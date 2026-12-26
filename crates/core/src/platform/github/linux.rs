compile_error!("memegit: Linux is not ported yet (stream S1).");

// What the GitHub sign-in needs of Linux (port-spec 2.13, 2.14), reached from
// `github/mod.rs` as `os::…`: SSH_KEYGEN (/usr/bin/ssh-keygen), open_in_browser
// (/usr/bin/xdg-open, not compiled into tests), copy_text (wl-copy, xclip or xsel by
// absolute path, the code on standard input; not compiled into tests), the
// Secret Service store, and private_folder, owner_only, local_date re-exported from
// `unix.rs`.
// Also: SystemStore (the Secret Service store) and STORE_NAME ("the system
// keyring"), used by the app and by the store's sentences.
