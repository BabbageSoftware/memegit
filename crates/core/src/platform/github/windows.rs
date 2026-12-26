compile_error!("memegit: Windows is not ported yet (stream S2).");

// What the GitHub sign-in needs of Windows (port-spec 2.10, 2.12-2.14), reached from
// `github/mod.rs` as `os::…`: SSH_KEYGEN (Windows' OpenSSH, else Git for Windows' own),
// open_in_browser (ShellExecuteW, never cmd; not compiled into tests), copy_text (the
// Win32 clipboard; not compiled into tests), the Credential Manager store, private_folder
// and owner_only (protected DACLs), local_date (GetLocalTime).
// Also: SystemStore (the Credential Manager store) and STORE_NAME
// ("Windows Credential Manager"), used by the app and by the store's sentences.
