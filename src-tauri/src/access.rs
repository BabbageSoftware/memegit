//! What the app does when a network run against a GitHub repository failed and the
//! connected sign-in may not reach it: asks GitHub once (the core's
//! [`access::ask`](memegit_core::github::access::ask), its answers kept for five minutes),
//! puts the finding on the run's error for the interface to word, and keeps a mark per tab
//! and remote for the side panel until a run on that remote succeeds.
//!
//! - When: only after a fetch (one remote or all, the fetch after adding a remote, the
//!   automatic fetch), a pull, or a push (a branch's, a tag's, a remote branch's delete)
//!   whose Git run against a remote failed, for each remote the writer noted as failed
//!   ([`RepoWriter::take_remote_runs`]), when that remote's stored address reads as a
//!   `github.com` repository through the address check (`repos_write::remote_repo`), and
//!   only while an account is connected. Never before a run, never on a success, never for
//!   a cancelled run or a push the remote refused as behind (the remote answered, so access
//!   is not the problem), never for another host. Everything runs on a blocking thread.
//! - What the person is told: the run's error, unchanged but for [`CoreError::access`]
//!   (the interface words the notice and offers the page). A failure the check finds
//!   nothing for is shown exactly as before. A `401` drops the sign-in as every `401` does
//!   ([`GithubAccount::with_token`]), and the error is unchanged.
//! - The marks: per tab and remote, in memory only, dropped when the tab closes or a run on
//!   that remote succeeds; each change is sent as `GithubAccessChanged`. The automatic
//!   fetch tells a finding once per remote ([`Access::tell`]) until it changes or clears.
//! - The pages ([`page`]): built by the core's [`GithubPage`] only, from the mark the app
//!   holds; the interface names a remote, never an address.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use memegit_core::github::GithubAccount;
use memegit_core::github::access::{self, AccessCache, AccessNote, Answer, Finding};
use memegit_core::github::pulls::{GithubRepo, PullProblem};
use memegit_core::github::repos_write;
use memegit_core::github::web::GithubPage;
use memegit_core::write::RepoWriter;
use memegit_core::{CoreError, ErrorKind, Repo};
use serde::Serialize;
use tauri::{AppHandle, Manager};
use tauri_specta::Event;

use crate::state::{AppState, RepoId};

/// What kind of run failed: a push reads GitHub's `200` differently (it needs `push`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ran {
    /// A fetch, or a pull's fetch.
    Fetch,
    /// A push.
    Push,
}

/// One remote's mark, held while a finding is held for it.
#[derive(Clone, Debug)]
struct Mark {
    /// The repository on GitHub, as the address check read the remote's address.
    repo: GithubRepo,
    /// The connected account's login when the finding was made, when known.
    login: Option<String>,
    /// What the check found.
    finding: Finding,
    /// For [`Finding::SignOnNeeded`]: the sign-on page the answer gave, when one was built.
    sign_on: Option<GithubPage>,
    /// Whether the person has been told this finding: by the failed run's own notice, or
    /// once by the automatic fetch.
    told: bool,
}

/// The access findings of the app: the core's kept answers and the marks per tab and
/// remote. Lock order: `marks` is taken alone, and no request is made while it is held.
#[derive(Default)]
pub struct Access {
    /// GitHub's answers, kept for five minutes per `owner/name`.
    cache: AccessCache,
    /// The marks by tab and remote name.
    marks: Mutex<HashMap<(RepoId, String), Mark>>,
}

/// The marks of tab `id` changed: the side panel shows the new list.
#[derive(Serialize, specta::Type, tauri_specta::Event, Clone, Debug)]
pub struct GithubAccessChanged {
    /// The tab.
    pub id: RepoId,
    /// Every mark the tab holds now, by remote name.
    pub marks: Vec<AccessNote>,
}

impl Access {
    /// The marks, whatever a panic left.
    fn marks(&self) -> MutexGuard<'_, HashMap<(RepoId, String), Mark>> {
        self.marks.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Every mark tab `id` holds, in remote name order, as the interface gets them.
    pub fn marks_of(&self, id: RepoId) -> Vec<AccessNote> {
        let mut out: Vec<AccessNote> = self
            .marks()
            .iter()
            .filter(|((tab, _), _)| *tab == id)
            .map(|((_, remote), mark)| note(id, remote, mark))
            .collect();
        out.sort_by(|a, b| a.remote.cmp(&b.remote));
        out
    }

    /// Tab `id` closed: its marks go.
    pub fn forget_tab(&self, id: RepoId) {
        self.marks().retain(|(tab, _), _| *tab != id);
    }

    /// Whether the finding held for remote `remote` of tab `id` is still to be told; it
    /// counts as told from now on. False when no finding is held.
    pub fn tell(&self, id: RepoId, remote: &str) -> bool {
        match self.marks().get_mut(&(id, remote.to_string())) {
            Some(mark) if !mark.told => {
                mark.told = true;
                true
            }
            _ => false,
        }
    }

    /// The page the button of remote `remote`'s finding in tab `id` opens; `None` when no
    /// finding is held for it. `remote` is the interface's, untrusted: only compared with
    /// the names the marks are held by.
    pub fn page_for(&self, id: RepoId, remote: &str) -> Option<GithubPage> {
        let mark = self.marks().get(&(id, remote.to_string())).cloned()?;
        Some(page(&mark))
    }

    /// The body of [`settle`], on a blocking thread: forgets the answers and the marks of
    /// the remotes that `runs` reached, and, when `check` (the run failed as a check is
    /// asked for) and an account is signed in through `github`, asks about each remote it
    /// failed against. The finding to put on the error (the first remote's with one), and
    /// whether tab `id`'s marks changed. `told`: the finding is told by the run's own
    /// notice.
    fn settle_blocking(
        &self,
        id: RepoId,
        repo: &Repo,
        runs: Vec<memegit_core::write::queue::RemoteRun>,
        check: Option<(&GithubAccount, Ran)>,
        told: bool,
    ) -> (Option<AccessNote>, bool) {
        let github_of = |remote: &str| repos_write::remote_repo(repo, remote).ok().flatten();
        let mut changed = false;
        // The remotes failed against, each once, in order: a later run that ended well
        // takes one off again.
        let mut failed: Vec<String> = Vec::new();
        for run in runs {
            if run.ok {
                failed.retain(|r| *r != run.remote);
                if let Some(gh) = github_of(&run.remote) {
                    self.cache.forget(&gh);
                }
                changed |= self.marks().remove(&(id, run.remote)).is_some();
            } else if !failed.contains(&run.remote) {
                failed.push(run.remote);
            }
        }
        let Some((github, ran)) = check else {
            return (None, changed);
        };
        // Only while an account is connected: no sign-in, no request.
        let Some(signed) = github.signed_in() else {
            return (None, changed);
        };
        let mut first = None;
        for remote in failed {
            let Some(gh) = github_of(&remote) else {
                continue;
            };
            let answer = self
                .cache
                .answer(&gh, signed.login.as_deref(), Instant::now(), || {
                    ask(github, &gh)
                });
            let Some(finding) = answer.finding(ran == Ran::Push) else {
                continue;
            };
            let sign_on = match answer {
                Answer::SignOn(page) => page,
                _ => None,
            };
            let key = (id, remote.clone());
            let mut marks = self.marks();
            let before = marks.get(&key).cloned();
            let same = before
                .as_ref()
                .is_some_and(|b| b.finding == finding && b.repo == gh);
            let mark = Mark {
                repo: gh,
                login: signed.login.clone(),
                finding,
                sign_on,
                told: told || (same && before.as_ref().is_some_and(|b| b.told)),
            };
            changed |= !same;
            let shown = note(id, &remote, &mark);
            marks.insert(key, mark);
            drop(marks);
            first.get_or_insert(shown);
        }
        (first, changed)
    }
}

/// Asks GitHub about `gh` with the sign-in's token; a `401` drops the sign-in as every
/// `401` does, and no sign-in is [`Answer::SignedOut`].
fn ask(github: &GithubAccount, gh: &GithubRepo) -> Answer {
    github
        .with_token(|e, t| match access::ask(e, t, gh) {
            Answer::SignedOut => Err(PullProblem::SignedOut),
            answer => Ok(answer),
        })
        .unwrap_or(Answer::SignedOut)
}

/// The mark of remote `remote` in tab `id` as the interface gets it.
fn note(id: RepoId, remote: &str, mark: &Mark) -> AccessNote {
    AccessNote {
        tab: id.0,
        remote: remote.to_string(),
        owner: mark.repo.owner.clone(),
        name: mark.repo.name.clone(),
        login: mark.login.clone(),
        finding: mark.finding,
    }
}

/// The page a finding's button opens: the app's access page for an organisation that has
/// not approved memegit or a repository not visible, the sign-on page (the app's access
/// page when none could be built) for a sign-on, the repository's page for read only.
fn page(mark: &Mark) -> GithubPage {
    match mark.finding {
        Finding::NotVisible | Finding::OrgNotApproved => GithubPage::AppAccess,
        Finding::SignOnNeeded => mark.sign_on.clone().unwrap_or(GithubPage::AppAccess),
        Finding::ReadOnly => GithubPage::Repo(mark.repo.clone()),
    }
}

/// Whether a failure is one the check is asked for: not a cancel, and not a push the
/// remote refused as behind (it answered, so the account reached it).
fn checks(e: &CoreError) -> bool {
    !matches!(e.kind, ErrorKind::Cancelled | ErrorKind::PushRejected)
}

/// After a network operation `op_id` (`None`: the automatic fetch) of tab `id` with
/// `writer` ended, failed with `error` or not (`None`): the remotes it reached well are
/// cleared, and on a failure the check runs (see the module), setting the error's
/// [`CoreError::access`] when a finding was made. Whether the tab's marks changed.
/// `told`: the error is shown as the run's own notice.
pub async fn settle_error(
    state: &AppState,
    id: RepoId,
    writer: &RepoWriter,
    op_id: Option<&str>,
    ran: Ran,
    error: Option<&mut CoreError>,
    told: bool,
) -> bool {
    let runs = writer.take_remote_runs(op_id);
    if runs.is_empty() {
        return false;
    }
    let Ok(repo) = state.repo(id) else {
        return false;
    };
    let github = error
        .as_deref()
        .filter(|e| checks(e))
        .and_then(|_| state.github_for_access());
    let access = state.access();
    let job = move || {
        let check = github.as_deref().map(|g| (g, ran));
        Ok(access.settle_blocking(id, &repo, runs, check, told))
    };
    // A check that stopped finds nothing: the run's own failure is shown as it is.
    let (found, changed) = crate::commands::off_thread("The check stopped unexpectedly.", job)
        .await
        .unwrap_or((None, false));
    if let (Some(e), Some(note)) = (error, found) {
        e.access = Some(Box::new(note));
    }
    changed
}

/// [`settle_error`] for a command's `result`, telling the interface when the tab's marks
/// changed.
pub async fn settle<T>(
    app: &AppHandle,
    state: &AppState,
    id: RepoId,
    writer: &RepoWriter,
    op_id: &str,
    ran: Ran,
    mut result: Result<T, CoreError>,
) -> Result<T, CoreError> {
    let error = result.as_mut().err();
    if settle_error(state, id, writer, Some(op_id), ran, error, true).await {
        emit(app, state, id);
    }
    result
}

/// Sends tab `id`'s marks as they are now.
pub fn emit(app: &AppHandle, state: &AppState, id: RepoId) {
    let marks = state.access().marks_of(id);
    if let Err(e) = (GithubAccessChanged { id, marks }).emit(app) {
        eprintln!("memegit: could not send GithubAccessChanged: {e}");
    }
}

/// The automatic fetch of tab `id` ended as `outcome`: as [`settle_error`] for its runs,
/// the finding not told yet (the timer tells it once, see [`Access::tell`]).
pub async fn settle_background(
    app: &AppHandle,
    id: RepoId,
    writer: &RepoWriter,
    mut outcome: memegit_core::write::background_fetch::BackgroundFetch,
) -> memegit_core::write::background_fetch::BackgroundFetch {
    use memegit_core::write::background_fetch::BackgroundFetch;
    let Some(state) = app.try_state::<AppState>() else {
        return outcome;
    };
    let error = match &mut outcome {
        BackgroundFetch::Failed(e) => Some(e),
        _ => None,
    };
    if settle_error(&state, id, writer, None, Ran::Fetch, error, false).await {
        emit(app, &state, id);
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use memegit_core::github::test_server::{Reply, TestServer, closed_base};
    use memegit_core::github::{Endpoints, MemoryStore, SecretStore};
    use memegit_core::write::{CancelToken, EnvSource};
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};

    const TOKEN: &str = "gho_KNOWNtokenFORtests0123456789abcdef";
    const OP: &str = "9a1c2b3a-5d6e-4f70-8a9b-0c1d2e3f4a5c";

    /// A working repository `work` with one commit on `main`, a bare repository
    /// `remote.git`, and Git's environment of the test's own (local files only).
    struct Repos {
        _tmp: tempfile::TempDir,
        env: HashMap<String, String>,
        work: PathBuf,
        bare: PathBuf,
    }

    impl Repos {
        fn new() -> Repos {
            let tmp = tempfile::tempdir().unwrap();
            let base = tmp.path().canonicalize().unwrap();
            let home = base.join("home");
            std::fs::create_dir(&home).unwrap();
            std::fs::write(home.join("gitconfig"), "").unwrap();
            let env = crate::test_git::git_env_with(
                &home,
                &home.join("gitconfig"),
                &crate::test_git::IDENTITY,
            );
            let r = Repos {
                _tmp: tmp,
                env,
                work: base.join("work"),
                bare: base.join("remote.git"),
            };
            r.git(&base, &["init", "-q", "--bare", "-b", "main", "remote.git"]);
            r.git(&base, &["init", "-q", "-b", "main", "work"]);
            r.at(&["commit", "-q", "--allow-empty", "-m", "first"]);
            r
        }

        fn git(&self, dir: &Path, args: &[&str]) {
            let out = crate::test_git::git_with(dir, &self.env)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }

        fn at(&self, args: &[&str]) {
            self.git(&self.work, args)
        }

        /// Remote `name` stored as `address`; Git reads `to` in its place (a local folder,
        /// gone or not), so no run reaches the network.
        fn remote(&self, name: &str, address: &str, to: &Path) {
            self.at(&["remote", "add", name, address]);
            self.at(&[
                "config",
                &format!("url.{}.insteadOf", to.to_string_lossy()),
                address,
            ]);
        }

        fn gone(&self) -> PathBuf {
            self.work.with_file_name("gone.git")
        }
    }

    /// The app's state with writes started, the account `signed` or not, requests going
    /// to `base`, and the working repository open.
    fn app(repos: &Repos, signed: bool, base: &str) -> (AppState, RepoId) {
        let state = AppState::without_settings(memegit_core::platform::locate_git());
        state.start_writes(EnvSource::fixed(repos.env.clone()), |_| {});
        let store = MemoryStore::default();
        if signed {
            store
                .save(&format!("memegit-github-v2\nocto-me\nrepo\n{TOKEN}"))
                .unwrap();
        }
        state.use_github_store(Endpoints::local(base), "client", Box::new(store));
        let id = state.open(&repos.work).unwrap().id;
        (state, id)
    }

    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    }

    /// Fetches `remote` as operation `OP`, then settles it as the command does.
    fn fetch(state: &AppState, id: RepoId, remote: &str) -> (Result<(), CoreError>, bool) {
        let writer = state.writer(id).unwrap();
        rt().block_on(async {
            let mut result = writer
                .fetch_remote(Some(OP), remote, |_| {}, &CancelToken::new())
                .await;
            let changed = settle_error(
                state,
                id,
                &writer,
                Some(OP),
                Ran::Fetch,
                result.as_mut().err(),
                true,
            )
            .await;
            (result, changed)
        })
    }

    /// Pushes `main` to `remote` as operation `OP`, then settles it as the command does.
    fn push(state: &AppState, id: RepoId, remote: &str) -> Result<(), CoreError> {
        let writer = state.writer(id).unwrap();
        rt().block_on(async {
            let to = memegit_core::write::remote_ops::PushTo {
                remote: remote.into(),
                name: "main".into(),
                set_upstream: false,
            };
            let mut result = writer
                .push(
                    Some(OP),
                    Some("main"),
                    Some(&to),
                    None,
                    |_| {},
                    &CancelToken::new(),
                )
                .await
                .map(|_| ());
            settle_error(
                state,
                id,
                &writer,
                Some(OP),
                Ran::Push,
                result.as_mut().err(),
                true,
            )
            .await;
            result
        })
    }

    fn org_not_approved() -> Reply {
        let mut reply = Reply::json(403, r#"{"message":"restricted"}"#);
        reply
            .headers
            .push(("x-ratelimit-remaining".into(), "4999".into()));
        reply
    }

    #[test]
    fn a_failed_fetch_of_a_github_remote_while_connected_carries_the_finding_and_the_mark() {
        let repos = Repos::new();
        repos.remote("origin", "https://github.com/acme/app.git", &repos.gone());
        let server = TestServer::start(vec![org_not_approved()]);
        let (state, id) = app(&repos, true, &server.base);
        let (result, changed) = fetch(&state, id, "origin");
        let err = result.unwrap_err();
        assert!(changed);
        let note = err.access.as_deref().expect("a finding");
        assert_eq!(
            note,
            &AccessNote {
                tab: id.0,
                remote: "origin".into(),
                owner: "acme".into(),
                name: "app".into(),
                login: Some("octo-me".into()),
                finding: Finding::OrgNotApproved,
            }
        );
        // Git's own failure is kept as it was.
        assert!(
            err.message.contains("gone.git") || err.detail.is_some(),
            "{err:?}"
        );
        let seen = server.seen();
        assert_eq!(seen.len(), 1);
        assert_eq!(
            (seen[0].method.as_str(), seen[0].path.as_str()),
            ("GET", "/repos/acme/app")
        );
        assert!(!seen[0].path.contains(TOKEN));
        assert_eq!(state.access().marks_of(id), std::slice::from_ref(note));
        // Told by the run's own notice: the automatic fetch does not tell it again.
        assert!(!state.access().tell(id, "origin"));
        assert_eq!(
            state.access().page_for(id, "origin"),
            Some(GithubPage::AppAccess)
        );
        // A second failure within five minutes asks nothing.
        let (result, changed) = fetch(&state, id, "origin");
        assert!(result.unwrap_err().access.is_some());
        assert!(!changed);
        assert_eq!(server.seen().len(), 1);
        // The serialized error carries it; never the token.
        let json = serde_json::to_string(&err).unwrap();
        assert!(json.contains("\"finding\":\"OrgNotApproved\""), "{json}");
        assert!(!json.contains(TOKEN));
    }

    #[test]
    fn a_success_asks_nothing_and_clears_the_mark() {
        let repos = Repos::new();
        repos.remote("origin", "https://github.com/acme/app.git", &repos.gone());
        let server = TestServer::start(vec![Reply::json(404, "{}")]);
        let (state, id) = app(&repos, true, &server.base);
        let (result, _) = fetch(&state, id, "origin");
        assert_eq!(
            result.unwrap_err().access.unwrap().finding,
            Finding::NotVisible
        );
        assert_eq!(state.access().marks_of(id).len(), 1);
        // The address now reaches a repository: the fetch succeeds.
        repos.at(&[
            "config",
            "--unset-all",
            &format!("url.{}.insteadOf", repos.gone().to_string_lossy()),
        ]);
        repos.at(&[
            "config",
            &format!("url.{}.insteadOf", repos.bare.to_string_lossy()),
            "https://github.com/acme/app.git",
        ]);
        let (result, changed) = fetch(&state, id, "origin");
        result.unwrap();
        assert!(changed);
        assert!(state.access().marks_of(id).is_empty());
        assert_eq!(server.seen().len(), 1);
        // The answer was forgotten too: the next failure asks again.
        repos.at(&[
            "config",
            &format!("url.{}.insteadOf", repos.gone().to_string_lossy()),
            "https://github.com/acme/app.git",
        ]);
        repos.at(&[
            "config",
            "--unset-all",
            &format!("url.{}.insteadOf", repos.bare.to_string_lossy()),
        ]);
        fetch(&state, id, "origin").0.unwrap_err();
        assert_eq!(server.seen().len(), 2);
    }

    #[test]
    fn not_connected_another_host_or_credentials_in_the_address_send_no_request() {
        let repos = Repos::new();
        let server = TestServer::start(vec![]);
        // Not connected.
        repos.remote("origin", "https://github.com/acme/app.git", &repos.gone());
        let (state, id) = app(&repos, false, &server.base);
        let (result, changed) = fetch(&state, id, "origin");
        assert!(result.unwrap_err().access.is_none());
        assert!(!changed);
        drop(state);
        // Another host, and an address holding a password: connected, still nothing.
        repos.remote("other", "https://gitlab.com/acme/app.git", &repos.gone());
        repos.remote(
            "secret",
            "https://me:hunter2@github.com/acme/app.git",
            &repos.gone(),
        );
        let (state, id) = app(&repos, true, &server.base);
        for remote in ["other", "secret"] {
            let (result, _) = fetch(&state, id, remote);
            let err = result.unwrap_err();
            assert!(err.access.is_none(), "{remote}");
            assert!(!format!("{err:?}").contains("hunter2"), "{remote}");
        }
        assert!(state.access().marks_of(id).is_empty());
        assert!(server.seen().is_empty());
    }

    #[test]
    fn a_failed_push_finds_read_only_and_its_button_opens_the_repository() {
        let repos = Repos::new();
        repos.remote("origin", "https://github.com/acme/app.git", &repos.gone());
        let server = TestServer::start(vec![Reply::json(
            200,
            r#"{"permissions":{"pull":true,"push":false}}"#,
        )]);
        let (state, id) = app(&repos, true, &server.base);
        let err = push(&state, id, "origin").unwrap_err();
        assert_eq!(err.access.unwrap().finding, Finding::ReadOnly);
        assert_eq!(
            state.access().page_for(id, "origin"),
            Some(GithubPage::Repo(GithubRepo {
                owner: "acme".into(),
                name: "app".into(),
            }))
        );
        // A fetch's failure on the same answer finds nothing new: the mark stays.
        let (result, _) = fetch(&state, id, "origin");
        assert!(result.unwrap_err().access.is_none());
        assert_eq!(state.access().marks_of(id).len(), 1);
    }

    #[test]
    fn a_401_drops_the_sign_in_and_finds_nothing() {
        let repos = Repos::new();
        repos.remote("origin", "https://github.com/acme/app.git", &repos.gone());
        let server = TestServer::start(vec![Reply::json(401, "{}")]);
        let (state, id) = app(&repos, true, &server.base);
        let (result, _) = fetch(&state, id, "origin");
        assert!(result.unwrap_err().access.is_none());
        assert!(state.github().signed_in().is_none());
    }

    #[test]
    fn no_answer_finds_nothing_and_the_error_is_unchanged() {
        let repos = Repos::new();
        repos.remote("origin", "https://github.com/acme/app.git", &repos.gone());
        let (state, id) = app(&repos, true, &closed_base());
        let writer = state.writer(id).unwrap();
        let plain = rt()
            .block_on(writer.fetch_remote(None, "origin", |_| {}, &CancelToken::new()))
            .unwrap_err();
        writer.take_remote_runs(None);
        let (result, changed) = fetch(&state, id, "origin");
        let err = result.unwrap_err();
        assert!(!changed);
        assert_eq!(
            (err.kind, &err.message, &err.detail),
            (plain.kind, &plain.message, &plain.detail)
        );
        assert!(err.access.is_none());
    }

    #[test]
    fn the_automatic_fetch_tells_a_finding_once_until_it_changes() {
        let repos = Repos::new();
        repos.remote("origin", "https://github.com/acme/app.git", &repos.gone());
        let mut sso = Reply::json(403, "{}");
        sso.headers.push((
            "X-GitHub-SSO".into(),
            "required; url=https://github.com/orgs/acme/sso?authorization_request=Q1".into(),
        ));
        let server = TestServer::start(vec![sso]);
        let (state, id) = app(&repos, true, &server.base);
        let writer = state.writer(id).unwrap();
        let background = || {
            rt().block_on(async {
                let mut outcome = writer.background_fetch(None, &CancelToken::new()).await;
                let error = match &mut outcome {
                    memegit_core::write::background_fetch::BackgroundFetch::Failed(e) => Some(e),
                    _ => None,
                };
                settle_error(&state, id, &writer, None, Ran::Fetch, error, false).await;
                outcome
            })
        };
        let memegit_core::write::background_fetch::BackgroundFetch::Failed(err) = background()
        else {
            panic!("not a failure")
        };
        let note = err.access.unwrap();
        assert_eq!(note.finding, Finding::SignOnNeeded);
        assert!(state.access().tell(id, "origin"));
        assert!(!state.access().tell(id, "origin"));
        background();
        assert!(!state.access().tell(id, "origin"));
        assert_eq!(server.seen().len(), 1);
        assert_eq!(
            state
                .access()
                .page_for(id, "origin")
                .and_then(|p| p.checked_address())
                .as_deref(),
            Some("https://github.com/orgs/acme/sso?authorization_request=Q1")
        );
    }

    static OPENED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn record(address: &str) -> Result<(), CoreError> {
        OPENED.lock().unwrap().push(address.to_string());
        Ok(())
    }

    #[test]
    fn the_open_commands_open_only_the_pages_the_app_builds() {
        let repos = Repos::new();
        repos.remote("origin", "https://github.com/acme/app.git", &repos.gone());
        let server = TestServer::start(vec![org_not_approved()]);
        let (state, id) = app(&repos, true, &server.base);
        state.use_opener(record);
        // No finding held: refused, nothing opened.
        crate::commands::github_access::open_for(&state, id, "origin").unwrap_err();
        fetch(&state, id, "origin").0.unwrap_err();
        crate::commands::github_access::open_for(&state, id, "origin").unwrap();
        crate::commands::github_access::open_for(&state, id, "-origin").unwrap_err();
        crate::commands::github_access::open_app_access(&state).unwrap();
        let app_page = format!(
            "https://github.com/settings/connections/applications/{}",
            memegit_core::github::GITHUB_CLIENT_ID
        );
        assert_eq!(*OPENED.lock().unwrap(), [app_page.clone(), app_page]);
        // A closed tab's marks go.
        state.access().forget_tab(id);
        assert!(state.access().marks_of(id).is_empty());
    }
}
