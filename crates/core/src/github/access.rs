//! Whether the GitHub sign-in can reach a repository, asked only after a network Git run
//! (a fetch, a pull, a push) against a remote on `github.com` failed while an account is
//! connected: one request, `GET /repos/OWNER/REPO` with the token ([`ask`]).
//!
//! Only four things of GitHub's answer are read: its status; on a `200`, the account's
//! `permissions.push` (not `permissions.pull`: a `200` already says the account can see
//! the repository); on a `403`, whether `X-GitHub-SSO` is there and
//! what it says (see [`sign_on_page`]); and the rate limit's headers. No text of GitHub's
//! body is kept, shown or logged.
//!
//! What it may find ([`Finding`]): the repository is not visible to the account (`404`:
//! it does not exist, the account cannot see it, or its organisation has not approved
//! memegit), the organisation needs its single sign-on (`403` with `X-GitHub-SSO`), the
//! organisation restricts third-party apps (any other `403` that is not a rate limit), or,
//! after a push only, the account can read but not push (`200` with `push` false). Any
//! other answer finds nothing, and the run's own failure is shown as it is.
//!
//! The answers are kept in memory for [`KEPT_FOR`] per `owner/name`, letter case aside
//! ([`AccessCache`]), so the minute's automatic fetch does not ask GitHub every minute; a
//! run on the repository that succeeds forgets its answer. Nothing is written to disk.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

use super::Secret;
use super::http::{Endpoints, Failure};
use super::pulls::{GithubRepo, repo_url};
use super::web::{GithubPage, sign_on_page};

/// How long an answer is kept before GitHub is asked again.
pub const KEPT_FOR: Duration = Duration::from_secs(5 * 60);

/// Why memegit's sign-in cannot reach a repository, as the check found it.
#[derive(Serialize, Deserialize, specta::Type, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Finding {
    /// `404`: the repository does not exist, this account cannot see it, or its
    /// organisation has not approved memegit. Its button opens the app's access page.
    NotVisible,
    /// `200` after a failed push, `permissions.push` false: the account can read the
    /// repository but not push to it. Its button opens the repository's page.
    ReadOnly,
    /// `403` with `X-GitHub-SSO`: the organisation asks for its single sign-on before
    /// this sign-in may reach its repositories. Its button opens the sign-on page.
    SignOnNeeded,
    /// Any other `403` that is not a rate limit: the organisation restricts third-party
    /// apps and has not approved memegit. Its button opens the app's access page.
    OrgNotApproved,
}

/// GitHub's answer about a repository, as it is kept: the same whatever run failed (a
/// push reads [`Answer::Permissions`] differently from a fetch, see [`Answer::finding`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// `200`: the account sees the repository; whether it may push.
    Permissions {
        /// `permissions.push`; `false` when GitHub gave no `true`.
        push: bool,
    },
    /// `404`.
    NotVisible,
    /// `403` with `X-GitHub-SSO`: the sign-on page to open (see [`sign_on_page`]); `None`
    /// when the owner is not of a login's shape, so no page is built.
    SignOn(Option<GithubPage>),
    /// Any other `403` that is not a rate limit.
    OrgNotApproved,
    /// Nothing to say: a rate limit, a `429`, a `5xx`, any other status, a redirect, a body
    /// of another shape. Kept like a finding, so GitHub is not asked again at once.
    Unknown,
    /// No answer at all: no connection, a timeout. Not kept: the next failure asks again.
    Unreachable,
    /// `401`: the sign-in is no longer accepted. Not kept; the caller drops the sign-in,
    /// as every `401` does.
    SignedOut,
}

impl Answer {
    /// What this answer finds after a failed run that was a push (`push`) or not.
    pub fn finding(&self, push: bool) -> Option<Finding> {
        match self {
            Answer::Permissions { push: false } if push => Some(Finding::ReadOnly),
            Answer::NotVisible => Some(Finding::NotVisible),
            Answer::SignOn(_) => Some(Finding::SignOnNeeded),
            Answer::OrgNotApproved => Some(Finding::OrgNotApproved),
            _ => None,
        }
    }

    /// Whether the answer is kept in an [`AccessCache`].
    fn is_kept(&self) -> bool {
        !matches!(self, Answer::Unreachable | Answer::SignedOut)
    }
}

/// The one field read of a `200`'s body; every other field is ignored.
#[derive(Deserialize)]
struct Repository {
    /// The account's permissions on the repository; absent when GitHub gives none.
    permissions: Option<Permissions>,
}

/// The account's permissions, as GitHub gives them on a repository. `pull` is not read:
/// a `200` already says the account can see the repository.
#[derive(Deserialize)]
struct Permissions {
    /// Whether the account may push.
    #[serde(default)]
    push: bool,
}

/// Asks GitHub about `repo` with `token`: one `GET {api}/repos/OWNER/REPO`, the two names
/// percent-encoded, through the shared agent (its timeout, no redirect followed, only the
/// API host). The token goes in the header only, never in the address.
pub fn ask(endpoints: &Endpoints, token: &Secret, repo: &GithubRepo) -> Answer {
    ask_at(endpoints, token, repo, SystemTime::now())
}

/// [`ask`] with the time a rate limit's reset is measured from.
fn ask_at(endpoints: &Endpoints, token: &Secret, repo: &GithubRepo, now: SystemTime) -> Answer {
    let answer = match endpoints.get(&repo_url(endpoints, repo), token) {
        Ok(answer) => answer,
        Err(Failure::Network | Failure::Timeout) => return Answer::Unreachable,
        Err(Failure::Redirect | Failure::Moved | Failure::TooLarge) => return Answer::Unknown,
    };
    match answer.status {
        200 => match answer.body.as_deref() {
            Ok(body) => match serde_json::from_slice::<Repository>(body) {
                Ok(r) => Answer::Permissions {
                    push: r.permissions.is_some_and(|p| p.push),
                },
                Err(_) => Answer::Unknown,
            },
            Err(_) => Answer::Unknown,
        },
        401 => Answer::SignedOut,
        404 => Answer::NotVisible,
        403 if answer.header("x-github-sso").is_some() => {
            Answer::SignOn(sign_on_page(answer.header("x-github-sso"), &repo.owner))
        }
        403 if super::repos::rate_limit(&answer, now).is_some() => Answer::Unknown,
        403 => Answer::OrgNotApproved,
        _ => Answer::Unknown,
    }
}

/// One kept answer.
#[derive(Clone, Debug)]
struct Kept {
    /// When GitHub gave it.
    at: Instant,
    /// The login of the account it was given to, when known: another account's answer is
    /// not used.
    login: Option<String>,
    /// The answer.
    answer: Answer,
}

/// The answers of [`ask`] kept for [`KEPT_FOR`], per `owner/name` in lower case. In memory
/// only. Lock order: taken alone; no request is made while it is held.
#[derive(Default)]
pub struct AccessCache {
    /// The answers by key ([`AccessCache::key`]).
    held: Mutex<HashMap<String, Kept>>,
}

impl AccessCache {
    /// An empty cache.
    pub fn new() -> AccessCache {
        AccessCache::default()
    }

    /// The key of `repo`: `owner/name` in lower case, as GitHub matches names.
    fn key(repo: &GithubRepo) -> String {
        format!("{}/{}", repo.owner, repo.name).to_ascii_lowercase()
    }

    /// The answer about `repo` for the account `login`: the one kept when it is younger
    /// than [`KEPT_FOR`] at `now` and was given to that account; else `ask`'s, kept when it
    /// may be ([`Answer::Unreachable`] and [`Answer::SignedOut`] are not). `ask` runs with
    /// no lock held.
    pub fn answer(
        &self,
        repo: &GithubRepo,
        login: Option<&str>,
        now: Instant,
        ask: impl FnOnce() -> Answer,
    ) -> Answer {
        let key = Self::key(repo);
        let kept = self.lock().get(&key).cloned();
        if let Some(kept) = kept
            && now.saturating_duration_since(kept.at) < KEPT_FOR
            && kept.login.as_deref() == login
        {
            return kept.answer;
        }
        let answer = ask();
        let mut held = self.lock();
        if answer.is_kept() {
            held.insert(
                key,
                Kept {
                    at: now,
                    login: login.map(str::to_string),
                    answer: answer.clone(),
                },
            );
        } else {
            held.remove(&key);
        }
        answer
    }

    /// Forgets the answer about `repo`: a run on it succeeded.
    pub fn forget(&self, repo: &GithubRepo) {
        self.lock().remove(&Self::key(repo));
    }

    /// The map, whatever a panic left.
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Kept>> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// What a failure's error carries when the check found something: the tab and the remote
/// it is about (the remote by its name, byte for byte one `git remote` listed), the
/// repository's owner and name as the address check read them, the account's login when
/// known, and the finding. The interface words it; owner, name and login are shown only
/// through its `oneLine`. Nothing of the remote's address but owner and name is in it.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct AccessNote {
    /// The tab the run was in.
    pub tab: u32,
    /// The remote the run failed against.
    pub remote: String,
    /// The repository's owner on GitHub, of a login's shape or as the address check read it.
    pub owner: String,
    /// The repository's name on GitHub.
    pub name: String,
    /// The connected account's login, when known (of a login's shape).
    pub login: Option<String>,
    /// What the check found.
    pub finding: Finding,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::test_server::{Reply, TestServer, closed_base};

    const TOKEN: &str = "gho_KNOWNtokenFORtests0123456789abcdef";

    fn token() -> Secret {
        Secret::new(TOKEN.into())
    }

    fn repo(owner: &str, name: &str) -> GithubRepo {
        GithubRepo {
            owner: owner.into(),
            name: name.into(),
        }
    }

    fn with_headers(status: u16, headers: &[(&str, &str)]) -> Reply {
        let mut reply = Reply::json(status, r#"{"message":"x"}"#);
        reply
            .headers
            .extend(headers.iter().map(|(k, v)| (k.to_string(), v.to_string())));
        reply
    }

    /// Asks once against a server answering `reply`; the answer and what was sent.
    fn asked(reply: Reply) -> (Answer, crate::github::test_server::Seen) {
        let server = TestServer::start(vec![reply]);
        let answer = ask(
            &Endpoints::local(&server.base),
            &token(),
            &repo("acme", "app"),
        );
        let seen = server.seen();
        assert_eq!(seen.len(), 1);
        (answer, seen[0].clone())
    }

    #[test]
    fn one_get_of_the_repository_with_the_token_in_the_header_only() {
        let (_, seen) = asked(Reply::json(200, r#"{"permissions":{"pull":true}}"#));
        assert_eq!(
            (seen.method.as_str(), seen.path.as_str()),
            ("GET", "/repos/acme/app")
        );
        assert_eq!(
            seen.header("authorization"),
            Some(format!("Bearer {TOKEN}").as_str())
        );
        assert_eq!(seen.header("accept"), Some("application/vnd.github+json"));
        assert!(!seen.path.contains(TOKEN));
    }

    #[test]
    fn the_names_are_percent_encoded_in_the_path() {
        let server = TestServer::start(vec![Reply::json(404, "{}")]);
        ask(
            &Endpoints::local(&server.base),
            &token(),
            &repo("a b", "c?d#e/f"),
        );
        assert_eq!(server.seen()[0].path, "/repos/a%20b/c%3Fd%23e%2Ff");
    }

    #[test]
    fn a_200_reads_push_and_finds_read_only_only_after_a_push() {
        let (answer, _) = asked(Reply::json(
            200,
            r#"{"permissions":{"pull":true,"push":true,"admin":false}}"#,
        ));
        assert_eq!(answer, Answer::Permissions { push: true });
        assert_eq!(answer.finding(true), None);
        assert_eq!(answer.finding(false), None);
        let (answer, _) = asked(Reply::json(
            200,
            r#"{"permissions":{"pull":true,"push":false}}"#,
        ));
        assert_eq!(answer, Answer::Permissions { push: false });
        assert_eq!(answer.finding(true), Some(Finding::ReadOnly));
        assert_eq!(answer.finding(false), None);
        // No permissions at all (a public repository read without them): no push.
        let (answer, _) = asked(Reply::json(200, r#"{"name":"app"}"#));
        assert_eq!(answer.finding(true), Some(Finding::ReadOnly));
        let (answer, _) = asked(Reply::json(200, "not json"));
        assert_eq!(answer, Answer::Unknown);
        assert_eq!(answer.finding(true), None);
    }

    #[test]
    fn a_404_is_not_visible() {
        let (answer, _) = asked(Reply::json(404, r#"{"message":"Not Found"}"#));
        assert_eq!(answer, Answer::NotVisible);
        assert_eq!(answer.finding(false), Some(Finding::NotVisible));
        assert_eq!(answer.finding(true), Some(Finding::NotVisible));
    }

    #[test]
    fn a_403_with_the_sign_on_header_needs_the_sign_on() {
        let (answer, _) = asked(with_headers(
            403,
            &[(
                "X-GitHub-SSO",
                "required; url=https://github.com/orgs/acme/sso?authorization_request=Zz9",
            )],
        ));
        assert_eq!(
            answer,
            Answer::SignOn(Some(GithubPage::OrgSignOn {
                org: "acme".into(),
                request: Some("Zz9".into()),
            }))
        );
        assert_eq!(answer.finding(false), Some(Finding::SignOnNeeded));
        // A header naming another page: the plain sign-on page of the owner.
        let (answer, _) = asked(with_headers(
            403,
            &[("X-GitHub-SSO", "required; url=https://evil.example/x")],
        ));
        assert_eq!(
            answer,
            Answer::SignOn(Some(GithubPage::OrgSignOn {
                org: "acme".into(),
                request: None,
            }))
        );
    }

    #[test]
    fn a_rate_limited_403_or_a_429_finds_nothing() {
        for reply in [
            with_headers(403, &[("x-ratelimit-remaining", "0")]),
            with_headers(
                403,
                &[("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "1")],
            ),
            with_headers(403, &[("retry-after", "30")]),
            Reply::json(429, "{}"),
        ] {
            let (answer, _) = asked(reply);
            assert_eq!(answer, Answer::Unknown);
            assert_eq!(answer.finding(true), None);
        }
    }

    #[test]
    fn a_plain_403_is_an_organisation_that_has_not_approved() {
        let (answer, _) = asked(with_headers(403, &[("x-ratelimit-remaining", "4999")]));
        assert_eq!(answer, Answer::OrgNotApproved);
        assert_eq!(answer.finding(false), Some(Finding::OrgNotApproved));
    }

    #[test]
    fn a_401_is_signed_out_and_anything_else_finds_nothing() {
        let (answer, _) = asked(Reply::json(401, r#"{"message":"Bad credentials"}"#));
        assert_eq!(answer, Answer::SignedOut);
        assert_eq!(answer.finding(true), None);
        for status in [500, 502, 410, 422, 400] {
            let (answer, _) = asked(Reply::json(status, "{}"));
            assert_eq!(answer, Answer::Unknown, "{status}");
            assert_eq!(answer.finding(true), None, "{status}");
        }
        let (answer, _) = asked(with_headers(301, &[("Location", "https://evil.example/")]));
        assert_eq!(answer, Answer::Unknown);
        let unreachable = ask(
            &Endpoints::local(&closed_base()),
            &token(),
            &repo("acme", "app"),
        );
        assert_eq!(unreachable, Answer::Unreachable);
        assert_eq!(unreachable.finding(true), None);
    }

    #[test]
    fn an_answer_is_kept_for_five_minutes_per_repository_and_account() {
        let cache = AccessCache::new();
        let r = repo("Acme", "App");
        let start = Instant::now();
        let asks = std::cell::Cell::new(0);
        let ask = || {
            asks.set(asks.get() + 1);
            Answer::NotVisible
        };
        assert_eq!(cache.answer(&r, Some("me"), start, ask), Answer::NotVisible);
        // The same repository in another letter case, within five minutes: not asked.
        let same = repo("acme", "app");
        let later = start + Duration::from_secs(299);
        assert_eq!(
            cache.answer(&same, Some("me"), later, ask),
            Answer::NotVisible
        );
        assert_eq!(asks.get(), 1);
        // Another account is asked for.
        cache.answer(&same, Some("other"), later, ask);
        assert_eq!(asks.get(), 2);
        // Five minutes on: asked again.
        let after = later + KEPT_FOR;
        cache.answer(&same, Some("other"), after, ask);
        assert_eq!(asks.get(), 3);
        // A success forgets it.
        cache.forget(&r);
        cache.answer(&same, Some("other"), after, ask);
        assert_eq!(asks.get(), 4);
    }

    #[test]
    fn no_answer_and_a_401_are_not_kept() {
        let cache = AccessCache::new();
        let r = repo("acme", "app");
        let now = Instant::now();
        for answer in [Answer::Unreachable, Answer::SignedOut] {
            let asks = std::cell::Cell::new(0);
            for _ in 0..2 {
                cache.answer(&r, None, now, || {
                    asks.set(asks.get() + 1);
                    answer.clone()
                });
            }
            assert_eq!(asks.get(), 2, "{answer:?}");
        }
    }

    #[test]
    fn a_kept_answer_is_asked_with_one_request_against_the_server() {
        let server = TestServer::start(vec![Reply::json(404, "{}")]);
        let endpoints = Endpoints::local(&server.base);
        let cache = AccessCache::new();
        let r = repo("acme", "app");
        let now = Instant::now();
        for _ in 0..3 {
            let answer = cache.answer(&r, Some("me"), now, || ask(&endpoints, &token(), &r));
            assert_eq!(answer.finding(false), Some(Finding::NotVisible));
        }
        assert_eq!(server.seen().len(), 1);
    }
}
