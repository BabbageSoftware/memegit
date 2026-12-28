compile_error!("perseus: Linux is not ported yet (stream S1).");

// Linux's half of the platform contract (port-spec section 3). `mod.rs` reaches every item
// below as `os::…` (the list is a grep of `os::` in `mod.rs` and its tests); until each
// exists, the build stops on Linux alone. Each item's contract is the doc comment of the
// `mod.rs` code that uses it.
//
// Re-export from unix.rs (`pub(super) use super::unix::{…};`, as macos.rs does):
// - processes: Tree (with `adopt(pid, Spawned)` and the methods ask_to_end, end,
//   has_live_member, hang_up_session, kill_session, session_has_live_member),
//   lead_own_group, lead_own_group_std, spawn_login_shell, child_exited,
//   wait_child_exited, process_alive, at_exit, no_console, no_console_tokio;
// - terminal: PtyFd (read_within, read_or_woken, Write), pty_reader_fd, pty_writer_fd,
//   Waker, Wake, wake, wake_pipe, EXIT_DRAIN_WAIT, drop_master;
// - prompt transport: Listener (accept), Stream (Read, Write, set_read_timeout,
//   set_write_timeout), MAX_SOCKET_PATH (107 on Linux), listen, connect,
//   peer_is_same_user (SO_PEERCRED, already written), prompt_endpoint, listener_gone
//   (unix.rs: always false);
// - files: make_private_dir, create_private_dir, write_private_file, dir_identity,
//   is_executable, set_executable, make_symlink, program_in, canonical, same_path,
//   path_starts_with, extra_name_rule, stat_fields, replace_keeping_attributes,
//   rename_over;
// - other: random_bytes, process_env, no_answer_program, COPY_PROGRAM, CAT_PROGRAM,
//   SED_PROGRAM, NULL_DEVICE, no_hooks_path, shell_word_path, record_native_crashes
//   (nothing: unix.rs), module_base (None: unix.rs).
// - repository rules (stream W-E): compares_executable_bit, working_file_executable,
//   LINKS_MAY_BE_FILES, MAKING_LINKS_MAY_BE_REFUSED, canonical_starts_with, canonical_same,
//   listed_path_matches, NAME_SEPARATORS, listed_path_allowed, env_name_key,
//   identity_path_rule, REFUSES_WITHOUT_HOOKS_PATH.
//
// Linux's own:
// - OS_NAME = "linux";
// - UNDO_KEYS = "Ctrl+Z";
// - git_candidates: unix::git_candidates_with(&["/usr/local/bin/git", "/usr/bin/git"]);
// - user_shell: $SHELL, else the account's shell (getpwuid_r(geteuid())->pw_shell), else
//   /bin/sh; terminal_shell: user_shell with -l. (`shell_or_default` is reached only by
//   a macOS-only test; Linux need not have it.)
// - process_start_time: /proc/self/stat field 22 (after the last ')') / _SC_CLK_TCK, plus
//   btime from /proc/stat;
// - open_no_follow: openat2 with RESOLVE_NO_SYMLINKS, falling back to an O_NOFOLLOW walk
//   on ENOSYS, EPERM or EINVAL (remembered in a OnceLock);
// - writable: access(W_OK); copy_attributes: user.* and system.posix_acl_access xattrs;
// - app_local_dir: Tauri's `app_local_data_dir` (`dirs::data_local_dir`):
//   `$XDG_DATA_HOME` when it is a full path, else `~/.local/share`, joined with
//   `com.gitperseus.app`;
// - prompt_parent_dir: $XDG_RUNTIME_DIR when it is a 0700 folder of this user, else
//   temp_dir(); key_parent: the settings folder.
// unix.rs's all_pids already reads /proc off macOS.
//
// Inherited from S0 (not done there, because it would change macOS):
// - `name_lossy` (port-spec 2.9 "Non-UTF-8 names", 3.2 row `read/mod.rs:36`, rule R1):
//   mark a path from Git whose bytes were not UTF-8 in the status and diff answers
//   (`read/mod.rs` `lossy`, the answer types, `src/ipc/bindings.ts`), and refuse every
//   action on such a path. Not done in S0: on macOS the index can hold a non-UTF-8 name
//   from a commit made elsewhere, and refusing it would change what macOS does today, so
//   decide with the owner whether the refusal is Linux-only or for every system.
// - The tests that use the probe (`EnvSource::from_shell`, `login_shell_env_from`) are
//   `cfg(unix)` already in the code; `crates/core/tests/it/runner.rs` calls them (S5).
