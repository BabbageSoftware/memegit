compile_error!("memegit: Windows is not ported yet (stream S2).");

// Windows' half of the platform contract (port-spec sections 2 and 3). `mod.rs` reaches
// every item below as `os::…`; until each exists, the build stops on Windows alone. Each
// item's contract is the doc comment of the `mod.rs` wrapper that calls it. The planned
// files: fs.rs, acl.rs, process.rs, pty.rs, pipe.rs, env.rs (port-spec 3.1).
//
// Locating Git: git_candidates (PATH + git.exe, Program Files, LocalAppData, the
// registry, scoop), is_executable (a regular file ending in .exe, nothing else).
// Files: open_no_follow (final-path compare), writable (read-only attribute, then the
// ACL), copy_attributes (Ok(()): the replace keeps them), set_executable (Ok(())),
// make_symlink (CreateSymbolicLinkW), dir_identity (volume serial + file index).
// Processes: process_start_time (GetProcessTimes), process_alive (OpenProcess),
// child_exited / wait_child_exited (WaitForSingleObject), lead_own_group /
// lead_own_group_std (CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | CREATE_SUSPENDED),
// terminate_group / kill_group / group_has_live_member and the session forms
// (TerminateJobObject, ActiveProcesses), at_exit.
// Terminal: PtyFd, pty_fd, wake_pipe (event-based, never a timer).
// Login shell: user_shell and spawn_login_shell are not used (no probe on Windows).
// Prompt transport: Listener, Stream, MAX_SOCKET_PATH, listen, connect,
// peer_is_same_user (named pipe, DACL, client token SID), make_private_dir,
// create_private_dir, write_private_file (protected DACLs).
// Other: NO_ANSWER (the askpass helper with no socket variable), random_bytes
// (BCryptGenRandom).
