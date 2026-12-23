//! Git flow: setting it up; the plan for finishing a branch, and the merge and the delete
//! a finish runs; and the two writes a release's finish needs, making an annotated tag and
//! pushing one tag. The settings are Git's own `gitflow.*` keys in the repository's
//! configuration; the core writes them as a step.

use memegit_core::CoreError;
use memegit_core::read::flow::{self, FinishPlan};
use memegit_core::read::refs;
use memegit_core::watch::ChangeScope;
use memegit_core::write::flow_ops::FlowSettings;
use memegit_core::write::{FastForward, OpOutcome};
use tauri::{AppHandle, State};

use super::history::merge_with;
use super::read::blocking;
use super::remote::after_push;
use super::repo::off_main;
use crate::events::{op_progress, repo_changed};
use crate::settings::MAX_PRIORITY_BRANCHES;
use crate::state::{AppState, RepoId, check_priority_names};

/// Sets up git flow in repository `id` with `settings`, as one step that cannot be
/// undone; refused before anything is written when a branch or prefix will not do. Then
/// the production branch and the development branch are added at the end of the
/// priority list, each only when it is not on it and was not already named by the
/// settings before this call, so a branch the person took off the list is not put back.
/// Every tab of the repository is told its references changed.
#[tauri::command]
pub async fn flow_setup(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    settings: FlowSettings,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let named = off_main(app.clone(), move |state| {
        let flow = refs::list(&state.repo(id)?)?.flow;
        Ok(flow.map_or_else(Vec::new, |flow| vec![flow.production, flow.development]))
    })
    .await?;
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.flow_setup(&settings))
        .await;
    if let Err(e) = result {
        repo_changed(&app, id, vec![ChangeScope::Refs]);
        return Err(e);
    }
    let tabs = off_main(app.clone(), move |state| {
        let names = [settings.production.as_str(), settings.development.as_str()];
        Ok(match add_to_priority(state, id, &named, names) {
            Ok(tabs) => tabs,
            Err(e) => {
                eprintln!(
                    "memegit: could not add the git flow branches to the priority list: {}",
                    e.message
                );
                Vec::new()
            }
        })
    })
    .await?;
    repo_changed(&app, id, vec![ChangeScope::Refs]);
    for tab in tabs.into_iter().filter(|tab| *tab != id) {
        repo_changed(&app, tab, vec![ChangeScope::Refs]);
    }
    Ok(())
}

/// How a finish merges: always a merge commit, whatever the fast-forward setting says.
const FLOW_MERGE: FastForward = FastForward::Never;

/// The plan for finishing the feature, release or hotfix branch `branch` of repository
/// `id`: what is left to do, what is done, why nothing can run now and what to say. A
/// read: it takes no write turn.
#[tauri::command]
pub async fn flow_finish_plan(
    state: State<'_, AppState>,
    id: RepoId,
    branch: String,
) -> Result<FinishPlan, CoreError> {
    let repo = state.repo(id)?;
    let git = state.runner()?.git_status();
    blocking(repo, move |repo| flow::finish_plan(&repo, &git, &branch)).await
}

/// Merges `rev` (the flow branch's full reference name, from the plan) into HEAD in
/// repository `id` as a finish does: always a merge commit, whatever the fast-forward
/// setting says. Otherwise the merge command's own body: its step, its conflicts, its
/// operation and what it tells the interface.
#[tauri::command]
pub async fn flow_merge(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    rev: String,
    op_id: Option<String>,
) -> Result<OpOutcome, CoreError> {
    merge_with(&app, &state, id, &rev, FLOW_MERGE, op_id.as_deref()).await
}

/// Deletes the flow branch `branch` of repository `id` at the end of a finish: refused,
/// inside the write's own turn, unless every branch git flow merges it into contains its
/// tip; then a forced delete, `Delete branch NAME`, that undo brings back.
#[tauri::command]
pub async fn flow_branch_delete(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    branch: String,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(op_id.as_deref(), writer.flow_delete(&branch))
        .await;
    repo_changed(&app, id, vec![ChangeScope::Refs]);
    result
}

/// Makes the annotated tag `name` in repository `id` on the commit `target` (a branch,
/// remote branch, tag or full commit id) resolves to now, with `message`: a step, `Tag
/// BRANCH as NAME`, that undo deletes while the tag is still where it put it. The name is
/// untrusted: the core checks it before any Git command sees it.
#[tauri::command]
pub async fn tag_create(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    name: String,
    target: String,
    message: String,
    op_id: Option<String>,
) -> Result<(), CoreError> {
    let writer = state.writer(id)?;
    let result = state
        .run_as_op(
            op_id.as_deref(),
            writer.tag_create(&name, &target, &message),
        )
        .await;
    repo_changed(&app, id, vec![ChangeScope::Refs]);
    result
}

/// Pushes tag `name` of repository `id` to the active remote, never forced: a Push step,
/// `Push tag NAME`, that cannot be undone and ends undo for the steps before it. Its
/// progress, cancelling and what follows it are those of `commands::remote::push`.
#[tauri::command]
pub async fn push_tag(
    app: AppHandle,
    state: State<'_, AppState>,
    id: RepoId,
    name: String,
    op_id: String,
) -> Result<(), CoreError> {
    let op = state.op_begin(&op_id)?;
    let writer = state.writer(id)?;
    let result = writer
        .push_tag(
            Some(op.id()),
            &name,
            op_progress(&app, &op_id),
            op.cancel_token(),
        )
        .await;
    after_push(&app, id, result.is_ok());
    result
}

/// Adds `after` (the production branch, then the development branch, as just set up) at
/// the end of repository `id`'s priority list, each only when it is not on the list and
/// is not in `before` (the branches the settings named before), and only while the list
/// holds fewer than [`MAX_PRIORITY_BRANCHES`]. A name that is not a branch name is
/// refused, as [`AppState::set_priority_branches`] refuses it. The list is read and saved
/// under one hold of the state's lock. Returns the tabs to tell, as
/// [`AppState::set_priority_branches`] does.
pub(crate) fn add_to_priority(
    state: &AppState,
    id: RepoId,
    before: &[String],
    after: [&str; 2],
) -> Result<Vec<RepoId>, CoreError> {
    check_priority_names(&after)?;
    state.change_priority(id, |current| {
        let mut list = current.to_vec();
        for name in after {
            if list.len() >= MAX_PRIORITY_BRANCHES {
                break;
            }
            if !list.iter().any(|n| n == name) && !before.iter().any(|n| n == name) {
                list.push(name.to_string());
            }
        }
        Some(list)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::history::merge_in;
    use crate::state::tests::Fixture;

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn the_first_set_up_puts_both_branches_on_the_priority_list() {
        let f = Fixture::new();
        let state = f.state();
        let id = state.open(&f.repo("a")).unwrap().id;
        let tabs = add_to_priority(&state, id, &[], ["main", "develop"]).unwrap();
        assert_eq!(tabs, [id]);
        assert_eq!(state.priority_branches(id).unwrap(), ["main", "develop"]);
    }

    #[test]
    fn a_branch_already_on_the_list_is_not_added_twice() {
        let f = Fixture::new();
        let state = f.state();
        let id = state.open(&f.repo("a")).unwrap().id;
        state
            .set_priority_branches(id, names(&["develop"]))
            .unwrap();
        add_to_priority(&state, id, &[], ["main", "develop"]).unwrap();
        assert_eq!(state.priority_branches(id).unwrap(), ["develop", "main"]);
    }

    #[test]
    fn a_later_save_adds_only_a_branch_newly_named() {
        let f = Fixture::new();
        let state = f.state();
        let id = state.open(&f.repo("a")).unwrap().id;
        add_to_priority(&state, id, &[], ["main", "develop"]).unwrap();
        // The person takes main off the list.
        state
            .set_priority_branches(id, names(&["develop"]))
            .unwrap();
        let before = names(&["main", "develop"]);
        add_to_priority(&state, id, &before, ["main", "dev"]).unwrap();
        assert_eq!(state.priority_branches(id).unwrap(), ["develop", "dev"]);
    }

    #[test]
    fn a_name_that_is_not_a_branch_name_is_refused_and_changes_nothing() {
        let f = Fixture::new();
        let state = f.state();
        let id = state.open(&f.repo("a")).unwrap().id;
        state
            .set_priority_branches(id, names(&["develop"]))
            .unwrap();
        let e = add_to_priority(&state, id, &[], ["main", "a..b"]).unwrap_err();
        assert_eq!(e.message, "“a..b” is not a branch name.");
        assert_eq!(state.priority_branches(id).unwrap(), ["develop"]);
    }

    #[test]
    fn a_full_list_stays_as_it_is() {
        let f = Fixture::new();
        let state = f.state();
        let id = state.open(&f.repo("a")).unwrap().id;
        let full: Vec<String> = (0..MAX_PRIORITY_BRANCHES)
            .map(|i| format!("b{i}"))
            .collect();
        state.set_priority_branches(id, full.clone()).unwrap();
        let tabs = add_to_priority(&state, id, &[], ["main", "develop"]).unwrap();
        assert_eq!(tabs, Vec::<RepoId>::new());
        assert_eq!(state.priority_branches(id).unwrap(), full);
    }

    /// Runs `git args` in `dir` with no system or global configuration and a fixed
    /// identity; returns what it printed.
    fn git(dir: &std::path::Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.com")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.com")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    #[test]
    fn the_flow_merge_makes_a_merge_commit_where_a_merge_could_fast_forward() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().canonicalize().unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "first"]);
        git(&dir, &["switch", "-q", "-c", "feature/login"]);
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "login"]);
        git(&dir, &["switch", "-q", "main"]);

        let state = AppState::without_settings(memegit_core::platform::locate_git());
        let mut env: std::collections::HashMap<String, String> = std::env::vars().collect();
        env.insert("GIT_CONFIG_NOSYSTEM".into(), "1".into());
        env.insert("GIT_CONFIG_GLOBAL".into(), "/dev/null".into());
        env.insert("GIT_AUTHOR_NAME".into(), "Test".into());
        env.insert("GIT_AUTHOR_EMAIL".into(), "test@example.com".into());
        env.insert("GIT_COMMITTER_NAME".into(), "Test".into());
        env.insert("GIT_COMMITTER_EMAIL".into(), "test@example.com".into());
        state.start_writes(memegit_core::write::EnvSource::fixed(env), |_| {});
        state.set_merge_fast_forward(true).unwrap();
        assert_eq!(state.fast_forward(), FastForward::WhenPossible);
        let id = state.open(&dir).unwrap().id;

        let outcome = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(merge_in(
                &state,
                id,
                "refs/heads/feature/login",
                FLOW_MERGE,
                None,
            ))
            .unwrap();
        assert_eq!(outcome, OpOutcome::Done);
        let parents = git(&dir, &["rev-list", "--parents", "-n", "1", "HEAD"]);
        assert_eq!(parents.split(' ').count(), 3, "a merge commit: {parents}");
    }
}
