compile_error!("memegit: Linux is not ported yet (stream S1).");

// Linux's half of the platform contract (port-spec section 3). `mod.rs` reaches every item
// below as `os::…`; until each exists, the build stops on Linux alone. Each item's contract
// is the doc comment of the `mod.rs` wrapper that uses it.
//
// Re-export from unix.rs (`pub(super) use super::unix::{…};`, as macos.rs does):
// Tree, Listener, Stream, MAX_SOCKET_PATH (107 on Linux), PtyFd, pty_fd, wake_pipe,
// at_exit, child_exited, wait_child_exited, connect, listen, peer_is_same_user
// (SO_PEERCRED, already written), create_private_dir, make_private_dir,
// write_private_file, dir_identity, is_executable, set_executable, make_symlink,
// process_alive, random_bytes, spawn_login_shell, lead_own_group, lead_own_group_std,
// no_answer_program, COPY_PROGRAM, CAT_PROGRAM, SED_PROGRAM, NULL_DEVICE, no_hooks_path,
// canonical, same_path, path_starts_with, extra_name_rule, stat_fields, shell_word_path,
// prompt_endpoint, process_env, program_in, replace_keeping_attributes, rename_over,
// no_console, no_console_tokio.
//
// Linux's own:
// - OS_NAME = "linux";
// - git_candidates: unix::git_candidates_with(&["/usr/local/bin/git", "/usr/bin/git"]);
// - user_shell: $SHELL, else the account's shell (getpwuid_r(geteuid())->pw_shell), else
//   /bin/sh; terminal_shell: user_shell with -l;
// - process_start_time: /proc/self/stat field 22 (after the last ')') / _SC_CLK_TCK, plus
//   btime from /proc/stat;
// - open_no_follow: openat2 with RESOLVE_NO_SYMLINKS, falling back to an O_NOFOLLOW walk
//   on ENOSYS, EPERM or EINVAL (remembered in a OnceLock);
// - writable: access(W_OK); copy_attributes: user.* and system.posix_acl_access xattrs;
// - prompt_parent_dir: $XDG_RUNTIME_DIR when it is a 0700 folder of this user, else
//   temp_dir(); key_parent: the settings folder.
// unix.rs's all_pids already reads /proc off macOS.
