//! Tauri shell: registers typed commands and starts the window.

// Every item has a comment, unit tests aside (`not(test)` leaves out the `#[cfg(test)]` code a
// test build compiles); the clippy half is checked only when clippy runs.
#![cfg_attr(not(test), deny(missing_docs, clippy::missing_docs_in_private_items))]

mod access;
mod auto_fetch;
#[cfg(test)]
mod bundle_tests;
// The build script's stack argument, so its cases run with the library's tests.
#[cfg(test)]
#[path = "../build/stack.rs"]
mod build_stack;
mod carry_over;
mod commands;
mod crash_log;
mod events;
mod measure;
mod prompts;
mod settings;
mod state;
#[cfg(test)]
mod test_git;
mod updates;

use std::sync::Arc;

use perseus_core::graph::GraphLen;
use perseus_core::prompt::{PromptEvent, SignInNotice};
use tauri::Manager;
use tauri_specta::{Builder, Event, collect_commands};

/// The app's version, as built.
#[tauri::command]
fn app_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// Every command and type the interface can reach; also the source of `src/ipc/bindings.ts`.
fn specta_builder() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        .commands(collect_commands![
            app_version,
            commands::repo::startup_check,
            commands::repo::repo_open_dialog,
            commands::repo::repo_open_recent,
            commands::repo::repo_init_dialog,
            commands::repo::repo_close,
            commands::repo::session_restore,
            commands::repo::tab_activate,
            commands::read::refs_list,
            commands::read::forecast,
            commands::read::commit_details,
            commands::read::head_oid,
            commands::read::rebase_list,
            commands::read::rebase_starts,
            commands::read::graph_rows,
            commands::read::graph_len,
            commands::read::graph_search,
            commands::read::graph_search_history,
            commands::read::graph_load_to,
            commands::read::graph_indexes_of,
            commands::read::graph_index_of,
            commands::read::graph_run,
            commands::read::graph_set_scope,
            commands::read::repo_gone,
            commands::read::diff_commit_file,
            commands::read::diff_worktree_file,
            commands::file_history::file_history,
            commands::file_history::blame_file,
            commands::file_history::read_cancel,
            commands::read::status,
            measure::measure_mark,
            measure::measure_config,
            commands::misc::oplog_list,
            commands::misc::settings_get,
            commands::misc::settings_set_theme,
            commands::misc::settings_set_graph_commit_limit,
            commands::misc::settings_set_merge_fast_forward,
            commands::misc::settings_set_pull_mode,
            commands::misc::settings_set_auto_fetch_seconds,
            commands::misc::settings_set_auto_resolve_conflicts,
            commands::misc::settings_set_auto_update,
            updates::update_check,
            updates::update_download,
            updates::update_install,
            commands::misc::shell_env_fallback,
            commands::misc::prompt_helper_missing,
            commands::misc::preview_templates,
            commands::priority::priority_branches,
            commands::priority::priority_branches_set,
            commands::priority::priority_pattern_check,
            commands::flow::flow_setup,
            commands::flow::flow_setup_check,
            commands::flow::flow_finish_plan,
            commands::flow::flow_merge,
            commands::flow::flow_branch_delete,
            commands::flow::tag_create,
            commands::flow::push_tag,
            commands::steps::steps_list,
            commands::steps::undo_plan,
            commands::steps::undo_run,
            commands::steps::undo_drop,
            commands::steps::undo_cover,
            commands::history::branch_create,
            commands::history::branch_switch,
            commands::history::checkout_detached,
            commands::history::branch_rename,
            commands::history::branch_delete,
            commands::history::merge,
            commands::history::rebase,
            commands::history::rebase_interactive,
            commands::history::cherry_pick,
            commands::history::cherry_pick_run,
            commands::history::revert,
            commands::history::reset,
            commands::history::reset_look,
            commands::history::reset_to,
            commands::history::stash_save,
            commands::history::stash_apply,
            commands::history::stash_pop,
            commands::history::stash_drop,
            commands::history::op_continue,
            commands::history::op_skip,
            commands::history::op_abort,
            commands::history::conflict_take,
            commands::history::conflict_mark_resolved,
            commands::history::conflict_auto_resolve,
            commands::history::conflict_auto_resolved,
            commands::history::conflict_auto_accept,
            commands::history::conflict_auto_put_back,
            commands::history::file_read,
            commands::history::file_write,
            commands::history::conflict_sides,
            commands::history::merge_tool_name,
            commands::history::conflict_merge_tool,
            commands::remote::prompt_answer,
            commands::remote::prompt_current,
            commands::remote::clone,
            commands::remote::fetch_all,
            commands::remote::fetch_remote,
            commands::remote::fetch_added_remote,
            commands::remote::pull,
            commands::remote::pull_branch,
            commands::remote::push_branch,
            commands::remote::push_target,
            commands::remote::set_upstream,
            commands::remote::unset_upstream,
            commands::remote::delete_remote_branch,
            commands::remote::remote_branch_switch,
            commands::remote::remote_add,
            commands::remote::remote_set_active,
            commands::remote::remote_rename,
            commands::remote::remote_set_address,
            commands::remote::remote_look,
            commands::remote::remote_remove,
            commands::remote::github_remote_check,
            commands::remote::op_cancel,
            commands::remote::pick_directory,
            commands::index::stage,
            commands::index::unstage,
            commands::index::stage_lines,
            commands::index::unstage_lines,
            commands::index::discard,
            commands::index::commit,
            commands::terminal::term_open,
            commands::terminal::term_write,
            commands::terminal::term_resize,
            commands::terminal::term_ack,
            commands::terminal::term_close,
            commands::worktree::worktree_look,
            commands::worktree::worktree_add,
            commands::worktree::worktree_remove,
            commands::worktree::worktree_open,
            commands::worktree::worktree_pick_folder,
            commands::auto_fetch::window_visible,
            commands::auto_fetch::fetch_status,
            commands::github::github_status,
            commands::github::github_connect_start,
            commands::github::github_connect_status,
            commands::github::github_connect_cancel,
            commands::github::github_open_device_page,
            commands::github::github_connect_show,
            commands::github::github_generate_key,
            commands::github::github_remove_key,
            commands::github::github_disconnect,
            commands::github::github_repos_start,
            commands::github::github_repos_read,
            commands::github::github_repos_cancel,
            commands::github_repos::github_owners,
            commands::github_repos::github_pick_folder,
            commands::github_repos::github_create,
            commands::github_repos::github_fork,
            commands::github_repos::github_related,
            commands::github_repos::github_open,
            commands::github_access::github_access_open,
            commands::github_access::github_app_access_open,
            commands::pulls::pr_entry,
            commands::pulls::pr_people,
            commands::pulls::pr_labels,
            commands::pulls::pr_create,
            commands::pulls::pr_refresh,
            commands::pulls::pr_open,
            commands::pull_panel::pr_list,
            commands::pull_panel::pr_checkout,
            commands::pull_panel::pr_merge,
            commands::pull_panel::pr_open_list,
        ])
        .events(events::all())
        .typ::<perseus_core::CoreError>()
}

/// Sends each graph's progress to the interface and hands it to the state, which logs
/// why a walk ended early and replaces graphs as needed.
fn graph_progress(
    app: tauri::AppHandle,
) -> impl Fn(state::RepoId, u32, GraphLen, &state::GraphInputs) + Send + Sync {
    move |id, generation, len, inputs| {
        let event = events::GraphProgress::new(id, generation, len, inputs);
        if let Err(e) = event.emit(&app) {
            eprintln!("perseus: could not send graph progress: {e}");
        }
        if let Some(state) = app.try_state::<state::AppState>() {
            state.graph_progressed(id, generation, len);
        }
    }
}

/// What the Git lookup started at launch found. A lookup thread that stopped without
/// an answer is told as Git not found, as when no `git` runs at all.
fn git_found(
    lookup: std::thread::JoinHandle<perseus_core::Result<perseus_core::platform::GitLocation>>,
) -> perseus_core::Result<perseus_core::platform::GitLocation> {
    lookup.join().unwrap_or_else(|_| {
        let (major, minor, _) = perseus_core::platform::MIN_GIT;
        Err(perseus_core::CoreError::new(
            perseus_core::ErrorKind::GitMissing,
            format!("Git was not found. GitPerseus needs Git {major}.{minor} or newer."),
        ))
    })
}

/// Runs the app until it exits: installs the crash log, looks for Git while the window is
/// made, reads the measurement arguments, starts the crash log's session, sets up the state, the credential prompts, the watchers and the
/// auto fetch timer, and at exit cancels running operations, ends terminals and a GitHub
/// connect, writes unsaved settings and stops the prompt service.
pub fn run() {
    // First, before anything that can panic: a panic from here on leaves a record.
    crash_log::install();
    // Git is looked for (it runs `git --version`) while the window and the web view are
    // made; `setup` waits for the answer.
    let git_lookup = std::thread::spawn(perseus_core::platform::locate_git);
    // The only place a path arrives from the command line; see `measure`.
    let measurement = match measure::parse_args(std::env::args_os().skip(1)) {
        Ok(args) => args.map(|args| {
            let start = perseus_core::platform::process_start_time();
            Arc::new(measure::Measurement::new(args, start))
        }),
        Err(e) => {
            eprintln!("perseus: {e}");
            std::process::exit(2);
        }
    };
    // After the arguments: a run refused for them above leaves no marker behind. A
    // measurement run keeps no files: no marker, no session record.
    crash_log::begin_session(measurement.is_some());
    let builder = specta_builder();
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Updates::default())
        .invoke_handler(builder.invoke_handler())
        .setup(move |app| {
            builder.mount_events(app)?;
            let git = git_found(git_lookup);
            let state = match &measurement {
                Some(_) => state::AppState::without_settings(git),
                None => {
                    let config = app.path().app_config_dir()?;
                    let local_data = app.path().app_local_data_dir()?;
                    // Before the settings are read: the first start after the rename
                    // carries memegit's settings and SSH key over (once; never fails).
                    carry_over::carry_over(&config, &local_data);
                    state::AppState::new(config, git).with_local_data_dir(local_data)
                }
            };
            // `--commits`: this run's limit, kept in memory only (no settings file).
            if let Some(limit) = measurement.as_ref().and_then(|m| m.args().commits)
                && let Err(e) = state.set_graph_commit_limit(limit)
            {
                eprintln!("perseus: {}", e.message);
            }
            // The saved theme, set on the window's appearance before the web view
            // paints: its system colour scheme then gives the right theme at once.
            app.set_theme(commands::misc::native_theme(state.theme()));
            let handle = app.handle().clone();
            let prompt_parent = perseus_core::platform::prompt_parent_dir();
            let prompts = prompts::PromptService::start(&prompt_parent, move |event| {
                // Only fails once the window is gone.
                let _ = match event {
                    PromptEvent::Requested(r) => events::PromptRequested(r).emit(&handle),
                    PromptEvent::Withdrawn { prompt_id } => {
                        events::PromptWithdrawn { prompt_id }.emit(&handle)
                    }
                    PromptEvent::SignIn {
                        notice,
                        repo,
                        op_id,
                    } => {
                        let id = repo.map(state::RepoId);
                        match notice {
                            SignInNotice::RepoSettings => {
                                events::GithubSignInBlocked { id, op_id }.emit(&handle)
                            }
                            SignInNotice::NotConnected => {
                                events::GithubSignInNeeded { id, op_id }.emit(&handle)
                            }
                            SignInNotice::PushHooks => {
                                events::GithubSignInPushBlocked { id, op_id }.emit(&handle)
                            }
                        }
                    }
                };
            });
            match &prompts {
                Ok(service) => {
                    state.use_prompts(service.hub(), prompts::askpass_path());
                    if let Some(notice) = state.prompt_notice() {
                        eprintln!("perseus: {notice}");
                    }
                }
                // Git still runs; any prompt it raises is refused.
                Err(e) => eprintln!("perseus: credential prompts unavailable: {}", e.message),
            }
            app.manage(prompts.ok());
            let handle = app.handle().clone();
            state.start_writes(perseus_core::write::EnvSource::start(), move |entry| {
                // Only fails once the window is gone; the entry stays in the log.
                let _ = events::OpLogAdded(entry.clone()).emit(&handle);
            });
            state.set_watcher(events::watcher_for(app.handle().clone()));
            state.on_graph_progress(graph_progress(app.handle().clone()));
            let handle = app.handle().clone();
            state.on_steps_changed(move |id| {
                if let Err(e) = (events::StepsChanged { id }).emit(&handle) {
                    eprintln!("perseus: could not send StepsChanged: {e}");
                }
            });
            let handle = app.handle().clone();
            state.on_submodules_left_behind(move |id, paths| {
                // The look runs after the write returned: a tab closed meanwhile hears
                // nothing.
                let open = handle
                    .try_state::<state::AppState>()
                    .is_some_and(|state| state.repo(id).is_ok());
                if !open {
                    return;
                }
                // The error names no path: they are the repository's text.
                if let Err(e) = (events::SubmodulesLeftBehind { id, paths }).emit(&handle) {
                    eprintln!("perseus: could not send SubmodulesLeftBehind: {e}");
                }
            });
            // One timer for the app; off in measurement mode, which must measure only
            // what it asks for.
            let seconds = match &measurement {
                Some(_) => 0,
                None => state.auto_fetch_seconds(),
            };
            let timer = Arc::new(auto_fetch::AutoFetch::new(seconds));
            let poke = timer.clone();
            state.on_session_changed(move || poke.poke());
            app.manage(timer.clone());
            tauri::async_runtime::spawn(
                timer.run(Arc::new(auto_fetch::AppHost(app.handle().clone()))),
            );
            // Managed before any repository opens, so a graph's progress can reach it.
            app.manage(state);
            let state = app.state::<state::AppState>();
            // The sign-in answers Git's HTTPS question for github.com: the token is read
            // from the sign-in when Git asks, never kept by the hub.
            let handle = app.handle().clone();
            state.use_sign_in(move || handle.try_state::<state::AppState>()?.sign_in_token());
            if let Some(m) = &measurement {
                if let Some(repo) = &m.args().repo
                    && let Err(e) = state.open(repo)
                {
                    let error = format!("could not open {}: {}", repo.display(), e.message);
                    measure::finish(app.handle(), m.fail(error));
                }
                measure::start_timeout(app.handle().clone(), m.clone());
            }
            app.manage(commands::read::StatusRuns::default());
            app.manage(commands::file_history::ReadLanes::default());
            app.manage(measure::MeasureState(measurement.clone()));
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building GitPerseus")
        .run(|app, event| match event {
            // Each step of a deliberate end, in the crash log (nothing in a measurement run).
            tauri::RunEvent::ExitRequested { code, .. } => {
                crash_log::note_exit(&crash_log::exit_requested_reason(code));
            }
            tauri::RunEvent::WindowEvent { label, event, .. } => match event {
                tauri::WindowEvent::CloseRequested { .. } => {
                    crash_log::note_exit(&crash_log::window_reason(&label, "close requested"));
                }
                tauri::WindowEvent::Destroyed => {
                    crash_log::note_exit(&crash_log::window_reason(&label, "destroyed"));
                }
                _ => {}
            },
            tauri::RunEvent::Exit => {
                crash_log::note_exit("exit event");
                shut_down(app);
                // Last: on Windows the installer it starts ends the process.
                updates::install_at_exit(app);
            }
            _ => {}
        });
}

/// What the app does as it exits: cancels running operations, ends terminals and a
/// GitHub connect, writes unsaved settings, stops the prompt service and removes the crash
/// log's session marker (the run ends cleanly). Run at the exit event, and by the Windows
/// updater before it ends the process without one; a second run finds nothing left.
fn shut_down(app: &tauri::AppHandle) {
    // Before the exit hook ends what is left of their `git` children.
    // Before the exit hook kills the shells: their output then drains.
    if let Some(state) = app.try_state::<state::AppState>() {
        state.cancel_all_ops();
        state.end_all_terminals();
        // A connect still polling GitHub stops with the app.
        state.end_github_connect();
        // The active tab, which a tab click does not write at once.
        state.save_at_exit();
    }
    if let Some(prompts) = app.try_state::<Option<prompts::PromptService>>()
        && let Some(service) = prompts.inner()
    {
        service.stop();
    }
    // Windows: the exit hook may not run after the event loop, so its work
    // (ending children's trees, the exit tidies) is done here; a second run
    // finds nothing left.
    #[cfg(windows)]
    perseus_core::platform::end_children_at_exit();
    crash_log::end_session();
}

#[cfg(test)]
mod tests {
    use specta_typescript::Typescript;

    const BINDINGS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../src/ipc/bindings.ts");

    /// Fails when `src/ipc/bindings.ts` differs from what the Rust commands generate.
    /// `npm run bindings` sets `UPDATE_BINDINGS=1` to rewrite the file instead.
    #[test]
    fn bindings_are_current() {
        if std::env::var_os("UPDATE_BINDINGS").is_some() {
            super::specta_builder()
                .export(Typescript::default(), BINDINGS)
                .expect("export bindings");
            return;
        }
        let fresh =
            std::env::temp_dir().join(format!("perseus-bindings-{}.ts", std::process::id()));
        super::specta_builder()
            .export(Typescript::default(), &fresh)
            .expect("export bindings");
        let expected = std::fs::read_to_string(&fresh).expect("read fresh bindings");
        let _ = std::fs::remove_file(&fresh);
        let committed = std::fs::read_to_string(BINDINGS).unwrap_or_default();
        assert!(
            committed == expected,
            "src/ipc/bindings.ts is stale: run `npm run bindings`"
        );
    }

    /// APP-4: `setup` gets what the lookup thread answered, as it was; a lookup thread
    /// that panics is told as Git not found, in `locate_git`'s words.
    #[test]
    fn the_early_git_lookup_answers_as_it_was_and_a_panic_is_git_missing() {
        use perseus_core::platform::GitLocation;
        use perseus_core::{CoreError, ErrorKind};

        let at = std::path::PathBuf::from("/opt/git/bin/git");
        let found = GitLocation {
            path: at.clone(),
            version: (2, 40, 1),
        };
        let found = super::git_found(std::thread::spawn(move || Ok(found))).unwrap();
        assert_eq!((found.path, found.version), (at, (2, 40, 1)));

        let old = super::git_found(std::thread::spawn(|| {
            Err(CoreError::new(ErrorKind::GitTooOld, "too old"))
        }));
        let old = old.unwrap_err();
        assert_eq!(
            (old.kind, old.message.as_str()),
            (ErrorKind::GitTooOld, "too old")
        );

        let missing = super::git_found(std::thread::spawn(|| panic!("lookup"))).unwrap_err();
        assert_eq!(missing.kind, ErrorKind::GitMissing);
        assert_eq!(
            missing.message,
            "Git was not found. GitPerseus needs Git 2.35 or newer."
        );
        assert_eq!((missing.detail, missing.log_entry.is_none()), (None, true));
    }
}
