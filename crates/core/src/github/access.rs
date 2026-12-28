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
//! GitPerseus), the organisation needs its single sign-on (`403` with `X-GitHub-SSO`), the
//! organisation restricts third-party apps (any other `403` that is not a rate limit), or,
//! after a push only, the account can read but not push (`200` with `push` false). Any
//! other answer finds nothing, and the run's own failure is shown as it is.
//!
//! A person waits on the failure while it is asked, so the asks of one failed run share
//! one limit, [`DEADLINE`] ([`ask_within`]); past it the failure is shown as it is.
//!
//! The answers are kept in memory for [`KEPT_FOR`] per `owner/name`, letter case aside
//! ([`AccessCache`]), so the minute's automatic fetch does not ask GitHub every minute; no
//! answer at all (no connection, past the limit) is kept for [`UNANSWERED_FOR`], so the
//! next failures do not wait again. A run on the repository that succeeds forgets its
//! answer, and an answer asked before that is not kept. Nothing is written to disk.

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

/// How long no answer (no connection, past the limit) is kept: GitHub is not asked about
/// that repository again meanwhile, and nothing is found.
pub const UNANSWERED_FOR: Duration = Duration::from_secs(60);

/// The most the asks of one failed run may take together before its failure is shown
/// without a finding.
pub const DEADLINE: Duration = Duration::from_secs(5);

/// Why GitPerseus's sign-in cannot reach a repository, as the check found it.
#[derive(Serialize, Deserialize, specta::Type, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Finding {
    /// `404`: the repository does not exist, this account cannot see it, or its
    /// organisation has not approved GitPerseus. Its button opens the app's access page.
    NotVisible,
    /// `200` after a failed push, `permissions.push` false: the account can read the
    /// repository but not push to it. Its button opens the repository's page.
    ReadOnly,
    /// `403` with `X-GitHub-SSO`: the organisation asks for its single sign-on before
    /// this sign-in may reach its repositories. Its button opens the sign-on page.
    SignOnNeeded,
    /// Any other `403` that is not a rate limit: the organisation restricts third-party
    /// apps and has not approved GitPerseus. Its button opens the app's access page.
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
    /// No answer at all: no connection, past the time limit. Kept for [`UNANSWERED_FOR`]
    /// only, so the next failures do not wait for it again.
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

    /// How long the answer is kept in an [`AccessCache`]; `None`: not kept.
    fn kept_for(&self) -> Option<Duration> {
        match self {
            Answer::SignedOut => None,
            Answer::Unreachable => Some(UNANSWERED_FOR),
            _ => Some(KEPT_FOR),
        }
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
    ask_within(endpoints, token, repo, Duration::MAX)
}

/// [`ask`], the request given at most `within` (never more than the agent's timeout): past
/// it, [`Answer::Unreachable`].
pub fn ask_within(
    endpoints: &Endpoints,
    token: &Secret,
    repo: &GithubRepo,
    within: Duration,
) -> Answer {
    ask_at(endpoints, token, repo, within, SystemTime::now())
}

/// [`ask_within`] with the time a rate limit's reset is measured from.
fn ask_at(
    endpoints: &Endpoints,
    token: &Secret,
    repo: &GithubRepo,
    within: Duration,
    now: SystemTime,
) -> Answer {
    let answer = match endpoints.get_within(&repo_url(endpoints, repo), token, within) {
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
    /// How long it is kept ([`Answer::kept_for`]).
    kept_for: Duration,
    /// The login of the account it was given to, when known: another account's answer is
    /// not used.
    login: Option<String>,
    /// The answer.
    answer: Answer,
}

/// What an [`AccessCache`] holds.
#[derive(Default)]
struct Held {
    /// The answers by key ([`AccessCache::key`]).
    answers: HashMap<String, Kept>,
    /// Per key, how many times its answer was forgotten: an ask begun before is not kept.
    generations: HashMap<String, u64>,
    /// How many times the whole cache was cleared: an ask begun before is not kept.
    epoch: u64,
}

/// Leave to keep the answer of one ask ([`AccessCache::lookup`], [`AccessCache::store`]):
/// worth nothing once the repository's answer was forgotten or the cache cleared since.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ticket {
    /// The repository's key.
    key: String,
    /// The key's generation when the ask began.
    generation: u64,
    /// The cache's epoch when the ask began.
    epoch: u64,
}

/// What [`AccessCache::lookup`] says about a repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lookup {
    /// An answer still kept: GitHub is not asked.
    Kept(Answer),
    /// Nothing kept: ask, then [`AccessCache::store`] with this ticket.
    Ask(Ticket),
}

/// The answers of [`ask`] kept for [`KEPT_FOR`] (no answer for [`UNANSWERED_FOR`]), per
/// `owner/name` in lower case. In memory only. Lock order: taken alone; no request is
/// made while it is held.
#[derive(Default)]
pub struct AccessCache {
    /// The answers and their generations.
    held: Mutex<Held>,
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

    /// The answer kept about `repo` for the account `login` when it is still kept at
    /// `now` and was given to that account; else the ticket to ask with.
    pub fn lookup(&self, repo: &GithubRepo, login: Option<&str>, now: Instant) -> Lookup {
        let key = Self::key(repo);
        let held = self.lock();
        if let Some(kept) = held.answers.get(&key)
            && now.saturating_duration_since(kept.at) < kept.kept_for
            && kept.login.as_deref() == login
        {
            return Lookup::Kept(kept.answer.clone());
        }
        Lookup::Ask(Ticket {
            generation: held.generations.get(&key).copied().unwrap_or(0),
            epoch: held.epoch,
            key,
        })
    }

    /// Keeps `answer`, asked at `now` for the account `login` with `ticket`, when it may be
    /// kept ([`Answer::SignedOut`] is not) and the repository's answer was neither
    /// forgotten nor the cache cleared since the ticket was given.
    pub fn store(&self, ticket: &Ticket, login: Option<&str>, now: Instant, answer: &Answer) {
        let mut held = self.lock();
        let current = held.generations.get(&ticket.key).copied().unwrap_or(0);
        if current != ticket.generation || held.epoch != ticket.epoch {
            return;
        }
        match answer.kept_for() {
            Some(kept_for) => {
                held.answers.insert(
                    ticket.key.clone(),
                    Kept {
                        at: now,
                        kept_for,
                        login: login.map(str::to_string),
                        answer: answer.clone(),
                    },
                );
            }
            None => {
                held.answers.remove(&ticket.key);
            }
        }
    }

    /// The answer about `repo` for the account `login` ([`AccessCache::lookup`]), else
    /// `ask`'s, kept as [`AccessCache::store`] says. `ask` runs with no lock held.
    pub fn answer(
        &self,
        repo: &GithubRepo,
        login: Option<&str>,
        now: Instant,
        ask: impl FnOnce() -> Answer,
    ) -> Answer {
        match self.lookup(repo, login, now) {
            Lookup::Kept(answer) => answer,
            Lookup::Ask(ticket) => {
                let answer = ask();
                self.store(&ticket, login, now, &answer);
                answer
            }
        }
    }

    /// Forgets the answer about `repo` (a run on it succeeded, its remote changed); an ask
    /// about it begun before is not kept.
    pub fn forget(&self, repo: &GithubRepo) {
        let key = Self::key(repo);
        let mut held = self.lock();
        held.answers.remove(&key);
        *held.generations.entry(key).or_insert(0) += 1;
    }

    /// Forgets every answer (the account changed); no ask begun before is kept.
    pub fn clear(&self) {
        let mut held = self.lock();
        held.answers.clear();
        held.generations.clear();
        held.epoch += 1;
    }

    /// The cache, whatever a panic left.
    fn lock(&self) -> std::sync::MutexGuard<'_, Held> {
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
    fn a_401_is_not_kept_and_no_answer_is_kept_for_a_minute() {
        let cache = AccessCache::new();
        let r = repo("acme", "app");
        let now = Instant::now();
        let asks = std::cell::Cell::new(0);
        let ask = |answer: Answer| {
            asks.set(asks.get() + 1);
            answer
        };
        for _ in 0..2 {
            cache.answer(&r, None, now, || ask(Answer::SignedOut));
        }
        assert_eq!(asks.get(), 2);
        // No answer: not asked again for a minute, and nothing is found meanwhile.
        cache.answer(&r, None, now, || ask(Answer::Unreachable));
        let kept = cache.answer(&r, None, now + Duration::from_secs(59), || {
            ask(Answer::NotVisible)
        });
        assert_eq!(
            (kept.clone(), kept.finding(true)),
            (Answer::Unreachable, None)
        );
        assert_eq!(asks.get(), 3);
        cache.answer(&r, None, now + UNANSWERED_FOR, || ask(Answer::NotVisible));
        assert_eq!(asks.get(), 4);
    }

    #[test]
    fn an_answer_asked_before_a_forget_or_a_clear_is_not_kept() {
        let cache = AccessCache::new();
        let r = repo("acme", "app");
        let now = Instant::now();
        let Lookup::Ask(ticket) = cache.lookup(&r, None, now) else {
            panic!("nothing kept yet")
        };
        // A run on the repository succeeded while it was asked.
        cache.forget(&repo("ACME", "app"));
        cache.store(&ticket, None, now, &Answer::NotVisible);
        let Lookup::Ask(ticket) = cache.lookup(&r, None, now) else {
            panic!("the late answer was kept")
        };
        // The account changed while it was asked.
        cache.clear();
        cache.store(&ticket, None, now, &Answer::NotVisible);
        let Lookup::Ask(ticket) = cache.lookup(&r, None, now) else {
            panic!("the late answer was kept")
        };
        cache.store(&ticket, None, now, &Answer::NotVisible);
        assert_eq!(
            cache.lookup(&r, None, now),
            Lookup::Kept(Answer::NotVisible)
        );
    }

    #[test]
    fn an_ask_within_a_limit_ends_there_with_no_answer() {
        let server = TestServer::start_silent();
        let start = Instant::now();
        let answer = ask_within(
            &Endpoints::local(&server.base),
            &token(),
            &repo("acme", "app"),
            Duration::from_millis(300),
        );
        assert_eq!(answer, Answer::Unreachable);
        assert!(
            start.elapsed() < Duration::from_secs(2),
            "{:?}",
            start.elapsed()
        );
        assert_eq!(server.seen().len(), 1);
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
