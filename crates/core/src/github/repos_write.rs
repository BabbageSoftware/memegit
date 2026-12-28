//! Repositories on GitHub: creating one for the account or an
//! organisation, forking one into the account and waiting for the fork, and the
//! repositories related to one (the one it was forked from, and its forks). Also the reads
//! of the local repository these need: a listed remote's GitHub repository, a new remote's
//! name, the branch a publish pushes.
//!
//! Every request goes to `endpoints.api`, its address built here from fixed parts and
//! names already checked, each percent-encoded. What GitHub answers is untrusted: of it
//! only an owner's login that passes [`is_login`], a repository name that passes
//! [`is_repo_name`], `private`, and which of a closed list of refusals an answer is are
//! kept. A failure is a [`RepoProblem`], which holds no text; its sentence is the app's own
//! ([`sentence`]), never GitHub's.

use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;
use serde_json::{Value, json};

use super::http::{Answer, Endpoints, Failure, Method};
use super::pulls::{GithubRepo, repo_url};
use super::repos::{ListedRepo, MAX_PAGE_BODY, RawRepo, rate_limit};
use super::web::encode;
use super::{LIST_SCOPE, Secret, is_login, is_repo_name};
use crate::read::refs;
use crate::write::github_remote::github_repo_of;
use crate::write::remote_ops::{current_push_branch, is_remote_name, is_usable_remote};
use crate::{CoreError, ErrorKind, HeadState, Repo, Result};

/// The most characters of a new repository's description.
pub const MAX_DESCRIPTION_CHARS: usize = 350;

/// How long a fork is waited for.
pub const FORK_WAIT: Duration = Duration::from_secs(30);

/// The least time between two looks at whether a fork exists.
pub const FORK_POLL: Duration = Duration::from_secs(1);

/// Forks asked for: the first page of GitHub's largest.
pub const FORKS_PER_PAGE: u32 = 100;

/// The design's sentence when the fork is not there after [`FORK_WAIT`].
pub const STILL_MAKING: &str =
    "The fork is still being made. Add it from \"Add a remote\" in a minute.";

/// The design's sentence for any refusal GitPerseus does not tell apart.
pub const REFUSED: &str = "GitHub did not accept that.";

/// Why a request failed. [`sentence`] says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepoProblem {
    /// The owner already has a repository of that name.
    NameTaken,
    /// The organisation does not let the person create a repository there (or GitHub
    /// does not show it to them).
    OrgRefused,
    /// The sign-in lacks the permission: GitHub's list of the token's scopes has no
    /// `repo`, or it refused creating in the person's own account.
    NoPermission,
    /// GitHub's rate limit.
    RateLimited,
    /// `401`: the sign-in is no longer accepted.
    SignedOut,
    /// A request that changes something got no readable answer (no network, a timeout, an
    /// answer too long): GitHub may have done it all the same.
    Unanswered,
    /// A look that changes nothing got no answer.
    Unreachable,
    /// Anything else: GitHub did not accept that.
    Refused,
}

/// The sentence for `problem`; `owner` and `name` are the repository asked for, already
/// checked.
pub fn sentence(problem: RepoProblem, owner: &str, name: &str) -> String {
    match problem {
        RepoProblem::NameTaken => format!("{owner} already has a repository named {name}."),
        RepoProblem::OrgRefused => {
            format!("{owner} does not allow you to create repositories there.")
        }
        RepoProblem::NoPermission => "The GitHub sign-in lacks permission for this. Connect again in the GitHub section of Settings.".into(),
        RepoProblem::RateLimited => "GitHub's request limit is reached. Try again later.".into(),
        RepoProblem::SignedOut => "Sign in to GitHub again.".into(),
        RepoProblem::Unanswered => "GitHub did not answer, so it may have done it all the same. Look on GitHub before trying again.".into(),
        RepoProblem::Unreachable => "Could not reach GitHub. Try again.".into(),
        RepoProblem::Refused => REFUSED.into(),
    }
}

/// The design's sentence when a publish's push fails after the repository was created.
pub fn push_failed(repo: &GithubRepo) -> String {
    format!(
        "{}/{} was created on GitHub, but the push failed. Push again from the toolbar.",
        repo.owner, repo.name
    )
}

/// A refusal of the app's own, with `message` as its sentence.
fn refused(message: impl Into<String>) -> CoreError {
    CoreError::new(ErrorKind::Internal, message)
}

/// Refuses a name a new repository cannot have: 1 to 100 letters, digits, `.`, `-` and
/// `_`; not `.` or `..` (nor `.git`, nor starting with `-`: see [`is_repo_name`]).
pub fn check_name(name: &str) -> Result<()> {
    if is_repo_name(name) {
        Ok(())
    } else {
        Err(refused(
            "A repository's name is 1 to 100 letters, digits, \".\", \"-\" and \"_\", \
             not \".\", \"..\" or \".git\", and does not start with \"-\".",
        ))
    }
}

/// Refuses a description longer than [`MAX_DESCRIPTION_CHARS`] characters or holding a
/// control or format character (a line break among them).
pub fn check_description(description: &str) -> Result<()> {
    let shaped = description.chars().count() <= MAX_DESCRIPTION_CHARS
        && !description
            .chars()
            .any(|c| c.is_control() || crate::write::clone_url::is_format_char(c));
    if shaped {
        Ok(())
    } else {
        Err(refused(format!(
            "A description is at most {MAX_DESCRIPTION_CHARS} characters, on one line."
        )))
    }
}

/// What a create sends; every part already checked.
pub struct NewRepo<'a> {
    /// The owner: the account's login, or an organisation's.
    pub owner: &'a str,
    /// Whether `owner` is the account itself (`POST /user/repos`), not an organisation
    /// (`POST /orgs/OWNER/repos`).
    pub account: bool,
    /// The repository's name; `check_name` has accepted it.
    pub name: &'a str,
    /// The description, possibly empty; `check_description` has accepted it.
    pub description: &'a str,
    /// Whether the repository is made private.
    pub private: bool,
}

/// Whether the answer says which scopes the token has and `repo` is not among them.
fn lacks_scope(answer: &Answer) -> bool {
    answer
        .header("x-oauth-scopes")
        .is_some_and(|scopes| !scopes.split(',').any(|s| s.trim() == LIST_SCOPE))
}

/// Which refusal an answer other than success is. `org`: the request created in an
/// organisation, whose `403` or `404` says it does not allow it; `account`: in the
/// person's own account, whose `403` says the sign-in lacks the permission.
fn refusal(answer: &Answer, org: bool, account: bool) -> RepoProblem {
    if lacks_scope(answer) {
        return RepoProblem::NoPermission;
    }
    match answer.status {
        401 => RepoProblem::SignedOut,
        429 => RepoProblem::RateLimited,
        403 if rate_limit(answer, SystemTime::now()).is_some() => RepoProblem::RateLimited,
        403 | 404 if org => RepoProblem::OrgRefused,
        403 if account => RepoProblem::NoPermission,
        422 if name_taken(answer) => RepoProblem::NameTaken,
        _ => RepoProblem::Refused,
    }
}

/// Whether a `422`'s errors say the name is taken: an entry for the field `name` whose
/// message says it already exists. Only compared; nothing of it is kept.
fn name_taken(answer: &Answer) -> bool {
    let Ok(body) = answer.body.as_deref() else {
        return false;
    };
    let Ok(value) = serde_json::from_slice::<Value>(body) else {
        return false;
    };
    value
        .get("errors")
        .and_then(Value::as_array)
        .is_some_and(|errors| {
            errors.iter().any(|e| {
                e.get("field").and_then(Value::as_str) == Some("name")
                    && e.get("message")
                        .and_then(Value::as_str)
                        .is_some_and(|m| m.contains("already exists"))
            })
        })
}

/// The problem a request that changes something is, when it got no answer to read.
fn unanswered(failure: Failure) -> RepoProblem {
    match failure {
        Failure::Network | Failure::Timeout | Failure::TooLarge => RepoProblem::Unanswered,
        Failure::Redirect | Failure::Moved => RepoProblem::Refused,
    }
}

/// The problem a look is, when it got no answer to read.
fn unreachable(failure: Failure) -> RepoProblem {
    match failure {
        Failure::Network | Failure::Timeout => RepoProblem::Unreachable,
        Failure::Redirect | Failure::Moved | Failure::TooLarge => RepoProblem::Refused,
    }
}

/// A repository of an answer, as kept: its owner and name when both have the shapes
/// kept.
fn kept(value: &Value) -> Option<ListedRepo> {
    let raw: RawRepo = serde_json::from_value(value.clone()).ok()?;
    let shaped = is_login(&raw.owner.login) && is_repo_name(&raw.name);
    shaped.then_some(ListedRepo {
        owner: raw.owner.login,
        name: raw.name,
        private: raw.private,
    })
}

/// The answer's body as JSON; [`RepoProblem::Refused`] when it is not.
fn json_of(answer: &Answer) -> std::result::Result<Value, RepoProblem> {
    let body = answer.body.as_deref().map_err(|_| RepoProblem::Refused)?;
    serde_json::from_slice(body).map_err(|_| RepoProblem::Refused)
}

/// Creates the empty repository `new` on GitHub (no README, so the first push cannot
/// conflict). Its owner and name are those asked for, already checked.
pub fn create(
    e: &Endpoints,
    t: &Secret,
    new: &NewRepo<'_>,
) -> std::result::Result<(), RepoProblem> {
    let url = if new.account {
        format!("{}/user/repos", e.api)
    } else {
        format!("{}/orgs/{}/repos", e.api, encode(new.owner))
    };
    let body = json!({
        "name": new.name,
        "description": new.description,
        "private": new.private,
        "auto_init": false,
    });
    let answer = e
        .send_json(Method::Post, &url, t, &body, MAX_PAGE_BODY)
        .map_err(unanswered)?;
    match answer.status {
        201 => Ok(()),
        _ => Err(refusal(&answer, !new.account, new.account)),
    }
}

/// Asks GitHub to fork `source` into the person's account; the fork's owner and name as
/// GitHub answers them, when both have the shapes kept (else [`RepoProblem::Refused`]).
pub fn fork(
    e: &Endpoints,
    t: &Secret,
    source: &GithubRepo,
) -> std::result::Result<GithubRepo, RepoProblem> {
    let url = format!("{}/forks", repo_url(e, source));
    let answer = e
        .send_json(Method::Post, &url, t, &json!({}), MAX_PAGE_BODY)
        .map_err(unanswered)?;
    if !(200..=299).contains(&answer.status) {
        return Err(refusal(&answer, false, false));
    }
    let fork = kept(&json_of(&answer)?).ok_or(RepoProblem::Refused)?;
    Ok(GithubRepo {
        owner: fork.owner,
        name: fork.name,
    })
}

/// Whether `repo` exists on GitHub (and the sign-in sees it): `200` yes, `404` not yet.
pub fn exists(
    e: &Endpoints,
    t: &Secret,
    repo: &GithubRepo,
) -> std::result::Result<bool, RepoProblem> {
    let answer = e
        .get_limited(&repo_url(e, repo), t, MAX_PAGE_BODY)
        .map_err(unreachable)?;
    match answer.status {
        200 => Ok(true),
        404 if !lacks_scope(&answer) => Ok(false),
        _ => Err(refusal(&answer, false, false)),
    }
}

/// The time a wait is counted in, and the pause between two looks. The app's is
/// [`Clock`]; tests give one whose time moves only when it pauses.
pub trait Pace {
    /// The time now, as this pace counts it.
    fn now(&self) -> Instant;
    /// Pauses for `pause`; false when the wait was cancelled meanwhile (or before).
    fn wait(&self, pause: Duration) -> bool;
}

/// The real time, cancelled when `cancelled` says so (looked at every 50 ms).
pub struct Clock<F: Fn() -> bool>(pub F);

impl<F: Fn() -> bool> Pace for Clock<F> {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn wait(&self, pause: Duration) -> bool {
        let end = Instant::now() + pause;
        loop {
            if (self.0)() {
                return false;
            }
            let now = Instant::now();
            if now >= end {
                return true;
            }
            std::thread::sleep((end - now).min(Duration::from_millis(50)));
        }
    }
}

/// How a wait for a fork ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waited {
    /// GitHub answered `200` for the fork: it exists and the sign-in sees it.
    Ready,
    /// Not there after [`FORK_WAIT`].
    StillMaking,
    /// The pace said the wait was cancelled; no look is made after that.
    Cancelled,
}

/// Waits until `repo` exists: looks at once, then at most once every [`FORK_POLL`],
/// until [`FORK_WAIT`] has passed since the first look or `pace` is cancelled.
pub fn wait_for(
    e: &Endpoints,
    t: &Secret,
    repo: &GithubRepo,
    pace: &dyn Pace,
) -> std::result::Result<Waited, RepoProblem> {
    let start = pace.now();
    loop {
        let asked = pace.now();
        if exists(e, t, repo)? {
            return Ok(Waited::Ready);
        }
        let now = pace.now();
        if now.duration_since(start) >= FORK_WAIT {
            return Ok(Waited::StillMaking);
        }
        let pause = FORK_POLL.saturating_sub(now.duration_since(asked));
        if !pace.wait(pause) {
            return Ok(Waited::Cancelled);
        }
    }
}

/// The repositories related to one, for the picker's `Related` group.
#[derive(Serialize, specta::Type, Clone, Debug, Default, PartialEq, Eq)]
pub struct Related {
    /// The repository it was forked from, if any.
    pub parent: Option<ListedRepo>,
    /// Its forks: the first [`FORKS_PER_PAGE`], those with names of the shapes kept.
    pub forks: Vec<ListedRepo>,
}

/// The repository `repo` was forked from, and its first [`FORKS_PER_PAGE`] forks: two
/// requests, `GET /repos/OWNER/REPO` and one page of `GET …/forks`.
pub fn related(
    e: &Endpoints,
    t: &Secret,
    repo: &GithubRepo,
) -> std::result::Result<Related, RepoProblem> {
    let look = |url: &str| {
        let answer = e.get_limited(url, t, MAX_PAGE_BODY).map_err(unreachable)?;
        if answer.status != 200 {
            return Err(refusal(&answer, false, false));
        }
        json_of(&answer)
    };
    let base = repo_url(e, repo);
    let parent = look(&base)?.get("parent").and_then(kept);
    let forks = match look(&format!("{base}/forks?per_page={FORKS_PER_PAGE}&page=1"))? {
        Value::Array(entries) => entries.iter().filter_map(kept).collect(),
        _ => return Err(RepoProblem::Refused),
    };
    Ok(Related { parent, forks })
}

/// The GitHub repository of remote `remote`: only when `remote` is, byte for byte, one of
/// the configured remotes' names that may reach Git, and its address passes the address
/// check. Read in-process.
pub fn remote_repo(repo: &Repo, remote: &str) -> Result<Option<GithubRepo>> {
    let gix = repo.gix_for_read()?;
    let listed = refs::remote_names(&gix)
        .into_iter()
        .any(|n| n == remote && is_usable_remote(&n));
    Ok(listed.then(|| github_of(&gix, remote)).flatten())
}

/// The GitHub repository a push to remote `remote` goes to, as Git would push: its
/// `pushurl` when it has one, else its `url`, with `url.<base>.insteadOf` and
/// `pushInsteadOf` applied as Git applies them. See [`run_repo`].
pub fn push_repo(repo: &Repo, remote: &str) -> Result<Option<GithubRepo>> {
    run_repo(repo, remote, gix::remote::Direction::Push)
}

/// The GitHub repository a fetch from remote `remote` reads, as Git would fetch: its `url`
/// with `url.<base>.insteadOf` applied as Git applies it. See [`run_repo`].
pub fn fetch_repo(repo: &Repo, remote: &str) -> Result<Option<GithubRepo>> {
    run_repo(repo, remote, gix::remote::Direction::Fetch)
}

/// The GitHub repository a run of `direction` against remote `remote` reaches, its
/// addresses rewritten as Git rewrites them. Only when `remote` is, byte for byte, one of
/// the configured remotes' names that may reach Git, the run goes to exactly one address,
/// and that address passes the address check; `None` otherwise (the values are the
/// configuration's, untrusted: only checked, never shown). Read in-process.
fn run_repo(
    repo: &Repo,
    remote: &str,
    direction: gix::remote::Direction,
) -> Result<Option<GithubRepo>> {
    use gix::bstr::ByteSlice;
    let gix = repo.gix_for_read()?;
    let listed = refs::remote_names(&gix)
        .into_iter()
        .any(|n| n == remote && is_usable_remote(&n));
    if !listed {
        return Ok(None);
    }
    let Ok(found) = gix.find_remote(remote.as_bytes().as_bstr()) else {
        return Ok(None);
    };
    let urls: Vec<String> = found
        .urls(direction)
        .map(|u| u.to_bstring().to_string())
        .collect();
    Ok(match urls.as_slice() {
        [url] => github_repo_of(url),
        _ => None,
    })
}

/// The GitHub repository of the active remote, when it is one.
pub fn active_repo(repo: &Repo) -> Result<Option<GithubRepo>> {
    let gix = repo.gix_for_read()?;
    let active = refs::active_remote(&gix, &refs::remote_names(&gix));
    Ok(active.and_then(|remote| github_of(&gix, &remote)))
}

/// The GitHub repository of the remote the current branch's pull requests default to
/// ([`home_remote`](crate::read::upstream::home_remote)), when it is one.
pub fn home_repo(repo: &Repo) -> Result<Option<GithubRepo>> {
    let gix = repo.gix_for_read()?;
    let branch = match crate::repo::head_state(&gix)? {
        HeadState::Branch(name) => Some(name),
        _ => None,
    };
    Ok(crate::read::pull_request::home_github(&gix, branch.as_deref()).map(|(_, gh)| gh))
}

/// The GitHub repository of `remote`'s stored address, when the address is one on GitHub
/// that `github_repo_of` accepts. The caller has checked `remote` is a listed remote.
fn github_of(gix: &gix::Repository, remote: &str) -> Option<GithubRepo> {
    refs::stored_address(gix.config_snapshot().plumbing(), remote)
        .as_deref()
        .and_then(github_repo_of)
}

/// Refuses `name` for a new remote: outside the names GitPerseus adds, or taken (letter
/// case aside, as Git's branches of two such remotes would collide).
pub fn check_new_remote(repo: &Repo, name: &str) -> Result<()> {
    if !is_remote_name(name) {
        return Err(refused(
            "That is not a valid remote name: use letters, digits, \".\", \"_\" and \"-\".",
        ));
    }
    let gix = repo.gix_for_read()?;
    if let Some(taken) = refs::remote_names(&gix)
        .into_iter()
        .find(|r| r.eq_ignore_ascii_case(name))
    {
        return Err(refused(format!("A remote named {taken} already exists.")));
    }
    Ok(())
}

/// The branch a publish pushes: the current branch when it has a commit and a push of
/// the current branch takes it; `None` on no branch or one with no commit yet.
pub fn publish_branch(repo: &Repo) -> Result<Option<String>> {
    let gix = repo.gix_for_read()?;
    Ok(match crate::repo::head_state(&gix)? {
        HeadState::Branch(name) => current_push_branch(&gix, &name).ok().map(|_| name),
        _ => None,
    })
}

/// Whether `remote` is the active remote now.
pub fn is_active_remote(repo: &Repo, remote: &str) -> Result<bool> {
    let gix = repo.gix_for_read()?;
    Ok(refs::active_remote(&gix, &refs::remote_names(&gix)).as_deref() == Some(remote))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::test_server::{Reply, Seen, TestServer, closed_base};
    use std::cell::{Cell, RefCell};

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

    fn body(seen: &Seen) -> Value {
        serde_json::from_str(&seen.body).unwrap()
    }

    fn with_scopes(mut reply: Reply, scopes: &str) -> Reply {
        reply.headers.push(("X-OAuth-Scopes".into(), scopes.into()));
        reply
    }

    fn new<'a>(owner: &'a str, account: bool) -> NewRepo<'a> {
        NewRepo {
            owner,
            account,
            name: "app",
            description: "A thing",
            private: true,
        }
    }

    #[test]
    fn names_are_checked_by_each_bound() {
        for ok in ["a", "my.app_2-x", ".github", "a..b", &"x".repeat(100)] {
            assert!(check_name(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            ".",
            "..",
            ".git",
            "-x",
            "a b",
            "a/b",
            "a\u{7}b",
            "a\nb",
            "é",
            &"x".repeat(101),
        ] {
            let err = check_name(bad).unwrap_err();
            assert_eq!(err.kind, ErrorKind::Internal, "{bad:?}");
        }
    }

    #[test]
    fn descriptions_are_checked_by_length_and_characters() {
        for ok in ["", "A tool.", &"é".repeat(350), "<b>plain</b> text"] {
            assert!(check_description(ok).is_ok(), "{ok}");
        }
        for bad in [
            &"x".repeat(351),
            "two\nlines",
            "tab\there",
            "nul\0",
            "bell\u{7}",
            "turn\u{202e}around",
            "zero\u{200b}width",
            // The line and paragraph separators (Zl, Zp) break a line too.
            "line\u{2028}separator",
            "paragraph\u{2029}separator",
        ] {
            let err = check_description(bad).unwrap_err();
            assert_eq!(
                err.message,
                "A description is at most 350 characters, on one line."
            );
        }
    }

    #[test]
    fn a_create_for_the_account_posts_to_user_repos_with_the_json_body() {
        let server = TestServer::start(vec![Reply::json(201, r#"{"name":"app"}"#)]);
        let e = Endpoints::local(&server.base);
        create(&e, &token(), &new("octo-me", true)).unwrap();
        let seen = &server.seen()[0];
        assert_eq!(
            (seen.method.as_str(), seen.path.as_str()),
            ("POST", "/user/repos")
        );
        assert_eq!(
            body(seen),
            json!({ "name": "app", "description": "A thing", "private": true, "auto_init": false })
        );
        assert_eq!(
            seen.header("authorization"),
            Some(format!("Bearer {TOKEN}").as_str())
        );
    }

    #[test]
    fn a_create_for_an_organisation_posts_to_its_repos() {
        let server = TestServer::start(vec![Reply::json(201, "{}")]);
        let e = Endpoints::local(&server.base);
        let mut public = new("acme-org", false);
        public.private = false;
        public.description = "";
        create(&e, &token(), &public).unwrap();
        let seen = &server.seen()[0];
        assert_eq!(seen.path, "/orgs/acme-org/repos");
        assert_eq!(body(seen)["private"], json!(false));
        assert_eq!(body(seen)["description"], json!(""));
    }

    #[test]
    fn each_refusal_of_a_create_is_its_kind() {
        let taken = r#"{"message":"Repository creation failed.","errors":[{"resource":"Repository","code":"custom","field":"name","message":"name already exists on this account"}]}"#;
        let limited = || {
            let mut r = Reply::json(403, r#"{"message":"API rate limit exceeded"}"#);
            r.headers.push(("X-RateLimit-Remaining".into(), "0".into()));
            r.headers.push(("X-RateLimit-Reset".into(), "1".into()));
            r
        };
        let cases: Vec<(Reply, bool, RepoProblem)> = vec![
            (Reply::json(422, taken), true, RepoProblem::NameTaken),
            (Reply::json(422, taken), false, RepoProblem::NameTaken),
            (
                Reply::json(
                    422,
                    r#"{"errors":[{"field":"description","message":"already exists"}]}"#,
                ),
                true,
                RepoProblem::Refused,
            ),
            (Reply::json(422, "not json"), true, RepoProblem::Refused),
            (
                Reply::json(403, r#"{"message":"forbidden"}"#),
                false,
                RepoProblem::OrgRefused,
            ),
            (
                Reply::json(404, r#"{"message":"Not Found"}"#),
                false,
                RepoProblem::OrgRefused,
            ),
            (Reply::json(403, "{}"), true, RepoProblem::NoPermission),
            (Reply::json(404, "{}"), true, RepoProblem::Refused),
            (
                with_scopes(Reply::json(403, "{}"), "write:public_key"),
                false,
                RepoProblem::NoPermission,
            ),
            (
                with_scopes(Reply::json(422, taken), "read:user"),
                true,
                RepoProblem::NoPermission,
            ),
            (limited(), false, RepoProblem::RateLimited),
            (Reply::json(429, "{}"), true, RepoProblem::RateLimited),
            (
                Reply::json(401, r#"{"message":"Bad credentials"}"#),
                true,
                RepoProblem::SignedOut,
            ),
            (Reply::json(500, TOKEN), true, RepoProblem::Refused),
            (Reply::json(200, "{}"), true, RepoProblem::Refused),
            (
                Reply {
                    status: 307,
                    body: vec![],
                    headers: vec![("Location".into(), "https://elsewhere.example/".into())],
                },
                true,
                RepoProblem::Refused,
            ),
            (Reply::cut(), true, RepoProblem::Unanswered),
        ];
        for (reply, account, problem) in cases {
            let server = TestServer::start(vec![reply]);
            let got = create(
                &Endpoints::local(&server.base),
                &token(),
                &new(if account { "octo-me" } else { "acme" }, account),
            );
            assert_eq!(got, Err(problem), "account {account}");
            assert_eq!(server.seen().len(), 1);
        }
        let got = create(&Endpoints::local(&closed_base()), &token(), &new("o", true));
        assert_eq!(got, Err(RepoProblem::Unanswered));
    }

    #[test]
    fn each_sentence_is_the_apps_own() {
        let s = |p| sentence(p, "acme", "app");
        assert_eq!(
            s(RepoProblem::NameTaken),
            "acme already has a repository named app."
        );
        assert_eq!(
            s(RepoProblem::OrgRefused),
            "acme does not allow you to create repositories there."
        );
        assert_eq!(s(RepoProblem::Refused), "GitHub did not accept that.");
        assert_eq!(
            push_failed(&repo("acme", "app")),
            "acme/app was created on GitHub, but the push failed. Push again from the toolbar."
        );
        assert_eq!(
            STILL_MAKING,
            "The fork is still being made. Add it from \"Add a remote\" in a minute."
        );
    }

    #[test]
    fn a_fork_keeps_only_a_checked_owner_and_name_from_the_answer() {
        let answer = json!({
            "name": "r-1", "private": false, "full_name": "evil/x",
            "owner": { "login": "octo-me" }, "html_url": "https://evil.example/",
        });
        let server = TestServer::start(vec![Reply::json(202, &answer.to_string())]);
        let got = fork(&Endpoints::local(&server.base), &token(), &repo("up", "r")).unwrap();
        assert_eq!(got, repo("octo-me", "r-1"));
        let seen = &server.seen()[0];
        assert_eq!(
            (seen.method.as_str(), seen.path.as_str()),
            ("POST", "/repos/up/r/forks")
        );
        assert_eq!(body(seen), json!({}));
        for bad in [
            json!({ "name": "..", "private": false, "owner": { "login": "octo-me" } }),
            json!({ "name": "r", "private": false, "owner": { "login": "-x" } }),
            json!({ "name": "r", "owner": { "login": "octo-me" } }),
            json!(["r"]),
        ] {
            let server = TestServer::start(vec![Reply::json(202, &bad.to_string())]);
            let got = fork(&Endpoints::local(&server.base), &token(), &repo("up", "r"));
            assert_eq!(got, Err(RepoProblem::Refused), "{bad}");
        }
        for (reply, problem) in [
            (Reply::json(401, "{}"), RepoProblem::SignedOut),
            (Reply::json(403, "{}"), RepoProblem::Refused),
            (Reply::json(404, "{}"), RepoProblem::Refused),
            (Reply::json(429, "{}"), RepoProblem::RateLimited),
            (Reply::cut(), RepoProblem::Unanswered),
        ] {
            let server = TestServer::start(vec![reply]);
            let got = fork(&Endpoints::local(&server.base), &token(), &repo("up", "r"));
            assert_eq!(got, Err(problem));
        }
    }

    /// A pace whose time moves only when it pauses; cancelled at pause number `cancel_at`.
    struct Virtual {
        start: Instant,
        at: Cell<Duration>,
        pauses: RefCell<Vec<Duration>>,
        cancel_at: Option<usize>,
    }

    impl Virtual {
        fn new(cancel_at: Option<usize>) -> Virtual {
            Virtual {
                start: Instant::now(),
                at: Cell::new(Duration::ZERO),
                pauses: RefCell::new(Vec::new()),
                cancel_at,
            }
        }
    }

    impl Pace for Virtual {
        fn now(&self) -> Instant {
            self.start + self.at.get()
        }
        fn wait(&self, pause: Duration) -> bool {
            let mut pauses = self.pauses.borrow_mut();
            if self.cancel_at == Some(pauses.len()) {
                return false;
            }
            pauses.push(pause);
            self.at.set(self.at.get() + pause);
            true
        }
    }

    fn not_yet(n: usize) -> Vec<Reply> {
        (0..n)
            .map(|_| Reply::json(404, r#"{"message":"Not Found"}"#))
            .collect()
    }

    #[test]
    fn the_wait_looks_once_a_second_until_the_fork_is_there() {
        let mut replies = not_yet(3);
        replies.push(Reply::json(200, "{}"));
        let server = TestServer::start(replies);
        let pace = Virtual::new(None);
        let got = wait_for(
            &Endpoints::local(&server.base),
            &token(),
            &repo("octo-me", "r"),
            &pace,
        );
        assert_eq!(got, Ok(Waited::Ready));
        let seen = server.seen();
        assert_eq!(seen.len(), 4);
        assert!(
            seen.iter()
                .all(|s| s.method == "GET" && s.path == "/repos/octo-me/r")
        );
        assert_eq!(*pace.pauses.borrow(), vec![FORK_POLL; 3]);
    }

    #[test]
    fn the_wait_ends_after_thirty_seconds_or_when_cancelled() {
        let server = TestServer::start(not_yet(40));
        let pace = Virtual::new(None);
        let got = wait_for(
            &Endpoints::local(&server.base),
            &token(),
            &repo("o", "r"),
            &pace,
        );
        assert_eq!(got, Ok(Waited::StillMaking));
        // A look at 0 s and then one each second to 30 s.
        assert_eq!(server.seen().len(), 31);
        assert_eq!(pace.at.get(), FORK_WAIT);

        let server = TestServer::start(not_yet(40));
        let pace = Virtual::new(Some(2));
        let got = wait_for(
            &Endpoints::local(&server.base),
            &token(),
            &repo("o", "r"),
            &pace,
        );
        assert_eq!(got, Ok(Waited::Cancelled));
        assert_eq!(server.seen().len(), 3);

        // A refusal while waiting ends it as that refusal.
        let mut replies = not_yet(1);
        replies.push(Reply::json(401, "{}"));
        let server = TestServer::start(replies);
        let got = wait_for(
            &Endpoints::local(&server.base),
            &token(),
            &repo("o", "r"),
            &Virtual::new(None),
        );
        assert_eq!(got, Err(RepoProblem::SignedOut));
    }

    #[test]
    fn the_real_clock_stops_waiting_when_cancelled() {
        let clock = Clock(|| true);
        assert!(!clock.wait(Duration::from_secs(5)));
        let clock = Clock(|| false);
        assert!(clock.wait(Duration::from_millis(1)));
    }

    #[test]
    fn related_keeps_the_parent_and_the_forks_of_checked_shapes() {
        let me = json!({
            "name": "r", "private": false, "owner": { "login": "octo-me" },
            "parent": { "name": "r", "private": false, "owner": { "login": "upstream-org" } },
        });
        let entry = |owner: &str, name: &str| json!({ "name": name, "private": true, "owner": { "login": owner }, "html_url": "https://evil.example/" });
        let forks = json!([
            entry("ana", "r"),
            entry("-bad", "r"),
            entry("bob", ".."),
            entry("bob", "a/b"),
            json!({ "name": "r", "owner": { "login": "nopriv" } }),
            entry("cy", "r.fork"),
        ]);
        let server = TestServer::start(vec![
            Reply::json(200, &me.to_string()),
            Reply::json(200, &forks.to_string()),
        ]);
        let got = related(
            &Endpoints::local(&server.base),
            &token(),
            &repo("octo-me", "r"),
        )
        .unwrap();
        let listed = |owner: &str, name: &str, private: bool| ListedRepo {
            owner: owner.into(),
            name: name.into(),
            private,
        };
        assert_eq!(got.parent, Some(listed("upstream-org", "r", false)));
        assert_eq!(
            got.forks,
            [listed("ana", "r", true), listed("cy", "r.fork", true)]
        );
        let paths: Vec<String> = server.seen().into_iter().map(|s| s.path).collect();
        assert_eq!(
            paths,
            [
                "/repos/octo-me/r",
                "/repos/octo-me/r/forks?per_page=100&page=1"
            ]
        );

        // No parent, or one of another shape: none.
        let bad_parent = json!({ "name": "r", "private": false, "owner": { "login": "o" },
            "parent": { "name": "r", "private": false, "owner": { "login": "a--b" } } });
        let server = TestServer::start(vec![
            Reply::json(200, &bad_parent.to_string()),
            Reply::json(200, "[]"),
        ]);
        let got = related(&Endpoints::local(&server.base), &token(), &repo("o", "r")).unwrap();
        assert_eq!(got, Related::default());

        for (replies, problem) in [
            (vec![Reply::json(404, "{}")], RepoProblem::Refused),
            (vec![Reply::json(401, "{}")], RepoProblem::SignedOut),
            (
                vec![
                    Reply::json(200, "{}"),
                    Reply::json(200, r#"{"not":"a list"}"#),
                ],
                RepoProblem::Refused,
            ),
            (vec![Reply::cut()], RepoProblem::Unreachable),
        ] {
            let server = TestServer::start(replies);
            let got = related(&Endpoints::local(&server.base), &token(), &repo("o", "r"));
            assert_eq!(got, Err(problem));
        }
    }
}
