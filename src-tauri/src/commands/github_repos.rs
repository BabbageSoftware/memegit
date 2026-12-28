//! Repositories on GitHub: the owners a repository can be created for,
//! creating one (`On GitHub`, in a new folder) or publishing the open one, forking one,
//! the repositories related to one, and opening a repository, a branch or a commit on
//! GitHub.
//!
//! Every request to GitHub runs off the main thread and outside every write turn: the
//! order is always the local checks, then (`On GitHub`) `git init`, then the request, then
//! the local writes (adding the remote, as the existing step; a publish's push, as the
//! existing push). The token never crosses to the interface: it is lent to the core's
//! request functions inside `GithubAccount::with_token_noting` (`noted`). What the
//! interface sends is checked by shape, or compared with what the core reads or holds; the
//! owner and repository of a remote come only from its address, through the address
//! check, and every address opened or added is built by the core (`web`). A failure after
//! something was made says what exists, except on paths where what was made goes unsaid,
//! among them: a fork GitHub accepted whose answer cannot be read, or whose address
//! `web::remote_address` refuses, is told as GitHub's refusal (`GitHub did not accept
//! that.`); a failed look while waiting for the fork (`repos_write::wait_for`) is told as
//! that failure's sentence; and a create's or fork's request thread that stops
//! unexpectedly is told as `The command stopped unexpectedly.`, though a folder's
//! repository, the repository on GitHub or the fork may exist.

use std::path::PathBuf;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use perseus_core::github::pulls::GithubRepo;
use perseus_core::github::repos_write::{self, Clock, Pace, Related, RepoProblem, Waited};
use perseus_core::github::{Endpoints, GithubAccount, Secret, key, web};
use perseus_core::watch::ChangeScope;
use perseus_core::write::CancelToken;
use perseus_core::write::progress::Progress;
use perseus_core::write::runner::SIGN_IN_FAILED;
use perseus_core::{CoreError, ErrorKind, Repo, Result};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};

use super::remote::after_push;
use super::repo::{init_folder, off_main, pick_folder};
use crate::events::{op_progress, repo_changed};
use crate::state::{AppState, RepoId, RepoInfo};

/// The remote a repository created `On GitHub` is added as.
const ORIGIN: &str = "origin";

/// What `Create` sends: `On GitHub` with `folder` (`git init` there first), or `Publish to
/// GitHub…` with `publish` (the open repository); exactly one of the two.
#[derive(Deserialize, specta::Type, Clone, Debug)]
pub struct NewRepo {
    /// The existing folder to run `git init` in: a full path.
    pub folder: Option<String>,
    /// The open repository to publish, and the name of the remote to add.
    pub publish: Option<Publish>,
    /// One of the owners [`github_owners`] gave.
    pub owner: String,
    /// The new repository's name: 1 to 100 letters, digits, `.`, `-` and `_`, not `.`,
    /// `..` or `.git` and not starting with `-` (checked by `repos_write::check_name`).
    pub name: String,
    /// At most 350 characters, with no control or format character
    /// (`repos_write::check_description`); empty by default.
    #[serde(default)]
    pub description: String,
    /// Private unless said otherwise.
    #[serde(default = "private_by_default")]
    pub private: bool,
}

/// `NewRepo::private` when the interface leaves it out.
fn private_by_default() -> bool {
    true
}

/// The open repository a publish is for, and the remote it adds (`origin` when free, else
/// the name the form asked for).
#[derive(Deserialize, specta::Type, Clone, Debug)]
pub struct Publish {
    /// The tab of the repository to publish.
    pub id: RepoId,
    /// The remote to add; refused unless it is a name GitPerseus adds and not taken
    /// (`repos_write::check_new_remote`).
    pub remote: String,
}

/// What a create did. Anything that failed after something was made is in `notice`, the
/// sentence saying what exists.
#[derive(Serialize, specta::Type, Clone, Debug)]
pub struct GithubCreated {
    /// The repository `git init` made and opened in a tab (a folder was given).
    pub repo: Option<RepoInfo>,
    /// The owner the repository was asked for.
    pub owner: String,
    /// The name the repository was asked for.
    pub name: String,
    /// Whether `owner/name` was created on GitHub.
    pub on_github: bool,
    /// The remote added for it.
    pub remote: Option<String>,
    /// Whether the current branch was pushed to it, its upstream set.
    pub pushed: bool,
    /// The app's sentence saying what exists, when something failed after something was
    /// made; `None` when nothing did.
    pub notice: Option<String>,
}

/// The fork made and added.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct GithubForked {
    /// The fork's owner, as GitHub answered it and the core checked its shape.
    pub owner: String,
    /// The fork's name, as GitHub answered it and the core checked its shape.
    pub name: String,
    /// The remote added for it.
    pub remote: String,
}

/// What to open on GitHub.
#[derive(Deserialize, specta::Type, Clone, Debug)]
pub enum Open {
    /// Remote `remote`'s repository.
    Repo {
        /// The remote's name; refused unless it is one of the configured remotes' names
        /// and its address is a GitHub repository's.
        remote: String,
    },
    /// Branch `name` of remote `remote`'s repository.
    Branch {
        /// The remote's name; refused unless it is one of the configured remotes' names
        /// and its address is a GitHub repository's.
        remote: String,
        /// The branch's name on that repository; refused unless it is a valid branch name.
        name: String,
    },
    /// Commit `oid` in the active remote's repository.
    Commit {
        /// The commit's full id; refused unless it is 40 or 64 hexadecimal digits.
        oid: String,
    },
}

/// The owners a repository can be created for: the account's login first, then the
/// organisations seen in repository listing `id` (`None`: the current one). Empty when no
/// account is signed in. No request.
#[tauri::command]
pub async fn github_owners(app: AppHandle, id: Option<u32>) -> Result<Vec<String>> {
    off_main(app, move |state| Ok(state.github().owners(id))).await
}

/// Asks for the folder of a repository created `On GitHub` with the native dialog. `None`
/// when cancelled. The folder returned is the only one [`github_create`] accepts until the
/// next pick; a path that is not valid UTF-8 is refused and not kept.
#[tauri::command]
pub async fn github_pick_folder(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Option<String>> {
    let Some(path) = pick_folder(app, "Create Repository on GitHub in Folder").await? else {
        return Ok(None);
    };
    let text = path.to_str().map(str::to_owned).ok_or_else(|| {
        CoreError::new(
            ErrorKind::Io,
            "The chosen folder's path cannot be used: it is not valid UTF-8.",
        )
    })?;
    state.create_folder_picked(path);
    Ok(Some(text))
}

/// Creates the repository `input` describes on GitHub (operation `op_id`, which
/// `op_cancel` stops during `git init`, before the request or during the push). The error's
/// message is the sentence to show; once something was made, the outcome carries it
/// instead, except a publish's push the GitHub sign-in could not answer: an error of the
/// kind `SignInFailed` whose message says what exists, so the interface can offer
/// `Connect…`.
///
/// Refused before anything is made, among other checks: no sign-in or no `repo`
/// permission, a name or description outside the core's rules, an owner `github_owners`
/// did not give, a folder that is not the one `github_pick_folder` returned last (or is
/// missing, or a Git repository already), and not exactly one of `folder` and `publish`.
/// The request runs outside every write turn and is logged as `Create OWNER/NAME on
/// GitHub`; the remote is added as an ordinary step, and a publish's upstream and push are
/// the ordinary steps.
/// `RepoChanged` is sent for the new tab when a folder was given; a publish's push reports
/// as a push does.
#[tauri::command]
pub async fn github_create(
    app: AppHandle,
    state: State<'_, AppState>,
    input: NewRepo,
    op_id: String,
) -> Result<GithubCreated> {
    let outcome = create(
        &state,
        input,
        &op_id,
        op_progress(&app, &op_id),
        |_, _| {},
        |id, ok| after_push(&app, id, ok),
    )
    .await;
    if let Ok(GithubCreated {
        repo: Some(info), ..
    }) = &outcome
    {
        repo_changed(&app, info.id, vec![ChangeScope::Refs]);
    }
    outcome
}

/// Forks remote `remote`'s GitHub repository into the account, waits for it (up to 30 s;
/// operation `op_id`, which `op_cancel` stops) and adds it as remote `name`. The active
/// remote does not change.
///
/// Refused before anything is made, among other checks: no sign-in or no `repo`
/// permission, a `remote` that is not, byte for byte, a configured remote with a GitHub
/// address, and a `name` that is not one GitPerseus adds or is taken. The request runs
/// outside every write turn and is logged as `Fork OWNER/NAME on GitHub`; the remote is
/// added last, as an ordinary step, so `RepoChanged` is sent only when the fork ended
/// well.
#[tauri::command]
pub async fn github_fork(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    remote: String,
    name: String,
    op_id: String,
) -> Result<GithubForked> {
    let forked = fork(&state, id, &remote, &name, &op_id, |cancel| {
        Clock(move || cancel.is_cancelled())
    })
    .await;
    if changes_refs(&forked) {
        repo_changed(&app, id, vec![ChangeScope::Refs]);
    }
    forked
}

/// Whether a fork's outcome changed the repository: only one that ended well added the
/// remote (a failure or a cancel adds none: the remote is added last, as one step).
fn changes_refs(forked: &Result<GithubForked>) -> bool {
    forked.is_ok()
}

/// The repository repository `id`'s GitHub repository was forked from, and its first 100
/// forks, for the picker's `Related` group. Empty, with no request, when it has no GitHub
/// remote or no account that can list is signed in.
#[tauri::command]
pub async fn github_related(app: AppHandle, id: RepoId) -> Result<Related> {
    off_main(app, move |state| related(state, id)).await
}

/// Opens `what` of repository `id` on GitHub in the browser, the address built by the
/// core from checked parts: a remote's owner and repository only when it is, byte for
/// byte, a configured remote with a GitHub address; a branch name and a commit id only in
/// the shapes the core accepts.
#[tauri::command]
pub async fn github_open(app: AppHandle, id: RepoId, what: Open) -> Result<()> {
    off_main(app, move |state| open(state, id, &what)).await
}

/// The body of [`github_create`]. `before_push` is told the repository and the new
/// remote just before a publish sets the branch's upstream and pushes (tests point the
/// remote's push address at a local stand-in there; the app does nothing); `after_push` hears whether a push it made
/// succeeded.
pub(crate) async fn create(
    state: &AppState,
    input: NewRepo,
    op_id: &str,
    on_progress: impl Fn(Progress) + Send + 'static,
    before_push: impl FnOnce(&Repo, &str),
    after_push: impl FnOnce(RepoId, bool),
) -> Result<GithubCreated> {
    // 1. Every local check, before anything is made.
    let github = state.github();
    let (signed, owners) = {
        let github = github.clone();
        blocking(move || (github.signed_in(), github.owners(None))).await?
    };
    let login = able(signed)?;
    repos_write::check_name(&input.name)?;
    repos_write::check_description(&input.description)?;
    if !owners.contains(&input.owner) {
        return Err(refused("Choose an owner from the list."));
    }
    let gh = GithubRepo {
        owner: input.owner.clone(),
        name: input.name.clone(),
    };
    let place = match (&input.folder, &input.publish) {
        (Some(folder), None) => Place::Folder(checked_folder(state, folder)?),
        (None, Some(publish)) => {
            repos_write::check_new_remote(&state.repo(publish.id)?, &publish.remote)?;
            Place::Open(publish.id, publish.remote.clone())
        }
        _ => {
            return Err(refused(
                "Give a folder or an open repository to create the repository from.",
            ));
        }
    };
    let op = state.op_begin(op_id)?;

    // 2. `git init`, when a folder was given.
    let (id, remote, info) = match place {
        Place::Folder(folder) => {
            let info = init_folder(state, &folder, op.cancel_token()).await?;
            (info.id, ORIGIN.to_string(), Some(info))
        }
        Place::Open(id, remote) => (id, remote, None),
    };
    let mut outcome = GithubCreated {
        repo: info,
        owner: gh.owner.clone(),
        name: gh.name.clone(),
        on_github: false,
        remote: None,
        pushed: false,
        notice: None,
    };
    // What a failure from here on says, when `git init` made a repository: it exists.
    let made_locally = |sentence: String| {
        format!("{sentence} The local repository was created and opened, without a remote.")
    };

    // 3. The request, outside every write turn and off the async threads.
    if op.cancel_token().is_cancelled() {
        let sentence = "Cancelled. Nothing was created on GitHub.".to_string();
        if outcome.repo.is_some() {
            outcome.notice = Some(made_locally(sentence));
            return Ok(outcome);
        }
        return Err(CoreError::new(ErrorKind::Cancelled, sentence));
    }
    let log = Logged::start(
        state,
        id,
        format!("Create {}/{} on GitHub", gh.owner, gh.name),
    );
    let account = login.as_deref() == Some(input.owner.as_str());
    let sent = {
        let (github, new) = (github.clone(), input.clone());
        blocking(move || {
            noted(&github, |e, t| {
                repos_write::create(
                    e,
                    t,
                    &repos_write::NewRepo {
                        owner: &new.owner,
                        account,
                        name: &new.name,
                        description: &new.description,
                        private: new.private,
                    },
                )
            })
        })
        .await?
    };
    if let Err(problem) = sent {
        let error = problem_error(problem, &gh.owner, &gh.name);
        log.end(None, &error.message);
        if outcome.repo.is_some() {
            outcome.notice = Some(made_locally(error.message));
            return Ok(outcome);
        }
        return Err(error);
    }
    log.end(Some(0), "");
    outcome.on_github = true;

    // 4. The local writes: the remote, as the existing step. From here on every failure
    // is a notice saying what exists; none is returned as a plain error (one exception, the
    // push's `SignInFailed`, below, still says what exists).
    let added = match (
        web::remote_address(&gh, holds_key(&github)),
        state.writer(id),
    ) {
        (Some(address), Ok(writer)) => match writer.remote_add(&remote, &address).await {
            Ok(()) => Some(writer),
            Err(_) => None,
        },
        _ => None,
    };
    let Some(writer) = added else {
        outcome.notice = Some(format!(
            "{}/{} was created on GitHub, but it could not be added as the remote {remote}. \
             Add it from \"Add a remote\".",
            gh.owner, gh.name
        ));
        return Ok(outcome);
    };
    outcome.remote = Some(remote.clone());

    // 5. A publish makes the new remote's branch of the same name the current branch's
    // upstream (one it had before is replaced: the person asked to publish this branch
    // there; a branch the remote does not have yet is one the next push makes), then pushes
    // it, when it has a commit, through the existing push, which follows that upstream.
    // Whichever remote is the active one. If the push fails, the toolbar's Push goes to the
    // new remote all the same.
    if outcome.repo.is_some() {
        return Ok(outcome);
    }
    let not_followed = |branch: &str| {
        format!(
            "{}/{} was created on GitHub and added as the remote {remote}, but {branch} could \
             not be set to follow it, so nothing was pushed. Set its upstream from the \
             branch's menu, then push.",
            gh.owner, gh.name
        )
    };
    let read = state
        .repo(id)
        .and_then(|repo| Ok((repos_write::publish_branch(&repo)?, repo)));
    let (repo, branch) = match read {
        Ok((None, _)) => return Ok(outcome),
        Ok((Some(branch), repo)) => (repo, branch),
        Err(_) => {
            outcome.notice = Some(not_followed("the current branch"));
            return Ok(outcome);
        }
    };
    before_push(&repo, &remote);
    if writer
        .set_upstream(&branch, &remote, &branch)
        .await
        .is_err()
    {
        outcome.notice = Some(not_followed(&branch));
        return Ok(outcome);
    }
    let pushed = writer
        .push(
            Some(op.id()),
            Some(&branch),
            None,
            None,
            on_progress,
            op.cancel_token(),
        )
        .await;
    after_push(id, pushed.is_ok());
    // The account has just made this repository, so its access is not checked; the push's
    // note of its remote is taken so none is left.
    writer.take_remote_runs(Some(op.id()));
    match pushed {
        Ok(_) => outcome.pushed = true,
        // The one failure returned as an error, so that the interface can offer `Connect…`:
        // the sign-in could not answer the push. What exists, then why; nothing of Git's,
        // and the push's log entry, as every sign-in failure carries.
        Err(e) if e.kind == ErrorKind::SignInFailed => {
            return Err(CoreError {
                kind: ErrorKind::SignInFailed,
                message: format!("{} {SIGN_IN_FAILED}", repos_write::push_failed(&gh)),
                detail: None,
                log_entry: e.log_entry,
                access: None,
            });
        }
        Err(_) => outcome.notice = Some(repos_write::push_failed(&gh)),
    }
    Ok(outcome)
}

/// Where a create makes the local repository.
enum Place {
    /// `git init` in this folder; `origin` is added.
    Folder(PathBuf),
    /// The open repository, with the remote to add.
    Open(RepoId, String),
}

/// The folder `folder` names when `On GitHub` can run `git init` in it: the folder the
/// core's own picker returned last ([`github_pick_folder`]), still an existing folder, and
/// not a Git repository already.
fn checked_folder(state: &AppState, folder: &str) -> Result<PathBuf> {
    let path = PathBuf::from(folder);
    state.check_create_folder(&path)?;
    if !path.is_absolute() || !std::fs::metadata(&path).is_ok_and(|m| m.is_dir()) {
        return Err(refused(format!(
            "The folder {} does not exist.",
            path.display()
        )));
    }
    if std::fs::symlink_metadata(path.join(".git")).is_ok() {
        return Err(refused(format!(
            "{} is a Git repository already. Open it, then publish it to GitHub.",
            path.display()
        )));
    }
    Ok(path)
}

/// The body of [`github_fork`]. `pace` makes the wait's time and pauses from the
/// operation's cancel token: the real clock in the app, a virtual one in tests.
pub(crate) async fn fork<P: Pace + Send + 'static>(
    state: &AppState,
    id: RepoId,
    remote: &str,
    name: &str,
    op_id: &str,
    pace: impl FnOnce(CancelToken) -> P,
) -> Result<GithubForked> {
    let github = state.github();
    let signed = {
        let github = github.clone();
        blocking(move || github.signed_in()).await?
    };
    able(signed)?;
    let repo = state.repo(id)?;
    let source = repos_write::remote_repo(&repo, remote)?
        .ok_or_else(|| refused("That remote is not a GitHub repository."))?;
    repos_write::check_new_remote(&repo, name)?;
    let op = state.op_begin(op_id)?;
    let pace = pace(op.cancel_token().clone());
    // A fork is public: a Cancel that came before the request sends nothing.
    const NOT_FORKED: &str = "Cancelled. Nothing was forked.";
    let cancel = op.cancel_token().clone();
    if cancel.is_cancelled() {
        return Err(CoreError::new(ErrorKind::Cancelled, NOT_FORKED));
    }

    let log = Logged::start(
        state,
        id,
        format!("Fork {}/{} on GitHub", source.owner, source.name),
    );
    let asked = {
        let (github, source) = (github.clone(), source.clone());
        blocking(move || {
            // Looked at again on the request's own thread, just before it goes.
            (!cancel.is_cancelled()).then(|| {
                noted(&github, |e, t| {
                    let fork = repos_write::fork(e, t, &source)?;
                    let waited = repos_write::wait_for(e, t, &fork, &pace)?;
                    Ok((fork, waited))
                })
            })
        })
        .await?
    };
    let Some(asked) = asked else {
        log.end(None, NOT_FORKED);
        return Err(CoreError::new(ErrorKind::Cancelled, NOT_FORKED));
    };
    let fork = match asked {
        Ok((fork, Waited::Ready)) => fork,
        Ok((_, Waited::StillMaking)) => {
            log.end(None, repos_write::STILL_MAKING);
            return Err(CoreError::new(ErrorKind::Io, repos_write::STILL_MAKING));
        }
        Ok((_, Waited::Cancelled)) => {
            let sentence = "Stopped waiting. The fork is still being made on GitHub: add it \
                            from \"Add a remote\" in a minute.";
            log.end(None, sentence);
            return Err(CoreError::new(ErrorKind::Cancelled, sentence));
        }
        Err(problem) => {
            let error = problem_error(problem, &source.owner, &source.name);
            log.end(None, &error.message);
            return Err(error);
        }
    };
    log.end(Some(0), &format!("{}/{}", fork.owner, fork.name));
    let address = web::remote_address(&fork, holds_key(&github))
        .ok_or_else(|| refused(repos_write::REFUSED))?;
    state
        .writer(id)?
        .remote_add(name, &address)
        .await
        .map_err(|_| {
            refused(format!(
                "The fork {}/{} was made on GitHub, but it could not be added as the remote \
                 {name}. Add it from \"Add a remote\".",
                fork.owner, fork.name
            ))
        })?;
    Ok(GithubForked {
        owner: fork.owner,
        name: fork.name,
        remote: name.to_string(),
    })
}

/// The body of [`github_related`].
fn related(state: &AppState, id: RepoId) -> Result<Related> {
    let Some(gh) = repos_write::home_repo(&state.repo(id)?)? else {
        return Ok(Related::default());
    };
    let github = state.github();
    if !github.signed_in().is_some_and(|s| s.can_list) {
        return Ok(Related::default());
    }
    noted(&github, |e, t| repos_write::related(e, t, &gh))
        .map_err(|p| problem_error(p, &gh.owner, &gh.name))
}

/// The body of [`github_open`].
fn open(state: &AppState, id: RepoId, what: &Open) -> Result<()> {
    let repo = state.repo(id)?;
    let of_remote = |remote: &str| {
        repos_write::remote_repo(&repo, remote)?
            .ok_or_else(|| refused("That remote is not a GitHub repository."))
    };
    let address = match what {
        Open::Repo { remote } => web::repo_page(&of_remote(remote)?),
        Open::Branch { remote, name } => web::branch_page(&of_remote(remote)?, name),
        Open::Commit { oid } => {
            let gh = repos_write::active_repo(&repo)?
                .ok_or_else(|| refused("The active remote is not a GitHub repository."))?;
            web::commit_page(&gh, oid)
        }
    };
    let address = address.ok_or_else(|| refused("This cannot be opened on GitHub."))?;
    (state.opener())(&address)
}

/// The login of a sign-in that can create and fork (GitHub granted `repo`); refused
/// otherwise, before anything is made.
fn able(signed: Option<perseus_core::github::account::SignedIn>) -> Result<Option<String>> {
    match signed {
        None => Err(problem_error(RepoProblem::SignedOut, "", "")),
        Some(s) if !s.can_list => Err(problem_error(RepoProblem::NoPermission, "", "")),
        Some(s) => Ok(s.login),
    }
}

/// Whether the app holds its own SSH key, the condition the runner uses to offer it: the
/// key's file in the app's folder.
fn holds_key(github: &GithubAccount) -> bool {
    github.key_dir().is_some_and(key::exists)
}

/// Runs `f` with the token; a `401` it meets drops the sign-in, as every request does.
fn noted<T>(
    github: &GithubAccount,
    f: impl FnOnce(&Endpoints, &Secret) -> std::result::Result<T, RepoProblem>,
) -> std::result::Result<T, RepoProblem> {
    github
        .with_token_noting(|e, t, refused| {
            let result = f(e, t);
            *refused |= matches!(result, Err(RepoProblem::SignedOut));
            Ok(result)
        })
        .unwrap_or(Err(RepoProblem::SignedOut))
}

/// Runs `f` on a blocking thread: a store read or a request.
/// The stop is not shown: the sentence alone, as before.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    super::off_thread("The command stopped unexpectedly.", move || Ok(f()))
        .await
        .map_err(|e| refused(e.message))
}

/// The sentence for `problem` as an error of its kind.
fn problem_error(problem: RepoProblem, owner: &str, name: &str) -> CoreError {
    let kind = match problem {
        RepoProblem::NameTaken => ErrorKind::GithubNameTaken,
        RepoProblem::OrgRefused => ErrorKind::GithubOrgRefused,
        RepoProblem::NoPermission => ErrorKind::GithubNoPermission,
        RepoProblem::RateLimited => ErrorKind::GithubRateLimited,
        _ => ErrorKind::Io,
    };
    CoreError::new(kind, repos_write::sentence(problem, owner, name))
}

/// A refusal with the app's `message`, of kind `Internal`.
fn refused(message: impl Into<String>) -> CoreError {
    CoreError::new(ErrorKind::Internal, message)
}

/// One request's entry in the operation log of repository `id`: its command names only
/// the owner and repository; its output is empty, the fork's name, or the app's sentence.
struct Logged<'a> {
    /// Where the operation log is.
    state: &'a AppState,
    /// The tab the entry is filed under.
    id: RepoId,
    /// The entry's command: `Create OWNER/NAME on GitHub` or `Fork OWNER/NAME on GitHub`.
    command: String,
    /// When the request started, for the entry's duration.
    started: Instant,
    /// When the request started, in milliseconds since the Unix epoch.
    started_ms: i64,
}

impl<'a> Logged<'a> {
    /// Starts timing the request named `command` of tab `id`; nothing is logged yet.
    fn start(state: &'a AppState, id: RepoId, command: String) -> Logged<'a> {
        Logged {
            state,
            id,
            command,
            started: Instant::now(),
            started_ms: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_millis() as i64),
        }
    }

    /// Logs the entry with `exit_code` (`Some(0)`: it went well) and `output`.
    fn end(self, exit_code: Option<i32>, output: &str) {
        self.state.log_action(
            self.id,
            &self.command,
            self.started_ms,
            u32::try_from(self.started.elapsed().as_millis()).unwrap_or(u32::MAX),
            exit_code,
            output,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use perseus_core::github::test_server::{Reply, Seen, TestServer};
    use perseus_core::github::{MemoryStore, SecretStore};
    use perseus_core::read::upstream::{Upstream, upstream_of};
    use serde_json::{Value, json};
    use std::collections::HashMap;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    const TOKEN: &str = "gho_KNOWNtokenFORtests0123456789abcdef";
    const OP: &str = "7a1c2b3a-5d6e-4f70-8a9b-0c1d2e3f4a5c";

    /// A folder of the test's own: a working repository `work` (one commit on `main`, no
    /// remote), a bare repository `remote.git` standing in for GitHub, and an empty folder
    /// `new`. Git runs with a configuration and a home of its own and local files only.
    struct Repos {
        _tmp: tempfile::TempDir,
        env: HashMap<String, String>,
        base: PathBuf,
        work: PathBuf,
        bare: PathBuf,
    }

    impl Repos {
        fn new() -> Repos {
            let tmp = tempfile::tempdir().unwrap();
            let base = tmp.path().canonicalize().unwrap();
            let home = base.join("home");
            std::fs::create_dir(&home).unwrap();
            std::fs::write(home.join("gitconfig"), "[init]\n\tdefaultBranch = main\n").unwrap();
            let env = crate::test_git::git_env_with(
                &home,
                &home.join("gitconfig"),
                &[
                    ("GIT_AUTHOR_NAME", "T"),
                    ("GIT_AUTHOR_EMAIL", "t@example.com"),
                    ("GIT_COMMITTER_NAME", "T"),
                    ("GIT_COMMITTER_EMAIL", "t@example.com"),
                ],
            );
            let r = Repos {
                _tmp: tmp,
                env,
                work: base.join("work"),
                bare: base.join("remote.git"),
                base,
            };
            std::fs::create_dir(r.base.join("new")).unwrap();
            r.git(
                &r.base,
                &["init", "-q", "--bare", "-b", "main", "remote.git"],
            );
            r.git(&r.base, &["init", "-q", "-b", "main", "work"]);
            r.at(&["commit", "-q", "--allow-empty", "-m", "first"]);
            r
        }

        fn git(&self, dir: &Path, args: &[&str]) -> String {
            let out = crate::test_git::git_with(dir, &self.env)
                .args(args)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{args:?}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8(out.stdout).unwrap().trim().to_string()
        }

        fn at(&self, args: &[&str]) -> String {
            self.git(&self.work, args)
        }

        /// The configured remotes of `dir`, a line each.
        fn remotes(&self, dir: &Path) -> String {
            self.git(dir, &["remote", "-v"])
        }

        fn new_folder(&self) -> PathBuf {
            self.base.join("new")
        }
    }

    /// An app state with writes started, signed in (`signed`) with requests going to
    /// `base`, and the working repository open as `id`.
    struct App {
        state: AppState,
        id: RepoId,
        store: Arc<MemoryStore>,
    }

    struct Shared(Arc<MemoryStore>);
    impl SecretStore for Shared {
        fn load(&self) -> Result<Option<String>> {
            self.0.load()
        }
        fn save(&self, v: &str) -> Result<()> {
            self.0.save(v)
        }
        fn delete(&self) -> Result<()> {
            self.0.delete()
        }
    }

    #[derive(Clone, Copy, PartialEq)]
    enum Account {
        None,
        CannotList,
        Signed,
    }

    fn app(repos: &Repos, account: Account, base: &str) -> App {
        app_with(repos, account, base, &repos.env, |_| {})
    }

    /// [`app`], Git's children given `env`, with `before` run on the state before writes
    /// start (the prompt hub is set there).
    fn app_with(
        repos: &Repos,
        account: Account,
        base: &str,
        env: &HashMap<String, String>,
        before: impl FnOnce(&AppState),
    ) -> App {
        let state = AppState::without_settings(perseus_core::platform::locate_git());
        before(&state);
        state.start_writes(perseus_core::write::EnvSource::fixed(env.clone()), |_| {});
        let store = Arc::new(MemoryStore::default());
        match account {
            Account::None => {}
            Account::CannotList => store
                .save(&format!("perseus-github-v2\nocto-me\n-\n{TOKEN}"))
                .unwrap(),
            Account::Signed => store
                .save(&format!("perseus-github-v2\nocto-me\nrepo\n{TOKEN}"))
                .unwrap(),
        }
        state.use_github_store(
            Endpoints::local(base),
            "client",
            Box::new(Shared(store.clone())),
        );
        let id = state.open(&repos.work).unwrap().id;
        // The folder the `On GitHub` picker returned.
        state.create_folder_picked(repos.new_folder());
        App { state, id, store }
    }

    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    }

    fn on_github(folder: &Path, owner: &str) -> NewRepo {
        NewRepo {
            folder: Some(folder.to_string_lossy().into_owned()),
            publish: None,
            owner: owner.into(),
            name: "app".into(),
            description: "A tool".into(),
            private: true,
        }
    }

    fn publish(a: &App, remote: &str) -> NewRepo {
        NewRepo {
            folder: None,
            publish: Some(Publish {
                id: a.id,
                remote: remote.into(),
            }),
            owner: "octo-me".into(),
            name: "app".into(),
            description: String::new(),
            private: true,
        }
    }

    /// [`create`] of `input` in `a`; the push, if any, goes to `push_to` (set as the new
    /// remote's push address just before it). With what the push reported.
    fn create_in(
        a: &App,
        input: NewRepo,
        push_to: Option<(&Repos, PathBuf)>,
    ) -> (Result<GithubCreated>, Option<bool>) {
        create_with(a, input, |repo, remote| {
            if let Some((repos, to)) = push_to {
                point_push(repos, repo.workdir(), remote, &to);
            }
        })
    }

    /// [`create`] of `input` in `a`, with `seam` run just before a publish sets the upstream
    /// and pushes.
    fn create_with(
        a: &App,
        input: NewRepo,
        seam: impl FnOnce(&Repo, &str),
    ) -> (Result<GithubCreated>, Option<bool>) {
        let mut pushed = None;
        let result = rt().block_on(create(
            &a.state,
            input,
            OP,
            |_| {},
            seam,
            |_, ok| pushed = Some(ok),
        ));
        (result, pushed)
    }

    /// Remote `remote` of the repository in `dir` pushes to the local folder `to`.
    fn point_push(repos: &Repos, dir: &Path, remote: &str, to: &Path) {
        repos.git(
            dir,
            &[
                "config",
                &format!("remote.{remote}.pushurl"),
                to.to_str().unwrap(),
            ],
        );
    }

    /// What the toolbar's Push runs for `branch` (`push_branch` with no target): the
    /// existing push, following the branch's upstream.
    fn toolbar_push(a: &App, branch: &str) -> Result<()> {
        let writer = a.state.writer(a.id).unwrap();
        rt().block_on(writer.push(
            None,
            Some(branch),
            None,
            None,
            |_| {},
            &CancelToken::default(),
        ))
        .map(|_| ())
    }

    /// The validated upstream of `branch`, as the references read gives the interface.
    fn upstream(a: &App, branch: &str) -> Option<Upstream> {
        upstream_of(&a.state.repo(a.id).unwrap(), branch).unwrap()
    }

    fn on_remote(remote: &str, branch: &str) -> Option<Upstream> {
        Some(Upstream::Remote {
            remote: remote.into(),
            branch: branch.into(),
        })
    }

    /// How many `git push` commands the operations log holds.
    fn pushes(a: &App) -> usize {
        a.state
            .oplog_list()
            .iter()
            .filter(|e| e.command.starts_with("git ") && e.command.contains(" push "))
            .count()
    }

    fn requests(server: &TestServer) -> Vec<(String, String)> {
        server
            .seen()
            .into_iter()
            .map(|s| (s.method, s.path))
            .collect()
    }

    fn body(seen: &Seen) -> Value {
        serde_json::from_str(&seen.body).unwrap()
    }

    fn created() -> Reply {
        Reply::json(201, r#"{"name":"app","owner":{"login":"octo-me"}}"#)
    }

    const TAKEN: &str = r#"{"message":"Repository creation failed.","errors":[{"resource":"Repository","code":"custom","field":"name","message":"name already exists on this account"}]}"#;

    /// Lists the account's repositories (with an organisation's among them) so its owners
    /// are offered.
    fn list_orgs(a: &App) {
        let github = a.state.github();
        github.repos_start(false).unwrap();
        let start = Instant::now();
        while github.repos_read(0).state == perseus_core::github::ListState::Loading {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(github.owners(None), ["octo-me", "acme-org"]);
    }

    fn org_listing() -> Reply {
        Reply::json(
            200,
            &json!([{ "name": "x", "private": false, "owner": { "login": "acme-org", "type": "Organization" } }])
                .to_string(),
        )
    }

    #[test]
    fn on_github_runs_git_init_then_the_request_then_adds_origin_and_pushes_nothing() {
        let server = TestServer::start(vec![created()]);
        let repos = Repos::new();
        let a = app(&repos, Account::Signed, &server.base);
        let folder = repos.new_folder();
        let (result, pushed) = create_in(&a, on_github(&folder, "octo-me"), None);
        let out = result.unwrap();
        assert_eq!(pushed, None);
        assert!(out.on_github && !out.pushed && out.notice.is_none());
        assert_eq!(out.remote.as_deref(), Some("origin"));
        let info = out.repo.unwrap();
        assert_eq!(Path::new(&info.path), folder);
        assert!(a.state.repo(info.id).is_ok());
        assert_eq!(
            repos.git(&folder, &["remote", "get-url", "origin"]),
            "https://github.com/octo-me/app.git"
        );
        assert_eq!(requests(&server), [("POST".into(), "/user/repos".into())]);
        assert_eq!(
            body(&server.seen()[0]),
            json!({ "name": "app", "description": "A tool", "private": true, "auto_init": false })
        );
        // The init ran through the runner, logged.
        assert!(
            a.state
                .oplog_list()
                .iter()
                .any(|e| e.command == "git init --quiet")
        );
    }

    #[test]
    fn private_is_the_default_of_the_input() {
        let input: NewRepo = serde_json::from_value(
            json!({ "folder": null, "publish": null, "owner": "o", "name": "n" }),
        )
        .unwrap();
        assert!(input.private);
        assert_eq!(input.description, "");
    }

    #[test]
    fn an_organisation_seen_in_the_list_can_own_it() {
        let server = TestServer::start(vec![org_listing(), created()]);
        let repos = Repos::new();
        let a = app(&repos, Account::Signed, &server.base);
        list_orgs(&a);
        let (result, _) = create_in(&a, on_github(&repos.new_folder(), "acme-org"), None);
        let out = result.unwrap();
        assert_eq!(out.owner, "acme-org");
        assert_eq!(
            requests(&server)[1],
            ("POST".into(), "/orgs/acme-org/repos".into())
        );
        assert_eq!(
            repos.git(&repos.new_folder(), &["remote", "get-url", "origin"]),
            "https://github.com/acme-org/app.git"
        );
    }

    #[test]
    fn what_fails_the_local_checks_runs_no_git_init_and_no_request() {
        let server = TestServer::start(vec![]);
        let repos = Repos::new();
        let a = app(&repos, Account::Signed, &server.base);
        let folder = repos.new_folder();
        let mut bad: Vec<NewRepo> = Vec::new();
        for name in ["", ".", "..", "a b", "a\u{7}", &"x".repeat(101)] {
            let mut input = on_github(&folder, "octo-me");
            input.name = name.into();
            bad.push(input);
        }
        for description in [&"d".repeat(351), "two\nlines"] {
            let mut input = on_github(&folder, "octo-me");
            input.description = description.to_string();
            bad.push(input);
        }
        // An owner not offered.
        bad.push(on_github(&folder, "someone-else"));
        // No folder and no repository; both.
        let mut neither = on_github(&folder, "octo-me");
        neither.folder = None;
        bad.push(neither);
        let mut both = publish(&a, "origin");
        both.folder = Some(folder.to_string_lossy().into_owned());
        bad.push(both);
        // A folder that does not exist, a relative one, one that is a repository already.
        bad.push(on_github(&repos.base.join("missing"), "octo-me"));
        bad.push(on_github(Path::new("new"), "octo-me"));
        bad.push(on_github(&repos.work, "octo-me"));
        for input in bad {
            let (result, _) = create_in(&a, input.clone(), None);
            assert!(result.is_err(), "{input:?}");
        }
        assert!(server.seen().is_empty());
        assert!(!folder.join(".git").exists());
    }

    /// The folder's refusals name it as it is, and cross to the interface as one line: a
    /// line feed or U+202E in the name is escaped.
    #[test]
    fn a_refused_folder_is_named_in_one_line() {
        let tmp = tempfile::tempdir().unwrap();
        let state = AppState::without_settings(perseus_core::platform::locate_git());
        let gone = tmp.path().join("g\no\u{202E}ne");
        state.create_folder_picked(gone.clone());
        let e = checked_folder(&state, gone.to_str().unwrap()).unwrap_err();
        let crossed = |e: &CoreError| serde_json::to_value(e).unwrap()["message"].clone();
        let name = perseus_core::one_line(gone.to_str().unwrap());
        assert!(name.ends_with(r"/g\no\u{202e}ne"), "{name}");
        assert_eq!(crossed(&e), format!("The folder {name} does not exist."));

        let repo = tmp.path().join("r\ne\u{202E}po");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        state.create_folder_picked(repo.clone());
        let e = checked_folder(&state, repo.to_str().unwrap()).unwrap_err();
        let name = perseus_core::one_line(repo.to_str().unwrap());
        assert!(name.ends_with(r"/r\ne\u{202e}po"), "{name}");
        assert_eq!(
            crossed(&e),
            format!("{name} is a Git repository already. Open it, then publish it to GitHub.")
        );
    }

    #[test]
    fn only_the_folder_the_picker_returned_is_accepted() {
        let server = TestServer::start(vec![created()]);
        let repos = Repos::new();
        let a = app(&repos, Account::Signed, &server.base);
        // Another existing, empty folder, never picked: refused before `git init`.
        let other = repos.base.join("other");
        std::fs::create_dir(&other).unwrap();
        let (result, _) = create_in(&a, on_github(&other, "octo-me"), None);
        assert_eq!(result.unwrap_err().kind, ErrorKind::PathOutsideRepo);
        assert!(!other.join(".git").exists());
        // Picked, but a repository already; picked, then gone.
        a.state.create_folder_picked(repos.work.clone());
        let (result, _) = create_in(&a, on_github(&repos.work, "octo-me"), None);
        assert!(
            result
                .unwrap_err()
                .message
                .contains("is a Git repository already")
        );
        let gone = repos.base.join("gone");
        std::fs::create_dir(&gone).unwrap();
        a.state.create_folder_picked(gone.clone());
        std::fs::remove_dir(&gone).unwrap();
        let (result, _) = create_in(&a, on_github(&gone, "octo-me"), None);
        assert!(result.unwrap_err().message.contains("does not exist"));
        assert!(server.seen().is_empty());
        // The folder the picker returned last: accepted.
        a.state.create_folder_picked(other.clone());
        let (result, _) = create_in(&a, on_github(&other, "octo-me"), None);
        assert!(result.unwrap().repo.is_some());
        assert!(other.join(".git").is_dir());
    }

    #[test]
    fn signed_out_or_unable_to_list_is_refused_before_anything() {
        for (account, kind) in [
            (Account::None, ErrorKind::Io),
            (Account::CannotList, ErrorKind::GithubNoPermission),
        ] {
            let server = TestServer::start(vec![]);
            let repos = Repos::new();
            let a = app(&repos, account, &server.base);
            let (result, _) = create_in(&a, on_github(&repos.new_folder(), "octo-me"), None);
            let err = result.unwrap_err();
            assert_eq!(err.kind, kind);
            assert!(server.seen().is_empty());
            assert!(!repos.new_folder().join(".git").exists());
        }
    }

    /// Review Focus 4.
    #[test]
    fn a_create_refused_after_git_init_leaves_the_repository_open_without_a_remote() {
        for reply in [
            Reply::json(422, TAKEN),
            Reply::cut(),
            Reply::json(500, "{}"),
        ] {
            let server = TestServer::start(vec![reply]);
            let repos = Repos::new();
            let a = app(&repos, Account::Signed, &server.base);
            let folder = repos.new_folder();
            let (result, _) = create_in(&a, on_github(&folder, "octo-me"), None);
            let out = result.unwrap();
            let info = out.repo.expect("the local repository is returned");
            assert!(a.state.repo(info.id).is_ok(), "and open");
            assert!(folder.join(".git").is_dir());
            assert_eq!(repos.remotes(&folder), "");
            assert!(!out.on_github && out.remote.is_none() && !out.pushed);
            let notice = out.notice.unwrap();
            assert!(
                notice.ends_with(" The local repository was created and opened, without a remote."),
                "{notice}"
            );
        }
        let server = TestServer::start(vec![Reply::json(422, TAKEN)]);
        let repos = Repos::new();
        let a = app(&repos, Account::Signed, &server.base);
        let (result, _) = create_in(&a, on_github(&repos.new_folder(), "octo-me"), None);
        assert_eq!(
            result.unwrap().notice.unwrap(),
            "octo-me already has a repository named app. The local repository was created and opened, without a remote."
        );
    }

    #[test]
    fn each_refusal_of_a_publish_is_its_kind_and_nothing_is_added() {
        let org_403 = Reply::json(403, r#"{"message":"forbidden"}"#);
        let cases: Vec<(Vec<Reply>, bool, ErrorKind, &str)> = vec![
            (
                vec![Reply::json(422, TAKEN)],
                false,
                ErrorKind::GithubNameTaken,
                "octo-me already has a repository named app.",
            ),
            (
                vec![org_listing(), org_403],
                true,
                ErrorKind::GithubOrgRefused,
                "acme-org does not allow you to create repositories there.",
            ),
            (
                vec![Reply::json(403, "{}")],
                false,
                ErrorKind::GithubNoPermission,
                "The GitHub sign-in lacks permission for this. Connect again in the GitHub section of Settings.",
            ),
            (
                vec![Reply::json(429, "{}")],
                false,
                ErrorKind::GithubRateLimited,
                "GitHub's request limit is reached. Try again later.",
            ),
            (
                vec![Reply::json(500, TOKEN)],
                false,
                ErrorKind::Io,
                "GitHub did not accept that.",
            ),
            (
                vec![Reply::json(401, "{}")],
                false,
                ErrorKind::Io,
                "Sign in to GitHub again.",
            ),
        ];
        for (replies, org, kind, sentence) in cases {
            let server = TestServer::start(replies);
            let repos = Repos::new();
            let a = app(&repos, Account::Signed, &server.base);
            let mut input = publish(&a, "origin");
            if org {
                list_orgs(&a);
                input.owner = "acme-org".into();
            }
            let (result, pushed) = create_in(&a, input, None);
            let err = result.unwrap_err();
            assert_eq!((err.kind, err.message.as_str()), (kind, sentence));
            assert!(!err.message.contains(TOKEN));
            assert_eq!(pushed, None);
            assert_eq!(repos.remotes(&repos.work), "");
        }
        // A 401 drops the sign-in.
        let server = TestServer::start(vec![Reply::json(401, "{}")]);
        let repos = Repos::new();
        let a = app(&repos, Account::Signed, &server.base);
        let _ = create_in(&a, publish(&a, "origin"), None);
        assert!(a.store.load().unwrap().is_none());
        assert!(a.state.github().signed_in().is_none());
    }

    #[test]
    fn publish_adds_the_remote_and_pushes_the_current_branch_setting_its_upstream() {
        let server = TestServer::start(vec![created()]);
        let repos = Repos::new();
        let a = app(&repos, Account::Signed, &server.base);
        let (result, pushed) = create_in(
            &a,
            publish(&a, "origin"),
            Some((&repos, repos.bare.clone())),
        );
        let out = result.unwrap();
        assert!(out.on_github && out.pushed && out.notice.is_none() && out.repo.is_none());
        assert_eq!(pushed, Some(true));
        assert_eq!(
            repos.at(&["remote", "get-url", "origin"]),
            "https://github.com/octo-me/app.git"
        );
        assert_eq!(
            repos.git(&repos.bare, &["rev-parse", "main"]),
            repos.at(&["rev-parse", "main"])
        );
        assert_eq!(repos.at(&["config", "branch.main.remote"]), "origin");
        assert_eq!(
            repos.at(&["config", "branch.main.merge"]),
            "refs/heads/main"
        );
        assert_eq!(requests(&server), [("POST".into(), "/user/repos".into())]);
    }

    #[test]
    fn a_push_that_fails_after_the_create_says_what_exists() {
        let server = TestServer::start(vec![created()]);
        let repos = Repos::new();
        let a = app(&repos, Account::Signed, &server.base);
        let missing = repos.base.join("missing.git");
        let (result, pushed) = create_in(&a, publish(&a, "origin"), Some((&repos, missing)));
        let out = result.unwrap();
        assert_eq!(pushed, Some(false));
        assert!(out.on_github && !out.pushed);
        assert_eq!(out.remote.as_deref(), Some("origin"));
        assert_eq!(
            out.notice.as_deref(),
            Some(
                "octo-me/app was created on GitHub, but the push failed. Push again from the toolbar."
            )
        );
        assert_eq!(
            repos.at(&["remote", "get-url", "origin"]),
            "https://github.com/octo-me/app.git"
        );
        // "Push again from the toolbar": the branch already follows the new remote's `main`,
        // which it does not have yet, so the toolbar's Push goes there at once with no dialog
        // (the interface asks only when there is no upstream on a remote: `sync.test.tsx`,
        // "with an upstream on a remote it pushes at once, and its tip names the target"),
        // and makes the branch there.
        assert_eq!(upstream(&a, "main"), on_remote("origin", "main"));
        point_push(&repos, &repos.work, "origin", &repos.bare);
        toolbar_push(&a, "main").unwrap();
        assert_eq!(
            repos.git(&repos.bare, &["rev-parse", "main"]),
            repos.at(&["rev-parse", "main"])
        );
    }

    #[test]
    fn a_failed_publish_push_leaves_the_branch_following_the_new_remote_not_its_old_upstream() {
        let server = TestServer::start(vec![created()]);
        let repos = Repos::new();
        let old = repos.base.join("old.git");
        repos.git(
            &repos.base,
            &["init", "-q", "--bare", "-b", "main", "old.git"],
        );
        repos.at(&["remote", "add", "origin", old.to_str().unwrap()]);
        repos.at(&["push", "-q", "-u", "origin", "main"]);
        repos.at(&["commit", "-q", "--allow-empty", "-m", "second"]);
        let old_main = repos.git(&old, &["rev-parse", "main"]);
        let a = app(&repos, Account::Signed, &server.base);
        let missing = repos.base.join("missing.git");
        let (result, pushed) = create_in(&a, publish(&a, "github"), Some((&repos, missing)));
        assert_eq!(pushed, Some(false));
        assert_eq!(
            result.unwrap().notice.as_deref(),
            Some(
                "octo-me/app was created on GitHub, but the push failed. Push again from the toolbar."
            )
        );
        assert_eq!(upstream(&a, "main"), on_remote("github", "main"));
        // The toolbar's Push goes to the new remote, not to the old upstream.
        point_push(&repos, &repos.work, "github", &repos.bare);
        toolbar_push(&a, "main").unwrap();
        assert_eq!(
            repos.git(&repos.bare, &["rev-parse", "main"]),
            repos.at(&["rev-parse", "main"])
        );
        assert_eq!(repos.git(&old, &["rev-parse", "main"]), old_main);
    }

    /// A listener on 127.0.0.1 that answers every request with a 401 asking for a
    /// password, until the test ends. Its address.
    fn asks_for_a_password() -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!(
            "http://127.0.0.1:{}/app.git",
            listener.local_addr().unwrap().port()
        );
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut buf = [0u8; 4096];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(
                    b"HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"t\"\r\n\
                      Content-Length: 0\r\nConnection: close\r\n\r\n",
                );
            }
        });
        address
    }

    #[test]
    fn a_publish_push_the_sign_in_cannot_answer_is_sign_in_failed_saying_what_exists() {
        use perseus_core::prompt::PromptHub;
        let server = TestServer::start(vec![created()]);
        let repos = Repos::new();
        // Git may speak HTTP to the one listener on 127.0.0.1 this test starts.
        let mut env = repos.env.clone();
        env.insert("GIT_ALLOW_PROTOCOL".into(), "file:http".into());
        let dir = tempfile::tempdir().unwrap();
        let dialogs = Arc::new(AtomicUsize::new(0));
        let seen = dialogs.clone();
        let hub = PromptHub::start(&dir.path().join("p"), move |_| {
            seen.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
        // The question Git asks the listener is not the one the hub answers: refused.
        hub.expect_sign_in_question_for_tests(b"not the question Git asks");
        let helper = crate::prompts::askpass_path().expect("built by build.rs");
        let a = app_with(&repos, Account::Signed, &server.base, &env, |state| {
            state.use_prompts(hub.clone(), Some(helper));
            state.use_sign_in(|| Some(Secret::new(TOKEN.to_string())));
        });
        // The listener's address goes through the plan as GitHub's would.
        a.state.runner().unwrap().force_sign_in_for_tests();
        let listener = asks_for_a_password();
        let (result, pushed) = create_with(&a, publish(&a, "github"), |repo, remote| {
            repos.git(
                repo.workdir(),
                &["config", &format!("remote.{remote}.pushurl"), &listener],
            );
        });
        hub.shutdown();
        assert_eq!(pushed, Some(false));
        let err = result.unwrap_err();
        assert_eq!(err.kind, ErrorKind::SignInFailed);
        assert_eq!(
            err.message,
            "octo-me/app was created on GitHub, but the push failed. Push again from the \
             toolbar. GitPerseus could not sign in to GitHub for this run. Connect again, or ask \
             the organisation to allow GitPerseus."
        );
        assert_eq!(err.detail, None, "nothing of Git's");
        let entry = err.log_entry.expect("the push's log entry");
        assert!(
            a.state
                .oplog_list()
                .iter()
                .any(|e| e.seq == entry && e.command.contains(" push ")),
            "the entry is the push's"
        );
        assert!(!format!("{err:?}").contains(TOKEN));
        assert_eq!(dialogs.load(Ordering::SeqCst), 0, "no dialog");
        // R's ruling: the upstream was set to the new remote before the push.
        assert_eq!(upstream(&a, "main"), on_remote("github", "main"));
    }

    #[test]
    fn when_the_upstream_cannot_be_set_nothing_is_pushed_and_the_sentence_says_what_exists() {
        let server = TestServer::start(vec![created()]);
        let repos = Repos::new();
        let a = app(&repos, Account::Signed, &server.base);
        // The repository's configuration is locked once the remote is added, so the upstream
        // cannot be written.
        let lock = repos.work.join(".git/config.lock");
        let (result, pushed) = create_with(&a, publish(&a, "origin"), |_, _| {
            std::fs::write(&lock, "").unwrap();
        });
        std::fs::remove_file(&lock).unwrap();
        let out = result.unwrap();
        assert_eq!(pushed, None);
        assert!(out.on_github && !out.pushed);
        assert_eq!(out.remote.as_deref(), Some("origin"));
        assert_eq!(
            out.notice.as_deref(),
            Some(
                "octo-me/app was created on GitHub and added as the remote origin, but main could not be set to follow it, so nothing was pushed. Set its upstream from the branch's menu, then push."
            )
        );
        assert_eq!(upstream(&a, "main"), None);
        assert_eq!(pushes(&a), 0);
        assert_eq!(repos.git(&repos.bare, &["branch", "--list"]), "");
    }

    #[test]
    fn publish_beside_an_existing_origin_pushes_to_the_new_remote_and_replaces_the_branchs_upstream_because_publish_was_asked()
     {
        let server = TestServer::start(vec![created()]);
        let repos = Repos::new();
        // `origin` is taken, a local folder, and `main` already follows `origin/main`.
        let old = repos.base.join("old.git");
        repos.git(
            &repos.base,
            &["init", "-q", "--bare", "-b", "main", "old.git"],
        );
        repos.at(&["remote", "add", "origin", old.to_str().unwrap()]);
        repos.at(&["push", "-q", "-u", "origin", "main"]);
        repos.at(&["commit", "-q", "--allow-empty", "-m", "second"]);
        let old_main = repos.git(&old, &["rev-parse", "main"]);
        let a = app(&repos, Account::Signed, &server.base);
        let (result, pushed) = create_in(
            &a,
            publish(&a, "github"),
            Some((&repos, repos.bare.clone())),
        );
        let out = result.unwrap();
        assert!(
            out.on_github && out.pushed && out.notice.is_none(),
            "{out:?}"
        );
        assert_eq!(pushed, Some(true));
        assert_eq!(out.remote.as_deref(), Some("github"));
        assert_eq!(
            repos.at(&["remote", "get-url", "github"]),
            "https://github.com/octo-me/app.git"
        );
        // Pushed to the new remote's local stand-in, which is now the branch's upstream.
        assert_eq!(
            repos.git(&repos.bare, &["rev-parse", "main"]),
            repos.at(&["rev-parse", "main"])
        );
        assert_eq!(repos.at(&["config", "branch.main.remote"]), "github");
        assert_eq!(
            repos.at(&["config", "branch.main.merge"]),
            "refs/heads/main"
        );
        // The active remote stays `origin`.
        let repo = a.state.repo(a.id).unwrap();
        assert!(repos_write::is_active_remote(&repo, "origin").unwrap());
        // Nothing else changed: one push was made, and the old remote's branch is where it was.
        assert_eq!(pushes(&a), 1);
        assert_eq!(repos.git(&old, &["rev-parse", "main"]), old_main);
    }

    #[test]
    fn publish_without_a_commit_pushes_nothing_and_a_taken_remote_is_refused_first() {
        let server = TestServer::start(vec![created()]);
        let repos = Repos::new();
        repos.at(&["checkout", "-q", "--orphan", "empty"]);
        let a = app(&repos, Account::Signed, &server.base);
        let (result, pushed) = create_in(&a, publish(&a, "gh"), None);
        let out = result.unwrap();
        assert!(out.on_github && !out.pushed && out.notice.is_none());
        assert_eq!(pushed, None);
        assert_eq!(out.remote.as_deref(), Some("gh"));

        // `gh` is taken now (letter case aside): refused before the request.
        let before = server.seen().len();
        for name in ["gh", "GH", "-x", "a b"] {
            let (result, _) = create_in(&a, publish(&a, name), None);
            assert!(result.is_err(), "{name}");
        }
        assert_eq!(server.seen().len(), before);
    }

    /// A pace whose time moves only when it pauses; cancelled at pause `cancel_at`.
    struct Virtual {
        start: Instant,
        at: Mutex<Duration>,
        pauses: AtomicUsize,
        cancel_at: Option<usize>,
    }

    impl Pace for Virtual {
        fn now(&self) -> Instant {
            self.start + *self.at.lock().unwrap()
        }
        fn wait(&self, pause: Duration) -> bool {
            if self.cancel_at == Some(self.pauses.load(Ordering::SeqCst)) {
                return false;
            }
            self.pauses.fetch_add(1, Ordering::SeqCst);
            *self.at.lock().unwrap() += pause;
            true
        }
    }

    fn virtual_pace(cancel_at: Option<usize>) -> impl FnOnce(CancelToken) -> Virtual {
        move |_| Virtual {
            start: Instant::now(),
            at: Mutex::new(Duration::ZERO),
            pauses: AtomicUsize::new(0),
            cancel_at,
        }
    }

    /// The working repository with `origin` reading as `https://github.com/up/r.git`.
    fn with_github_origin(repos: &Repos) {
        repos.at(&["remote", "add", "origin", "https://github.com/up/r.git"]);
    }

    fn fork_answer() -> Reply {
        Reply::json(
            202,
            &json!({ "name": "r", "private": false, "owner": { "login": "octo-me" } }).to_string(),
        )
    }

    fn not_yet(n: usize) -> Vec<Reply> {
        (0..n).map(|_| Reply::json(404, "{}")).collect()
    }

    fn fork_in(
        a: &App,
        remote: &str,
        name: &str,
        cancel_at: Option<usize>,
    ) -> Result<GithubForked> {
        rt().block_on(fork(
            &a.state,
            a.id,
            remote,
            name,
            OP,
            virtual_pace(cancel_at),
        ))
    }

    #[test]
    fn a_fork_is_asked_for_waited_for_and_added_without_moving_the_active_remote() {
        let mut replies = vec![fork_answer()];
        replies.extend(not_yet(2));
        replies.push(Reply::json(200, "{}"));
        let server = TestServer::start(replies);
        let repos = Repos::new();
        with_github_origin(&repos);
        let a = app(&repos, Account::Signed, &server.base);
        let out = fork_in(&a, "origin", "octo-me", None).unwrap();
        assert_eq!(
            out,
            GithubForked {
                owner: "octo-me".into(),
                name: "r".into(),
                remote: "octo-me".into()
            }
        );
        let paths: Vec<(String, String)> = requests(&server);
        assert_eq!(paths[0], ("POST".into(), "/repos/up/r/forks".into()));
        assert_eq!(paths.len(), 4);
        assert!(
            paths[1..]
                .iter()
                .all(|p| *p == ("GET".into(), "/repos/octo-me/r".into()))
        );
        assert_eq!(
            repos.at(&["remote", "get-url", "octo-me"]),
            "https://github.com/octo-me/r.git"
        );
        let repo = a.state.repo(a.id).unwrap();
        assert!(repos_write::is_active_remote(&repo, "origin").unwrap());
    }

    #[test]
    fn a_fork_not_there_after_the_wait_or_cancelled_adds_nothing() {
        let mut replies = vec![fork_answer()];
        replies.extend(not_yet(40));
        let server = TestServer::start(replies);
        let repos = Repos::new();
        with_github_origin(&repos);
        let a = app(&repos, Account::Signed, &server.base);
        let err = fork_in(&a, "origin", "octo-me", None).unwrap_err();
        assert_eq!(
            err.message,
            "The fork is still being made. Add it from \"Add a remote\" in a minute."
        );
        assert_eq!(server.seen().len(), 1 + 31);

        let mut replies = vec![fork_answer()];
        replies.extend(not_yet(40));
        let server = TestServer::start(replies);
        let a = app(&repos, Account::Signed, &server.base);
        let err = fork_in(&a, "origin", "octo-me", Some(1)).unwrap_err();
        assert_eq!(err.kind, ErrorKind::Cancelled);
        assert_eq!(server.seen().len(), 1 + 2);
        assert_eq!(
            repos.remotes(&repos.work).lines().count(),
            2,
            "origin alone"
        );
    }

    #[test]
    fn a_fork_with_a_taken_name_or_from_a_remote_not_on_github_asks_nothing() {
        let server = TestServer::start(vec![]);
        let repos = Repos::new();
        with_github_origin(&repos);
        repos.at(&["remote", "add", "local", repos.bare.to_str().unwrap()]);
        let a = app(&repos, Account::Signed, &server.base);
        for (remote, name) in [
            ("origin", "origin"),
            ("origin", "ORIGIN"),
            ("origin", "local"),
            ("origin", "-x"),
            ("local", "octo-me"),
            ("missing", "octo-me"),
            ("-origin", "octo-me"),
        ] {
            assert!(fork_in(&a, remote, name, None).is_err(), "{remote} {name}");
        }
        assert!(server.seen().is_empty());
        let a = app(&repos, Account::None, &server.base);
        assert!(fork_in(&a, "origin", "octo-me", None).is_err());
        assert!(server.seen().is_empty());
    }

    /// A fork is public, so Cancel pressed right after Fork started, before the request
    /// went, asks GitHub for nothing.
    #[test]
    fn a_fork_cancelled_before_its_request_asks_nothing() {
        let server = TestServer::start(vec![fork_answer()]);
        let repos = Repos::new();
        with_github_origin(&repos);
        let a = app(&repos, Account::Signed, &server.base);
        let err = rt()
            .block_on(fork(&a.state, a.id, "origin", "octo-me", OP, |cancel| {
                // The operation is registered: Cancel reaches it from here on.
                a.state.op_cancel(OP);
                virtual_pace(None)(cancel)
            }))
            .unwrap_err();
        assert_eq!(
            (err.kind, err.message.as_str()),
            (ErrorKind::Cancelled, "Cancelled. Nothing was forked.")
        );
        assert!(server.seen().is_empty());
        assert_eq!(
            repos.remotes(&repos.work).lines().count(),
            2,
            "origin alone"
        );
        assert_eq!(a.state.running_ops(), 0);
        // Nothing changed: no refresh is sent for it.
        assert!(!changes_refs(&Err(err)));
        assert!(changes_refs(&Ok(GithubForked {
            owner: "o".into(),
            name: "r".into(),
            remote: "octo-me".into(),
        })));
    }

    #[test]
    fn related_asks_for_the_home_remotes_repository() {
        let me = json!({ "name": "r", "private": false, "owner": { "login": "up" },
            "parent": { "name": "r", "private": true, "owner": { "login": "first" } } });
        let forks = json!([
            { "name": "r", "private": false, "owner": { "login": "ana" } },
            { "name": "..", "private": false, "owner": { "login": "bad" } },
        ]);
        let server = TestServer::start(vec![
            Reply::json(200, &me.to_string()),
            Reply::json(200, &forks.to_string()),
        ]);
        let repos = Repos::new();
        with_github_origin(&repos);
        let a = app(&repos, Account::Signed, &server.base);
        let got = related(&a.state, a.id).unwrap();
        assert_eq!(got.parent.unwrap().owner, "first");
        assert_eq!(got.forks.len(), 1);
        assert_eq!(
            requests(&server),
            [
                ("GET".into(), "/repos/up/r".into()),
                ("GET".into(), "/repos/up/r/forks?per_page=100&page=1".into()),
            ]
        );

        // No GitHub remote, or no account that can list: empty, nothing asked.
        let server = TestServer::start(vec![]);
        let plain = Repos::new();
        let a = app(&plain, Account::Signed, &server.base);
        assert_eq!(related(&a.state, a.id).unwrap(), Related::default());
        let a = app(&repos, Account::CannotList, &server.base);
        assert_eq!(related(&a.state, a.id).unwrap(), Related::default());
        assert!(server.seen().is_empty());
    }

    static OPENED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn record(address: &str) -> Result<()> {
        OPENED.lock().unwrap().push(address.to_string());
        Ok(())
    }

    #[test]
    fn each_opened_address_is_built_from_checked_parts_and_nothing_else_opens() {
        let server = TestServer::start(vec![]);
        let repos = Repos::new();
        with_github_origin(&repos);
        repos.at(&["remote", "add", "local", repos.bare.to_str().unwrap()]);
        let a = app(&repos, Account::None, &server.base);
        a.state.use_opener(record);
        let oid = "0123456789abcdef0123456789abcdef01234567";
        for what in [
            Open::Repo {
                remote: "origin".into(),
            },
            Open::Branch {
                remote: "origin".into(),
                name: "feature/a b#1".into(),
            },
            Open::Branch {
                remote: "origin".into(),
                name: "fix/ä".into(),
            },
            Open::Commit { oid: oid.into() },
            Open::Commit {
                oid: "a".repeat(64),
            },
        ] {
            // `feature/a b#1` is no branch name: refused.
            let _ = open(&a.state, a.id, &what);
        }
        for what in [
            Open::Repo {
                remote: "local".into(),
            },
            Open::Repo {
                remote: "missing".into(),
            },
            Open::Branch {
                remote: "local".into(),
                name: "main".into(),
            },
            Open::Branch {
                remote: "origin".into(),
                name: "-x".into(),
            },
            Open::Branch {
                remote: "origin".into(),
                name: "a..b".into(),
            },
            Open::Commit { oid: "abc".into() },
            Open::Commit {
                oid: "g".repeat(40),
            },
            Open::Commit {
                oid: format!("{oid} "),
            },
        ] {
            assert!(open(&a.state, a.id, &what).is_err(), "{what:?}");
        }
        assert_eq!(
            *OPENED.lock().unwrap(),
            [
                "https://github.com/up/r".to_string(),
                "https://github.com/up/r/tree/fix/%C3%A4".into(),
                format!("https://github.com/up/r/commit/{oid}"),
                format!("https://github.com/up/r/commit/{}", "a".repeat(64)),
            ]
        );
        // The active remote not on GitHub: no commit opens.
        repos.at(&["config", "perseus.activeRemote", "local"]);
        assert!(open(&a.state, a.id, &Open::Commit { oid: oid.into() }).is_err());
        assert_eq!(OPENED.lock().unwrap().len(), 4);
    }
}
