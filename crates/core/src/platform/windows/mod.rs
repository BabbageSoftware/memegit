//! Windows' half of the platform contract (port-spec sections 2 and 3). `platform/mod.rs`
//! reaches every item below as `os::…`; each item's contract is the doc comment of the
//! `platform/mod.rs` code that uses it. Every item a file supplies is declared
//! `pub(in crate::platform)` there and re-exported here, as `macos.rs` re-exports `unix.rs`,
//! so a missing or renamed item is a compile error on Windows alone.
//!
//! - This file: `OS_NAME` ("windows"), `NULL_DEVICE` ("NUL").
//! - `env.rs`, programs and the environment: `git_candidates` (`PATH` + `git.exe`, Program
//!   Files, LocalAppData Programs, the registry's Git for Windows `InstallPath`, scoop),
//!   `is_executable` (a regular file ending in `.exe`, nothing else), `program_in`
//!   (`PATHEXT`), `process_env` (upper-cased names; `login_shell_env` answers with it on
//!   Windows), `terminal_shell` (pwsh, powershell, `%ComSpec%`), `no_answer_program` (the
//!   askpass helper with no socket variable), `COPY_PROGRAM` / `CAT_PROGRAM` / `SED_PROGRAM`
//!   (as Git for Windows' `sh` sees them), `random_bytes` (`BCryptGenRandom`), `key_parent`
//!   (the local data folder), `app_local_dir` (`%LOCALAPPDATA%\com.gitperseus.app`).
//! - `fs.rs`, files and paths: `open_no_follow` (link and junction tags refused, other
//!   reparse points read through their filter, final-path compare), `writable` (read-only
//!   attribute, then the ACL), `copy_attributes` (nothing: the replace keeps them),
//!   `replace_keeping_attributes` (`ReplaceFileW`, with retries), `rename_over`
//!   (`MoveFileExW`, with retries), `set_executable` (nothing), `make_symlink`
//!   (`CreateSymbolicLinkW` through std), `dir_identity` (volume serial + file index),
//!   `stat_fields` (no inode, owner or group), `canonical` (no `\\?\` prefix), `same_path` /
//!   `path_starts_with` (ignoring case), `extra_name_rule` (Git's `is_valid_win32_path` and
//!   `is_ntfs_dotgit`), `shell_word_path` (`/` separators), `no_hooks_path` (the private empty
//!   folder).
//! - `rules.rs`: the text work behind `fs.rs` and `env.rs` (names, case-blind comparison, the
//!   `\\?\` prefix, retries, `PATHEXT`), compiled into the tests on every system.
//! - `crash.rs`, the crash log's native-crash line: `record_native_crashes`
//!   (`SetUnhandledExceptionFilter`, writing to a handle opened in advance; the main thread's
//!   id and the image's size at install; `GetCurrentThreadStackLimits`, the context's stack
//!   pointer and `VirtualQuery` over the stack at the crash), `module_base`
//!   (`GetModuleHandleW(NULL)`); `crash_line.rs` builds the line and picks the
//!   return-address candidates without allocating, compiled into the tests on every system.
//! - `acl.rs`, owner-only folders and files (protected DACLs): `make_private_dir`,
//!   `create_private_dir`, `write_private_file`.
//! - `pipe.rs`, the prompt transport (a named pipe, a DACL for this user, the client's
//!   identity checked): `Listener` (`accept -> (Stream, _)`), `Stream` (`Read`, `Write`,
//!   `set_read_timeout`, `set_write_timeout`), `MAX_SOCKET_PATH`, `listen`, `connect`,
//!   `peer_is_same_user`, `prompt_endpoint` (a pipe name with 128 random bits),
//!   `prompt_parent_dir`, `listener_gone` (the error `accept` gives once the pipe can serve no
//!   one again).
//! - `process.rs`, processes: `Tree` (made by `Tree::adopt(pid, Spawned)` right after the
//!   spawn: a job object, the child assigned, its main thread resumed; never fails outward),
//!   with `ask_to_end` and `end` (`TerminateJobObject`), `has_live_member`
//!   (`ActiveProcesses > 0`), `hang_up_session` (nothing), `kill_session`,
//!   `session_has_live_member`; `process_start_time` (`GetProcessTimes`), `process_alive`
//!   (`OpenProcess`), `child_exited` / `wait_child_exited` (`WaitForSingleObject`),
//!   `lead_own_group` / `lead_own_group_std` (`CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP |
//!   CREATE_SUSPENDED`), `no_console` / `no_console_tokio` (`CREATE_NO_WINDOW`), `at_exit`.
//! - `pty.rs`, the terminal (event-based, never a timer): `PtyFd` (`read_within`,
//!   `read_or_woken`, `Write`), `pty_reader_fd`, `pty_writer_fd`, `Waker`, `Wake`, `wake`,
//!   `wake_pipe`, `EXIT_DRAIN_WAIT`, `drop_master`.
//! - `repo.rs`: the Windows forms of the repository rules shared code asks for (stream W-E),
//!   re-exported whole.
//!
//! Unix only, not needed here: `user_shell`, `spawn_login_shell`, `shell_or_default`.
//!
//! Inherited from S0, done in stream W-E (shared code; each would change macOS or touch a
//! file only Windows needs changed):
//! - `steps/files.rs` `differs_by_times`: compare the executable bit only when
//!   `core.fileMode` is true (port-spec 2.8), behind `os::` so macOS keeps comparing.
//! - `steps/files.rs` `write_one`: `make_symlink` only when `core.symlinks` is true, else
//!   write the target bytes as a file (port-spec 2.8), behind `os::` for the same reason.
//! - `src-tauri/src/state.rs` `github_key_dir`: the key folder through
//!   `platform::key_parent(config, local_data)` (port-spec 2.14 "Key folder (H6)").
//! - `write/worktree_ops.rs` `linked_at`: Git prints `C:/…` worktree paths; the byte compare
//!   (rule R1) needs a Windows form that stays byte-exact on Unix (port-spec 2.9).
//! - `repo.rs` `resolve_inside`: `strip_prefix` of the canonical path is case-sensitive;
//!   Windows needs a case-insensitive strip (port-spec 2.9, rule R2).
//! - `write/net.rs` `sign_in_plan` returns None when `no_hooks_path` fails and the run then
//!   starts plain without a word; on Windows refuse with a notice the person sees
//!   (`SignInNotice`) instead, carrying "GitPerseus's empty hooks folder is not empty: <path>"
//!   (port-spec 2.15).

mod acl;
mod crash;
mod crash_line;
mod env;
mod fs;
mod pipe;
mod process;
mod pty;
mod repo;
mod rules;

pub(super) use self::acl::{create_private_dir, make_private_dir, write_private_file};
pub(super) use self::crash::{module_base, record_native_crashes};
pub(super) use self::env::{
    CAT_PROGRAM, COPY_PROGRAM, SED_PROGRAM, app_local_dir, git_candidates, is_executable,
    key_parent, no_answer_program, process_env, program_in, random_bytes, terminal_shell,
};
pub(super) use self::fs::{
    canonical, copy_attributes, dir_identity, extra_name_rule, make_symlink, no_hooks_path,
    open_no_follow, path_starts_with, rename_over, replace_keeping_attributes, same_path,
    set_executable, shell_word_path, stat_fields, writable,
};
pub(super) use self::pipe::{
    Listener, MAX_SOCKET_PATH, Stream, connect, listen, listener_gone, peer_is_same_user,
    prompt_endpoint, prompt_parent_dir,
};
pub(super) use self::process::{
    Tree, at_exit, child_exited, lead_own_group, lead_own_group_std, no_console, no_console_tokio,
    process_alive, process_start_time, wait_child_exited,
};
pub(super) use self::pty::{
    EXIT_DRAIN_WAIT, PtyFd, Wake, Waker, drop_master, pty_reader_fd, pty_writer_fd, wake, wake_pipe,
};
// What W-E's file supplies is not fixed by `platform/mod.rs` alone; whatever it declares
// `pub(in crate::platform)` is reached as `os::…`.
pub(super) use self::repo::*;

/// [`super::OS_NAME`] on this system.
pub(super) const OS_NAME: &str = "windows";

/// [`super::NULL_DEVICE`]: `NUL`, the null device as Git for Windows accepts it in a path.
pub(super) const NULL_DEVICE: &str = "NUL";
