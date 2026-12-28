compile_error!("perseus: Linux is not ported yet (stream S1).");

// What the GitHub sign-in needs of Linux (port-spec 2.13, 2.14), reached from
// `github/mod.rs` as `os::…`:
// - ssh_keygen_program (/usr/bin/ssh-keygen), ssh_keygen_env (nothing);
// - open_in_browser: /usr/bin/xdg-open; not compiled into tests;
// - copy_text: wl-copy, xclip or xsel by absolute path, the code on standard input; not
//   compiled into tests;
// - SystemStore (the Secret Service store) and STORE_NAME ("the system keyring");
// - private_folder, owner_only, local_date re-exported from `unix.rs`.
