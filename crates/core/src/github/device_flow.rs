//! GitHub's device flow: `POST /login/device/code` gives a code for the person to enter
//! on GitHub; `POST /login/oauth/access_token` is then asked, no more often than GitHub's
//! interval (5 seconds longer after each `slow_down`), until GitHub answers with a token,
//! a refusal, or the code's expiry.
//!
//! Every ending is one plain sentence (the constants below). None holds the device code,
//! the token, or anything of the request.

use std::time::Duration;

use serde::Deserialize;

use super::http::{Endpoints, Failure};
use super::{SCOPE, Secret, shown_text};
use crate::{CoreError, ErrorKind, Result};

/// The grant type of the device flow's token request.
const GRANT_TYPE: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// What GitHub adds to the interval after `slow_down`, in seconds.
const SLOW_DOWN_STEP: u64 = 5;

/// The longest a code is waited for, whatever GitHub says: 30 minutes.
const MAX_EXPIRY: u64 = 30 * 60;

/// The longest interval accepted from GitHub, in seconds.
const MAX_INTERVAL: u64 = 120;

/// Shown when GitHub could not be reached or did not answer in time; the other GitHub
/// modules show it too.
pub const NETWORK: &str = "Could not reach GitHub. Check the connection and try again.";
/// Shown when the code expired, by GitHub's `expired_token` or because the next request
/// would come after the expiry.
pub const EXPIRED: &str =
    "The code expired before it was entered on GitHub. Connect again to get a new one.";
/// Shown for GitHub's `access_denied`: the person declined on GitHub.
pub const DENIED: &str = "Access was not granted on GitHub, so GitPerseus is not connected.";
/// Shown for GitHub's `device_flow_disabled`: the OAuth App does not allow the device flow.
pub const DISABLED: &str =
    "GitHub refused the sign-in: device flow is not enabled for GitPerseus's GitHub app.";
/// Shown for any answer of a shape GitPerseus does not read: an unknown error code, a
/// missing field, a code or token of the wrong shape, a redirect or a body too large.
pub const UNEXPECTED: &str =
    "GitHub gave an answer GitPerseus does not understand. Try again later.";
/// The ending when the person stopped the connect while it waited. The connect then reads
/// `Idle` (`GithubAccount::connect_run`), so this sentence is not shown.
pub const CANCELLED: &str = "Connecting to GitHub was cancelled.";

/// The code GitHub gave: the user code is shown to the person; the device code is a
/// secret, used only in the token requests.
pub struct DeviceCode {
    /// What the person types on GitHub, as `XXXX-XXXX`.
    pub user_code: String,
    /// The secret half: sent only in the form of the token requests to the login host,
    /// never shown, logged or put on the clipboard; its `Debug` above leaves it out. The
    /// account gives it to `redact`, so a plain copy sits in the redaction lists.
    pub(crate) device_code: Secret,
    /// How long to wait between token requests: GitHub's interval, kept within 1 second and
    /// `MAX_INTERVAL`, 5 seconds when GitHub gave none.
    pub(crate) interval: Duration,
    /// How long the code is waited for: GitHub's expiry, at most `MAX_EXPIRY`, 15 minutes
    /// when GitHub gave none.
    pub(crate) expires_in: Duration,
}

impl std::fmt::Debug for DeviceCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceCode")
            .field("user_code", &self.user_code)
            .finish_non_exhaustive()
    }
}

/// A token GitHub gave, and the scopes it says it granted: GitHub may grant fewer than
/// were asked for. `scopes` is `None` when the answer has no `scope` field at all.
#[derive(Debug)]
pub(crate) struct Granted {
    /// Its `Debug` prints nothing of the token.
    pub token: Secret,
    /// The scopes GitHub says it granted, as it spelled them; `None` when the answer did
    /// not say.
    pub scopes: Option<Vec<String>>,
}

/// The fields of either answer GitPerseus reads; the rest is ignored.
#[derive(Deserialize, Default)]
struct Reply {
    /// The code answer's device code; wrapped in a `Secret` as soon as it is taken out.
    device_code: Option<String>,
    /// The code answer's user code; accepted only when `is_user_code` passes.
    user_code: Option<String>,
    /// The code's lifetime in seconds, as GitHub gives it.
    expires_in: Option<u64>,
    /// The polling interval in seconds: in the code answer, and in a `slow_down` answer.
    interval: Option<u64>,
    /// The token answer's token; wrapped in a `Secret` as soon as it is taken out.
    access_token: Option<String>,
    /// The token answer's granted scopes, comma-separated.
    scope: Option<String>,
    /// GitHub's error code (`authorization_pending`, `slow_down`, `expired_token`, …),
    /// untrusted: matched against the known codes; put in an unknown code's error detail
    /// through `shown_text` only when it is a plain word and no description came.
    error: Option<String>,
    /// GitHub's description of the error, untrusted: put in an unknown code's error
    /// detail through `shown_text`. The connect's ending keeps only the message, so
    /// neither this nor the code is shown.
    error_description: Option<String>,
}

/// An ending of the flow: `message`, one of the constants above, with no detail.
fn failed(kind: ErrorKind, message: &str) -> CoreError {
    CoreError::new(kind, message)
}

/// The ending for a request that got no answer to read: `NETWORK` for no connection or a
/// timeout, `UNEXPECTED` for the rest.
fn http_failure(f: Failure) -> CoreError {
    match f {
        Failure::Network | Failure::Timeout => failed(ErrorKind::Io, NETWORK),
        Failure::Redirect | Failure::Moved | Failure::TooLarge => {
            failed(ErrorKind::Internal, UNEXPECTED)
        }
    }
}

/// The ending for GitHub's `error` code: `expired_token` is `EXPIRED`, `access_denied`
/// `DENIED`, `device_flow_disabled` `DISABLED`, and any other code `UNEXPECTED` with
/// GitHub's description (or the code, when it is a plain word) as the detail. In
/// `wait_for_token` the codes that mean "keep waiting" (`authorization_pending`,
/// `slow_down`) are handled first and never reach here; from `request_code` every code
/// does, and those two end as `UNEXPECTED`.
fn ending(error: &str, description: Option<&str>) -> CoreError {
    match error {
        "expired_token" => failed(ErrorKind::Cancelled, EXPIRED),
        "access_denied" => failed(ErrorKind::Cancelled, DENIED),
        "device_flow_disabled" => failed(ErrorKind::Internal, DISABLED),
        _ => CoreError {
            kind: ErrorKind::Internal,
            message: UNEXPECTED.into(),
            // GitHub's own words, as plain text; its code is shown only if it is a plain
            // word, never something else of the answer.
            detail: Some(match description {
                Some(d) => shown_text(d),
                None if error.bytes().all(|b| b.is_ascii_lowercase() || b == b'_') => {
                    shown_text(error)
                }
                None => String::new(),
            }),
            log_entry: None,
            access: None,
        },
    }
}

/// The answer's JSON; `UNEXPECTED` when it is not the object expected.
fn parse(body: &[u8]) -> Result<Reply> {
    serde_json::from_slice(body).map_err(|_| failed(ErrorKind::Internal, UNEXPECTED))
}

/// Whether `code` looks like a user code: 4 to 16 capital letters, digits and `-`.
fn is_user_code(code: &str) -> bool {
    (4..=16).contains(&code.len())
        && code
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'-')
}

/// Whether `text` can be a token or a device code: 1 to 255 visible ASCII characters.
fn is_opaque(text: &str) -> bool {
    (1..=255).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_graphic())
}

/// Asks GitHub for a code for `client_id`, with the scope [`SCOPE`].
pub(crate) fn request_code(endpoints: &Endpoints, client_id: &str) -> Result<DeviceCode> {
    let url = format!("{}/login/device/code", endpoints.login);
    let answer = endpoints
        .post_form(&url, &[("client_id", client_id), ("scope", SCOPE)])
        .map_err(http_failure)?;
    let reply = parse(&answer.body.map_err(http_failure)?)?;
    if let Some(error) = &reply.error {
        return Err(ending(error, reply.error_description.as_deref()));
    }
    let (Some(device_code), Some(user_code), true) =
        (reply.device_code, reply.user_code, answer.status == 200)
    else {
        return Err(failed(ErrorKind::Internal, UNEXPECTED));
    };
    let device_code = Secret::new(device_code);
    if !is_opaque(device_code.expose()) || !is_user_code(&user_code) {
        return Err(failed(ErrorKind::Internal, UNEXPECTED));
    }
    Ok(DeviceCode {
        user_code,
        device_code,
        interval: Duration::from_secs(reply.interval.unwrap_or(5).clamp(1, MAX_INTERVAL)),
        expires_in: Duration::from_secs(reply.expires_in.unwrap_or(900).min(MAX_EXPIRY)),
    })
}

/// The scopes in a token answer's `scope`: separated by commas (GitHub's form) or spaces.
fn scopes(scope: &str) -> Vec<String> {
    scope
        .split([',', ' '])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Asks for the token until GitHub gives it or the flow ends. `wait(d)` waits `d` before
/// each request and returns false when the person cancelled; the time it is asked to wait
/// counts towards the code's expiry.
pub(crate) fn wait_for_token(
    endpoints: &Endpoints,
    client_id: &str,
    code: &DeviceCode,
    wait: &mut dyn FnMut(Duration) -> bool,
) -> Result<Granted> {
    let url = format!("{}/login/oauth/access_token", endpoints.login);
    let mut interval = code.interval;
    let mut waited = Duration::ZERO;
    loop {
        // The next request would come after the code expired: it is not sent.
        if waited + interval > code.expires_in {
            return Err(failed(ErrorKind::Cancelled, EXPIRED));
        }
        if !wait(interval) {
            return Err(failed(ErrorKind::Cancelled, CANCELLED));
        }
        waited += interval;
        let answer = endpoints
            .post_form(
                &url,
                &[
                    ("client_id", client_id),
                    ("device_code", code.device_code.expose()),
                    ("grant_type", GRANT_TYPE),
                ],
            )
            .map_err(http_failure)?;
        let reply = parse(&answer.body.map_err(http_failure)?)?;
        match (reply.access_token, reply.error.as_deref()) {
            (Some(token), None) if answer.status == 200 => {
                let token = Secret::new(token);
                if !is_opaque(token.expose()) {
                    return Err(failed(ErrorKind::Internal, UNEXPECTED));
                }
                return Ok(Granted {
                    token,
                    scopes: reply.scope.as_deref().map(scopes),
                });
            }
            (_, Some("authorization_pending")) => {}
            (_, Some("slow_down")) => {
                let longer = interval.as_secs() + SLOW_DOWN_STEP;
                let given = reply.interval.unwrap_or(0);
                interval = Duration::from_secs(longer.max(given).min(MAX_INTERVAL));
            }
            (_, Some(error)) => return Err(ending(error, reply.error_description.as_deref())),
            (_, None) => return Err(failed(ErrorKind::Internal, UNEXPECTED)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::test_server::{Reply as R, TestServer, closed_base};

    const DEVICE: &str = "3584d83530557fdd1f46af8289938c8ef79f9dc5";
    const TOKEN: &str = "gho_16C7e42F292c6912E7710c838347Ae178B4a";

    fn code_reply() -> R {
        R::json(
            200,
            &format!(
                r#"{{"device_code":"{DEVICE}","user_code":"WDJB-MJHT","verification_uri":"https://github.com/login/device","expires_in":900,"interval":5}}"#
            ),
        )
    }

    fn error(code: &str) -> R {
        R::json(
            200,
            &format!(r#"{{"error":"{code}","error_description":"x"}}"#),
        )
    }

    fn token_reply() -> R {
        R::json(
            200,
            &format!(
                r#"{{"access_token":"{TOKEN}","token_type":"bearer","scope":"repo,write:public_key"}}"#
            ),
        )
    }

    /// A flow's ending, each wait it asked for, and the server it asked.
    type Flow<T> = (Result<T>, Vec<Duration>, TestServer);

    /// Runs the whole flow against `replies`, recording each wait; the token's text.
    fn flow(replies: Vec<R>) -> Flow<String> {
        let (result, waits, server) = granted(replies);
        (result.map(|(token, _)| token), waits, server)
    }

    /// Runs the whole flow against `replies`; the token's text and the scopes granted.
    fn granted(replies: Vec<R>) -> Flow<(String, Option<Vec<String>>)> {
        let server = TestServer::start(replies);
        let endpoints = Endpoints::local(&server.base);
        let mut waits = Vec::new();
        let result = request_code(&endpoints, "client123").and_then(|code| {
            assert_eq!(code.user_code, "WDJB-MJHT");
            wait_for_token(&endpoints, "client123", &code, &mut |d| {
                waits.push(d);
                true
            })
            .map(|g| (g.token.expose().to_string(), g.scopes))
        });
        (result, waits, server)
    }

    fn assert_no_secret(err: &CoreError) {
        let all = format!("{} {:?} {:?}", err.message, err.detail, err);
        assert!(!all.contains(DEVICE) && !all.contains(TOKEN), "{all}");
    }

    #[test]
    fn success_sends_the_documented_requests() {
        let (result, waits, server) = flow(vec![code_reply(), token_reply()]);
        assert_eq!(result.unwrap(), TOKEN);
        assert_eq!(waits, [Duration::from_secs(5)]);
        let seen = server.seen();
        assert_eq!(seen[0].method, "POST");
        assert_eq!(seen[0].path, "/login/device/code");
        // Every permission in one request, space-separated.
        assert_eq!(
            seen[0].body,
            "client_id=client123&scope=write%3Apublic_key+repo+workflow"
        );
        assert_eq!(seen[0].header("accept"), Some("application/json"));
        assert_eq!(seen[1].path, "/login/oauth/access_token");
        assert_eq!(
            seen[1].body,
            format!(
                "client_id=client123&device_code={DEVICE}&grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Adevice_code"
            )
        );
    }

    #[test]
    fn the_scopes_granted_are_read_from_the_token_answer() {
        let answer = |scope: Option<&str>| {
            let scope = scope.map_or(String::new(), |s| format!(r#","scope":"{s}""#));
            R::json(
                200,
                &format!(r#"{{"access_token":"{TOKEN}","token_type":"bearer"{scope}}}"#),
            )
        };
        for (scope, expected) in [
            (
                Some("repo,write:public_key"),
                vec!["repo", "write:public_key"],
            ),
            (
                Some("write:public_key repo"),
                vec!["write:public_key", "repo"],
            ),
            (Some("write:public_key"), vec!["write:public_key"]),
            (Some(""), vec![]),
        ] {
            let expected: Vec<String> = expected.into_iter().map(String::from).collect();
            let (result, _, _) = granted(vec![code_reply(), answer(scope)]);
            assert_eq!(result.unwrap().1, Some(expected), "{scope:?}");
        }
        // No `scope` field: GitHub said nothing of what it granted.
        let (result, _, _) = granted(vec![code_reply(), answer(None)]);
        assert_eq!(result.unwrap().1, None);
    }

    #[test]
    fn pending_then_success() {
        let (result, waits, _) = flow(vec![
            code_reply(),
            error("authorization_pending"),
            error("authorization_pending"),
            token_reply(),
        ]);
        assert_eq!(result.unwrap(), TOKEN);
        assert_eq!(waits.len(), 3);
    }

    #[test]
    fn slow_down_lengthens_the_interval_by_five_seconds() {
        let (result, waits, _) = flow(vec![
            code_reply(),
            error("slow_down"),
            error("authorization_pending"),
            error("slow_down"),
            token_reply(),
        ]);
        assert_eq!(result.unwrap(), TOKEN);
        let secs: Vec<u64> = waits.iter().map(Duration::as_secs).collect();
        assert_eq!(secs, [5, 10, 10, 15]);
    }

    #[test]
    fn expiry_from_github_and_from_the_clock() {
        let (result, _, _) = flow(vec![code_reply(), error("expired_token")]);
        let err = result.unwrap_err();
        assert_eq!(err.message, EXPIRED);
        assert_no_secret(&err);

        // A code that expires after 12 seconds, interval 5: asked at 5 s and 10 s; the next
        // request would be at 15 s, after the expiry, so it is not sent.
        let short = R::json(
            200,
            &format!(
                r#"{{"device_code":"{DEVICE}","user_code":"WDJB-MJHT","expires_in":12,"interval":5}}"#
            ),
        );
        let pending = error("authorization_pending");
        let (result, waits, server) = flow(vec![short, pending.clone(), pending.clone(), pending]);
        assert_eq!(result.unwrap_err().message, EXPIRED);
        assert_eq!(waits.len(), 2);
        // The code request and two token requests.
        assert_eq!(server.seen().len(), 3);

        // An interval longer than the code's life: no token request at all.
        let shorter = R::json(
            200,
            &format!(
                r#"{{"device_code":"{DEVICE}","user_code":"WDJB-MJHT","expires_in":4,"interval":5}}"#
            ),
        );
        let (result, waits, server) = flow(vec![shorter]);
        assert_eq!(result.unwrap_err().message, EXPIRED);
        assert!(waits.is_empty());
        assert_eq!(server.seen().len(), 1);
    }

    #[test]
    fn refusal_ends_the_flow() {
        let (result, _, _) = flow(vec![code_reply(), error("access_denied")]);
        let err = result.unwrap_err();
        assert_eq!(err.message, DENIED);
        assert_no_secret(&err);
    }

    #[test]
    fn cancel_stops_before_the_next_request() {
        let server = TestServer::start(vec![code_reply(), error("authorization_pending")]);
        let endpoints = Endpoints::local(&server.base);
        let code = request_code(&endpoints, "c").unwrap();
        let mut calls = 0;
        let err = wait_for_token(&endpoints, "c", &code, &mut |_| {
            calls += 1;
            calls < 2
        })
        .unwrap_err();
        assert_eq!(err.kind, ErrorKind::Cancelled);
        assert_eq!(err.message, CANCELLED);
        assert_eq!(server.seen().len(), 2);
    }

    #[test]
    fn device_flow_disabled_on_either_request() {
        let (result, _, _) = flow(vec![error("device_flow_disabled")]);
        assert_eq!(result.unwrap_err().message, DISABLED);
        let (result, _, _) = flow(vec![code_reply(), error("device_flow_disabled")]);
        assert_eq!(result.unwrap_err().message, DISABLED);
    }

    #[test]
    fn network_failure() {
        let endpoints = Endpoints::local(&closed_base());
        let err = request_code(&endpoints, "c").unwrap_err();
        assert_eq!(err.message, NETWORK);
        assert_eq!(err.kind, ErrorKind::Io);
    }

    #[test]
    fn unknown_errors_malformed_and_oversized_answers_leak_nothing() {
        let mut big = format!(r#"{{"error":"x","error_description":"{TOKEN}{DEVICE}"#).into_bytes();
        big.extend(vec![b'a'; 70 * 1024]);
        big.extend(b"\"}");
        for bad in [
            R::json(200, &format!("not json {TOKEN} {DEVICE}")),
            R {
                status: 200,
                body: big,
                headers: vec![],
            },
            R {
                status: 302,
                body: Vec::new(),
                headers: vec![("Location".into(), "https://elsewhere.example/".into())],
            },
            R::json(
                400,
                r#"{"error":"incorrect_device_code","error_description":"The device_code provided is not valid."}"#,
            ),
        ] {
            let (result, _, _) = flow(vec![code_reply(), bad]);
            let err = result.unwrap_err();
            assert_no_secret(&err);
            assert!(
                [UNEXPECTED].contains(&err.message.as_str()),
                "{}",
                err.message
            );
        }
    }

    #[test]
    fn a_strange_user_code_is_refused() {
        let reply = R::json(
            200,
            &format!(
                r#"{{"device_code":"{DEVICE}","user_code":"<b>x</b>","expires_in":900,"interval":5}}"#
            ),
        );
        let server = TestServer::start(vec![reply]);
        let err = request_code(&Endpoints::local(&server.base), "c").unwrap_err();
        assert_eq!(err.message, UNEXPECTED);
    }
}
