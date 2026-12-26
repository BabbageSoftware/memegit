compile_error!("memegit: Windows is not ported yet (stream S2).");

// Windows' half of the platform contract (port-spec sections 2 and 3). `mod.rs` reaches
// every item below as `os::…` (the list is a grep of `os::` in `mod.rs` and its tests);
// until each exists, the build stops on Windows alone. Each item's contract is the doc
// comment of the `mod.rs` code that uses it. Planned files: fs.rs, acl.rs, process.rs,
// pty.rs, pipe.rs, env.rs (port-spec 3.1). `mod.rs` needs no change for Windows except
// what the report of S0 lists (prompt_listen's folder step).
//
// - OS_NAME = "windows"; NULL_DEVICE = "NUL".
// - Locating Git: git_candidates (PATH + git.exe, Program Files, LocalAppData, the
//   registry, scoop), is_executable (a regular file ending in .exe, nothing else),
//   program_in (PATHEXT).
// - Files and paths: open_no_follow (final-path compare), writable (read-only attribute,
//   then the ACL), copy_attributes (Ok(()): the replace keeps them),
//   replace_keeping_attributes (ReplaceFileW, with retries), rename_over (MoveFileExW,
//   with retries), set_executable (Ok(())), make_symlink (CreateSymbolicLinkW),
//   dir_identity (volume serial + file index), stat_fields (no ino/uid/gid), canonical
//   (no \\?\ prefix), same_path / path_starts_with (ignoring case), extra_name_rule
//   (Git's is_valid_win32_path and is_ntfs_dotgit), shell_word_path (`/` separators),
//   no_hooks_path (the private empty folder).
// - Processes: Tree, made by `Tree::adopt(pid, Spawned)` right after the spawn (Spawned
//   carries the tokio, std or portable-pty child, so its handle: make the job, assign the
//   child, resume its main thread; must not fail outward: fall back to a tree of the one
//   process), with the methods ask_to_end and end (TerminateJobObject), has_live_member
//   (ActiveProcesses > 0), hang_up_session (nothing), kill_session (TerminateJobObject),
//   session_has_live_member; process_start_time (GetProcessTimes), process_alive
//   (OpenProcess), child_exited / wait_child_exited (WaitForSingleObject),
//   lead_own_group / lead_own_group_std (CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP |
//   CREATE_SUSPENDED), no_console / no_console_tokio (CREATE_NO_WINDOW), at_exit.
// - Environment: process_env (upper-cased keys; `login_shell_env` already answers with it
//   on Windows), terminal_shell (pwsh, powershell, %ComSpec%). user_shell,
//   spawn_login_shell and shell_or_default are Unix-only and not needed.
// - Terminal: PtyFd (read_within, read_or_woken, Write), pty_fd, Waker, Wake, wake,
//   wake_pipe (event-based, never a timer).
// - Prompt transport: Listener (accept -> (Stream, _)), Stream (Read, Write,
//   set_read_timeout, set_write_timeout), MAX_SOCKET_PATH, listen, connect,
//   peer_is_same_user (named pipe, DACL, client token SID), prompt_endpoint (a pipe name
//   with 128 random bits), prompt_parent_dir, make_private_dir, create_private_dir,
//   write_private_file (protected DACLs).
// - Programs: no_answer_program (the askpass helper with no socket variable),
//   COPY_PROGRAM / CAT_PROGRAM / SED_PROGRAM (as Git's sh sees them), random_bytes
//   (BCryptGenRandom), key_parent (the local data folder).
//
// Inherited from S0 (not done there, because each would change macOS or touch a file only
// Windows needs changed):
// - `steps/files.rs:2502` (`differs_by_times`): compare the executable bit only when
//   `core.fileMode` is true (port-spec 2.8). Put the choice behind `os::` so macOS keeps
//   comparing: a macOS repository may set core.fileMode=false, and S0 kept today's check.
// - `steps/files.rs:1619` (`write_one`): `make_symlink` only when `core.symlinks` is true,
//   else write the target bytes as a file (port-spec 2.8); behind `os::` for the same
//   reason.
// - `src-tauri/src/state.rs:878-882` (`github_key_dir`): the key folder through
//   `platform::key_parent(config, local_data)`; AppState has no local data folder yet
//   (port-spec 2.14 "Key folder (H6)").
// - `write/worktree_ops.rs` `linked_at`: Git prints `C:/…` worktree paths; the byte compare
//   (rule R1) needs a Windows form that stays byte-exact on Unix (port-spec 2.9).
// - `repo.rs` `resolve_inside`: `strip_prefix` of the canonical path is case-sensitive;
//   Windows needs a case-insensitive strip (port-spec 2.9, rule R2).
// - `write/net.rs` `sign_in_plan` returns None when `no_hooks_path` fails and the run then
//   starts plain without a word; on Windows refuse with a notice the person sees
//   (`SignInNotice`) instead, carrying "memegit's empty hooks folder is not empty: <path>"
//   (port-spec 2.15).
// - `platform/mod.rs`'s `use std::io::Read;` may go unused once Windows' items are in: if
//   clippy says so on Windows, gate it (or the code that reads) with `cfg(unix)` rather
//   than remove it, so macOS builds the same.
