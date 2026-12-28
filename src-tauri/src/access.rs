//! What the app does when a network run against a GitHub repository failed and the
//! connected sign-in may not reach it: asks GitHub (the core's
//! [`access::ask_within`](perseus_core::github::access::ask_within), its answers kept for
//! five minutes), puts the findings on the run's error for the interface to word, and keeps
//! a mark per tab and remote for the side panel.
//!
//! - When: only after a fetch (one remote or all, the fetch after adding a remote, the
//!   automatic fetch), a pull, or a push (a branch's, a tag's, a remote branch's delete, a
//!   pull request's) whose Git run against a remote failed, for each remote the writer
//!   noted as failed ([`RepoWriter::take_remote_runs`]), and only while an account is
//!   connected. The repository asked about is where Git really fetches from
//!   (`repos_write::fetch_repo`: the `url`, `insteadOf` applied) or pushes to
//!   (`repos_write::push_repo`: the `pushurl`, else the `url`, `insteadOf` and
//!   `pushInsteadOf` applied), and only when that is exactly one address and the address
//!   check reads it as a `github.com` repository. Never before a run, never on a success,
//!   never for a cancelled run or a push the remote refused as behind (the remote answered,
//!   so access is not the problem), never for another host. Everything runs off the async
//!   threads.
//! - How long: the asks of one failed run go in parallel, at most [`MOST_ASKED`] of them,
//!   and share one limit ([`access::DEADLINE`]); a cancel of the operation, or the limit
//!   passing, gives the run's failure at once, unchanged. A repository that gave no answer
//!   is not asked again for a minute (the core's cache).
//! - What the person is told: the run's error, unchanged but for [`CoreError::access`], one
//!   note per remote with a finding (the interface words the notices and offers the pages).
//!   A failure the check finds nothing for is shown exactly as before. A `401` drops the
//!   sign-in as every `401` does ([`GithubAccount::with_token_as`]), and the error is
//!   unchanged.
//! - The marks: per tab and remote, in memory only, each change sent as
//!   `GithubAccessChanged`. A mark goes when a run on its remote succeeds (a
//!   [`Finding::ReadOnly`] one only when a push does: a fetch says nothing about pushing),
//!   when the remote is renamed, removed or given another address, when the tab closes,
//!   and every mark goes when the account signs out or another signs in. A check begun
//!   before any of these leaves no mark ([`Access`]'s generations). The automatic fetch
//!   tells a finding once per remote ([`Access::tell`]) until it changes or clears.
//! - The pages ([`page`]): built by the core's [`GithubPage`] only, from the mark the app
//!   holds; the interface names a remote, never an address.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use perseus_core::github::GithubAccount;
use perseus_core::github::access::{self, AccessCache, AccessNote, Answer, Finding, Lookup};
use perseus_core::github::pulls::{GithubRepo, PullProblem};
use perseus_core::github::repos_write;
use perseus_core::github::web::GithubPage;
use perseus_core::write::queue::RemoteRun;
use perseus_core::write::{CancelToken, RepoWriter};
use perseus_core::{CoreError, ErrorKind, Repo};
use serde::Serialize;
use tauri::{AppHandle, Manager};
use tauri_specta::Event;

use crate::state::{AppState, RepoId};

/// The most repositories one failed run asks GitHub about: the first failed GitHub remotes
/// with no kept answer, in the order the run met them (Git's order). The others get no
/// check this time, and nothing is kept about them, so a later failure asks.
const MOST_ASKED: usize = 8;

/// How much longer than the asks' own limit the waiting side waits before it gives up on
/// them (a thread slow to start or to end).
const MARGIN: Duration = Duration::from_millis(250);

/// What kind of run failed: a push reads GitHub's `200` differently (it needs `push`), and
/// is checked against where Git pushes.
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
    /// The repository on GitHub the check asked about.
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

/// The marks and what guards them against a check that ended late.
#[derive(Default)]
struct Inner {
    /// The marks by tab and remote name.
    marks: HashMap<(RepoId, String), Mark>,
    /// Per tab and remote, how many times its mark was taken away (a success, the remote
    /// changed): a check begun before leaves no mark.
    generations: HashMap<(RepoId, String), u64>,
    /// Per tab, how many times it closed: a check of that tab begun before leaves no mark.
    /// Kept after the tab closes, so a late check of it never matches again.
    tab_epochs: HashMap<RepoId, u64>,
    /// How many times every mark went (the account changed): no check begun before leaves
    /// a mark.
    account_epoch: u64,
    /// The sign-in the marks and kept answers are of (its login, when known), once a check
    /// has run; `None` before.
    account: Option<Option<String>>,
}

impl Inner {
    /// Tab `id`'s epoch: its closes and the account's changes so far.
    fn epoch_of(&self, id: RepoId) -> Epoch {
        Epoch {
            tab: self.tab_epochs.get(&id).copied().unwrap_or(0),
            account: self.account_epoch,
        }
    }
}

/// When a check of a tab began, as [`Inner::epoch_of`] gives it: a check whose epoch no
/// longer matches leaves no mark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Epoch {
    /// The tab's closes.
    tab: u64,
    /// The account's changes.
    account: u64,
}

/// The access findings of the app: the core's kept answers and the marks per tab and
/// remote. Lock order: `inner` and the cache are each taken alone, and no request is made
/// while either is held.
pub struct Access {
    /// GitHub's answers, kept for five minutes per `owner/name` (no answer for one).
    cache: AccessCache,
    /// The marks and their generations.
    inner: Mutex<Inner>,
    /// The limit the asks of one failed run share: [`access::DEADLINE`], shorter in tests.
    deadline: Mutex<Duration>,
}

impl Default for Access {
    fn default() -> Access {
        Access {
            cache: AccessCache::default(),
            inner: Mutex::default(),
            deadline: Mutex::new(access::DEADLINE),
        }
    }
}

/// The marks of tab `id` changed: the side panel shows the new list.
#[derive(Serialize, specta::Type, tauri_specta::Event, Clone, Debug)]
pub struct GithubAccessChanged {
    /// The tab.
    pub id: RepoId,
    /// Every mark the tab holds now, by remote name.
    pub marks: Vec<AccessNote>,
}

/// One remote a failed run is to be checked for.
#[derive(Clone, Debug)]
struct Pending {
    /// The remote's name, one `git remote` listed.
    remote: String,
    /// The repository to ask about.
    repo: GithubRepo,
    /// The remote's generation when the check began.
    generation: u64,
}

/// What [`Access::prepare`] gives: the remotes to check, the epoch they were taken in, and
/// whether a success took a mark away.
#[derive(Default)]
struct Prepared {
    /// The remotes to check.
    pending: Vec<Pending>,
    /// The tab's epoch when the check began.
    epoch: Epoch,
    /// Whether a mark was taken away.
    changed: bool,
}

/// One remote's answer, as [`Access::check`] gives it.
struct Asked {
    /// The remote and repository asked about.
    pending: Pending,
    /// GitHub's answer, or the kept one.
    answer: Answer,
    /// The login of the account the answer is for, when known.
    login: Option<String>,
}

/// What [`Access::check`] gives: the sign-in it found (`None`: none, so nothing was
/// asked) and the answers.
struct Checked {
    /// The sign-in: its login when known; `None` when no account is signed in.
    signed: Option<Option<String>>,
    /// The answers, one per remote asked about.
    asked: Vec<Asked>,
}

impl Access {
    /// The marks and their generations, whatever a panic left.
    fn inner(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The limit the asks of one failed run share.
    fn deadline(&self) -> Duration {
        *self.deadline.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Tests only: a shorter limit, so a test of it does not wait five seconds.
    #[cfg(test)]
    pub fn set_deadline(&self, deadline: Duration) {
        *self.deadline.lock().unwrap() = deadline;
    }

    /// Every mark tab `id` holds, in remote name order, as the interface gets them.
    pub fn marks_of(&self, id: RepoId) -> Vec<AccessNote> {
        let mut out: Vec<AccessNote> = self
            .inner()
            .marks
            .iter()
            .filter(|((tab, _), _)| *tab == id)
            .map(|((_, remote), mark)| note(id, remote, mark))
            .collect();
        out.sort_by(|a, b| a.remote.cmp(&b.remote));
        out
    }

    /// Tab `id` closed: its marks go, and a check of it still running leaves none. Other
    /// tabs' checks are not touched.
    pub fn forget_tab(&self, id: RepoId) {
        let mut inner = self.inner();
        inner.marks.retain(|(tab, _), _| *tab != id);
        inner.generations.retain(|(tab, _), _| *tab != id);
        *inner.tab_epochs.entry(id).or_insert(0) += 1;
    }

    /// Remote `remote` of tab `id` was renamed, removed or given another address: its mark
    /// and the answer about its repository go, and a check of it still running leaves
    /// none. Whether a mark went.
    pub fn forget_remote(&self, id: RepoId, remote: &str) -> bool {
        let key = (id, remote.to_string());
        let gone = {
            let mut inner = self.inner();
            *inner.generations.entry(key.clone()).or_insert(0) += 1;
            inner.marks.remove(&key)
        };
        if let Some(mark) = &gone {
            self.cache.forget(&mark.repo);
        }
        gone.is_some()
    }

    /// The sign-in is now `signed` (its login when known; `None`: none): when it is not the
    /// one the marks and kept answers are of, every mark and answer goes, and no check
    /// begun before leaves one. The tabs whose marks went.
    pub fn sync_account(&self, signed: Option<Option<String>>) -> Vec<RepoId> {
        let mut inner = self.inner();
        let Some(held) = inner.account.clone() else {
            inner.account = signed;
            return Vec::new();
        };
        if signed.as_ref() == Some(&held) {
            return Vec::new();
        }
        let mut tabs: Vec<RepoId> = inner.marks.keys().map(|(tab, _)| *tab).collect();
        tabs.sort_by_key(|t| t.0);
        tabs.dedup();
        inner.marks.clear();
        inner.generations.clear();
        inner.account_epoch += 1;
        inner.account = signed;
        drop(inner);
        self.cache.clear();
        tabs
    }

    /// Whether the finding held for remote `remote` of tab `id` is still to be told; it
    /// counts as told from now on. False when no finding is held.
    pub fn tell(&self, id: RepoId, remote: &str) -> bool {
        match self.inner().marks.get_mut(&(id, remote.to_string())) {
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
        let mark = self.inner().marks.get(&(id, remote.to_string())).cloned()?;
        Some(page(&mark))
    }

    /// The first part of [`settle_error`], on a blocking thread (it reads the repository's
    /// configuration): forgets the answers and the marks of the remotes that `runs` reached
    /// well (a [`Finding::ReadOnly`] mark only on a push), and, when `check` (the run failed
    /// as a check is asked for), gives each remote it failed against whose repository is
    /// known (where Git fetches from or pushes to, rewrites applied), with its generation
    /// now, in the order the run met them.
    fn prepare(
        &self,
        id: RepoId,
        repo: &Repo,
        runs: Vec<RemoteRun>,
        check: Option<Ran>,
    ) -> Prepared {
        let fetched = |remote: &str| repos_write::fetch_repo(repo, remote).ok().flatten();
        let pushed = |remote: &str| repos_write::push_repo(repo, remote).ok().flatten();
        let mut changed = false;
        // The remotes failed against, each once, in order: a later run that ended well
        // takes one off again.
        let mut failed: Vec<String> = Vec::new();
        for run in runs {
            if !run.ok {
                if !failed.contains(&run.remote) {
                    failed.push(run.remote);
                }
                continue;
            }
            failed.retain(|r| *r != run.remote);
            let key = (id, run.remote);
            let marked = self.inner().marks.get(&key).map(|m| m.repo.clone());
            for gh in [marked, fetched(&key.1), pushed(&key.1)]
                .into_iter()
                .flatten()
            {
                self.cache.forget(&gh);
            }
            let mut inner = self.inner();
            *inner.generations.entry(key.clone()).or_insert(0) += 1;
            let goes = inner
                .marks
                .get(&key)
                .is_some_and(|m| run.push || m.finding != Finding::ReadOnly);
            if goes {
                inner.marks.remove(&key);
                changed = true;
            }
        }
        let mut prepared = Prepared {
            pending: Vec::new(),
            epoch: self.inner().epoch_of(id),
            changed,
        };
        let Some(ran) = check else {
            return prepared;
        };
        for remote in failed {
            let gh = match ran {
                Ran::Fetch => fetched(&remote),
                Ran::Push => pushed(&remote),
            };
            let Some(gh) = gh else {
                continue;
            };
            let generation = self
                .inner()
                .generations
                .get(&(id, remote.clone()))
                .copied()
                .unwrap_or(0);
            prepared.pending.push(Pending {
                remote,
                repo: gh,
                generation,
            });
        }
        prepared
    }

    /// The second part of [`settle_error`], on a blocking thread: when an account is
    /// signed in through `github`, the answer about each of `pending`'s repositories, the
    /// kept one or GitHub's, all asked at once and together within `deadline` (past it, no
    /// answer); at most [`MOST_ASKED`] are asked, the others left out this time. Every answer is kept as the cache says, even when the waiting side has
    /// given up.
    fn check(&self, github: &GithubAccount, pending: Vec<Pending>, deadline: Duration) -> Checked {
        let started = Instant::now();
        let Some(signed) = github.signed_in() else {
            return Checked {
                signed: None,
                asked: Vec::new(),
            };
        };
        let login = signed.login;
        let mut asked = Vec::new();
        let mut to_ask = Vec::new();
        for p in pending {
            match self.cache.lookup(&p.repo, login.as_deref(), Instant::now()) {
                Lookup::Kept(answer) => asked.push(Asked {
                    pending: p,
                    answer,
                    login: login.clone(),
                }),
                Lookup::Ask(ticket) if to_ask.len() < MOST_ASKED => to_ask.push((p, ticket)),
                // Past the cap: no check this time, and nothing kept.
                Lookup::Ask(_) => {}
            }
        }
        std::thread::scope(|scope| {
            let asking: Vec<_> = to_ask
                .into_iter()
                .map(|(p, ticket)| {
                    scope.spawn(move || {
                        let within = deadline.saturating_sub(started.elapsed());
                        let (answer, login) = ask(github, &p.repo, within);
                        self.cache
                            .store(&ticket, login.as_deref(), Instant::now(), &answer);
                        Asked {
                            pending: p,
                            answer,
                            login,
                        }
                    })
                })
                .collect();
            for one in asking {
                if let Ok(one) = one.join() {
                    asked.push(one);
                }
            }
        });
        Checked {
            signed: Some(login),
            asked,
        }
    }

    /// The last part of [`settle_error`]: the marks of `asked`'s findings after a run
    /// `ran`, unless the tab closed or every mark went since `epoch`, or the remote's mark
    /// was taken away since its check began. The notes to put on the error, in remote
    /// order, and whether tab `id`'s marks changed. `told`: told by the run's own notice.
    fn apply(
        &self,
        id: RepoId,
        epoch: Epoch,
        asked: Vec<Asked>,
        ran: Ran,
        told: bool,
    ) -> (Vec<AccessNote>, bool) {
        let mut inner = self.inner();
        if inner.epoch_of(id) != epoch {
            return (Vec::new(), false);
        }
        let mut notes = Vec::new();
        let mut changed = false;
        for Asked {
            pending,
            answer,
            login,
        } in asked
        {
            let Some(finding) = answer.finding(ran == Ran::Push) else {
                continue;
            };
            let key = (id, pending.remote.clone());
            if inner.generations.get(&key).copied().unwrap_or(0) != pending.generation {
                continue;
            }
            let sign_on = match answer {
                Answer::SignOn(page) => page,
                _ => None,
            };
            let before = inner.marks.get(&key);
            let same = before.is_some_and(|b| b.finding == finding && b.repo == pending.repo);
            let mark = Mark {
                repo: pending.repo,
                login: login.clone(),
                finding,
                sign_on,
                told: told || (same && before.is_some_and(|b| b.told)),
            };
            changed |= !same;
            notes.push(note(id, &pending.remote, &mark));
            inner.marks.insert(key, mark);
            inner.account = Some(login);
        }
        notes.sort_by(|a, b| a.remote.cmp(&b.remote));
        (notes, changed)
    }
}

/// Asks GitHub about `gh` with the sign-in's token, the request given at most `within`;
/// with the login of the account the token is of. A `401` drops the sign-in as every
/// `401` does, and no sign-in is [`Answer::SignedOut`].
fn ask(github: &GithubAccount, gh: &GithubRepo, within: Duration) -> (Answer, Option<String>) {
    github
        .with_token_as(|e, t, login| match access::ask_within(e, t, gh, within) {
            Answer::SignedOut => Err(PullProblem::SignedOut),
            answer => Ok((answer, login.map(str::to_string))),
        })
        .unwrap_or((Answer::SignedOut, None))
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
/// not approved GitPerseus or a repository not visible, the sign-on page (the app's access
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
/// [`CoreError::access`] when a finding was made. Returns at once when `cancel` is
/// cancelled, and at the latest at the shared limit, with the error then unchanged. The
/// tabs whose marks changed. `told`: the error is shown as the run's own notice.
#[allow(clippy::too_many_arguments)]
pub async fn settle_error(
    state: &AppState,
    id: RepoId,
    writer: &RepoWriter,
    op_id: Option<&str>,
    ran: Ran,
    error: Option<&mut CoreError>,
    told: bool,
    cancel: &CancelToken,
) -> Vec<RepoId> {
    let runs = writer.take_remote_runs(op_id);
    if runs.is_empty() {
        return Vec::new();
    }
    let Ok(repo) = state.repo(id) else {
        return Vec::new();
    };
    let check = error.as_deref().filter(|e| checks(e)).map(|_| ran);
    let access = state.access();
    let prepared = {
        let access = access.clone();
        crate::commands::off_thread("The check stopped unexpectedly.", move || {
            Ok(access.prepare(id, &repo, runs, check))
        })
        .await
        .unwrap_or_default()
    };
    let mut tabs = if prepared.changed {
        vec![id]
    } else {
        Vec::new()
    };
    let (Some(error), Some(github)) = (error, state.github_for_access()) else {
        return tabs;
    };
    if prepared.pending.is_empty() {
        return tabs;
    }
    let deadline = access.deadline();
    let job = {
        let access = access.clone();
        let pending = prepared.pending;
        tauri::async_runtime::spawn_blocking(move || access.check(&github, pending, deadline))
    };
    // A cancel, the limit passing or a check that stopped finds nothing: the run's own
    // failure is shown as it is. The job, if still running, ends by itself within the
    // limit; its answers are kept, its findings dropped.
    let checked = tokio::select! {
        done = job => done.ok(),
        _ = cancel.cancelled() => None,
        _ = tokio::time::sleep(deadline + MARGIN) => None,
    };
    let Some(checked) = checked else {
        return tabs;
    };
    tabs.extend(access.sync_account(checked.signed));
    // A tab closed meanwhile keeps no mark (its epoch moved on when it closed).
    if state.repo(id).is_err() {
        return tabs;
    }
    let (notes, changed) = access.apply(id, prepared.epoch, checked.asked, ran, told);
    if changed && !tabs.contains(&id) {
        tabs.push(id);
    }
    if !notes.is_empty() {
        error.access = Some(notes);
    }
    tabs
}

/// [`settle_error`] for a command's `result`, telling the interface of each tab whose marks
/// changed.
#[allow(clippy::too_many_arguments)]
pub async fn settle<T>(
    app: &AppHandle,
    state: &AppState,
    id: RepoId,
    writer: &RepoWriter,
    op_id: &str,
    ran: Ran,
    cancel: &CancelToken,
    mut result: Result<T, CoreError>,
) -> Result<T, CoreError> {
    let error = result.as_mut().err();
    for tab in settle_error(state, id, writer, Some(op_id), ran, error, true, cancel).await {
        emit(app, state, tab);
    }
    result
}

/// Sends tab `id`'s marks as they are now.
pub fn emit(app: &AppHandle, state: &AppState, id: RepoId) {
    let marks = state.access().marks_of(id);
    if let Err(e) = (GithubAccessChanged { id, marks }).emit(app) {
        eprintln!("perseus: could not send GithubAccessChanged: {e}");
    }
}

/// Remote `remote` of tab `id` was renamed, removed or given another address: its mark
/// goes ([`Access::forget_remote`]), and the interface is told when there was one.
pub fn forget_remote(app: &AppHandle, state: &AppState, id: RepoId, remote: &str) {
    if state.access().forget_remote(id, remote) {
        emit(app, state, id);
    }
}

/// The sign-in may have changed (a disconnect, a connect, a status read): when it is not
/// the one the marks are of, every mark goes ([`Access::sync_account`]) and each tab that
/// had one is told. Reads the sign-in from memory once it was read; call off the main
/// thread.
pub fn account_now(app: &AppHandle, state: &AppState) {
    let Some(github) = state.github_for_access() else {
        return;
    };
    let signed = github.signed_in().map(|s| s.login);
    for tab in state.access().sync_account(signed) {
        emit(app, state, tab);
    }
}

/// The automatic fetch of tab `id` ended as `outcome`: as [`settle_error`] for its runs,
/// the findings not told yet (the timer tells each once, see [`Access::tell`]); `cancel`
/// is the fetch's own.
pub async fn settle_background(
    app: &AppHandle,
    id: RepoId,
    writer: &RepoWriter,
    cancel: &CancelToken,
    mut outcome: perseus_core::write::background_fetch::BackgroundFetch,
) -> perseus_core::write::background_fetch::BackgroundFetch {
    use perseus_core::write::background_fetch::BackgroundFetch;
    let Some(state) = app.try_state::<AppState>() else {
        return outcome;
    };
    let error = match &mut outcome {
        BackgroundFetch::Failed(e) => Some(e),
        _ => None,
    };
    for tab in settle_error(&state, id, writer, None, Ran::Fetch, error, false, cancel).await {
        emit(app, &state, tab);
    }
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use perseus_core::github::test_server::{Reply, TestServer, closed_base};
    use perseus_core::github::{Endpoints, MemoryStore, SecretStore};
    use perseus_core::write::EnvSource;
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};

    const TOKEN: &str = "gho_KNOWNtokenFORtests0123456789abcdef";
    const OP: &str = "9a1c2b3a-5d6e-4f70-8a9b-0c1d2e3f4a5c";

    /// A working repository `work` with one commit on `main`, a bare repository
    /// `remote.git`, and Git's environment of the test's own (local files only: an
    /// `https` run fails at once, before any connection).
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

        /// Remote `name` stored as `address`. An `https` run to it fails at once: the
        /// tests' Git allows local files only, so no run reaches the network.
        fn remote(&self, name: &str, address: &str) {
            self.at(&["remote", "add", name, address]);
        }

        /// Git reads `to` for `address` from now on (`url.<to>.insteadOf`).
        fn read_as(&self, address: &str, to: &Path) {
            self.at(&[
                "config",
                "--add",
                &format!("url.{}.insteadOf", to.to_string_lossy()),
                address,
            ]);
        }

        /// Git no longer reads `to` for anything.
        fn stop_reading_as(&self, to: &Path) {
            self.at(&[
                "config",
                "--unset-all",
                &format!("url.{}.insteadOf", to.to_string_lossy()),
            ]);
        }

        fn gone(&self) -> PathBuf {
            self.work.with_file_name("gone.git")
        }
    }

    /// The app's state with writes started, the account `signed` or not, requests going
    /// to `base`, and the working repository open.
    fn app(repos: &Repos, signed: bool, base: &str) -> (AppState, RepoId) {
        let state = AppState::without_settings(perseus_core::platform::locate_git());
        state.start_writes(EnvSource::fixed(repos.env.clone()), |_| {});
        let store = MemoryStore::default();
        if signed {
            store
                .save(&format!("perseus-github-v2\nocto-me\nrepo\n{TOKEN}"))
                .unwrap();
        }
        state.use_github_store(Endpoints::local(base), "client", Box::new(store));
        // Isolated: only the repository's own configuration is read in-process, never the
        // developer's global one (its rewrites would change what the checks see).
        let id = state.open_isolated(&repos.work).unwrap().id;
        (state, id)
    }

    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    }

    /// Settles operation `OP` of tab `id` as a command does; the tabs whose marks changed.
    async fn settled(
        state: &AppState,
        id: RepoId,
        ran: Ran,
        result: &mut Result<(), CoreError>,
        cancel: &CancelToken,
    ) -> Vec<RepoId> {
        let writer = state.writer(id).unwrap();
        settle_error(
            state,
            id,
            &writer,
            Some(OP),
            ran,
            result.as_mut().err(),
            true,
            cancel,
        )
        .await
    }

    /// Fetches `remote` as operation `OP`, then settles it as the command does; whether
    /// tab `id`'s marks changed.
    fn fetch(state: &AppState, id: RepoId, remote: &str) -> (Result<(), CoreError>, bool) {
        let writer = state.writer(id).unwrap();
        rt().block_on(async {
            let cancel = CancelToken::new();
            let mut result = writer.fetch_remote(Some(OP), remote, |_| {}, &cancel).await;
            let tabs = settled(state, id, Ran::Fetch, &mut result, &cancel).await;
            (result, tabs.contains(&id))
        })
    }

    /// Fetches every remote as operation `OP`, then settles it; the result, and how long
    /// the settle took.
    fn fetch_all(
        state: &AppState,
        id: RepoId,
        cancel: &CancelToken,
    ) -> (Result<(), CoreError>, Duration) {
        let writer = state.writer(id).unwrap();
        rt().block_on(async {
            let mut result = writer
                .fetch_all(Some(OP), |_| {}, &CancelToken::new())
                .await;
            let started = Instant::now();
            settled(state, id, Ran::Fetch, &mut result, cancel).await;
            (result, started.elapsed())
        })
    }

    /// Pushes `main` to `remote` as operation `OP`, then settles it as the command does.
    fn push(state: &AppState, id: RepoId, remote: &str) -> Result<(), CoreError> {
        let writer = state.writer(id).unwrap();
        rt().block_on(async {
            let to = perseus_core::write::remote_ops::PushTo {
                remote: remote.into(),
                name: "main".into(),
                set_upstream: false,
            };
            let cancel = CancelToken::new();
            let mut result = writer
                .push(Some(OP), Some("main"), Some(&to), None, |_| {}, &cancel)
                .await
                .map(|_| ());
            settled(state, id, Ran::Push, &mut result, &cancel).await;
            result
        })
    }

    /// The access notes of `err`.
    fn notes(err: &CoreError) -> Vec<AccessNote> {
        err.access.clone().unwrap_or_default()
    }

    fn org_not_approved() -> Reply {
        let mut reply = Reply::json(403, r#"{"message":"restricted"}"#);
        reply
            .headers
            .push(("x-ratelimit-remaining".into(), "4999".into()));
        reply
    }

    fn acme(name: &str) -> GithubRepo {
        GithubRepo {
            owner: "acme".into(),
            name: name.into(),
        }
    }

    #[test]
    fn a_failed_fetch_of_a_github_remote_while_connected_carries_the_finding_and_the_mark() {
        let repos = Repos::new();
        repos.remote("origin", "https://github.com/acme/app.git");
        let server = TestServer::start(vec![org_not_approved()]);
        let (state, id) = app(&repos, true, &server.base);
        let (result, changed) = fetch(&state, id, "origin");
        let err = result.unwrap_err();
        assert!(changed);
        let found = notes(&err);
        assert_eq!(
            found,
            [AccessNote {
                tab: id.0,
                remote: "origin".into(),
                owner: "acme".into(),
                name: "app".into(),
                login: Some("octo-me".into()),
                finding: Finding::OrgNotApproved,
            }]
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
        assert_eq!(state.access().marks_of(id), found);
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
        repos.remote("origin", "https://github.com/acme/app.git");
        let server = TestServer::start(vec![Reply::json(404, "{}")]);
        let (state, id) = app(&repos, true, &server.base);
        let (result, _) = fetch(&state, id, "origin");
        assert_eq!(notes(&result.unwrap_err())[0].finding, Finding::NotVisible);
        assert_eq!(state.access().marks_of(id).len(), 1);
        // The address now reaches a repository: the fetch succeeds.
        repos.read_as("https://github.com/acme/app.git", &repos.bare);
        let (result, changed) = fetch(&state, id, "origin");
        result.unwrap();
        assert!(changed);
        assert!(state.access().marks_of(id).is_empty());
        assert_eq!(server.seen().len(), 1);
        // The answer was forgotten too: the next failure asks again.
        repos.stop_reading_as(&repos.bare);
        fetch(&state, id, "origin").0.unwrap_err();
        assert_eq!(server.seen().len(), 2);
    }

    #[test]
    fn not_connected_another_host_or_credentials_in_the_address_send_no_request() {
        let repos = Repos::new();
        let server = TestServer::start(vec![]);
        // Not connected.
        repos.remote("origin", "https://github.com/acme/app.git");
        let (state, id) = app(&repos, false, &server.base);
        let (result, changed) = fetch(&state, id, "origin");
        assert!(result.unwrap_err().access.is_none());
        assert!(!changed);
        drop(state);
        // Another host, and an address holding a password: connected, still nothing.
        repos.remote("other", "https://gitlab.com/acme/app.git");
        repos.remote("secret", "https://me:hunter2@github.com/acme/app.git");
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
    fn a_failed_push_finds_read_only_which_only_a_push_clears() {
        let repos = Repos::new();
        // No rewrite: Git pushes to github.com itself, which the tests' Git refuses at
        // once (local files only).
        repos.at(&["remote", "add", "origin", "https://github.com/acme/app.git"]);
        let server = TestServer::start(vec![Reply::json(
            200,
            r#"{"permissions":{"pull":true,"push":false}}"#,
        )]);
        let (state, id) = app(&repos, true, &server.base);
        let err = push(&state, id, "origin").unwrap_err();
        assert_eq!(notes(&err)[0].finding, Finding::ReadOnly);
        assert_eq!(server.seen()[0].path, "/repos/acme/app");
        assert_eq!(
            state.access().page_for(id, "origin"),
            Some(GithubPage::Repo(acme("app")))
        );
        // A fetch's failure on the same answer finds nothing new: the mark stays.
        let (result, _) = fetch(&state, id, "origin");
        assert!(result.unwrap_err().access.is_none());
        assert_eq!(state.access().marks_of(id).len(), 1);
        // A fetch that works says nothing about pushing: the mark stays.
        repos.read_as("https://github.com/acme/app.git", &repos.bare);
        let (result, changed) = fetch(&state, id, "origin");
        result.unwrap();
        assert!(!changed);
        assert_eq!(state.access().marks_of(id).len(), 1);
        // A push that works takes it away.
        push(&state, id, "origin").unwrap();
        assert!(state.access().marks_of(id).is_empty());
    }

    #[test]
    fn a_push_is_checked_against_its_push_address_and_not_at_all_when_git_rewrites_it() {
        let repos = Repos::new();
        // A separate push address: the check names the repository pushed to.
        repos.at(&["remote", "add", "origin", "https://github.com/acme/app.git"]);
        repos.at(&[
            "config",
            "remote.origin.pushurl",
            "https://github.com/octo-me/fork.git",
        ]);
        let server = TestServer::start(vec![Reply::json(404, "{}"), Reply::json(404, "{}")]);
        let (state, id) = app(&repos, true, &server.base);
        let err = push(&state, id, "origin").unwrap_err();
        let found = notes(&err);
        assert_eq!(
            (found[0].owner.as_str(), found[0].name.as_str()),
            ("octo-me", "fork")
        );
        assert_eq!(server.seen()[0].path, "/repos/octo-me/fork");
        // Git rewrites the address (`insteadOf`) to somewhere not on GitHub: no check.
        repos.remote("mirror", "https://github.com/acme/mirror.git");
        repos.read_as("https://github.com/acme/mirror.git", &repos.gone());
        let err = push(&state, id, "mirror").unwrap_err();
        assert!(err.access.is_none());
        // A `pushInsteadOf` to another GitHub repository: the check names that one.
        repos.at(&["remote", "add", "up", "https://github.com/acme/up.git"]);
        repos.at(&[
            "config",
            "url.https://github.com/acme/elsewhere.git.pushInsteadOf",
            "https://github.com/acme/up.git",
        ]);
        let err = push(&state, id, "up").unwrap_err();
        assert_eq!(notes(&err)[0].name, "elsewhere");
        assert_eq!(server.seen().len(), 2);
        assert_eq!(server.seen()[1].path, "/repos/acme/elsewhere");
    }

    #[test]
    fn a_401_drops_the_sign_in_and_finds_nothing() {
        let repos = Repos::new();
        repos.remote("origin", "https://github.com/acme/app.git");
        let server = TestServer::start(vec![Reply::json(401, "{}")]);
        let (state, id) = app(&repos, true, &server.base);
        let (result, _) = fetch(&state, id, "origin");
        assert!(result.unwrap_err().access.is_none());
        assert!(state.github().signed_in().is_none());
    }

    #[test]
    fn no_answer_finds_nothing_and_the_error_is_unchanged() {
        let repos = Repos::new();
        repos.remote("origin", "https://github.com/acme/app.git");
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
    fn a_server_that_does_not_answer_holds_the_failure_no_longer_than_the_limit_once() {
        let repos = Repos::new();
        repos.remote("origin", "https://github.com/acme/app.git");
        repos.remote("fork", "https://github.com/acme/fork.git");
        repos.remote("third", "https://github.com/acme/third.git");
        let server = TestServer::start_silent();
        let (state, id) = app(&repos, true, &server.base);
        let limit = Duration::from_millis(400);
        state.access().set_deadline(limit);
        let writer = state.writer(id).unwrap();
        let plain = rt()
            .block_on(writer.fetch_all(None, |_| {}, &CancelToken::new()))
            .unwrap_err();
        writer.take_remote_runs(None);
        // Three remotes are asked at once: the wait is the limit, not three of it.
        let (result, took) = fetch_all(&state, id, &CancelToken::new());
        assert!(took < limit + Duration::from_millis(800), "{took:?}");
        let err = result.unwrap_err();
        assert_eq!(
            (err.kind, &err.message, &err.detail, &err.access),
            (plain.kind, &plain.message, &plain.detail, &None)
        );
        assert_eq!(server.seen().len(), 3);
        // No answer is kept for a minute: the next failure does not wait or ask again.
        let (result, took) = fetch_all(&state, id, &CancelToken::new());
        assert!(result.unwrap_err().access.is_none());
        assert!(took < Duration::from_millis(300), "{took:?}");
        assert_eq!(server.seen().len(), 3);
    }

    #[test]
    fn a_cancel_during_the_check_returns_at_once_with_the_failure() {
        let repos = Repos::new();
        repos.remote("origin", "https://github.com/acme/app.git");
        let server = TestServer::start_silent();
        let (state, id) = app(&repos, true, &server.base);
        state.access().set_deadline(Duration::from_secs(5));
        let cancel = CancelToken::new();
        let later = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            later.cancel();
        });
        let (result, took) = fetch_all(&state, id, &cancel);
        assert!(took < Duration::from_secs(2), "{took:?}");
        assert!(result.unwrap_err().access.is_none());
        assert!(state.access().marks_of(id).is_empty());
    }

    #[test]
    fn a_fetch_of_every_remote_carries_a_note_per_remote_with_a_finding() {
        let repos = Repos::new();
        repos.remote("origin", "https://github.com/acme/app.git");
        repos.remote("fork", "https://github.com/acme/fork.git");
        let server = TestServer::start(vec![Reply::json(404, "{}"), Reply::json(404, "{}")]);
        let (state, id) = app(&repos, true, &server.base);
        let (result, _) = fetch_all(&state, id, &CancelToken::new());
        let found = notes(&result.unwrap_err());
        let remotes: Vec<&str> = found.iter().map(|n| n.remote.as_str()).collect();
        assert_eq!(remotes, ["fork", "origin"]);
        assert_eq!(state.access().marks_of(id), found);
        // Both were on the run's notice.
        assert!(!state.access().tell(id, "fork"));
        assert!(!state.access().tell(id, "origin"));
    }

    #[test]
    fn the_automatic_fetch_tells_each_finding_once_per_remote() {
        let repos = Repos::new();
        repos.remote("origin", "https://github.com/acme/app.git");
        let mut sso = Reply::json(403, "{}");
        sso.headers.push((
            "X-GitHub-SSO".into(),
            "required; url=https://github.com/orgs/acme/sso?authorization_request=Q1".into(),
        ));
        let server = TestServer::start(vec![sso, Reply::json(404, "{}")]);
        let (state, id) = app(&repos, true, &server.base);
        let writer = state.writer(id).unwrap();
        let background = || {
            rt().block_on(async {
                let cancel = CancelToken::new();
                let mut outcome = writer.background_fetch(None, &cancel).await;
                let error = match &mut outcome {
                    perseus_core::write::background_fetch::BackgroundFetch::Failed(e) => Some(e),
                    _ => None,
                };
                settle_error(&state, id, &writer, None, Ran::Fetch, error, false, &cancel).await;
                outcome
            })
        };
        let perseus_core::write::background_fetch::BackgroundFetch::Failed(err) = background()
        else {
            panic!("not a failure")
        };
        assert_eq!(notes(&err)[0].finding, Finding::SignOnNeeded);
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
        // A second remote's new finding is still to be told, whatever the first's.
        repos.remote("fork", "https://github.com/acme/fork.git");
        let perseus_core::write::background_fetch::BackgroundFetch::Failed(err) = background()
        else {
            panic!("not a failure")
        };
        let remotes: Vec<String> = notes(&err).into_iter().map(|n| n.remote).collect();
        assert_eq!(remotes, ["fork", "origin"]);
        assert!(!state.access().tell(id, "origin"));
        assert!(state.access().tell(id, "fork"));
    }

    #[test]
    fn a_fetch_is_checked_against_where_git_fetches_from() {
        let repos = Repos::new();
        // A GitHub address Git rewrites to another host: nothing is asked.
        repos.remote("origin", "https://github.com/acme/app.git");
        repos.at(&[
            "config",
            "url.https://gitlab.com/acme/app.git.insteadOf",
            "https://github.com/acme/app.git",
        ]);
        // An address of another host Git rewrites to a GitHub one: that one is asked about.
        repos.remote("mirror", "https://git.example.com/acme/app.git");
        repos.at(&[
            "config",
            "url.https://github.com/acme/real.git.insteadOf",
            "https://git.example.com/acme/app.git",
        ]);
        let server = TestServer::start(vec![Reply::json(404, "{}")]);
        let (state, id) = app(&repos, true, &server.base);
        let (result, _) = fetch(&state, id, "origin");
        assert!(result.unwrap_err().access.is_none());
        assert!(server.seen().is_empty());
        let (result, _) = fetch(&state, id, "mirror");
        let found = notes(&result.unwrap_err());
        assert_eq!(
            (found[0].owner.as_str(), found[0].name.as_str()),
            ("acme", "real")
        );
        assert_eq!(server.seen().len(), 1);
        assert_eq!(server.seen()[0].path, "/repos/acme/real");
    }

    #[test]
    fn one_failed_run_asks_about_at_most_eight_repositories() {
        let repos = Repos::new();
        for n in 0..20 {
            repos.remote(
                &format!("r{n:02}"),
                &format!("https://github.com/acme/app{n:02}.git"),
            );
        }
        let server = TestServer::start((0..20).map(|_| Reply::json(404, "{}")).collect());
        let (state, id) = app(&repos, true, &server.base);
        let (result, _) = fetch_all(&state, id, &CancelToken::new());
        let found = notes(&result.unwrap_err());
        assert_eq!(server.seen().len(), MOST_ASKED);
        // The first eight in Git's order.
        let mut paths: Vec<String> = server.seen().into_iter().map(|s| s.path).collect();
        paths.sort();
        let first: Vec<String> = (0..8).map(|n| format!("/repos/acme/app{n:02}")).collect();
        assert_eq!(paths, first);
        assert_eq!(found.len(), MOST_ASKED);
        // Nothing is kept about the others: the next failure asks about them.
        fetch_all(&state, id, &CancelToken::new()).0.unwrap_err();
        assert_eq!(server.seen().len(), 2 * MOST_ASKED);
    }

    /// One answer about `repo` for remote `remote`, as a check begun at `generation` gives it.
    fn asked(remote: &str, repo: GithubRepo, generation: u64, answer: Answer) -> Asked {
        Asked {
            pending: Pending {
                remote: remote.into(),
                repo,
                generation,
            },
            answer,
            login: Some("octo-me".into()),
        }
    }

    #[test]
    fn a_check_that_ends_after_a_success_a_change_of_remote_or_a_closed_tab_leaves_no_mark() {
        let access = Access::default();
        let id = RepoId(4);
        let epoch = access.inner().epoch_of(id);
        // A success (or a rename, a removal, a new address) while the check ran.
        access.forget_remote(id, "origin");
        let late = asked("origin", acme("app"), 0, Answer::NotVisible);
        assert_eq!(
            access.apply(id, epoch, vec![late], Ran::Fetch, true),
            (vec![], false)
        );
        assert!(access.marks_of(id).is_empty());
        // Begun after it: kept.
        let now = asked("origin", acme("app"), 1, Answer::NotVisible);
        assert!(access.apply(id, epoch, vec![now], Ran::Fetch, true).1);
        // The tab closed while a check ran: nothing is kept.
        access.forget_tab(id);
        let late = asked("origin", acme("app"), 0, Answer::NotVisible);
        assert_eq!(
            access.apply(id, epoch, vec![late], Ran::Fetch, true),
            (vec![], false)
        );
        assert!(access.marks_of(id).is_empty());
    }

    #[test]
    fn closing_one_tab_leaves_another_tabs_running_check_alone() {
        let access = Access::default();
        let (a, b) = (RepoId(1), RepoId(2));
        let epoch_a = access.inner().epoch_of(a);
        let epoch_b = access.inner().epoch_of(b);
        access.forget_tab(a);
        // Tab b's check, begun before tab a closed, still leaves its mark.
        let one = asked("origin", acme("app"), 0, Answer::NotVisible);
        assert!(access.apply(b, epoch_b, vec![one], Ran::Fetch, true).1);
        assert_eq!(access.marks_of(b).len(), 1);
        // Tab a's does not.
        let late = asked("origin", acme("app"), 0, Answer::NotVisible);
        assert_eq!(
            access.apply(a, epoch_a, vec![late], Ran::Fetch, true),
            (vec![], false)
        );
        // A change of account drops every tab's running check.
        let epoch_b = access.inner().epoch_of(b);
        access.sync_account(Some(Some("octo-me".into())));
        access.sync_account(Some(Some("other".into())));
        let late = asked("fork", acme("fork"), 0, Answer::NotVisible);
        assert_eq!(
            access.apply(b, epoch_b, vec![late], Ran::Fetch, true),
            (vec![], false)
        );
    }

    #[test]
    fn a_changed_remote_or_account_takes_the_marks_away() {
        let access = Access::default();
        let (a, b) = (RepoId(1), RepoId(2));
        let mark = |id: RepoId, remote: &str| {
            let epoch = access.inner().epoch_of(id);
            access.apply(
                id,
                epoch,
                vec![asked(remote, acme("app"), 0, Answer::OrgNotApproved)],
                Ran::Fetch,
                true,
            );
        };
        mark(a, "origin");
        mark(a, "fork");
        mark(b, "origin");
        assert_eq!(access.sync_account(Some(Some("octo-me".into()))), vec![]);
        // The remote renamed, removed or given another address.
        assert!(access.forget_remote(a, "fork"));
        assert!(!access.forget_remote(a, "fork"));
        assert_eq!(access.marks_of(a).len(), 1);
        // Another account signed in: every mark goes, each tab named once.
        assert_eq!(access.sync_account(Some(Some("other".into()))), vec![a, b]);
        assert!(access.marks_of(a).is_empty() && access.marks_of(b).is_empty());
        // Signed out: the marks made since go too.
        mark(a, "origin");
        assert_eq!(access.sync_account(None), vec![a]);
        assert!(access.marks_of(a).is_empty());
    }

    static OPENED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn record(address: &str) -> Result<(), CoreError> {
        OPENED.lock().unwrap().push(address.to_string());
        Ok(())
    }

    #[test]
    fn the_open_commands_open_only_the_pages_the_app_builds() {
        let repos = Repos::new();
        repos.remote("origin", "https://github.com/acme/app.git");
        let server = TestServer::start(vec![org_not_approved()]);
        let (state, id) = app(&repos, true, &server.base);
        state.use_opener(record);
        // No finding held: nothing opened, and no failure (the interface says so).
        assert!(!crate::commands::github_access::open_for(&state, id, "origin").unwrap());
        fetch(&state, id, "origin").0.unwrap_err();
        assert!(crate::commands::github_access::open_for(&state, id, "origin").unwrap());
        assert!(!crate::commands::github_access::open_for(&state, id, "-origin").unwrap());
        crate::commands::github_access::open_app_access(&state).unwrap();
        let app_page = format!(
            "https://github.com/settings/connections/applications/{}",
            perseus_core::github::GITHUB_CLIENT_ID
        );
        assert_eq!(*OPENED.lock().unwrap(), [app_page.clone(), app_page]);
        // A closed tab's marks go.
        state.access().forget_tab(id);
        assert!(state.access().marks_of(id).is_empty());
    }
}
