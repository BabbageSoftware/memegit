//! The person's repositories on GitHub, for the picker: one page of
//! `GET /user/repos?affiliation=owner,collaborator,organization_member&sort=pushed&per_page=100&page=N`.
//!
//! What GitHub answers is untrusted. An entry is kept only when its owner has the shape of
//! a GitHub login ([`is_login`]) and its name the shape of a repository name
//! ([`is_repo_name`], the rule the app's own address check uses too, so every repository
//! listed can be added as a remote); the rest are dropped without a word. Only the two names and whether
//! the repository is private are kept: no address, no URL and no other text of the
//! answer. The interface builds the address from the two names. The next page is asked
//! for by its number, never by an address from the answer.
//!
//! Every failure is one of the sentences below; none holds GitHub's text or the token.

use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::http::{Endpoints, Failure};
use super::{LIST_SCOPE, Secret, is_login, is_repo_name};

/// The most repositories listed; then the picker says to type the address.
pub const LIMIT: u32 = 1000;

/// Repositories asked for per page: GitHub's largest page.
pub const PER_PAGE: u32 = 100;

/// The most pages asked for: twice [`LIMIT`] / [`PER_PAGE`]. The limit counts the
/// repositories kept, and pages that shift while they are read repeat some; this bounds
/// the requests whatever the answers.
pub const PAGES: u32 = 2 * LIMIT / PER_PAGE;

/// The largest page read. A page of 100 repositories is a few hundred KiB of JSON.
pub(crate) const MAX_PAGE_BODY: u64 = 4 * 1024 * 1024;

/// Shown when a page took longer than the request's time limit.
pub const TIMEOUT: &str = "GitHub took too long to answer. Try again.";
/// Shown when GitHub says the token's scopes lack `repo`; a new connect asks for it
/// (`SCOPE` holds it).
pub const NO_PERMISSION: &str =
    "memegit cannot list your repositories yet. Connect again in the GitHub section of Settings.";
/// The start of a rate limit's sentence; the wait, when GitHub gives one, follows.
pub const RATE_LIMITED: &str = "GitHub's limit on requests has been reached.";
/// Shown for a `403` that carries no rate limit's headers (GitHub's secondary limits may
/// carry none); the sign-in is left as it is.
pub const REFUSED_FOR_NOW: &str =
    "GitHub refused to list the repositories just now. Try again in a minute.";
/// Shown when a listing is asked for with no sign-in.
pub const SIGNED_OUT: &str = "Connect to GitHub first, in Settings.";

/// One repository as the interface gets it.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct ListedRepo {
    /// The owner's login, of a GitHub login's shape.
    pub owner: String,
    /// The repository's name: letters, digits, `.`, `_` and `-`.
    pub name: String,
    /// Whether GitHub says the repository is private.
    pub private: bool,
}

/// Why a listing ended without its list.
#[derive(Serialize, specta::Type, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ListProblem {
    /// GitHub could not be reached.
    Network,
    /// GitHub took longer than the time limit.
    Timeout,
    /// GitHub no longer accepts the sign-in (it is dropped), or there is none.
    SignedOut,
    /// The sign-in lacks the `repo` permission: connect again in Settings.
    NoPermission,
    /// GitHub's rate limit.
    RateLimited,
    /// Anything else.
    Other,
}

/// How the session's listing stands.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq)]
pub enum ListState {
    /// None asked for, or it was stopped.
    Idle,
    /// Pages are still coming.
    Loading,
    /// All listed; `truncated` when it stopped at [`LIMIT`] with more on GitHub.
    Done {
        /// The listing holds `LIMIT` repositories and GitHub had more past them.
        truncated: bool,
    },
    /// Ended, for this reason, with the sentence to show.
    Failed {
        /// The kind of failure, for the interface to pick its action (Retry, Connect).
        problem: ListProblem,
        /// The app's own sentence, one of the constants of this module or of `api` and
        /// `device_flow`; never GitHub's text.
        message: String,
    },
}

/// What the picker reads: the repositories from position `from` on, of listing
/// `listing` (`None`: no listing), how many there are in all, and how it stands.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq)]
pub struct RepoPage {
    /// The listing's number, so the picker can tell one listing from the next.
    pub listing: Option<u32>,
    /// The repositories kept so far, from position `from` on.
    pub repos: Vec<ListedRepo>,
    /// How many repositories the listing has kept so far, in all.
    pub total: u32,
    /// How the listing stands: idle (no listing, or it was stopped), loading, done (maybe
    /// cut at `LIMIT`), or failed.
    pub state: ListState,
}

/// A failure of one page: its kind and its sentence.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ListError {
    /// The kind of failure; met on a page, `SignedOut` drops the sign-in and `NoPermission`
    /// marks it as one that cannot list.
    pub problem: ListProblem,
    /// The app's sentence to show; never GitHub's text.
    pub message: String,
}

impl ListError {
    /// A failure of `problem` with the sentence `message`.
    pub(crate) fn new(problem: ListProblem, message: impl Into<String>) -> ListError {
        ListError {
            problem,
            message: message.into(),
        }
    }
}

/// One page as read: the entries kept, whether GitHub has more after it, and the owners
/// of kept entries that GitHub says are organisations (each once, in the page's order).
#[derive(Debug)]
pub(crate) struct Page {
    /// The entries whose owner and name passed the shape checks, in GitHub's order.
    pub repos: Vec<ListedRepo>,
    /// Whether the page was full and the `Link` header, when there was one, named a next
    /// page.
    pub more: bool,
    /// The owners GitHub marks as organisations, compared without case.
    pub orgs: Vec<String>,
}

/// The failure for a request that got no answer to read; no text of the request in it.
fn http_failure(f: Failure) -> ListError {
    match f {
        Failure::Network => ListError::new(ListProblem::Network, super::device_flow::NETWORK),
        Failure::Timeout => ListError::new(ListProblem::Timeout, TIMEOUT),
        Failure::Redirect | Failure::Moved | Failure::TooLarge => {
            ListError::new(ListProblem::Other, super::api::FAILED)
        }
    }
}

/// The address of page `page`: built here from fixed parts and the number only.
fn page_url(endpoints: &Endpoints, page: u32) -> String {
    format!(
        "{}/user/repos?affiliation=owner,collaborator,organization_member&sort=pushed&per_page={PER_PAGE}&page={page}",
        endpoints.api
    )
}

/// Page `page` (from 1) of the person's repositories. `now` is the time a rate limit's
/// reset is counted from.
pub(crate) fn fetch_page(
    endpoints: &Endpoints,
    token: &Secret,
    page: u32,
    now: SystemTime,
) -> Result<Page, ListError> {
    let answer = endpoints
        .get_limited(&page_url(endpoints, page), token, MAX_PAGE_BODY)
        .map_err(http_failure)?;
    if answer.status == 401 {
        return Err(ListError::new(
            ListProblem::SignedOut,
            super::api::UNAUTHORIZED,
        ));
    }
    // The one sign of a missing permission: GitHub says which scopes the token has, on
    // any answer, and `repo` is not among them (a `200` would then hold only public
    // repositories). Nothing else turns the sign-in into one that cannot list.
    if let Some(scopes) = answer.header("x-oauth-scopes")
        && !scopes.split(',').any(|s| s.trim() == LIST_SCOPE)
    {
        return Err(ListError::new(ListProblem::NoPermission, NO_PERMISSION));
    }
    match answer.status {
        200 => {}
        // A refusal for now (a rate limit, GitHub's secondary limits among them, which may
        // carry no header): a sentence and Retry, the sign-in left as it is.
        403 | 429 => {
            return Err(match rate_limit(&answer, now) {
                Some(message) => ListError::new(ListProblem::RateLimited, message),
                None if answer.status == 429 => {
                    ListError::new(ListProblem::RateLimited, format!("{RATE_LIMITED} {LATER}"))
                }
                None => ListError::new(ListProblem::RateLimited, REFUSED_FOR_NOW),
            });
        }
        _ => return Err(ListError::new(ListProblem::Other, super::api::FAILED)),
    }
    let body = answer.body.as_deref().map_err(|f| http_failure(*f))?;
    let entries: Vec<serde_json::Value> = serde_json::from_slice(body)
        .map_err(|_| ListError::new(ListProblem::Other, super::api::FAILED))?;
    let full = entries.len() >= PER_PAGE as usize;
    // GitHub's `Link` header names the next page when there is one; only that fact is
    // read, never its address. Without the header, a full page may have more.
    let more = full
        && answer
            .header("link")
            .is_none_or(|link| link.contains("rel=\"next\""));
    let kept: Vec<RawRepo> = entries
        .into_iter()
        .filter_map(|e| serde_json::from_value::<RawRepo>(e).ok())
        .filter(|r| is_login(&r.owner.login) && is_repo_name(&r.name))
        .collect();
    let mut orgs: Vec<String> = Vec::new();
    for r in &kept {
        if r.owner.kind.as_deref() == Some(ORGANIZATION)
            && !orgs.iter().any(|o| o.eq_ignore_ascii_case(&r.owner.login))
        {
            orgs.push(r.owner.login.clone());
        }
    }
    let repos = kept
        .into_iter()
        .map(|r| ListedRepo {
            owner: r.owner.login,
            name: r.name,
            private: r.private,
        })
        .collect();
    Ok(Page { repos, more, orgs })
}

/// The owner type GitHub gives an organisation (`owner.type`); any other value, or none,
/// is not one.
const ORGANIZATION: &str = "Organization";

/// The end of a rate limit's sentence when GitHub gives no wait.
const LATER: &str = "Try again later.";

/// The sentence for a rate limit, when the answer is one: `Retry-After` (seconds), or
/// `X-RateLimit-Remaining: 0` with `X-RateLimit-Reset` (seconds since 1970, UTC).
pub(crate) fn rate_limit(answer: &super::http::Answer, now: SystemTime) -> Option<String> {
    let number = |name: &str| {
        answer
            .header(name)
            .and_then(|v| v.trim().parse::<u64>().ok())
    };
    let wait = if answer.header("retry-after").is_some() {
        number("retry-after")
    } else if answer.header("x-ratelimit-remaining").map(str::trim) == Some("0") {
        let now = now.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
        number("x-ratelimit-reset").map(|reset| reset.saturating_sub(now))
    } else {
        return None;
    };
    Some(match wait {
        Some(secs) => {
            let minutes = secs.div_ceil(60).max(1);
            let unit = if minutes == 1 { "minute" } else { "minutes" };
            format!("{RATE_LIMITED} Try again in {minutes} {unit}.")
        }
        None => format!("{RATE_LIMITED} {LATER}"),
    })
}

/// The fields of one repository read from GitHub's answer (here, and in `repos_write`);
/// every other field, addresses included, is ignored. Untrusted until the names pass
/// `is_login` and `is_repo_name`.
#[derive(Deserialize)]
pub(crate) struct RawRepo {
    /// The repository's name as GitHub gives it.
    pub name: String,
    /// Whether the repository is private.
    pub private: bool,
    /// The repository's owner: its login and whether it is an organisation.
    pub owner: RawOwner,
}

/// The owner of a `RawRepo`.
#[derive(Deserialize)]
pub(crate) struct RawOwner {
    /// The owner's login as GitHub gives it; kept only when `is_login` accepts it.
    pub login: String,
    /// `User` or `Organization`; only compared with [`ORGANIZATION`].
    #[serde(rename = "type", default)]
    pub kind: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::api::{FAILED, UNAUTHORIZED};
    use crate::github::device_flow::NETWORK;
    use crate::github::test_server::{Reply, TestServer, closed_base};
    use crate::write::github_remote::GithubRemote;

    const TOKEN: &str = "gho_KNOWNtokenFORtests0123456789abcdef";

    fn token() -> Secret {
        Secret::new(TOKEN.into())
    }

    /// One entry of GitHub's answer, with some of the other fields GitHub sends.
    pub(crate) fn entry(owner: &str, name: &str, private: bool) -> serde_json::Value {
        serde_json::json!({
            "id": 1,
            "name": name,
            "full_name": format!("{owner}/{name}"),
            "private": private,
            "owner": { "login": owner, "id": 2, "type": "User" },
            "html_url": "https://evil.example/x",
            "ssh_url": "git@evil.example:x/y.git",
            "clone_url": "https://evil.example/x/y.git",
            "description": "<img src=x onerror=alert(1)>",
        })
    }

    fn page_reply(entries: Vec<serde_json::Value>, headers: &[(&str, &str)]) -> Reply {
        let mut reply = Reply::json(200, &serde_json::Value::Array(entries).to_string());
        for (k, v) in headers {
            reply.headers.push((k.to_string(), v.to_string()));
        }
        reply
    }

    fn fetch(reply: Reply) -> (Result<Page, ListError>, TestServer) {
        let server = TestServer::start(vec![reply]);
        let result = fetch_page(
            &Endpoints::local(&server.base),
            &token(),
            3,
            SystemTime::now(),
        );
        (result, server)
    }

    #[test]
    fn a_page_is_asked_for_by_its_number_with_the_token() {
        let (result, server) = fetch(page_reply(vec![entry("octocat", "app", true)], &[]));
        result.unwrap();
        let seen = &server.seen()[0];
        assert_eq!(seen.method, "GET");
        assert_eq!(
            seen.path,
            "/user/repos?affiliation=owner,collaborator,organization_member&sort=pushed&per_page=100&page=3"
        );
        assert_eq!(
            seen.header("authorization"),
            Some(format!("Bearer {TOKEN}").as_str())
        );
        assert_eq!(seen.header("accept"), Some("application/vnd.github+json"));
    }

    #[test]
    fn only_the_two_names_and_private_are_kept() {
        let (result, _) = fetch(page_reply(
            vec![
                entry("octocat", "app", true),
                entry("some-org", "service.rs", false),
            ],
            &[],
        ));
        let page = result.unwrap();
        assert_eq!(
            page.repos,
            [
                ListedRepo {
                    owner: "octocat".into(),
                    name: "app".into(),
                    private: true
                },
                ListedRepo {
                    owner: "some-org".into(),
                    name: "service.rs".into(),
                    private: false
                },
            ]
        );
        // Fewer than a full page: nothing more.
        assert!(!page.more);
    }

    #[test]
    fn the_owners_github_calls_organisations_are_noted_once() {
        let org = |owner: &str, name: &str| {
            let mut e = entry(owner, name, false);
            e["owner"]["type"] = serde_json::json!("Organization");
            e
        };
        let mut odd = entry("weird", "r", false);
        odd["owner"]["type"] = serde_json::json!(5);
        let (result, _) = fetch(page_reply(
            vec![
                entry("octocat", "mine", false),
                org("acme", "one"),
                entry("friend", "shared", false),
                org("ACME", "two"),
                org("-bad", "dropped"),
                org("tools-org", "x"),
                odd,
            ],
            &[],
        ));
        let page = result.unwrap();
        assert_eq!(page.orgs, ["acme", "tools-org"]);
        assert_eq!(page.repos.len(), 5);
    }

    #[test]
    fn entries_of_another_shape_are_dropped() {
        let mut odd = entry("octocat", "fine", false);
        odd["private"] = serde_json::json!("yes");
        let mut no_owner = entry("octocat", "fine", false);
        no_owner.as_object_mut().unwrap().remove("owner");
        let entries = vec![
            entry("octocat", "kept", false),
            entry("-bad", "r", false),
            entry("a--b", "r", false),
            entry("<b>x</b>", "r", false),
            entry("octocat", "a/b", false),
            entry("octocat", "..", false),
            entry("octocat", ".", false),
            entry("octocat", "", false),
            entry("octocat", "has space", false),
            entry("octocat", "é", false),
            entry("octocat", "x\u{202e}y", false),
            entry("octocat", &"r".repeat(101), false),
            entry("octocat", "-lead", false),
            entry("octocat", ".git", false),
            odd,
            no_owner,
            serde_json::json!("not an object"),
            serde_json::json!({ "name": 5, "owner": { "login": "octocat" }, "private": false }),
            entry("octocat", &"r".repeat(100), false),
            entry("octocat", ".github", false),
        ];
        let (result, _) = fetch(page_reply(entries, &[]));
        let names: Vec<String> = result.unwrap().repos.into_iter().map(|r| r.name).collect();
        assert_eq!(
            names,
            ["kept".to_string(), "r".repeat(100), ".github".into()]
        );
    }

    #[test]
    fn repository_names_are_recognised_by_shape() {
        for ok in [
            "a",
            "app",
            "my.app_2-x",
            ".github",
            "a..b",
            "r-",
            "x.git",
            &"x".repeat(100),
        ] {
            assert!(is_repo_name(ok), "{ok}");
        }
        for bad in [
            "",
            ".",
            "..",
            ".git",
            "-r",
            "a/b",
            "a b",
            "a\\b",
            "é",
            "a:b",
            &"x".repeat(101),
        ] {
            assert!(!is_repo_name(bad), "{bad}");
        }
    }

    #[test]
    fn the_addresses_built_from_kept_names_pass_the_apps_own_check() {
        let long = "r".repeat(100);
        for (owner, name) in [
            ("octocat", "app"),
            ("a-b", "x.y_z-1"),
            ("o", "foo.git"),
            ("some-org", ".github"),
            ("o", ".r.git"),
            ("o", long.as_str()),
        ] {
            assert!(is_login(owner) && is_repo_name(name));
            // The picker's two forms, each with `.git`; and without it, for a name that
            // does not itself end in `.git`.
            let mut addresses = vec![
                format!("git@github.com:{owner}/{name}.git"),
                format!("https://github.com/{owner}/{name}.git"),
            ];
            if !name.ends_with(".git") {
                addresses.push(format!("git@github.com:{owner}/{name}"));
                addresses.push(format!("https://github.com/{owner}/{name}"));
            }
            for address in addresses {
                let parsed = GithubRemote::parse(&address).unwrap();
                assert_eq!((parsed.owner.as_str(), parsed.repo.as_str()), (owner, name));
            }
        }
    }

    #[test]
    fn a_full_page_has_more_unless_github_says_it_is_the_last() {
        let full = || {
            (0..100)
                .map(|i| entry("o", &format!("r{i}"), false))
                .collect::<Vec<_>>()
        };
        let (result, _) = fetch(page_reply(full(), &[]));
        assert!(result.unwrap().more);
        let next = r#"<https://api.github.com/user/repos?page=4>; rel="next", <https://api.github.com/user/repos?page=9>; rel="last""#;
        let (result, _) = fetch(page_reply(full(), &[("Link", next)]));
        assert!(result.unwrap().more);
        let last = r#"<https://api.github.com/user/repos?page=2>; rel="prev", <https://api.github.com/user/repos?page=1>; rel="first""#;
        let (result, _) = fetch(page_reply(full(), &[("Link", last)]));
        assert!(!result.unwrap().more);
        // Dropped entries still count towards a full page.
        let mut odd = full();
        odd[0] = entry("-x", "r", false);
        let (result, _) = fetch(page_reply(odd, &[]));
        let page = result.unwrap();
        assert!(page.more && page.repos.len() == 99);
    }

    #[test]
    fn a_token_without_repo_cannot_list() {
        let (result, _) = fetch(page_reply(
            vec![entry("o", "r", false)],
            &[("X-OAuth-Scopes", "write:public_key")],
        ));
        assert_eq!(
            result.unwrap_err(),
            ListError::new(ListProblem::NoPermission, NO_PERMISSION)
        );
        let (result, _) = fetch(page_reply(
            vec![entry("o", "r", false)],
            &[("X-OAuth-Scopes", "repo, write:public_key")],
        ));
        assert_eq!(result.unwrap().repos.len(), 1);
        // GitHub's say on the scopes counts whatever the status.
        let mut refused = Reply::json(403, r#"{"message":"Resource not accessible"}"#);
        refused
            .headers
            .push(("X-OAuth-Scopes".into(), "write:public_key".into()));
        let (result, _) = fetch(refused);
        assert_eq!(result.unwrap_err().problem, ListProblem::NoPermission);
    }

    #[test]
    fn a_403_or_429_without_that_evidence_is_a_refusal_for_now() {
        let bare = Reply::json(
            403,
            r#"{"message":"You have exceeded a secondary rate limit"}"#,
        );
        let (result, _) = fetch(bare);
        assert_eq!(
            result.unwrap_err(),
            ListError::new(ListProblem::RateLimited, REFUSED_FOR_NOW)
        );
        let mut with_repo = Reply::json(403, "{}");
        with_repo
            .headers
            .push(("X-OAuth-Scopes".into(), "repo, write:public_key".into()));
        let (result, _) = fetch(with_repo);
        assert_eq!(
            result.unwrap_err(),
            ListError::new(ListProblem::RateLimited, REFUSED_FOR_NOW)
        );
        let (result, _) = fetch(Reply::json(429, "{}"));
        assert_eq!(
            result.unwrap_err(),
            ListError::new(
                ListProblem::RateLimited,
                format!("{RATE_LIMITED} Try again later.")
            )
        );
    }

    #[test]
    fn the_rate_limit_says_when_it_resets() {
        let now = SystemTime::now();
        let reset = now.duration_since(UNIX_EPOCH).unwrap().as_secs() + 14 * 60 + 5;
        let limited = |status: u16, headers: Vec<(String, String)>| Reply {
            status,
            body: br#"{"message":"API rate limit exceeded"}"#.to_vec(),
            headers,
        };
        let run = |reply: Reply| {
            let server = TestServer::start(vec![reply]);
            fetch_page(&Endpoints::local(&server.base), &token(), 1, now).unwrap_err()
        };
        let err = run(limited(
            403,
            vec![
                ("X-RateLimit-Remaining".into(), "0".into()),
                ("X-RateLimit-Reset".into(), reset.to_string()),
            ],
        ));
        assert_eq!(err.problem, ListProblem::RateLimited);
        assert_eq!(
            err.message,
            format!("{RATE_LIMITED} Try again in 15 minutes.")
        );
        let err = run(limited(429, vec![("Retry-After".into(), "30".into())]));
        assert_eq!(
            err.message,
            format!("{RATE_LIMITED} Try again in 1 minute.")
        );
        let err = run(limited(403, vec![("Retry-After".into(), "120".into())]));
        assert_eq!(
            err.message,
            format!("{RATE_LIMITED} Try again in 2 minutes.")
        );
        let err = run(limited(429, vec![]));
        assert_eq!(err.message, format!("{RATE_LIMITED} Try again later."));
        let err = run(limited(
            403,
            vec![
                ("X-RateLimit-Remaining".into(), "0".into()),
                ("X-RateLimit-Reset".into(), "soon".into()),
            ],
        ));
        assert_eq!(err.message, format!("{RATE_LIMITED} Try again later."));
    }

    #[test]
    fn each_failure_is_one_sentence_without_githubs_text_or_the_token() {
        let cases = [
            (
                Reply::json(401, r#"{"message":"Bad credentials"}"#),
                ListProblem::SignedOut,
                UNAUTHORIZED,
            ),
            (
                Reply::json(500, &format!("oops {TOKEN}")),
                ListProblem::Other,
                FAILED,
            ),
            (
                Reply::json(404, r#"{"message":"Not Found"}"#),
                ListProblem::Other,
                FAILED,
            ),
            (
                Reply::json(200, &format!("{{not json {TOKEN}")),
                ListProblem::Other,
                FAILED,
            ),
            (
                Reply::json(200, r#"{"message":"an object"}"#),
                ListProblem::Other,
                FAILED,
            ),
            (
                Reply {
                    status: 200,
                    body: vec![b'['; MAX_PAGE_BODY as usize + 1],
                    headers: vec![],
                },
                ListProblem::Other,
                FAILED,
            ),
            (
                Reply {
                    status: 302,
                    body: Vec::new(),
                    headers: vec![("Location".into(), "https://elsewhere.example/".into())],
                },
                ListProblem::Other,
                FAILED,
            ),
        ];
        for (reply, problem, message) in cases {
            let (result, server) = fetch(reply);
            let err = result.unwrap_err();
            assert_eq!((err.problem, err.message.as_str()), (problem, message));
            assert!(!format!("{err:?}").contains(TOKEN));
            // One request: a redirect is not followed.
            assert_eq!(server.seen().len(), 1);
        }
        let err = fetch_page(
            &Endpoints::local(&closed_base()),
            &token(),
            1,
            SystemTime::now(),
        )
        .unwrap_err();
        assert_eq!(err.problem, ListProblem::Network);
        assert_eq!(err.message, NETWORK);
    }

    #[test]
    fn a_timeout_is_said_as_one() {
        assert_eq!(
            http_failure(Failure::Timeout),
            ListError::new(ListProblem::Timeout, TIMEOUT)
        );
    }
}
