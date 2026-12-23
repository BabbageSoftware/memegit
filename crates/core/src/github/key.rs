//! The app's own SSH key pair: `memegit_ed25519` and `memegit_ed25519.pub` in a folder of
//! the app's (next to its settings), the folder mode `0700`, the private key `0600`. Made
//! by `/usr/bin/ssh-keygen -t ed25519` with no passphrase and the comment `memegit`;
//! never made over an existing file.

use std::path::{Path, PathBuf};

use crate::platform::github as os;
use crate::{CoreError, ErrorKind, Result};

/// The key's folder, inside the app's configuration folder.
pub const KEY_FOLDER: &str = "ssh";

/// The private key's file name; the public key adds `.pub`.
pub const KEY_FILE: &str = "memegit_ed25519";

/// The key's comment.
const COMMENT: &str = "memegit";

/// The longest public key file read.
const MAX_PUBLIC: u64 = 4096;

pub const EXISTS: &str = "memegit already has an SSH key. Remove it first to make a new one.";

/// The private key's path in `dir`.
pub fn private_path(dir: &Path) -> PathBuf {
    dir.join(KEY_FILE)
}

/// The public key's path in `dir`.
pub fn public_path(dir: &Path) -> PathBuf {
    dir.join(format!("{KEY_FILE}.pub"))
}

/// Whether the private key is in `dir`, as a file (a link does not count).
pub fn exists(dir: &Path) -> bool {
    std::fs::symlink_metadata(private_path(dir)).is_ok_and(|m| m.is_file())
}

fn io(message: impl Into<String>, e: std::io::Error) -> CoreError {
    CoreError {
        kind: ErrorKind::Io,
        message: message.into(),
        detail: Some(e.to_string()),
        log_entry: None,
    }
}

/// Makes the key pair in `dir` (created with mode `0700` when missing) and returns the
/// public key's line. Refused, touching nothing, when either file is there already or
/// `dir` is a link.
pub fn generate(dir: &Path) -> Result<String> {
    let (private, public) = (private_path(dir), public_path(dir));
    if std::fs::symlink_metadata(&private).is_ok() || std::fs::symlink_metadata(&public).is_ok() {
        return Err(CoreError::new(ErrorKind::Busy, EXISTS));
    }
    os::private_folder(dir)
        .map_err(|e| io("Could not create memegit's folder for its SSH key.", e))?;
    os::ssh_keygen_ed25519(&private, COMMENT)?;
    let line = (|| -> Result<String> {
        os::owner_only(&private, 0o600)
            .map_err(|e| io("Could not make the new SSH key private.", e))?;
        read_public(&public)
    })();
    if line.is_err() {
        let _ = remove(dir);
    }
    line
}

/// The public key's one line, checked to be an ed25519 key.
fn read_public(public: &Path) -> Result<String> {
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(public)
        .and_then(|f| f.take(MAX_PUBLIC).read_to_string(&mut text))
        .map_err(|e| io("Could not read the new public key.", e))?;
    let line = text.trim().to_string();
    if !line.starts_with("ssh-ed25519 ") || line.contains(['\n', '\r']) {
        return Err(CoreError::new(
            ErrorKind::Internal,
            "ssh-keygen made a public key memegit does not recognise.",
        ));
    }
    Ok(line)
}

/// The key's SHA-256 fingerprint (`SHA256:…`); `None` when there is no key.
pub fn fingerprint(dir: &Path) -> Result<Option<String>> {
    if !exists(dir) {
        return Ok(None);
    }
    os::ssh_key_fingerprint(&public_path(dir)).map(Some)
}

/// Deletes both files of the key pair; a file already gone is not an error.
pub fn remove(dir: &Path) -> Result<()> {
    for path in [private_path(dir), public_path(dir)] {
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io("Could not delete memegit's SSH key.", e)),
        }
    }
    Ok(())
}

/// The title the key gets on GitHub: `memegit (YYYY-MM-DD)`, today's local date.
pub fn title() -> String {
    format!("memegit ({})", os::local_date())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A key folder inside a fresh temporary folder, its path holding a space as the
    /// app's does (`Application Support`).
    fn key_dir() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Application Support").join("ssh");
        std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
        (tmp, dir)
    }

    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn generates_an_ed25519_pair_with_private_modes() {
        let (_tmp, dir) = key_dir();
        let line = generate(&dir).unwrap();
        assert!(line.starts_with("ssh-ed25519 "), "{line}");
        assert!(line.ends_with(" memegit"), "{line}");
        assert!(exists(&dir));
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&private_path(&dir)), 0o600);
        let private = std::fs::read_to_string(private_path(&dir)).unwrap();
        assert!(private.starts_with("-----BEGIN OPENSSH PRIVATE KEY-----"));
        // No passphrase: ssh-keygen can read the public half back without one.
        let fp = fingerprint(&dir).unwrap().unwrap();
        assert!(fp.starts_with("SHA256:") && fp.len() > 20, "{fp}");
    }

    #[test]
    fn an_existing_folder_is_made_private() {
        let (_tmp, dir) = key_dir();
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        generate(&dir).unwrap();
        assert_eq!(mode(&dir), 0o700);
    }

    #[test]
    fn never_overwrites_an_existing_key() {
        let (_tmp, dir) = key_dir();
        generate(&dir).unwrap();
        let before = std::fs::read(private_path(&dir)).unwrap();
        let err = generate(&dir).unwrap_err();
        assert_eq!(err.message, EXISTS);
        assert_eq!(std::fs::read(private_path(&dir)).unwrap(), before);

        // A public half alone blocks it too.
        let (_tmp2, other) = key_dir();
        std::fs::create_dir(&other).unwrap();
        std::fs::write(public_path(&other), "mine").unwrap();
        assert_eq!(generate(&other).unwrap_err().message, EXISTS);
        assert_eq!(
            std::fs::read_to_string(public_path(&other)).unwrap(),
            "mine"
        );
        assert!(!exists(&other));
    }

    #[test]
    fn removal_deletes_both_files() {
        let (_tmp, dir) = key_dir();
        generate(&dir).unwrap();
        remove(&dir).unwrap();
        assert!(!private_path(&dir).exists() && !public_path(&dir).exists());
        assert_eq!(fingerprint(&dir).unwrap(), None);
        remove(&dir).unwrap();
    }

    #[test]
    fn a_linked_key_does_not_count() {
        let (tmp, dir) = key_dir();
        std::fs::create_dir(&dir).unwrap();
        let elsewhere = tmp.path().join("elsewhere");
        std::fs::write(&elsewhere, "x").unwrap();
        std::os::unix::fs::symlink(&elsewhere, private_path(&dir)).unwrap();
        assert!(!exists(&dir));
        assert_eq!(generate(&dir).unwrap_err().message, EXISTS);
    }

    #[test]
    fn the_title_has_the_date() {
        let t = title();
        let date = t
            .strip_prefix("memegit (")
            .unwrap()
            .strip_suffix(')')
            .unwrap();
        let parts: Vec<&str> = date.split('-').collect();
        assert_eq!(
            parts.iter().map(|p| p.len()).collect::<Vec<_>>(),
            [4, 2, 2],
            "{t}"
        );
    }
}
