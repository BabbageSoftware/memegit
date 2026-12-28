//! The two REST calls the token is used for: `GET /user` (the login name) and
//! `POST /user/keys` (adding the app's public key). A `401` is told apart, so the caller
//! can drop the token.

use serde::Deserialize;

use super::http::{Endpoints, Failure};
use super::{Secret, is_login, shown_text};
use crate::{CoreError, ErrorKind};

/// Shown when GitHub answers `401`: the token is no longer valid; where a sign-in is held,
/// the caller drops it.
pub const UNAUTHORIZED: &str = "GitHub no longer accepts this sign-in. Connect again.";
/// The start of the sentence shown when GitHub refuses the key; followed by GitHub's
/// reason (cleaned by `shown_text`) or the status.
pub const KEY_REFUSED: &str = "GitHub did not add the key";
/// Shown for any answer GitPerseus cannot use: an unexpected status, a redirect, a body too
/// large or not of the expected shape. No text of GitHub's goes into it.
pub const FAILED: &str = "GitHub did not answer as expected. Try again later.";

/// How a call failed.
#[derive(Debug)]
pub enum ApiError {
    /// `401`: the token is no longer valid.
    Unauthorized,
    /// Anything else, as the sentence to show.
    Failed(CoreError),
}

impl ApiError {
    /// The error to show.
    pub fn into_core(self) -> CoreError {
        match self {
            ApiError::Unauthorized => CoreError::new(ErrorKind::Internal, UNAUTHORIZED),
            ApiError::Failed(e) => e,
        }
    }
}

/// The error for a request that got no answer to read: the network sentence for no
/// connection or a timeout, `FAILED` for the rest.
fn http_failure(f: Failure) -> ApiError {
    ApiError::Failed(match f {
        Failure::Network | Failure::Timeout => {
            CoreError::new(ErrorKind::Io, super::device_flow::NETWORK)
        }
        Failure::Redirect | Failure::Moved | Failure::TooLarge => {
            CoreError::new(ErrorKind::Internal, FAILED)
        }
    })
}

/// The one field read from `GET /user`; every other field is ignored.
#[derive(Deserialize)]
struct User {
    /// The account's login, untrusted: kept only when `is_login` accepts it.
    login: Option<String>,
}

/// The login name of the token's account; `None` when GitHub's answer has none of the
/// shape of a GitHub login (it is then never shown).
pub fn user_login(endpoints: &Endpoints, token: &Secret) -> Result<Option<String>, ApiError> {
    let answer = endpoints
        .get(&format!("{}/user", endpoints.api), token)
        .map_err(http_failure)?;
    match answer.status {
        200 => {}
        401 => return Err(ApiError::Unauthorized),
        _ => {
            return Err(ApiError::Failed(CoreError::new(
                ErrorKind::Internal,
                FAILED,
            )));
        }
    }
    let body = answer.body.map_err(http_failure)?;
    let user: User = serde_json::from_slice(&body)
        .map_err(|_| ApiError::Failed(CoreError::new(ErrorKind::Internal, FAILED)))?;
    Ok(user.login.filter(|l| is_login(l)))
}

/// GitHub's body when it refuses the key; read only for the reason to show.
#[derive(Deserialize)]
struct Refusal {
    /// GitHub's general message, untrusted; shown only through `shown_text`.
    message: Option<String>,
    /// The per-field errors; the first one with a message is the reason shown.
    #[serde(default)]
    errors: Vec<FieldError>,
}

/// One per-field error of a `Refusal`.
#[derive(Deserialize)]
struct FieldError {
    /// GitHub's text for the field ("key is already in use"), untrusted; shown only
    /// through `shown_text`.
    message: Option<String>,
}

/// Adds `public_key` to the account as `title`. A `201` means it was added, whatever the
/// answer's body (which is then not needed); only another status reads the body for
/// GitHub's reason.
pub fn add_key(
    endpoints: &Endpoints,
    token: &Secret,
    title: &str,
    public_key: &str,
) -> Result<(), ApiError> {
    let body = serde_json::json!({ "title": title, "key": public_key });
    let answer = endpoints
        .post_json(&format!("{}/user/keys", endpoints.api), token, &body)
        .map_err(http_failure)?;
    match answer.status {
        201 => Ok(()),
        401 => Err(ApiError::Unauthorized),
        status => {
            // GitHub's reason, as plain text: the field error ("key is already in use")
            // when there is one, else its message.
            let reason = answer
                .body
                .ok()
                .and_then(|body| serde_json::from_slice::<Refusal>(&body).ok())
                .and_then(|r| r.errors.into_iter().find_map(|e| e.message).or(r.message))
                .map(|r| shown_text(&r))
                .filter(|r| !r.is_empty());
            let message = match reason {
                Some(reason) => format!("{KEY_REFUSED}: {reason}."),
                None => format!("{KEY_REFUSED} (HTTP {status})."),
            };
            Err(ApiError::Failed(CoreError::new(
                ErrorKind::Internal,
                message,
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::test_server::{Reply, TestServer, closed_base};

    const TOKEN: &str = "gho_KNOWNtokenFORtests0123456789abcdef";

    fn token() -> Secret {
        Secret::new(TOKEN.into())
    }

    #[test]
    fn user_sends_the_token_and_reads_the_login() {
        let server = TestServer::start(vec![Reply::json(200, r#"{"login":"octo-cat","id":1}"#)]);
        let login = user_login(&Endpoints::local(&server.base), &token()).unwrap();
        assert_eq!(login.as_deref(), Some("octo-cat"));
        let seen = &server.seen()[0];
        assert_eq!((seen.method.as_str(), seen.path.as_str()), ("GET", "/user"));
        assert_eq!(
            seen.header("authorization"),
            Some(format!("Bearer {TOKEN}").as_str())
        );
        assert_eq!(seen.header("accept"), Some("application/vnd.github+json"));
    }

    #[test]
    fn a_login_of_another_shape_is_not_kept() {
        let server = TestServer::start(vec![Reply::json(200, r#"{"login":"<img src=x>"}"#)]);
        assert_eq!(
            user_login(&Endpoints::local(&server.base), &token()).unwrap(),
            None
        );
    }

    #[test]
    fn a_201_means_the_key_was_added_whatever_its_body() {
        for body in [vec![b'x'; 100 * 1024], b"not json".to_vec(), Vec::new()] {
            let server = TestServer::start(vec![Reply {
                status: 201,
                body,
                headers: vec![],
            }]);
            add_key(&Endpoints::local(&server.base), &token(), "t", "k").unwrap();
        }
    }

    #[test]
    fn add_key_posts_title_and_key() {
        let server = TestServer::start(vec![Reply::json(
            201,
            r#"{"id":2,"key":"ssh-ed25519 AAA","title":"t"}"#,
        )]);
        add_key(
            &Endpoints::local(&server.base),
            &token(),
            "GitPerseus (2026-12-23)",
            "ssh-ed25519 AAAA GitPerseus",
        )
        .unwrap();
        let seen = &server.seen()[0];
        assert_eq!(
            (seen.method.as_str(), seen.path.as_str()),
            ("POST", "/user/keys")
        );
        let body: serde_json::Value = serde_json::from_str(&seen.body).unwrap();
        assert_eq!(body["title"], "GitPerseus (2026-12-23)");
        assert_eq!(body["key"], "ssh-ed25519 AAAA GitPerseus");
    }

    #[test]
    fn unauthorized_is_told_apart() {
        for call in 0..2 {
            let server =
                TestServer::start(vec![Reply::json(401, r#"{"message":"Bad credentials"}"#)]);
            let ep = Endpoints::local(&server.base);
            let result = match call {
                0 => user_login(&ep, &token()).map(|_| ()),
                _ => add_key(&ep, &token(), "t", "k"),
            };
            assert!(matches!(result, Err(ApiError::Unauthorized)));
        }
    }

    #[test]
    fn a_key_already_in_use_says_so() {
        let server = TestServer::start(vec![Reply::json(
            422,
            r#"{"message":"Validation Failed","errors":[{"resource":"PublicKey","code":"custom","field":"key","message":"key is already in use"}]}"#,
        )]);
        let ApiError::Failed(err) =
            add_key(&Endpoints::local(&server.base), &token(), "t", "k").unwrap_err()
        else {
            panic!("not Failed")
        };
        assert_eq!(
            err.message,
            "GitHub did not add the key: key is already in use."
        );
    }

    #[test]
    fn no_failure_repeats_the_token() {
        let mut big = format!("{{\"message\":\"{TOKEN}").into_bytes();
        big.extend(vec![b'a'; 70 * 1024]);
        let replies = [
            Reply::json(
                422,
                &format!(
                    r#"{{"message":"Validation Failed","errors":[{{"message":"x"}}]}} {TOKEN}"#
                ),
            ),
            Reply::json(500, &format!("oops {TOKEN}")),
            Reply::json(200, &format!("{{not json {TOKEN}")),
            Reply {
                status: 422,
                body: big,
                headers: vec![],
            },
        ];
        for reply in replies {
            for call in 0..2 {
                let server = TestServer::start(vec![reply.clone()]);
                let ep = Endpoints::local(&server.base);
                let result = match call {
                    0 => user_login(&ep, &token()).map(|_| ()),
                    _ => add_key(&ep, &token(), "t", "k"),
                };
                let err = result.unwrap_err().into_core();
                let all = format!("{err:?}");
                assert!(!all.contains(TOKEN), "{all}");
            }
        }
        let err = user_login(&Endpoints::local(&closed_base()), &token())
            .unwrap_err()
            .into_core();
        assert!(!format!("{err:?}").contains(TOKEN));
    }
}
