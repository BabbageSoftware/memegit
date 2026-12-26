compile_error!("memegit: Windows is not ported yet (stream S2).");

// What the GitHub sign-in needs of Windows (port-spec 2.10, 2.12-2.14), reached from
// `github/mod.rs` as `os::…`:
// - ssh_keygen_program: Windows' OpenSSH, else Git for Windows' own;
// - ssh_keygen_env: SystemRoot and SystemDrive, copied into its otherwise empty
//   environment (port-spec B19);
// - open_in_browser: ShellExecuteW, never cmd; not compiled into tests;
// - copy_text: the Win32 clipboard; not compiled into tests;
// - SystemStore (the Credential Manager store) and STORE_NAME ("Windows Credential
//   Manager");
// - private_folder and owner_only (protected DACLs), local_date (GetLocalTime).
