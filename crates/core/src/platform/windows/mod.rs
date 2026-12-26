compile_error!("memegit: Windows is not ported yet (stream S2).");

// Windows' half of the platform contract (port-spec sections 2 and 3). `mod.rs` reaches
// every item below as `os::…`; until each exists, the build stops on Windows alone. Each
// item's contract is the doc comment of the `mod.rs` wrapper that uses it. Planned files:
// fs.rs, acl.rs, process.rs, pty.rs, pipe.rs, env.rs (port-spec 3.1).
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
// - Processes: Tree (a job object; constructed from the child's handle, so `Tree::led_by`
//   changes signature here), process_start_time (GetProcessTimes), process_alive
//   (OpenProcess), child_exited / wait_child_exited (WaitForSingleObject), lead_own_group /
//   lead_own_group_std (CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | CREATE_SUSPENDED),
//   no_console / no_console_tokio (CREATE_NO_WINDOW), at_exit.
// - Environment: process_env (upper-cased keys), user_shell / spawn_login_shell (no probe:
//   login_shell_env returns process_env), terminal_shell (pwsh, powershell, %ComSpec%).
// - Terminal: PtyFd, pty_fd, wake_pipe (event-based, never a timer).
// - Prompt transport: Listener, Stream, MAX_SOCKET_PATH, listen, connect,
//   peer_is_same_user (named pipe, DACL, client token SID), prompt_endpoint (a pipe name
//   with 128 random bits), prompt_parent_dir, make_private_dir, create_private_dir,
//   write_private_file (protected DACLs).
// - Programs: no_answer_program (the askpass helper with no socket variable),
//   COPY_PROGRAM / CAT_PROGRAM / SED_PROGRAM (as Git's sh sees them), random_bytes
//   (BCryptGenRandom), key_parent (the local data folder).
