//! Pull requests: what the entry offers, the dialog's two lists, creating one, the open
//! ones of the current branch (the chip), and opening one's page.
//!
//! Every request to GitHub runs off the main thread and outside the repository's write
//! turn; only the fresh look of [`pr_create`] and its push take the turn. The token never
//! crosses to the interface: it is lent, inside `GithubAccount::with_token` or
//! `with_token_noting`, to the core's request functions, and the commands return what the
//! core made of the answers. What the interface sends (a
//! [`PrInput`], a number) is untrusted: compared with what the core has just read or
//! holds, or checked by shape, and never passed to Git. The title, the description, the
//! labels and the logins reach no log entry, event or command line.

use std::time::{Instant, SystemTime, UNIX_EPOCH};

use perseus_core::github::pulls::{
    self, Created, GithubRepo, Label, NewPull, OpenPull, PullProblem,
};
use perseus_core::github::{GithubAccount, is_login};
use perseus_core::read::pull_request::{
    NoPull, PrContext, PrHead, PrPrepare, pr_context, pr_head, with_targets,
};
use perseus_core::read::upstream::upstream_configured;
use perseus_core::write::progress::Progress;
use perseus_core::write::remote_ops::PushTo;
use perseus_core::{CoreError, ErrorKind, Result};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, State};
use tauri_specta::Event;

use super::pull_panel::{held, held_parent};
use super::remote::after_push;
use super::repo::off_main;
use crate::events::{PrCreateSending, op_progress};
use crate::state::{AppState, Pulls, RepoId};

/// What the log entry says when a create is cancelled after its push.
const CANCELLED: &str = "Cancelled. No pull request was created.";

/// The most characters of a title.
const MAX_TITLE_CHARS: usize = 256;
/// The most characters of a description.
const MAX_BODY_CHARS: usize = 65_536;
/// The most reviewers chosen.
const MOST_REVIEWERS: usize = 15;
/// The most assignees chosen.
const MOST_ASSIGNEES: usize = 10;
/// The most labels chosen.
const MOST_LABELS: usize = 20;

/// What the fresh look says when the dialog no longer matches the repository.
const CHANGED: &str = "The branch or the remote changed. Open the dialog again.";

/// What a create into the parent says when the held list names no parent.
const NO_PARENT: &str = "The repository this one was forked from is not known. Refresh the pull requests, then try again.";

/// What the entry to create a pull request offers now.
#[derive(Serialize, specta::Type)]
pub enum PrEntry {
    /// The dialog, opening with this.
    Ready(PrPrepare),
    /// Disabled, for this reason.
    Disabled(NoPull),
    /// No account is signed in (or sign-in is not set up in this build).
    SignIn,
    /// The account lacks the `repo` permission.
    ConnectAgain,
}

/// How the account stands for pull requests, for the entry's words: three plain values,
/// nothing of the account's own.
#[derive(Serialize, specta::Type, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrAccount {
    /// An account that can list is signed in.
    Ready,
    /// No account is signed in (or sign-in is not set up in this build).
    SignIn,
    /// The account lacks the `repo` permission.
    ConnectAgain,
}

/// What [`pr_refresh`] answers: the open pull requests, the branch and the active remote
/// they were asked for, and how the account stands.
#[derive(Serialize, specta::Type)]
pub struct PrRefresh {
    /// How the account stands; `None` (not known) where it was not read: the active
    /// remote is not a GitHub repository, or HEAD is on no branch.
    pub account: Option<PrAccount>,
    /// The current branch the answer is for, as the core read it; `None` where there is
    /// nothing to look for (as for `account`).
    pub branch: Option<String>,
    /// The active remote the answer is for; `None` as `branch`.
    pub remote: Option<String>,
    /// The open pull requests from the branch, lowest number first; empty where nothing
    /// was asked, and in the other empty cases `pr_refresh` names.
    pub open: Vec<OpenPull>,
}

/// A picker's list: at most 1,000 entries; `capped` when there were more.
#[derive(Serialize, specta::Type)]
pub struct PickList<T> {
    /// The entries, as the core read them from GitHub's answer.
    pub entries: Vec<T>,
    /// GitHub had more than the list holds.
    pub capped: bool,
}

/// What the dialog sends. Untrusted: see the module's comment.
#[derive(Deserialize, specta::Type)]
pub struct PrInput {
    /// The current branch, as the dialog named it.
    pub branch: String,
    /// The active remote, as the dialog named it.
    pub remote: String,
    /// The branch a push goes to on the remote, as the dialog named it (`as NAME on
    /// REMOTE`).
    pub remote_branch: String,
    /// The branch chosen in Into: one of the dialog's targets.
    pub target: String,
    /// The title: not empty, at most 256 characters.
    pub title: String,
    /// The description: at most 65,536 characters.
    pub body: String,
    /// Create the pull request as a draft.
    pub draft: bool,
    /// Logins to ask for a review: at most 15, each in a login's shape.
    pub reviewers: Vec<String>,
    /// Logins to assign: at most 10, each in a login's shape.
    pub assignees: Vec<String>,
    /// Label names: at most 20, each in the shape GitPerseus sends (`pulls::is_label_name`).
    pub labels: Vec<String>,
    /// Push the branch first.
    pub push: bool,
    /// Into the repository this one was forked from (as the held pull request list names
    /// it), not into this one: `target` is then that repository's default branch, as held.
    #[serde(default)]
    #[specta(optional)]
    pub into_parent: bool,
}

/// Which of the follow-up requests failed after the pull request was created.
#[derive(Serialize, specta::Type, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FollowUp {
    /// Every follow-up asked for was made (or none was asked for).
    Done,
    /// Setting the assignees and labels failed.
    AssigneesLabels,
    /// Asking for the reviews failed.
    Reviewers,
    /// Both failed.
    Both,
}

/// How a create ended when the pull request exists.
#[derive(Serialize, specta::Type, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrOutcome {
    /// GitHub created pull request `number`; `follow_up` says which follow-ups failed.
    Created {
        /// The new pull request's number, as GitHub answered it.
        number: u32,
        /// Which follow-up requests failed.
        follow_up: FollowUp,
    },
    /// The create's answer could not be read, and exactly one open pull request from the
    /// branch into the target was found: `number`. The follow-ups were not made.
    OpenUnread {
        /// The number of the one open pull request found.
        number: u32,
    },
}

/// What the entry offers for repository `id` now. No request and no write turn: it reads
/// the repository in-process and keeps the owner and repository the dialog opens for,
/// which `pr_create` compares with.
#[tauri::command]
pub async fn pr_entry(app: AppHandle, id: RepoId) -> Result<PrEntry> {
    off_main(app, move |state| entry(state, id)).await
}

/// The people who can be assigned in repository `id`'s GitHub repository, for Reviewers
/// and Assignees: at most 1,000, `capped` when there were more. Refused before any request
/// when no account is signed in or it lacks the `repo` permission.
#[tauri::command]
pub async fn pr_people(app: AppHandle, id: RepoId) -> Result<PickList<String>> {
    off_main(app, move |state| people(state, id)).await
}

/// The labels of repository `id`'s GitHub repository: at most 1,000. Refused before any
/// request as `pr_people` is.
#[tauri::command]
pub async fn pr_labels(app: AppHandle, id: RepoId) -> Result<PickList<Label>> {
    off_main(app, move |state| labels_of(state, id)).await
}

/// Creates the pull request `input` describes from repository `id`'s current branch,
/// pushing it first when `input.push` (operation `op_id`, which `op_cancel` stops while
/// it pushes). [`PrCreateSending`] tells when the push has ended (or there is none) and
/// the first request to GitHub is about to be made. The error's message is the sentence
/// to show.
///
/// Refused before anything runs: no sign-in or no `repo` permission, and choices that fail their
/// shape (`checked`). The fresh look takes the write turn and must find the branch, remote, remote
/// branch, owner and repository the dialog was opened with, and a listed target (into a parent: the
/// parent's default branch as the held list names it, else `NO_PARENT` or `CHANGED`); the push is
/// the ordinary push, a step that cannot be undone. The requests then run outside the turn and file
/// no step. Once the fresh look (and, into a parent, the held parent) has passed, the create is
/// logged as one action naming the branch and the target; the title, the description, the labels
/// and the logins reach no log entry or event. `op_id` is registered first; a cancel stops the
/// push, or the create before its first request. A push reports as a push does (`after_push`);
/// without one nothing in the repository changes and no `RepoChanged` is sent.
#[tauri::command]
pub async fn pr_create(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    input: PrInput,
    op_id: String,
) -> Result<PrOutcome> {
    let sending = PrCreateSending {
        id,
        op_id: op_id.clone(),
    };
    let result = create(
        &state,
        id,
        input,
        &op_id,
        op_progress(&app, &op_id),
        |ok| after_push(&app, id, ok),
        || {
            // Only fails once the window is gone.
            let _ = sending.emit(&app);
        },
    )
    .await;
    // The push's access marks (`crate::access`), as they are now.
    crate::access::emit(&app, &state, id);
    result
}

/// The open pull requests from repository `id`'s current branch, held for opening, the
/// branch and the active remote they are for, and how the account stands (no request for
/// that; the account is read only where the active remote is a GitHub repository and HEAD
/// is on a branch). Empty, with no request, when no account that can list is signed in,
/// the active remote is not a GitHub repository, HEAD is on no branch or the branch is not
/// on the remote; empty after a `401`, which drops the sign-in. `Err` for any other
/// failure, so what is shown stays. While a request is in flight for the same owner,
/// repository and branch, no second is made and what is held now is the answer; for
/// others, the request is made at once, and the late answer for the old ones is dropped.
/// Reads the repository with the small read ([`pr_head`]).
#[tauri::command]
pub async fn pr_refresh(app: AppHandle, id: RepoId) -> Result<PrRefresh> {
    off_main(app, move |state| refreshed(state, id)).await
}

/// Opens pull request `number` of repository `id` in the browser, only when GitPerseus knows
/// it: one the panel's list holds for the repository, remote and account as they are now;
/// one held for the current branch; or one created here this session, into the repository
/// behind the active remote now or into its parent as the held list names it. Any other
/// is refused. The address is built by the core (`pulls::page_address`) from that
/// repository and the number.
#[tauri::command]
pub async fn pr_open(app: AppHandle, id: RepoId, number: u32) -> Result<()> {
    off_main(app, move |state| open(state, id, number)).await
}

/// How the account stands now; reads what the account holds, no request.
pub(super) fn standing(state: &AppState) -> PrAccount {
    match state.github().signed_in() {
        None => PrAccount::SignIn,
        Some(s) if !s.can_list => PrAccount::ConnectAgain,
        Some(_) => PrAccount::Ready,
    }
}

/// The body of `pr_entry`: the account first, then the repository; the dialog's owner and
/// repository are kept only while the tab is open.
pub(super) fn entry(state: &AppState, id: RepoId) -> Result<PrEntry> {
    match standing(state) {
        PrAccount::SignIn => return Ok(PrEntry::SignIn),
        PrAccount::ConnectAgain => return Ok(PrEntry::ConnectAgain),
        PrAccount::Ready => {}
    }
    Ok(match context(state, id)? {
        Ok(ctx) => {
            let mut kept = state.pr_kept();
            // Under the lock `forget` takes after the tab is gone.
            if state.repo(id).is_ok() {
                kept.entry(id).or_default().dialog = Some(ctx.repo);
            }
            PrEntry::Ready(ctx.prepare)
        }
        Err(no) => PrEntry::Disabled(no),
    })
}

/// [`pr_head`] of repository `id` now.
fn head(state: &AppState, id: RepoId) -> Result<std::result::Result<PrHead, NoPull>> {
    pr_head(&state.repo(id)?)
}

/// Refuses, before any request, an account that cannot list: as [`create`] does.
fn able(state: &AppState) -> Result<()> {
    match standing(state) {
        PrAccount::Ready => Ok(()),
        PrAccount::SignIn => Err(problem_error(PullProblem::SignedOut, "", "")),
        PrAccount::ConnectAgain => Err(problem_error(PullProblem::NotAllowed, "", "")),
    }
}

/// The body of [`pr_people`].
fn people(state: &AppState, id: RepoId) -> Result<PickList<String>> {
    able(state)?;
    let ctx = ready(state, id)?;
    let (entries, capped) = state
        .github()
        .with_token(|e, t| pulls::assignable(e, t, &ctx.repo))
        .map_err(|p| problem_error(p, &ctx.prepare.branch, ""))?;
    Ok(PickList { entries, capped })
}

/// The body of [`pr_labels`].
fn labels_of(state: &AppState, id: RepoId) -> Result<PickList<Label>> {
    able(state)?;
    let ctx = ready(state, id)?;
    let (entries, capped) = state
        .github()
        .with_token(|e, t| pulls::labels(e, t, &ctx.repo))
        .map_err(|p| problem_error(p, &ctx.prepare.branch, ""))?;
    Ok(PickList { entries, capped })
}

/// [`pr_context`] of repository `id` now.
fn context(state: &AppState, id: RepoId) -> Result<std::result::Result<PrContext, NoPull>> {
    pr_context(&state.repo(id)?)
}

/// [`context`], with the entry's reason as the error when there is no pull request to
/// make from here.
fn ready(state: &AppState, id: RepoId) -> Result<PrContext> {
    context(state, id)?.map_err(|no| {
        CoreError::new(
            ErrorKind::Internal,
            match no {
                NoPull::NoBranch => "Check out a branch first.",
                NoPull::BranchRefused => BRANCH_REFUSED,
                NoPull::NotGithub => "This branch's remote is not a GitHub repository.",
            },
        )
    })
}

/// Why a pull request cannot be made from a branch the push refuses as it is.
const BRANCH_REFUSED: &str = "This branch cannot be pushed as it is: it links to another branch, or its name starts with \"-\".";

/// The app's sentence for `problem` as an error.
pub(super) fn problem_error(problem: PullProblem, branch: &str, target: &str) -> CoreError {
    let kind = match problem {
        // The two refusals after which the interface asks for the chips again.
        PullProblem::AlreadyOpen => ErrorKind::PullAlreadyOpen,
        PullProblem::Refused => ErrorKind::PullRefused,
        _ => ErrorKind::Io,
    };
    CoreError::new(kind, pulls::sentence(problem, branch, target))
}

/// A refusal with the app's `message`, of kind `Internal`.
fn refusal(message: &str) -> CoreError {
    CoreError::new(ErrorKind::Internal, message)
}

/// The body of [`pr_refresh`]: the small read, then [`refresh`], with how the account
/// stands once it is done (a `401` met has dropped it).
fn refreshed(state: &AppState, id: RepoId) -> Result<PrRefresh> {
    let Ok(now) = head(state, id)? else {
        state.pulls().remove(&id);
        return Ok(PrRefresh {
            account: None,
            branch: None,
            remote: None,
            open: Vec::new(),
        });
    };
    let open = refresh(state, id, &now)?;
    Ok(PrRefresh {
        account: Some(standing(state)),
        branch: Some(now.branch),
        remote: Some(now.remote),
        open,
    })
}

/// The open pull requests from `now.remote_branch` in `now.repo`, asked and held for
/// repository `id`.
fn refresh(state: &AppState, id: RepoId, now: &PrHead) -> Result<Vec<OpenPull>> {
    let github = state.github();
    if !now.on_remote || !github.signed_in().is_some_and(|s| s.can_list) {
        state.pulls().remove(&id);
        return Ok(Vec::new());
    }
    let (repo, head) = (&now.repo, &now.remote_branch);
    // The numbers held when the request starts: any other held when its answer comes was
    // held meanwhile (one just created), and the answer may predate it.
    let before: Vec<u32>;
    let ticket = TICKETS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    {
        let mut held = state.pulls();
        match held.get_mut(&id) {
            Some(p) if p.repo == *repo && p.head == *head => {
                if p.asking.is_some() {
                    return Ok(p.open.clone());
                }
                p.asking = Some(ticket);
                before = p.open.iter().map(|o| o.number).collect();
            }
            _ => {
                // Checked under the lock `forget` takes after the tab is gone, so nothing
                // is kept for a closed tab.
                state.repo(id)?;
                held.insert(
                    id,
                    Pulls {
                        repo: repo.clone(),
                        head: head.clone(),
                        open: Vec::new(),
                        asking: Some(ticket),
                    },
                );
                before = Vec::new();
            }
        }
    }
    let asking = Asking::new(state, id, ticket);
    let got = with_targets(&state.repo(id)?, &now.remote, |listed| {
        github.with_token(|e, t| pulls::list_open(e, t, repo, head, None, listed))
    })?;
    let latest = self::head(state, id);
    let mut held = state.pulls();
    asking.disarm();
    let Some(p) = held.get_mut(&id).filter(|p| p.asking == Some(ticket)) else {
        // Closed, or replaced (for other three, or for these three again with a newer
        // request out): this answer is dropped.
        return Ok(held.get(&id).map(|p| p.open.clone()).unwrap_or_default());
    };
    p.asking = None;
    let same = matches!(&latest, Ok(Ok(h)) if h.repo == *repo && h.remote_branch == *head);
    match got {
        Ok(mut open) if same => {
            // Held while it was asked: kept.
            for o in std::mem::take(&mut p.open) {
                if !before.contains(&o.number) && !open.iter().any(|a| a.number == o.number) {
                    open.push(o);
                }
            }
            open.sort_by_key(|o| o.number);
            p.open = open.clone();
            Ok(open)
        }
        // The branch, or the owner and repository, changed while it was asked.
        Ok(_) => Ok(Vec::new()),
        Err(PullProblem::SignedOut) => {
            held.remove(&id);
            Ok(Vec::new())
        }
        Err(problem) => Err(problem_error(problem, &now.branch, "")),
    }
}

/// The body of [`pr_open`]: a number the pull request panel's list holds for the
/// repository, remote and account as they are now; or a number held for the current
/// branch, or one created here in this session, either in the owner and repository behind
/// the active remote now; else one created here into the repository that one was forked
/// from (as the held list names it).
pub(super) fn open(state: &AppState, id: RepoId, number: u32) -> Result<()> {
    // One the panel's list holds for the repository, remote and account as they are now.
    if let Ok((key, ..)) = held(state, id, number) {
        return (state.opener())(&pulls::page_address(&key.repo, number));
    }
    let unknown = || refusal("This pull request is not one GitPerseus knows for this branch.");
    let now = head(state, id)?.map_err(|_| unknown())?;
    let held = state.pulls().get(&id).is_some_and(|p| {
        p.repo == now.repo
            && p.head == now.remote_branch
            && p.open.iter().any(|o| o.number == number)
    });
    let created = || {
        state.pr_kept().get(&id).is_some_and(|k| {
            k.created
                .iter()
                .any(|(r, n)| *r == now.repo && *n == number)
        })
    };
    if held || created() {
        return (state.opener())(&pulls::page_address(&now.repo, number));
    }
    let parent = held_parent(state, id, &now.repo).map(|p| GithubRepo {
        owner: p.owner,
        name: p.name,
    });
    let into_parent = parent.filter(|parent| {
        state
            .pr_kept()
            .get(&id)
            .is_some_and(|k| k.created.iter().any(|(r, n)| r == parent && *n == number))
    });
    match into_parent {
        Some(parent) => (state.opener())(&pulls::page_address(&parent, number)),
        None => Err(unknown()),
    }
}

/// The ticket of the next pull request refresh: see [`Pulls::asking`].
static TICKETS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Marks the refresh with `ticket` of repository `id` as ended when dropped, unless
/// disarmed: `asking` cannot stay set when the request path ends early or panics. A newer
/// request's ticket is left alone.
struct Asking<'a> {
    /// Where the held pull requests are.
    state: &'a AppState,
    /// The tab the refresh is for.
    id: RepoId,
    /// The refresh's ticket.
    ticket: u64,
    /// Whether dropping this still clears `asking`.
    armed: bool,
}

impl<'a> Asking<'a> {
    /// Armed for the refresh with `ticket` of tab `id`.
    fn new(state: &'a AppState, id: RepoId, ticket: u64) -> Self {
        Asking {
            state,
            id,
            ticket,
            armed: true,
        }
    }

    /// The answer was taken under the lock, which cleared `asking` there.
    fn disarm(mut self) {
        self.armed = false;
    }
}

impl Drop for Asking<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut held = self.state.pulls();
        if let Some(p) = held
            .get_mut(&self.id)
            .filter(|p| p.asking == Some(self.ticket))
        {
            p.asking = None;
        }
    }
}

/// What the person chose, checked by shape.
struct Chosen {
    /// The title, as sent.
    title: String,
    /// The description, as sent.
    body: String,
    /// Whether the pull request is a draft.
    draft: bool,
    /// The reviewers, without the account's own login.
    reviewers: Vec<String>,
    /// The assignees.
    assignees: Vec<String>,
    /// The labels.
    labels: Vec<String>,
}

/// Checks the person's choices before anything runs; the account's own login (`own`) is
/// left out of the reviewers, letter case ignored.
fn checked(input: &PrInput, own: Option<&str>) -> Result<Chosen> {
    if input.title.trim().is_empty() {
        return Err(refusal("The title is empty."));
    }
    if input.title.chars().count() > MAX_TITLE_CHARS {
        return Err(refusal("The title is longer than 256 characters."));
    }
    if input.body.chars().count() > MAX_BODY_CHARS {
        return Err(refusal("The description is longer than 65,536 characters."));
    }
    if input.reviewers.len() > MOST_REVIEWERS
        || input.assignees.len() > MOST_ASSIGNEES
        || input.labels.len() > MOST_LABELS
    {
        return Err(refusal(
            "Choose at most 15 reviewers, 10 assignees and 20 labels.",
        ));
    }
    let people_ok = input
        .reviewers
        .iter()
        .chain(&input.assignees)
        .all(|l| is_login(l));
    if !people_ok || !input.labels.iter().all(|l| pulls::is_label_name(l)) {
        return Err(refusal(
            "A chosen reviewer, assignee or label cannot be sent to GitHub.",
        ));
    }
    let reviewers = input
        .reviewers
        .iter()
        .filter(|r| own.is_none_or(|own| !own.eq_ignore_ascii_case(r)))
        .cloned()
        .collect();
    Ok(Chosen {
        title: input.title.clone(),
        body: input.body.clone(),
        draft: input.draft,
        reviewers,
        assignees: input.assignees.clone(),
        labels: input.labels.clone(),
    })
}

/// The body of `pr_create`, in this order: the checks, the fresh look
/// in the write turn, the push, then the requests outside the turn on a blocking thread.
/// `after_push` hears whether a push it made succeeded; `sending`, once the push has
/// ended well (or with none) and the look after it passed, just before the first request.
/// The log gets one entry once the fresh look (and, into a parent, the held parent) has
/// passed, however it ends.
pub(crate) async fn create(
    state: &AppState,
    id: RepoId,
    input: PrInput,
    op_id: &str,
    on_progress: impl Fn(Progress) + Send + 'static,
    after_push: impl FnOnce(bool),
    sending: impl FnOnce(),
) -> Result<PrOutcome> {
    let github = state.github();
    let signed = {
        let github = github.clone();
        tokio::task::spawn_blocking(move || github.signed_in())
            .await
            .map_err(|_| refusal("The command stopped unexpectedly."))?
    };
    let Some(signed) = signed else {
        return Err(problem_error(PullProblem::SignedOut, "", ""));
    };
    if !signed.can_list {
        return Err(problem_error(PullProblem::NotAllowed, "", ""));
    }
    let chosen = checked(&input, signed.login.as_deref())?;
    // The owner and repository the dialog was opened for, as the core read them then.
    let opened = state.pr_kept().get(&id).and_then(|k| k.dialog.clone());
    let op = state.op_begin(op_id)?;
    let writer = state.writer(id)?;

    // 1. The fresh look, in the write turn.
    let ctx = {
        let turn = writer.turn_cancellable(op.cancel_token()).await?;
        // A gix read: on a blocking thread, the turn held meanwhile.
        let repo = turn.repo().clone();
        tokio::task::spawn_blocking(move || pr_context(&repo))
            .await
            .map_err(|_| refusal("The command stopped unexpectedly."))??
    };
    let ctx = match ctx {
        Ok(ctx)
            if ctx.prepare.branch == input.branch
                && ctx.prepare.remote == input.remote
                && ctx.prepare.remote_branch == input.remote_branch
                && opened.as_ref() == Some(&ctx.repo)
                && (input.into_parent || ctx.prepare.targets.contains(&input.target)) =>
        {
            ctx
        }
        _ => return Err(refusal(CHANGED)),
    };
    // Into the parent: its owner, name and default branch as the held list has them; the
    // target must be that branch, byte for byte (the parent's branches are not listed here).
    let into = if input.into_parent {
        match held_parent(state, id, &ctx.repo) {
            Some(parent) if parent.base.as_deref() == Some(input.target.as_str()) => Some(Into {
                repo: GithubRepo {
                    owner: parent.owner,
                    name: parent.name,
                },
                head_owner: ctx.repo.owner.clone(),
            }),
            Some(_) => return Err(refusal(CHANGED)),
            None => return Err(refusal(NO_PARENT)),
        }
    } else {
        None
    };

    let started = Instant::now();
    let started_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64);
    let log = |exit_code: Option<i32>, output: &str| {
        state.log_action(
            id,
            &format!("Create pull request {} into {}", input.branch, input.target),
            started_ms,
            u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX),
            exit_code,
            output,
        );
    };

    // 2. The push: the existing push, of the branch the fresh look saw (named, so a
    // switch since cannot send another), to the remote branch it saw, with its own log
    // entry and step. A branch with no upstream configured gets that one as its upstream;
    // one configured (on a remote, local, or not valid) stays as it is.
    if input.push {
        let to = PushTo {
            remote: ctx.prepare.remote.clone(),
            name: ctx.prepare.remote_branch.clone(),
            set_upstream: !upstream_configured(&state.repo(id)?, &input.branch)?,
        };
        let mut pushed = writer
            .push(
                Some(op.id()),
                Some(&input.branch),
                Some(&to),
                None,
                on_progress,
                op.cancel_token(),
            )
            .await;
        after_push(pushed.is_ok());
        // As every push: a success clears the remote's access mark, a failure may find why
        // (`crate::access`); `pr_create` tells the interface of the marks.
        crate::access::settle_error(
            state,
            id,
            &writer,
            Some(op.id()),
            crate::access::Ran::Push,
            pushed.as_mut().err(),
            true,
            op.cancel_token(),
        )
        .await;
        if let Err(e) = pushed {
            log(None, &e.message);
            return Err(e);
        }
        // The push took its own turn, so the active remote, its owner and repository, the
        // branch, or the target may have moved meanwhile: looked at once more, and nothing
        // is asked of GitHub unless they are still what the fresh look found (the target
        // still listed, as the fresh look checked it).
        let still = matches!(
            context(state, id),
            Ok(Ok(now)) if now.repo == ctx.repo
                && now.prepare.remote == ctx.prepare.remote
                && now.prepare.branch == ctx.prepare.branch
                && now.prepare.remote_branch == ctx.prepare.remote_branch
                && (input.into_parent || now.prepare.targets.contains(&input.target))
        );
        if !still {
            log(None, CHANGED);
            return Err(refusal(CHANGED));
        }
    }

    // A Cancel that came once the push had ended, before the dialog heard the requests
    // begin, stops the create here: nothing has been asked of GitHub.
    if op.cancel_token().is_cancelled() {
        log(None, CANCELLED);
        return Err(CoreError::new(ErrorKind::Cancelled, CANCELLED));
    }

    // 3 to 5, outside the turn and off the async threads.
    sending();
    let repo = ctx.repo.clone();
    let head = ctx.prepare.remote_branch.clone();
    let target = input.target.clone();
    let targets = ctx.prepare.targets.clone();
    let sent_into = into.clone();
    let sent = tokio::task::spawn_blocking(move || {
        send(
            &github,
            &repo,
            &head,
            &target,
            &targets,
            &chosen,
            sent_into.as_ref(),
        )
    })
    .await
    .map_err(|_| refusal("The command stopped unexpectedly."));
    let sent = match sent {
        Ok(sent) => sent,
        Err(e) => {
            log(None, &e.message);
            return Err(e);
        }
    };
    match sent {
        Ok((outcome, pull)) => {
            let number = pull.number;
            match &into {
                Some(into) => created_in(state, id, &into.repo, number),
                None => hold(state, id, &ctx.repo, &ctx.prepare.remote_branch, pull),
            }
            log(Some(0), &format!("#{number}"));
            Ok(outcome)
        }
        Err(problem) => {
            let error = problem_error(problem, &input.branch, &input.target);
            log(None, &error.message);
            Err(error)
        }
    }
}

/// Where a pull request from a fork into its parent goes: the parent, and the head given
/// as `OWNER:BRANCH`, the owner being the fork's.
#[derive(Clone)]
struct Into {
    /// The parent, as the held list names it.
    repo: GithubRepo,
    /// The fork's owner, which the head is given under.
    head_owner: String,
}

/// Creates the pull request and makes its follow-ups (steps 3 to 5 of `create`); blocks on
/// the network. A create whose answer cannot be read is looked for once, with the
/// target: exactly one found is the outcome, and no follow-up is made. With `into`, every
/// request goes to the parent, and the head is `OWNER:BRANCH`.
fn send(
    github: &GithubAccount,
    repo: &GithubRepo,
    head: &str,
    target: &str,
    targets: &[String],
    chosen: &Chosen,
    into: Option<&Into>,
) -> std::result::Result<(PrOutcome, OpenPull), PullProblem> {
    let (repo, head_owner) = match into {
        Some(into) => (&into.repo, into.head_owner.as_str()),
        None => (repo, repo.owner.as_str()),
    };
    let sent_head = match into {
        Some(_) => format!("{head_owner}:{head}"),
        None => head.to_string(),
    };
    // A `401` met where the outcome keeps its own words (the recheck, a follow-up) is
    // noted, so the sign-in is dropped all the same.
    github.with_token_noting(|e, t, refused| {
        let mut note = |r: std::result::Result<(), PullProblem>| match r {
            Ok(()) => true,
            Err(p) => {
                *refused |= p == PullProblem::SignedOut;
                false
            }
        };
        let new = NewPull {
            title: &chosen.title,
            body: &chosen.body,
            head: &sent_head,
            base: target,
            draft: chosen.draft,
        };
        let number = match pulls::create(e, t, repo, &new)? {
            Created::Number(number) => number,
            Created::Unreadable => {
                let found =
                    pulls::list_open_from(e, t, repo, head_owner, head, Some(target), &|b| {
                        targets.iter().any(|t| t == b) || (into.is_some() && b == target)
                    });
                return match found.as_deref() {
                    Ok([one]) => Ok((PrOutcome::OpenUnread { number: one.number }, one.clone())),
                    Ok(_) => Err(PullProblem::Unreachable),
                    Err(p) => {
                        note(Err(*p));
                        Err(PullProblem::Unreachable)
                    }
                };
            }
        };
        let labelled = (chosen.assignees.is_empty() && chosen.labels.is_empty())
            || note(pulls::set_assignees_labels(
                e,
                t,
                repo,
                number,
                &chosen.assignees,
                &chosen.labels,
            ));
        let reviewed = chosen.reviewers.is_empty()
            || note(pulls::request_reviewers(
                e,
                t,
                repo,
                number,
                &chosen.reviewers,
            ));
        let follow_up = match (labelled, reviewed) {
            (true, true) => FollowUp::Done,
            (false, true) => FollowUp::AssigneesLabels,
            (true, false) => FollowUp::Reviewers,
            (false, false) => FollowUp::Both,
        };
        let pull = OpenPull {
            number,
            draft: chosen.draft,
            base: Some(target.to_string()),
        };
        Ok((PrOutcome::Created { number, follow_up }, pull))
    })
}

/// Keeps pull request `number`, just created or found in `repo` (a fork's parent), as
/// created there for repository `id`, so its notice can open it. Nothing is kept once its
/// tab is closed.
fn created_in(state: &AppState, id: RepoId, repo: &GithubRepo, number: u32) {
    let mut kept = state.pr_kept();
    // Under the lock `forget` takes after the tab is gone.
    if state.repo(id).is_err() {
        return;
    }
    let created = &mut kept.entry(id).or_default().created;
    if !created.iter().any(|(r, n)| r == repo && *n == number) {
        created.push((repo.clone(), number));
    }
}

/// Holds `pull`, just created or found, for repository `id`: kept as created there in
/// `repo` (so its notice can open it whatever the branch), and held for the chips when
/// `repo` and `head` are still its owner and repository and its branch. Nothing is kept
/// once its tab is closed.
fn hold(state: &AppState, id: RepoId, repo: &GithubRepo, head: &str, pull: OpenPull) {
    created_in(state, id, repo, pull.number);
    let Ok(Ok(now)) = self::head(state, id) else {
        return;
    };
    if now.repo != *repo || now.remote_branch != head {
        return;
    }
    let mut held = state.pulls();
    // Under the lock `forget` takes after the tab is gone.
    if state.repo(id).is_err() {
        return;
    }
    let p = held.entry(id).or_insert_with(|| Pulls {
        repo: repo.clone(),
        head: head.to_string(),
        open: Vec::new(),
        asking: None,
    });
    if p.repo != *repo || p.head != head {
        *p = Pulls {
            repo: repo.clone(),
            head: head.to_string(),
            open: Vec::new(),
            asking: None,
        };
    }
    if !p.open.iter().any(|o| o.number == pull.number) {
        p.open.push(pull);
        p.open.sort_by_key(|o| o.number);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use perseus_core::github::test_server::{Reply, Seen, TestServer};
    use perseus_core::github::{Endpoints, MemoryStore, SecretStore};
    use perseus_core::oplog::OpLogEntry;
    use perseus_core::read::pull_request::Standing;
    use serde_json::{Value, json};
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::{Arc, Mutex};

    const TOKEN: &str = "gho_KNOWNtokenFORtests0123456789abcdef";
    const OP: &str = "4f1c2b3a-5d6e-4f70-8a9b-0c1d2e3f4a5b";

    /// How the account is signed in.
    #[derive(Clone, Copy)]
    enum Account {
        None,
        NotSetUp,
        CannotList,
        Signed,
    }

    /// A working repository whose remote `origin` reads as `https://github.com/o/r.git`
    /// and pushes to a local bare repository (`remote.origin.pushurl`), never the
    /// network. Git runs with a configuration and a home of its own.
    struct Repos {
        tmp: tempfile::TempDir,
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
                &[
                    ("GIT_AUTHOR_NAME", "T"),
                    ("GIT_AUTHOR_EMAIL", "t@example.com"),
                    ("GIT_COMMITTER_NAME", "T"),
                    ("GIT_COMMITTER_EMAIL", "t@example.com"),
                ],
            );
            let (work, bare) = (base.join("work"), base.join("remote.git"));
            let r = Repos {
                tmp,
                env,
                work,
                bare,
            };
            r.git(&base, &["init", "-q", "--bare", "-b", "main", "remote.git"]);
            r.git(&base, &["init", "-q", "-b", "main", "work"]);
            r.commit("first");
            r.at(&["branch", "develop"]);
            r.at(&["checkout", "-q", "-b", "feature"]);
            r.commit("Fix the radius");
            r.at(&["remote", "add", "origin", "https://github.com/o/r.git"]);
            let bare = r.bare.to_string_lossy().into_owned();
            r.at(&["config", "remote.origin.pushurl", &bare]);
            r.at(&["push", "-q", &bare, "main", "develop", "feature"]);
            r.at(&["fetch", "-q", &bare, "+refs/heads/*:refs/remotes/origin/*"]);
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

        fn commit(&self, message: &str) {
            self.at(&["commit", "-q", "--allow-empty", "-m", message]);
        }

        /// Where the bare repository's `branch` is.
        fn pushed(&self, branch: &str) -> String {
            self.git(&self.bare, &["rev-parse", branch])
        }
    }

    /// An app state with writes started (every log entry heard), `account` signed in with
    /// requests going to `base`, and the working repository open.
    struct App {
        state: AppState,
        id: RepoId,
        heard: Arc<Mutex<Vec<OpLogEntry>>>,
        store: Arc<MemoryStore>,
        /// How many times the account read its store.
        loads: Arc<AtomicU32>,
        /// How many times a create said its requests begin.
        told: Arc<Mutex<u32>>,
    }

    /// A store the test can look into after the account owns its copy, counting its
    /// reads (each would be a Keychain read in the app).
    struct Shared(Arc<MemoryStore>, Arc<AtomicU32>);
    impl SecretStore for Shared {
        fn load(&self) -> Result<Option<String>> {
            self.1.fetch_add(1, Ordering::SeqCst);
            self.0.load()
        }
        fn save(&self, v: &str) -> Result<()> {
            self.0.save(v)
        }
        fn delete(&self) -> Result<()> {
            self.0.delete()
        }
    }

    fn app(repos: &Repos, account: Account, base: &str) -> App {
        let state = AppState::without_settings(perseus_core::platform::locate_git());
        let heard = Arc::new(Mutex::new(Vec::new()));
        let h = heard.clone();
        state.start_writes(
            perseus_core::write::EnvSource::fixed(repos.env.clone()),
            move |e| h.lock().unwrap().push(e.clone()),
        );
        let store = Arc::new(MemoryStore::default());
        let value = match account {
            Account::None | Account::NotSetUp => None,
            Account::CannotList => Some(format!("perseus-github-v2\nocto-me\n-\n{TOKEN}")),
            Account::Signed => Some(format!("perseus-github-v2\nocto-me\nrepo\n{TOKEN}")),
        };
        if let Some(value) = value {
            store.save(&value).unwrap();
        }
        let client = match account {
            Account::NotSetUp => "",
            _ => "client",
        };
        let loads = Arc::new(AtomicU32::new(0));
        state.use_github_store(
            Endpoints::local(base),
            client,
            Box::new(Shared(store.clone(), loads.clone())),
        );
        let id = state.open(&repos.work).unwrap().id;
        App {
            state,
            id,
            heard,
            store,
            loads,
            told: Arc::new(Mutex::new(0)),
        }
    }

    fn input(push: bool) -> PrInput {
        PrInput {
            branch: "feature".into(),
            remote: "origin".into(),
            remote_branch: "feature".into(),
            target: "main".into(),
            title: "Fix the radius".into(),
            body: "Why".into(),
            draft: false,
            reviewers: vec![],
            assignees: vec![],
            labels: vec![],
            push,
            into_parent: false,
        }
    }

    fn rt() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    }

    /// [`create`] of `input` in `a`, the dialog opened first (`pr_entry`), with what the
    /// push reported.
    fn create_in(a: &App, input: PrInput) -> (Result<PrOutcome>, Vec<Progress>, Option<bool>) {
        opened(a);
        let progress = Arc::new(Mutex::new(Vec::new()));
        let p = progress.clone();
        let mut pushed = None;
        let result = rt().block_on(create(
            &a.state,
            a.id,
            input,
            OP,
            move |x| p.lock().unwrap().push(x),
            |ok| pushed = Some(ok),
            || *a.told.lock().unwrap() += 1,
        ));
        let progress = progress.lock().unwrap().clone();
        (result, progress, pushed)
    }

    /// The dialog is opened in `a`: the entry is asked what it offers (the dialog, when
    /// the account and the repository allow it).
    fn opened(a: &App) {
        let _ = entry(&a.state, a.id);
    }

    /// [`refreshed`]'s pull requests.
    fn refresh(state: &AppState, id: RepoId) -> Result<Vec<OpenPull>> {
        refreshed(state, id).map(|r| r.open)
    }

    fn pr_entries(a: &App) -> Vec<OpLogEntry> {
        a.state
            .oplog_list()
            .into_iter()
            .filter(|e| e.command.starts_with("Create pull request"))
            .collect()
    }

    fn json_reply(status: u16, value: Value) -> Reply {
        Reply::json(status, &value.to_string())
    }

    fn pull(number: u32, base: &str) -> Value {
        pull_from(number, "feature", base)
    }

    fn pull_from(number: u32, head: &str, base: &str) -> Value {
        json!({ "number": number, "draft": false, "title": "t", "head": { "ref": head }, "base": { "ref": base } })
    }

    fn body(seen: &Seen) -> Value {
        serde_json::from_str(&seen.body).unwrap()
    }

    fn requests(server: &TestServer) -> Vec<(String, String)> {
        server
            .seen()
            .into_iter()
            .map(|s| (s.method, s.path))
            .collect()
    }

    #[test]
    fn the_entry_says_sign_in_connect_again_disabled_or_ready() {
        let server = TestServer::start(vec![]);
        let repos = Repos::new();
        for account in [Account::None, Account::NotSetUp] {
            let a = app(&repos, account, &server.base);
            assert!(matches!(entry(&a.state, a.id).unwrap(), PrEntry::SignIn));
        }
        let a = app(&repos, Account::CannotList, &server.base);
        assert!(matches!(
            entry(&a.state, a.id).unwrap(),
            PrEntry::ConnectAgain
        ));
        let a = app(&repos, Account::Signed, &server.base);
        let PrEntry::Ready(prepare) = entry(&a.state, a.id).unwrap() else {
            panic!("not ready");
        };
        assert_eq!(
            (prepare.branch.as_str(), prepare.remote.as_str()),
            ("feature", "origin")
        );
        assert_eq!(prepare.standing, Standing::Same);
        assert_eq!(prepare.targets, ["develop", "main"]);

        repos.at(&["checkout", "-q", "--detach"]);
        assert!(matches!(
            entry(&a.state, a.id).unwrap(),
            PrEntry::Disabled(NoPull::NoBranch)
        ));
        repos.at(&["checkout", "-q", "feature"]);
        repos.at(&["remote", "set-url", "origin", "https://example.com/o/r.git"]);
        assert!(matches!(
            entry(&a.state, a.id).unwrap(),
            PrEntry::Disabled(NoPull::NotGithub)
        ));
        // The interface's sentence, word for word.
        let Err(refused) = ready(&a.state, a.id) else {
            panic!("ready");
        };
        assert_eq!(
            refused.message,
            "This branch's remote is not a GitHub repository."
        );
        // A branch that is a link to another: a branch is checked out, but cannot be pushed
        // as it is.
        repos.at(&["remote", "set-url", "origin", "https://github.com/o/r.git"]);
        repos.at(&["symbolic-ref", "refs/heads/link", "refs/heads/feature"]);
        repos.at(&["symbolic-ref", "HEAD", "refs/heads/link"]);
        assert!(matches!(
            entry(&a.state, a.id).unwrap(),
            PrEntry::Disabled(NoPull::BranchRefused)
        ));
        let Err(refused) = ready(&a.state, a.id) else {
            panic!("ready");
        };
        assert_eq!(
            refused.message,
            "This branch cannot be pushed as it is: it links to another branch, or its name \
             starts with \"-\"."
        );
        assert!(server.seen().is_empty());
    }

    #[test]
    fn create_runs_push_create_assignees_labels_reviewers_in_order() {
        let server = TestServer::start(vec![
            json_reply(201, json!({ "number": 12 })),
            json_reply(200, json!({})),
            json_reply(201, json!({})),
        ]);
        let repos = Repos::new();
        repos.commit("One more");
        let a = app(&repos, Account::Signed, &server.base);
        let input = PrInput {
            draft: true,
            reviewers: vec!["hubot".into(), "Octo-Me".into()],
            assignees: vec!["octo-me".into()],
            labels: vec!["bug".into(), "dev \u{1F469}\u{200D}\u{1F4BB}".into()],
            ..input(true)
        };
        let (result, _, pushed) = create_in(&a, input);
        assert_eq!(
            result.unwrap(),
            PrOutcome::Created {
                number: 12,
                follow_up: FollowUp::Done
            }
        );
        // Pushed first, as the push does: its own entry, before the action's.
        assert_eq!(pushed, Some(true));
        assert_eq!(repos.pushed("feature"), repos.at(&["rev-parse", "feature"]));
        let log = a.state.oplog_list();
        let push = log.iter().position(|e| e.command.contains("push")).unwrap();
        let action = log
            .iter()
            .position(|e| e.command == "Create pull request feature into main")
            .unwrap();
        assert!(push < action);
        assert!(log[push].step.is_some());

        let seen = server.seen();
        assert_eq!(
            requests(&server),
            [
                ("POST".to_string(), "/repos/o/r/pulls".to_string()),
                ("PATCH".to_string(), "/repos/o/r/issues/12".to_string()),
                (
                    "POST".to_string(),
                    "/repos/o/r/pulls/12/requested_reviewers".to_string()
                ),
            ]
        );
        assert_eq!(
            body(&seen[0]),
            json!({ "title": "Fix the radius", "body": "Why", "head": "feature", "base": "main", "draft": true })
        );
        assert_eq!(
            body(&seen[1]),
            json!({ "assignees": ["octo-me"], "labels": ["bug", "dev \u{1F469}\u{200D}\u{1F4BB}"] })
        );
        // The account's own login is left out of the reviewers, letter case ignored.
        assert_eq!(body(&seen[2]), json!({ "reviewers": ["hubot"] }));
        for s in &seen {
            assert_eq!(
                s.header("authorization"),
                Some(format!("Bearer {TOKEN}").as_str())
            );
        }
        // The new pull request is held for the branch, so its page can be opened.
        let held = a.state.pulls();
        let p = held.get(&a.id).unwrap();
        assert_eq!(p.head, "feature");
        assert_eq!(
            p.open,
            [OpenPull {
                number: 12,
                draft: true,
                base: Some("main".into())
            }]
        );
        assert_eq!(a.state.running_ops(), 0);
    }

    #[test]
    fn a_changed_branch_remote_or_target_does_nothing() {
        let server = TestServer::start(vec![]);
        let repos = Repos::new();
        repos.commit("One more");
        let before = repos.pushed("feature");
        let a = app(&repos, Account::Signed, &server.base);
        for changed in [
            PrInput {
                branch: "main".into(),
                ..input(true)
            },
            PrInput {
                remote: "upstream".into(),
                ..input(true)
            },
            PrInput {
                target: "gone".into(),
                ..input(true)
            },
            // The branch's own branch on the remote is not a target.
            PrInput {
                target: "feature".into(),
                ..input(true)
            },
            // The branch the push goes to is not the one the dialog named.
            PrInput {
                remote_branch: "trunk".into(),
                ..input(true)
            },
        ] {
            let (result, _, pushed) = create_in(&a, changed);
            assert_eq!(result.unwrap_err().message, CHANGED);
            assert_eq!(pushed, None);
        }
        assert!(server.seen().is_empty());
        assert_eq!(repos.pushed("feature"), before);
        assert!(pr_entries(&a).is_empty());
        assert_eq!(a.state.running_ops(), 0);
    }

    #[test]
    fn a_remote_changed_during_the_push_ends_before_any_request() {
        let server = TestServer::start(vec![json_reply(201, json!({ "number": 1 }))]);
        let repos = Repos::new();
        repos.commit("One more");
        // While the push runs, the active remote's address moves to another repository
        // (the push itself still goes to the local bare one, through `pushurl`).
        let hook = repos.work.join(".git/hooks/pre-push");
        std::fs::write(
            &hook,
            "#!/bin/sh\ngit remote set-url origin https://github.com/o/other.git\n",
        )
        .unwrap();
        // Git for Windows runs a hook through its own `sh`, with no executable bit.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let a = app(&repos, Account::Signed, &server.base);
        let (result, _, pushed) = create_in(&a, input(true));
        assert_eq!(pushed, Some(true));
        assert_eq!(result.unwrap_err().message, CHANGED);
        assert!(server.seen().is_empty());
        let entries = pr_entries(&a);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].output, CHANGED);
        assert_eq!(entries[0].exit_code, None);
        assert_eq!(a.state.running_ops(), 0);
        // No request was begun, so none was told.
        assert_eq!(*a.told.lock().unwrap(), 0);
    }

    /// A target gone from the remote's branches while the push ran: nothing is asked of
    /// GitHub, whose own refusal would otherwise be shown.
    #[test]
    fn a_target_gone_during_the_push_ends_before_any_request() {
        let server = TestServer::start(vec![json_reply(201, json!({ "number": 1 }))]);
        let repos = Repos::new();
        repos.commit("One more");
        let hook = repos.work.join(".git/hooks/pre-push");
        std::fs::write(
            &hook,
            "#!/bin/sh\ngit update-ref -d refs/remotes/origin/main\n",
        )
        .unwrap();
        // Git for Windows runs a hook through its own `sh`, with no executable bit.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let a = app(&repos, Account::Signed, &server.base);
        let (result, _, pushed) = create_in(&a, input(true));
        assert_eq!(pushed, Some(true));
        assert_eq!(result.unwrap_err().message, CHANGED);
        assert!(server.seen().is_empty());
        assert_eq!(a.state.running_ops(), 0);
    }

    /// The push sets the upstream only for a branch with none configured: a local upstream
    /// (`.`), or one configured that does not validate, stays as it is.
    #[test]
    fn the_push_sets_the_upstream_only_when_none_is_configured() {
        for (remote, merge) in [
            (Some("."), Some("refs/heads/develop")),
            (Some("gone"), Some("refs/heads/feature")),
            (None, None),
        ] {
            let server = TestServer::start(vec![json_reply(201, json!({ "number": 1 }))]);
            let repos = Repos::new();
            repos.commit("One more");
            if let (Some(remote), Some(merge)) = (remote, merge) {
                repos.at(&["config", "branch.feature.remote", remote]);
                repos.at(&["config", "branch.feature.merge", merge]);
            }
            let local = repos.at(&["rev-parse", "feature"]);
            let a = app(&repos, Account::Signed, &server.base);
            let (result, _, pushed) = create_in(&a, input(true));
            assert!(result.is_ok(), "{remote:?}: {result:?}");
            assert_eq!(pushed, Some(true), "{remote:?}");
            assert_eq!(repos.pushed("feature"), local, "{remote:?}");
            let settings = (
                repos.at(&["config", "branch.feature.remote"]),
                repos.at(&["config", "branch.feature.merge"]),
            );
            let expected = match (remote, merge) {
                (Some(r), Some(m)) => (r.to_string(), m.to_string()),
                _ => ("origin".to_string(), "refs/heads/feature".to_string()),
            };
            assert_eq!(settings, expected, "{remote:?}");
        }
    }

    #[test]
    fn a_failed_push_ends_before_any_request() {
        let server = TestServer::start(vec![json_reply(201, json!({ "number": 1 }))]);
        let repos = Repos::new();
        repos.commit("One more");
        let missing = repos.tmp.path().join("missing.git");
        repos.at(&["config", "remote.origin.pushurl", missing.to_str().unwrap()]);
        let a = app(&repos, Account::Signed, &server.base);
        let (result, _, pushed) = create_in(&a, input(true));
        let err = result.unwrap_err();
        assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
        assert_eq!(pushed, Some(false));
        assert!(server.seen().is_empty());
        // The action's entry says how it ended: the push's own error.
        let entries = pr_entries(&a);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].output, err.message);
        assert_eq!(entries[0].exit_code, None);
        assert_eq!(*a.told.lock().unwrap(), 0);
    }

    #[test]
    fn the_requests_are_told_once_the_push_has_ended_and_before_the_first() {
        let server = TestServer::start(vec![
            json_reply(201, json!({ "number": 1 })),
            json_reply(201, json!({ "number": 2 })),
        ]);
        let repos = Repos::new();
        repos.commit("One more");
        let local = repos.at(&["rev-parse", "feature"]);
        let a = app(&repos, Account::Signed, &server.base);
        opened(&a);
        // Where the remote's branch is, and how many requests were made, when told.
        let told = Mutex::new(Vec::new());
        let mut pushed = None;
        let result = rt().block_on(create(
            &a.state,
            a.id,
            input(true),
            OP,
            |_| {},
            |ok| pushed = Some(ok),
            || {
                told.lock()
                    .unwrap()
                    .push((repos.pushed("feature"), server.seen().len()))
            },
        ));
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(pushed, Some(true));
        assert_eq!(*told.lock().unwrap(), [(local.clone(), 0)]);
        assert_eq!(server.seen().len(), 1);

        // Without a push, told before the first request all the same.
        let told = Mutex::new(Vec::new());
        let result = rt().block_on(create(
            &a.state,
            a.id,
            input(false),
            OP,
            |_| {},
            |_| panic!("no push"),
            || told.lock().unwrap().push(server.seen().len()),
        ));
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(*told.lock().unwrap(), [1]);
        assert_eq!(server.seen().len(), 2);
    }

    #[test]
    fn the_event_that_the_requests_begin_carries_the_repository_and_the_operation_only() {
        let event = PrCreateSending {
            id: RepoId(7),
            op_id: OP.into(),
        };
        assert_eq!(
            serde_json::to_value(&event).unwrap(),
            json!({ "id": 7, "op_id": OP })
        );
    }

    #[test]
    fn each_partial_failure_is_reported_and_nothing_is_retried() {
        let repos = Repos::new();
        let chosen = PrInput {
            reviewers: vec!["hubot".into()],
            assignees: vec!["octocat".into()],
            labels: vec!["bug".into()],
            ..input(false)
        };
        for (patch, post, expected) in [
            (500, 201, FollowUp::AssigneesLabels),
            (200, 422, FollowUp::Reviewers),
            (403, 404, FollowUp::Both),
        ] {
            let server = TestServer::start(vec![
                json_reply(201, json!({ "number": 7 })),
                json_reply(patch, json!({})),
                json_reply(post, json!({})),
            ]);
            let a = app(&repos, Account::Signed, &server.base);
            let (result, _, _) = create_in(
                &a,
                PrInput {
                    reviewers: chosen.reviewers.clone(),
                    assignees: chosen.assignees.clone(),
                    labels: chosen.labels.clone(),
                    ..input(false)
                },
            );
            assert_eq!(
                result.unwrap(),
                PrOutcome::Created {
                    number: 7,
                    follow_up: expected
                }
            );
            assert_eq!(server.seen().len(), 3, "{expected:?}");
            assert_eq!(pr_entries(&a)[0].output, "#7");
        }
        // Only what was chosen is asked for.
        let server = TestServer::start(vec![
            json_reply(201, json!({ "number": 8 })),
            json_reply(201, json!({})),
        ]);
        let a = app(&repos, Account::Signed, &server.base);
        let only_reviewers = PrInput {
            reviewers: vec!["hubot".into()],
            ..input(false)
        };
        assert!(create_in(&a, only_reviewers).0.is_ok());
        assert_eq!(
            requests(&server)[1].1,
            "/repos/o/r/pulls/8/requested_reviewers"
        );
        assert_eq!(server.seen().len(), 2);
    }

    #[test]
    fn an_unreadable_create_looks_once_and_skips_the_follow_ups() {
        let repos = Repos::new();
        let chosen = || PrInput {
            reviewers: vec!["hubot".into()],
            labels: vec!["bug".into()],
            ..input(false)
        };
        let found = TestServer::start(vec![
            json_reply(201, json!({ "title": "no number" })),
            json_reply(200, json!([pull(9, "main")])),
        ]);
        let a = app(&repos, Account::Signed, &found.base);
        assert_eq!(
            create_in(&a, chosen()).0.unwrap(),
            PrOutcome::OpenUnread { number: 9 }
        );
        assert_eq!(
            requests(&found),
            [
                ("POST".to_string(), "/repos/o/r/pulls".to_string()),
                (
                    "GET".to_string(),
                    "/repos/o/r/pulls?state=open&head=o%3Afeature&per_page=100&base=main"
                        .to_string()
                ),
            ]
        );
        assert_eq!(pr_entries(&a)[0].output, "#9");
        assert!(a.state.pulls()[&a.id].open.iter().any(|p| p.number == 9));

        for listed in [
            json_reply(200, json!([])),
            json_reply(200, json!([pull(9, "main"), pull(10, "main")])),
            json_reply(500, json!({})),
        ] {
            let server = TestServer::start(vec![Reply::cut(), listed]);
            let a = app(&repos, Account::Signed, &server.base);
            let err = create_in(&a, chosen()).0.unwrap_err();
            assert_eq!(err.message, "Could not reach GitHub. Try again.");
            assert_eq!(server.seen().len(), 2);
            assert_eq!(pr_entries(&a)[0].output, err.message);
        }
    }

    #[test]
    fn the_log_entry_names_the_branches_and_the_number_only() {
        let server = TestServer::start(vec![
            json_reply(201, json!({ "number": 12, "title": "GITHUBS_OWN_TEXT" })),
            json_reply(200, json!({})),
            json_reply(201, json!({})),
        ]);
        let repos = Repos::new();
        repos.commit("One more");
        let a = app(&repos, Account::Signed, &server.base);
        let secrets = [
            "SECRET_TITLE",
            "SECRET_BODY",
            "SECRET-LABEL",
            "secret-login",
            "GITHUBS_OWN_TEXT",
            TOKEN,
        ];
        let secret_input = PrInput {
            title: "SECRET_TITLE".into(),
            body: "SECRET_BODY".into(),
            reviewers: vec!["secret-login".into()],
            assignees: vec!["secret-login".into()],
            labels: vec!["SECRET-LABEL".into()],
            ..input(true)
        };
        let (result, progress, _) = create_in(&a, secret_input);
        let outcome = result.unwrap();
        let entries = pr_entries(&a);
        assert_eq!(entries.len(), 1);
        let e = &entries[0];
        assert_eq!(e.command, "Create pull request feature into main");
        assert_eq!(e.output, "#12");
        assert_eq!((e.step, e.repo, e.exit_code), (None, Some(a.id.0), Some(0)));
        // Every entry heard (each becomes an event), every progress event, the outcome.
        let mut texts: Vec<String> = a
            .heard
            .lock()
            .unwrap()
            .iter()
            .map(|e| serde_json::to_string(e).unwrap())
            .collect();
        texts.extend(progress.iter().map(|p| serde_json::to_string(p).unwrap()));
        texts.push(serde_json::to_string(&outcome).unwrap());
        assert!(texts.len() > 2);
        for text in &texts {
            for secret in secrets {
                assert!(!text.contains(secret), "{secret} in {text}");
            }
        }
        // And when GitHub refuses, the error and its entry say only the sentence.
        let server = TestServer::start(vec![json_reply(
            422,
            json!({ "message": "GITHUBS_OWN_TEXT", "errors": [{ "message": "No commits between" }] }),
        )]);
        let a = app(&repos, Account::Signed, &server.base);
        let err = create_in(
            &a,
            PrInput {
                title: "SECRET_TITLE".into(),
                ..input(false)
            },
        )
        .0
        .unwrap_err();
        assert_eq!(err.message, "feature has no commits that main lacks.");
        assert_eq!(pr_entries(&a)[0].output, err.message);
        let text = format!("{err:?} {:?}", a.state.oplog_list());
        for secret in secrets {
            assert!(!text.contains(secret), "{secret} in {text}");
        }
    }

    #[test]
    fn a_reviewer_assignee_or_label_of_another_shape_is_refused_before_any_request() {
        let server = TestServer::start(vec![]);
        let repos = Repos::new();
        repos.commit("One more");
        let before = repos.pushed("feature");
        let a = app(&repos, Account::Signed, &server.base);
        let many = |n: usize, f: fn(usize) -> String| (0..n).map(f).collect::<Vec<_>>();
        let cases = [
            PrInput {
                reviewers: vec!["bad login".into()],
                ..input(true)
            },
            PrInput {
                assignees: vec!["-x".into()],
                ..input(true)
            },
            PrInput {
                reviewers: vec!["a.b".into()],
                ..input(true)
            },
            PrInput {
                labels: vec!["a\nb".into()],
                ..input(true)
            },
            PrInput {
                labels: vec!["txt\u{202E}fdp".into()],
                ..input(true)
            },
            PrInput {
                labels: vec![String::new()],
                ..input(true)
            },
            PrInput {
                labels: vec!["x".repeat(51)],
                ..input(true)
            },
            PrInput {
                reviewers: many(16, |i| format!("r{i}")),
                ..input(true)
            },
            PrInput {
                assignees: many(11, |i| format!("a{i}")),
                ..input(true)
            },
            PrInput {
                labels: many(21, |i| format!("l{i}")),
                ..input(true)
            },
            PrInput {
                title: " \t ".into(),
                ..input(true)
            },
            PrInput {
                title: "é".repeat(257),
                ..input(true)
            },
            PrInput {
                body: "é".repeat(65_537),
                ..input(true)
            },
        ];
        for case in cases {
            let (result, _, pushed) = create_in(&a, case);
            assert_eq!(result.unwrap_err().kind, ErrorKind::Internal);
            assert_eq!(pushed, None);
        }
        assert!(server.seen().is_empty());
        assert_eq!(repos.pushed("feature"), before);
        assert!(pr_entries(&a).is_empty());
        // The limits themselves pass.
        let server = TestServer::start(vec![json_reply(201, json!({ "number": 3 }))]);
        let a = app(&repos, Account::Signed, &server.base);
        let at_limits = PrInput {
            title: "é".repeat(256),
            body: "é".repeat(65_536),
            ..input(false)
        };
        assert!(create_in(&a, at_limits).0.is_ok());
    }

    #[test]
    fn refresh_is_empty_and_silent_when_signed_out_not_github_detached_or_not_on_the_remote() {
        let server = TestServer::start(vec![]);
        let repos = Repos::new();
        for account in [Account::None, Account::NotSetUp] {
            let a = app(&repos, account, &server.base);
            assert_eq!(refresh(&a.state, a.id).unwrap(), []);
        }
        let a = app(&repos, Account::Signed, &server.base);
        repos.at(&["checkout", "-q", "--detach"]);
        assert_eq!(refresh(&a.state, a.id).unwrap(), []);
        repos.at(&["checkout", "-q", "-b", "fresh"]);
        assert_eq!(refresh(&a.state, a.id).unwrap(), []);
        repos.at(&["checkout", "-q", "feature"]);
        repos.at(&["remote", "set-url", "origin", "git@gitlab.com:o/r.git"]);
        assert_eq!(refresh(&a.state, a.id).unwrap(), []);
        assert!(server.seen().is_empty());
        assert!(a.state.pulls().is_empty());
    }

    #[test]
    fn refresh_with_an_account_that_lacks_repo_asks_nothing() {
        let server = TestServer::start(vec![]);
        let repos = Repos::new();
        let a = app(&repos, Account::CannotList, &server.base);
        assert_eq!(refresh(&a.state, a.id).unwrap(), []);
        assert!(server.seen().is_empty());
        assert!(a.state.github().status().connected);
    }

    #[test]
    fn the_refresh_says_how_the_account_stands() {
        let server = TestServer::start(vec![json_reply(200, json!([pull(4, "main")]))]);
        let repos = Repos::new();
        for account in [Account::None, Account::NotSetUp] {
            let a = app(&repos, account, &server.base);
            let got = refreshed(&a.state, a.id).unwrap();
            assert_eq!((got.account, got.open.len()), (Some(PrAccount::SignIn), 0));
        }
        let a = app(&repos, Account::CannotList, &server.base);
        let got = refreshed(&a.state, a.id).unwrap();
        assert_eq!(
            (got.account, got.open.len()),
            (Some(PrAccount::ConnectAgain), 0)
        );
        // Neither asked GitHub.
        assert!(server.seen().is_empty());
        // Where there is no pull request to look for (HEAD detached), the account is not
        // read: not known.
        repos.at(&["checkout", "-q", "--detach"]);
        assert_eq!(refreshed(&a.state, a.id).unwrap().account, None);
        repos.at(&["checkout", "-q", "feature"]);
        let a = app(&repos, Account::Signed, &server.base);
        let got = refreshed(&a.state, a.id).unwrap();
        assert_eq!((got.account, got.open.len()), (Some(PrAccount::Ready), 1));
        // Three plain values, nothing of the account's.
        assert_eq!(
            serde_json::to_value(&got).unwrap()["account"],
            json!("Ready")
        );
    }

    #[test]
    fn a_refresh_met_by_a_401_says_sign_in() {
        let bad = json_reply(401, json!({ "message": "Bad credentials" }));
        let server = TestServer::start(vec![bad]);
        let repos = Repos::new();
        let a = app(&repos, Account::Signed, &server.base);
        let got = refreshed(&a.state, a.id).unwrap();
        assert_eq!((got.account, got.open.len()), (Some(PrAccount::SignIn), 0));
    }

    #[test]
    fn a_401_drops_the_sign_in() {
        let bad = || json_reply(401, json!({ "message": "Bad credentials" }));
        let repos = Repos::new();
        let server = TestServer::start(vec![json_reply(200, json!([pull(4, "main")])), bad()]);
        let a = app(&repos, Account::Signed, &server.base);
        assert_eq!(refresh(&a.state, a.id).unwrap().len(), 1);
        // Silent, and what was held goes.
        assert_eq!(refresh(&a.state, a.id).unwrap(), []);
        assert!(a.state.pulls().is_empty());
        let status = a.state.github().status();
        assert!(!status.connected);
        assert!(status.notice.is_some());
        assert_eq!(a.store.load().unwrap(), None);

        let server = TestServer::start(vec![bad()]);
        let a = app(&repos, Account::Signed, &server.base);
        let err = create_in(&a, input(false)).0.unwrap_err();
        assert_eq!(err.message, "Sign in to GitHub again.");
        assert!(!a.state.github().status().connected);
        // Signed out now: the next create asks nothing.
        let err = create_in(&a, input(false)).0.unwrap_err();
        assert_eq!(err.message, "Sign in to GitHub again.");
        assert_eq!(server.seen().len(), 1);
    }

    #[test]
    fn a_401_on_the_recheck_or_a_follow_up_drops_the_sign_in_and_keeps_the_outcome() {
        let bad = || json_reply(401, json!({ "message": "Bad credentials" }));
        let repos = Repos::new();
        let chosen = || PrInput {
            reviewers: vec!["hubot".into()],
            assignees: vec!["octocat".into()],
            labels: vec!["bug".into()],
            ..input(false)
        };
        let dropped = |a: &App| {
            let status = a.state.github().status();
            assert!(!status.connected);
            assert!(status.notice.is_some());
            assert_eq!(a.store.load().unwrap(), None);
        };
        // The create's answer cannot be read, and the recheck is refused: still the
        // design's sentence for that case.
        let server = TestServer::start(vec![Reply::cut(), bad()]);
        let a = app(&repos, Account::Signed, &server.base);
        let err = create_in(&a, chosen()).0.unwrap_err();
        assert_eq!(err.message, "Could not reach GitHub. Try again.");
        assert_eq!(server.seen().len(), 2);
        dropped(&a);
        // A follow-up refused: still a follow-up's failure.
        for (patch, post, expected) in [
            (401, 201, FollowUp::AssigneesLabels),
            (200, 401, FollowUp::Reviewers),
        ] {
            let server = TestServer::start(vec![
                json_reply(201, json!({ "number": 7 })),
                json_reply(patch, json!({})),
                json_reply(post, json!({})),
            ]);
            let a = app(&repos, Account::Signed, &server.base);
            assert_eq!(
                create_in(&a, chosen()).0.unwrap(),
                PrOutcome::Created {
                    number: 7,
                    follow_up: expected
                }
            );
            assert_eq!(server.seen().len(), 3, "{expected:?}");
            dropped(&a);
        }
    }

    static OPENED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn record(address: &str) -> Result<()> {
        OPENED.lock().unwrap().push(address.to_string());
        Ok(())
    }

    #[test]
    fn open_refuses_a_number_it_does_not_hold_and_opens_the_built_address() {
        let repos = Repos::new();
        let server = TestServer::start(vec![json_reply(
            200,
            json!([pull(12, "main"), { "number": 13, "head": { "ref": "feature" }, "html_url": "https://evil.example/" }]),
        )]);
        let a = app(&repos, Account::Signed, &server.base);
        // Before anything is held, nothing opens; nor does the default opener of tests.
        assert!(open(&a.state, a.id, 12).is_err());
        a.state.use_opener(record);
        assert!(open(&a.state, a.id, 12).is_err());
        let open_now = refresh(&a.state, a.id).unwrap();
        assert_eq!(
            open_now.iter().map(|p| p.number).collect::<Vec<_>>(),
            [12, 13]
        );
        open(&a.state, a.id, 12).unwrap();
        assert_eq!(*OPENED.lock().unwrap(), ["https://github.com/o/r/pull/12"]);
        assert!(open(&a.state, a.id, 14).is_err());
        // The branch changed: what was held is not for it.
        repos.at(&["checkout", "-q", "main"]);
        assert!(open(&a.state, a.id, 12).is_err());
        assert_eq!(OPENED.lock().unwrap().len(), 1);
    }

    /// A local server that reads one request, says so, and answers `reply` only once
    /// released.
    fn gated(
        reply: Reply,
    ) -> (
        String,
        std::sync::mpsc::Receiver<()>,
        std::sync::mpsc::Sender<()>,
    ) {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (asked_tx, asked) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut len = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let line = line.trim_end();
                if line.is_empty() {
                    break;
                }
                if let Some((k, v)) = line.split_once(':')
                    && k.eq_ignore_ascii_case("content-length")
                {
                    len = v.trim().parse().unwrap();
                }
            }
            let mut body = vec![0; len];
            reader.read_exact(&mut body).unwrap();
            let _ = asked_tx.send(());
            let _ = released.recv();
            let head = format!(
                "HTTP/1.1 {} X\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n",
                reply.status,
                reply.body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&reply.body);
        });
        (base, asked, release)
    }

    /// A local server for `replies.len()` requests, each on its own connection: it says
    /// each request's path when read, and answers the `n`th request with `replies[n]` only
    /// once the `n`th sender is used.
    fn gated_each(
        replies: Vec<Reply>,
    ) -> (
        String,
        std::sync::mpsc::Receiver<String>,
        Vec<std::sync::mpsc::Sender<()>>,
    ) {
        use std::io::{BufRead, BufReader, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (asked_tx, asked) = std::sync::mpsc::channel();
        let mut releases = Vec::new();
        let mut gates = Vec::new();
        for _ in &replies {
            let (release, released) = std::sync::mpsc::channel::<()>();
            releases.push(release);
            gates.push(released);
        }
        std::thread::spawn(move || {
            for (reply, released) in replies.into_iter().zip(gates) {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let asked_tx = asked_tx.clone();
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut first = String::new();
                    reader.read_line(&mut first).unwrap();
                    loop {
                        let mut line = String::new();
                        reader.read_line(&mut line).unwrap();
                        if line.trim_end().is_empty() {
                            break;
                        }
                    }
                    let path = first.split(' ').nth(1).unwrap_or_default().to_string();
                    let _ = asked_tx.send(path);
                    let _ = released.recv();
                    let head = format!(
                        "HTTP/1.1 {} X\r\nContent-Length: {}\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n",
                        reply.status,
                        reply.body.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(&reply.body);
                });
            }
        });
        (base, asked, releases)
    }

    #[test]
    fn a_refresh_for_another_branch_is_not_held_back_and_the_old_answer_is_dropped() {
        let repos = Repos::new();
        let (base, asked, release) = gated_each(vec![
            json_reply(200, json!([pull(21, "main")])),
            json_reply(200, json!([pull_from(22, "develop", "main")])),
        ]);
        let a = Arc::new(app(&repos, Account::Signed, &base));
        let refresh_in_thread = || {
            let a = a.clone();
            std::thread::spawn(move || refresh(&a.state, a.id))
        };
        let wait = std::time::Duration::from_secs(20);
        let first = refresh_in_thread();
        let path = asked.recv_timeout(wait).expect("the first branch is asked");
        assert!(path.contains("head=o%3Afeature"), "{path}");
        // The branch changes while it is in flight: the new branch is asked at once.
        repos.at(&["checkout", "-q", "develop"]);
        let second = refresh_in_thread();
        let path = asked
            .recv_timeout(wait)
            .expect("the new branch is asked while the old is in flight");
        assert!(path.contains("head=o%3Adevelop"), "{path}");
        // The same branch again while that one runs: no third request, what is held now.
        assert_eq!(refresh(&a.state, a.id).unwrap(), []);
        // The new branch's answer is held.
        release[1].send(()).unwrap();
        assert_eq!(
            second
                .join()
                .unwrap()
                .unwrap()
                .iter()
                .map(|p| p.number)
                .collect::<Vec<_>>(),
            [22]
        );
        // The old branch's answer, coming late, is dropped: never held under the new one.
        release[0].send(()).unwrap();
        let late = first.join().unwrap().unwrap();
        assert!(!late.iter().any(|p| p.number == 21));
        let held = a.state.pulls();
        let p = &held[&a.id];
        assert_eq!(p.head, "develop");
        assert_eq!(p.open.iter().map(|p| p.number).collect::<Vec<_>>(), [22]);
        drop(held);
        assert!(asked.try_recv().is_err());
        assert!(open(&a.state, a.id, 21).is_err());
    }

    #[test]
    fn a_create_outlives_its_repository_closing() {
        let repos = Repos::new();
        let (base, asked, release) = gated(json_reply(201, json!({ "number": 5 })));
        let a = app(&repos, Account::Signed, &base);
        opened(&a);
        let result = rt().block_on(async {
            let create = create(&a.state, a.id, input(false), OP, |_| {}, |_| {}, || {});
            let close = async {
                tokio::task::spawn_blocking(move || asked.recv().unwrap())
                    .await
                    .unwrap();
                a.state.close(a.id).unwrap();
                release.send(()).unwrap();
            };
            tokio::join!(create, close).0
        });
        assert_eq!(
            result.unwrap(),
            PrOutcome::Created {
                number: 5,
                follow_up: FollowUp::Done
            }
        );
        assert!(a.state.pulls().is_empty());
        assert_eq!(pr_entries(&a)[0].output, "#5");
        assert!(a.state.repo(a.id).is_err());
        assert_eq!(a.state.running_ops(), 0);
    }

    #[test]
    fn one_refresh_at_a_time_and_a_late_answer_is_dropped() {
        let repos = Repos::new();
        let (base, asked, release) = gated(json_reply(200, json!([pull(21, "main")])));
        let a = Arc::new(app(&repos, Account::Signed, &base));
        let first = {
            let a = a.clone();
            std::thread::spawn(move || refresh(&a.state, a.id))
        };
        asked.recv().unwrap();
        // While it is in flight, another for the same three asks nothing.
        assert_eq!(refresh(&a.state, a.id).unwrap(), []);
        assert!(a.state.pulls()[&a.id].asking.is_some());
        // The branch changes before the answer comes: it is dropped, nothing is held.
        repos.at(&["checkout", "-q", "main"]);
        release.send(()).unwrap();
        assert_eq!(first.join().unwrap().unwrap(), []);
        assert!(a.state.pulls()[&a.id].open.is_empty());
        assert!(open(&a.state, a.id, 21).is_err());
    }

    #[test]
    fn a_number_held_while_a_refresh_is_in_flight_is_kept_by_its_answer() {
        let repos = Repos::new();
        let (base, asked, release) = gated(json_reply(200, json!([pull(21, "main")])));
        let a = Arc::new(app(&repos, Account::Signed, &base));
        let first = {
            let a = a.clone();
            std::thread::spawn(move || refresh(&a.state, a.id))
        };
        asked.recv().unwrap();
        // A pull request created here while the list is asked: the answer may predate it.
        let now = head(&a.state, a.id).unwrap().unwrap();
        let made = OpenPull {
            number: 5,
            draft: false,
            base: None,
        };
        hold(&a.state, a.id, &now.repo, &now.remote_branch, made);
        release.send(()).unwrap();
        let open: Vec<u32> = first
            .join()
            .unwrap()
            .unwrap()
            .iter()
            .map(|o| o.number)
            .collect();
        assert_eq!(open, [5, 21]);
        let held: Vec<u32> = a.state.pulls()[&a.id]
            .open
            .iter()
            .map(|o| o.number)
            .collect();
        assert_eq!(held, [5, 21]);
    }

    #[test]
    fn a_cancel_after_the_push_ended_stops_the_create_before_any_request() {
        let server = TestServer::start(vec![json_reply(201, json!({ "number": 1 }))]);
        let repos = Repos::new();
        repos.commit("One more");
        let a = app(&repos, Account::Signed, &server.base);
        opened(&a);
        // Cancel is pressed once the push has ended, before the dialog hears the
        // requests begin.
        let result = rt().block_on(create(
            &a.state,
            a.id,
            input(true),
            OP,
            |_| {},
            |ok| {
                assert!(ok);
                a.state.op_cancel(OP);
            },
            || *a.told.lock().unwrap() += 1,
        ));
        assert_eq!(result.unwrap_err().kind, ErrorKind::Cancelled);
        assert!(server.seen().is_empty());
        assert_eq!(*a.told.lock().unwrap(), 0);
        // Pushed all the same, and the action's entry is written.
        assert_eq!(repos.pushed("feature"), repos.at(&["rev-parse", "feature"]));
        let entries = pr_entries(&a);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].exit_code, None);
        assert_eq!(a.state.running_ops(), 0);
    }

    #[test]
    fn the_fresh_look_compares_the_repository_the_dialog_was_opened_for() {
        let server = TestServer::start(vec![]);
        let repos = Repos::new();
        repos.commit("One more");
        let before = repos.pushed("feature");
        let a = app(&repos, Account::Signed, &server.base);
        let send = |a: &App| {
            rt().block_on(create(
                &a.state,
                a.id,
                input(true),
                OP,
                |_| {},
                |_| panic!("no push"),
                || panic!("no request"),
            ))
        };
        // No dialog was opened for it.
        assert_eq!(send(&a).unwrap_err().message, CHANGED);
        // Opened for o/r; the remote's address moves to o/other meanwhile (its name and
        // the branch's stay).
        opened(&a);
        repos.at(&[
            "remote",
            "set-url",
            "origin",
            "https://github.com/o/other.git",
        ]);
        assert_eq!(send(&a).unwrap_err().message, CHANGED);
        assert!(server.seen().is_empty());
        assert_eq!(repos.pushed("feature"), before);
        assert!(pr_entries(&a).is_empty());
    }

    #[test]
    fn the_refusals_that_refresh_the_chip_say_so_by_their_kind() {
        let repos = Repos::new();
        let refusal = |message: &str| {
            json_reply(
                422,
                json!({ "message": "Validation Failed", "errors": [{ "message": message }] }),
            )
        };
        for (reply, kind) in [
            (
                refusal("A pull request already exists for o:feature."),
                ErrorKind::PullAlreadyOpen,
            ),
            (refusal("Something else"), ErrorKind::PullRefused),
            (
                refusal("No commits between main and feature"),
                ErrorKind::Io,
            ),
        ] {
            let server = TestServer::start(vec![reply]);
            let a = app(&repos, Account::Signed, &server.base);
            assert_eq!(create_in(&a, input(false)).0.unwrap_err().kind, kind);
        }
    }

    #[test]
    fn the_refresh_says_which_branch_and_remote_it_answered_for() {
        let server = TestServer::start(vec![json_reply(200, json!([pull(4, "main")]))]);
        let repos = Repos::new();
        let a = app(&repos, Account::Signed, &server.base);
        let got = refreshed(&a.state, a.id).unwrap();
        assert_eq!(
            (got.branch.as_deref(), got.remote.as_deref()),
            (Some("feature"), Some("origin"))
        );
        repos.at(&["checkout", "-q", "--detach"]);
        let got = refreshed(&a.state, a.id).unwrap();
        assert_eq!((got.branch, got.remote), (None, None));
    }

    #[test]
    fn a_refresh_outside_github_does_not_read_the_account() {
        let server = TestServer::start(vec![]);
        let repos = Repos::new();
        repos.at(&["remote", "set-url", "origin", "git@gitlab.com:o/r.git"]);
        let a = app(&repos, Account::Signed, &server.base);
        let got = refreshed(&a.state, a.id).unwrap();
        assert_eq!(got.account, None);
        assert!(got.open.is_empty());
        assert_eq!(a.loads.load(Ordering::SeqCst), 0);
        assert!(server.seen().is_empty());
        // On GitHub it is read.
        repos.at(&["remote", "set-url", "origin", "https://github.com/o/r.git"]);
        let server = TestServer::start(vec![json_reply(200, json!([]))]);
        let a = app(&repos, Account::Signed, &server.base);
        assert_eq!(
            refreshed(&a.state, a.id).unwrap().account,
            Some(PrAccount::Ready)
        );
        assert!(a.loads.load(Ordering::SeqCst) > 0);
    }

    static CREATED_OPENED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn record_created(address: &str) -> Result<()> {
        CREATED_OPENED.lock().unwrap().push(address.to_string());
        Ok(())
    }

    #[test]
    fn a_number_created_here_opens_after_a_branch_switch() {
        let server = TestServer::start(vec![json_reply(201, json!({ "number": 12 }))]);
        let repos = Repos::new();
        let a = app(&repos, Account::Signed, &server.base);
        a.state.use_opener(record_created);
        assert!(create_in(&a, input(false)).0.is_ok());
        repos.at(&["checkout", "-q", "main"]);
        open(&a.state, a.id, 12).unwrap();
        assert_eq!(
            *CREATED_OPENED.lock().unwrap(),
            ["https://github.com/o/r/pull/12"]
        );
        // Still never a number it does not hold.
        assert!(open(&a.state, a.id, 13).is_err());
        // Nor one made in another repository than the remote's now.
        repos.at(&[
            "remote",
            "set-url",
            "origin",
            "https://github.com/o/other.git",
        ]);
        assert!(open(&a.state, a.id, 12).is_err());
        assert_eq!(CREATED_OPENED.lock().unwrap().len(), 1);
        // Forgotten with the tab.
        repos.at(&["remote", "set-url", "origin", "https://github.com/o/r.git"]);
        a.state.close(a.id).unwrap();
        assert!(a.state.pr_kept().is_empty());
    }

    #[test]
    fn people_and_labels_are_listed_capped_and_refused_as_the_other_commands() {
        let repos = Repos::new();
        let person = |login: &str| json!({ "login": login });
        let label = |name: &str| json!({ "name": name, "color": "ff0000" });
        // Success.
        let server = TestServer::start(vec![
            json_reply(200, json!([person("octocat"), person("mona_cat")])),
            json_reply(200, json!([label("bug")])),
        ]);
        let a = app(&repos, Account::Signed, &server.base);
        let got = people(&a.state, a.id).unwrap();
        assert_eq!(
            (got.entries, got.capped),
            (vec!["octocat".to_string(), "mona_cat".to_string()], false)
        );
        let got = labels_of(&a.state, a.id).unwrap();
        assert_eq!(got.entries[0].name, "bug");
        assert!(!got.capped);
        // The cap: ten full pages, and GitHub says there are more.
        let page = |p: usize| {
            let list: Vec<Value> = (0..100).map(|i| person(&format!("p{p}x{i}"))).collect();
            with_link(json_reply(200, Value::Array(list)))
        };
        let server = TestServer::start((0..10).map(page).collect());
        let a = app(&repos, Account::Signed, &server.base);
        let got = people(&a.state, a.id).unwrap();
        assert_eq!((got.entries.len(), got.capped), (1000, true));
        // A failure: the design's sentence, and nothing else.
        let server = TestServer::start(vec![
            json_reply(500, json!({ "message": "GITHUBS_OWN_TEXT" })),
            json_reply(500, json!({ "message": "GITHUBS_OWN_TEXT" })),
        ]);
        let a = app(&repos, Account::Signed, &server.base);
        for err in [
            people(&a.state, a.id).map(|_| ()).unwrap_err(),
            labels_of(&a.state, a.id).map(|_| ()).unwrap_err(),
        ] {
            assert_eq!(err.message, "Could not reach GitHub. Try again.");
        }
        // A 401 drops the sign-in.
        for call in [0, 1] {
            let server = TestServer::start(vec![json_reply(401, json!({}))]);
            let a = app(&repos, Account::Signed, &server.base);
            let err = match call {
                0 => people(&a.state, a.id).map(|_| ()).unwrap_err(),
                _ => labels_of(&a.state, a.id).map(|_| ()).unwrap_err(),
            };
            assert_eq!(err.message, "Sign in to GitHub again.");
            assert!(!a.state.github().status().connected);
            assert_eq!(a.store.load().unwrap(), None);
        }
        // No account, or one without the permission: refused before any request.
        let server = TestServer::start(vec![]);
        for (account, sentence) in [
            (
                Account::None,
                pulls::sentence(PullProblem::SignedOut, "", ""),
            ),
            (
                Account::CannotList,
                pulls::sentence(PullProblem::NotAllowed, "", ""),
            ),
        ] {
            let a = app(&repos, account, &server.base);
            assert_eq!(
                people(&a.state, a.id).map(|_| ()).unwrap_err().message,
                sentence
            );
            assert_eq!(
                labels_of(&a.state, a.id).map(|_| ()).unwrap_err().message,
                sentence
            );
        }
        assert!(server.seen().is_empty());
    }

    /// `reply` with GitHub's sign that a next page exists.
    fn with_link(mut reply: Reply) -> Reply {
        reply
            .headers
            .push(("Link".into(), "<https://x/?page=2>; rel=\"next\"".into()));
        reply
    }

    #[test]
    fn asking_is_cleared_when_the_request_path_ends_early() {
        let repos = Repos::new();
        let server = TestServer::start(vec![]);
        let a = app(&repos, Account::Signed, &server.base);
        let repo = GithubRepo {
            owner: "o".into(),
            name: "r".into(),
        };
        let held = || Pulls {
            repo: repo.clone(),
            head: "feature".into(),
            open: Vec::new(),
            asking: Some(7),
        };
        a.state.pulls().insert(a.id, held());
        let ended = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _asking = Asking::new(&a.state, a.id, 7);
            panic!("the request path ends");
        }));
        assert!(ended.is_err());
        assert_eq!(a.state.pulls()[&a.id].asking, None);
        // Once disarmed (the answer was taken under the lock), it changes nothing.
        a.state.pulls().insert(a.id, held());
        Asking::new(&a.state, a.id, 7).disarm();
        assert_eq!(a.state.pulls()[&a.id].asking, Some(7));
        // Nor does an older request for the same three (held A, B, then A again): the
        // newer request's turn goes on, so no second request starts meanwhile.
        Asking::new(&a.state, a.id, 6);
        assert_eq!(a.state.pulls()[&a.id].asking, Some(7));
    }
}
