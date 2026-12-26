compile_error!("memegit: Linux is not ported yet (stream S1).");

// Linux's half of the platform contract (port-spec section 3). `mod.rs` reaches every item
// below as `os::…`; until each exists, the build stops on Linux alone. Shared Unix items
// are re-exported from `unix.rs` (`pub(super) use super::unix::{…};`, as `macos.rs` does);
// the rest is Linux's own. Each item's contract is the doc comment of the `mod.rs` wrapper
// that calls it.
//
// Re-exported from unix.rs: Listener, Stream, MAX_SOCKET_PATH (107 on Linux), NO_ANSWER,
// PtyFd, pty_fd, wake_pipe, at_exit, child_exited, wait_child_exited, connect, listen,
// peer_is_same_user (SO_PEERCRED), create_private_dir, make_private_dir,
// write_private_file, dir_identity, is_executable, set_executable, make_symlink,
// process_alive, random_bytes (getentropy), spawn_login_shell, lead_own_group,
// lead_own_group_std, terminate_group, kill_group, group_has_live_member,
// hang_up_session, kill_session, session_has_live_member, user_shell.
//
// Linux's own: git_candidates (PATH, then /usr/local/bin/git, /usr/bin/git), the shell
// default (the account's shell from getpwuid_r, else /bin/sh), process_start_time
// (/proc/self/stat field 22 + btime), open_no_follow (openat2 RESOLVE_NO_SYMLINKS, with
// the walk fallback), writable (access W_OK), copy_attributes (user.* and the POSIX ACL
// xattrs).
