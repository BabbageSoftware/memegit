//! The core's integration tests, one test program: one build and one link for all of
//! them, in place of one program per file. Run one file's tests with
//! `cargo test -p memegit-core --test it <module>::`.
//!
//! A file whose tests need a process of their own (they set this process's environment,
//! end every child of the process, count its open descriptors, or need the automatic
//! resolution library's one parse cache to themselves) stays a program of its own beside
//! this one: `exit.rs`, `active_remote_global.rs`, `undo_remote_global.rs`, `terminal.rs`
//! and `auto_resolve_cache.rs`. Everything else lives here: a new file is
//! one `mod` line below.

#[path = "../common/mod.rs"]
mod common;

mod active_remote;
mod auto_resolve;
mod auto_resolve_accept;
mod auto_resolve_cancel;
mod auto_resolve_git;
mod auto_resolve_guards;
mod auto_resolve_write;
mod background_fetch;
mod branch_ops;
mod branch_push_pull;
mod conflict_ops;
mod conflict_sides;
mod cpu_time;
mod diff;
mod file_history;
mod first_remote;
mod flow_ops;
mod flow_plan;
mod forecast;
mod graph;
mod graph_run;
mod helpers;
mod history_ops;
mod history_search;
mod index_ops;
mod merge_tool;
mod net_runs;
mod patch;
mod preview;
mod progress;
mod prompt;
mod pull_ops;
mod read_refs;
mod rebase_interactive;
mod refs_timing;
mod remote_add;
mod remote_manage;
mod remote_ops;
mod repo;
mod reset_to;
mod runner;
mod sign_in_hub;
mod sign_in_plan;
mod ssh_identity;
mod stash_ops;
mod status;
mod steps;
mod submodule_recurse;
mod sync;
mod tag_ops;
mod undo_files;
mod undo_mixed;
mod undo_refs;
mod upstream;
mod watch;
mod worktree_ops;
mod worktrees_read;
