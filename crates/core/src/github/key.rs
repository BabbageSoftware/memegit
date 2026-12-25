//! The app's own SSH key pair: `memegit_ed25519` and `memegit_ed25519.pub` in a folder of
//! the app's (next to its settings), the folder mode `0700`, the private key `0600`. Made
//! by `/usr/bin/ssh-keygen -t ed25519` with no passphrase and the comment `memegit`;
//! never made over an existing key.
//!
//! A new pair is made under pending names (`memegit_ed25519.new`, `.new.pub`) and takes
//! the key's names only by [`commit`], once GitHub has accepted its public half. So a
//! file at the key's name is the app's record that a key was made and added: the runner
//! offers that one and nothing else. A pending pair is never offered; [`discard`] (or
//! the next [`generate`]) deletes it.

use std::path::{Path, PathBuf};

use crate::platform::github as os;
use crate::{CoreError, ErrorKind, Result};

/// The key's folder, inside the app's configuration folder.
pub const KEY_FOLDER: &str = "ssh";

/// The private key's file name; the public key adds `.pub`.
pub const KEY_FILE: &str = "memegit_ed25519";

/// The pending pair's private key's file name; its public key adds `.pub`.
const PENDING_FILE: &str = "memegit_ed25519.new";

/// The key's comment.
const COMMENT: &str = "memegit";

/// The longest public key file read.
const MAX_PUBLIC: u64 = 4096;

pub const EXISTS: &str = "memegit already has an SSH key. Remove it first to make a new one.";

/// Said when a key GitHub accepted could not be put in place: it is listed there, unused.
/// The same sentence as the GitHub section's after a removal.
pub const STILL_LISTED: &str =
    "The key is still listed on GitHub. Delete it there: github.com/settings/keys.";

/// The private key's path in `dir`.
pub fn private_path(dir: &Path) -> PathBuf {
    dir.join(KEY_FILE)
}

/// The public key's path in `dir`.
pub fn public_path(dir: &Path) -> PathBuf {
    dir.join(format!("{KEY_FILE}.pub"))
}

/// The pending private key's path in `dir`.
pub fn pending_private_path(dir: &Path) -> PathBuf {
    dir.join(PENDING_FILE)
}

fn pending_public_path(dir: &Path) -> PathBuf {
    dir.join(format!("{PENDING_FILE}.pub"))
}

/// Whether the committed private key is in `dir`, as a file (a link does not count).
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

/// Deletes `path`; one already gone is not an error.
fn remove_file(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Makes a pending key pair in `dir` (created with mode `0700` when missing) and returns
/// its public key's line; [`commit`] puts it in place, [`discard`] deletes it. Refused,
/// touching nothing, when the private key is there already (even as a link). A public
/// half alone is not a key (a commit stopped between its two renames) and is deleted. A
/// pending pair left from before is replaced. On any failure nothing of the new pair is
/// left.
pub fn generate(dir: &Path) -> Result<String> {
    if std::fs::symlink_metadata(private_path(dir)).is_ok() {
        return Err(CoreError::new(ErrorKind::Busy, EXISTS));
    }
    os::private_folder(dir)
        .map_err(|e| io("Could not create memegit's folder for its SSH key.", e))?;
    remove_file(&public_path(dir))
        .map_err(|e| io("Could not delete memegit's unfinished SSH key.", e))?;
    // Never added to GitHub: an attempt that did not finish.
    let _ = discard(dir);
    let (private, public) = (pending_private_path(dir), pending_public_path(dir));
    let line = os::ssh_keygen_ed25519(&private, COMMENT).and_then(|()| {
        os::owner_only(&private, 0o600)
            .map_err(|e| io("Could not make the new SSH key private.", e))?;
        read_public(&public)
    });
    if line.is_err() {
        let _ = discard(dir);
    }
    line
}

/// Puts the pending pair in place as the key: the public half first, so the private key
/// (what makes a key exist) arrives last. Each file takes its name only when nothing is
/// there (a link made, then the pending name removed): a file put at the key's name
/// meanwhile, by another memegit for one, is never replaced nor deleted. Called once
/// GitHub has accepted the key: a failure says it is listed there, and leaves nothing of
/// this pair.
pub fn commit(dir: &Path) -> Result<()> {
    let failed = |e| {
        let _ = discard(dir);
        io(
            format!("Could not put memegit's new SSH key in place. {STILL_LISTED}"),
            e,
        )
    };
    let place = |from: PathBuf, to: PathBuf| {
        std::fs::hard_link(&from, &to).and_then(|()| remove_file(&from))
    };
    place(pending_public_path(dir), public_path(dir)).map_err(failed)?;
    place(pending_private_path(dir), private_path(dir)).map_err(|e| {
        // The public half this commit put in place.
        let _ = remove_file(&public_path(dir));
        failed(e)
    })
}

/// Deletes the pending pair; files already gone are not an error.
pub fn discard(dir: &Path) -> Result<()> {
    for path in [pending_private_path(dir), pending_public_path(dir)] {
        remove_file(&path).map_err(|e| io("Could not delete memegit's new SSH key.", e))?;
    }
    Ok(())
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

/// Deletes both files of the key pair, and any pending pair; a file already gone is not
/// an error.
pub fn remove(dir: &Path) -> Result<()> {
    for path in [private_path(dir), public_path(dir)] {
        remove_file(&path).map_err(|e| io("Could not delete memegit's SSH key.", e))?;
    }
    discard(dir)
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

    /// A key made and committed, as after GitHub accepted it.
    fn made(dir: &Path) -> String {
        let line = generate(dir).unwrap();
        commit(dir).unwrap();
        line
    }

    #[test]
    fn generates_an_ed25519_pair_with_private_modes() {
        let (_tmp, dir) = key_dir();
        let line = generate(&dir).unwrap();
        assert!(line.starts_with("ssh-ed25519 "), "{line}");
        assert!(line.ends_with(" memegit"), "{line}");
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&pending_private_path(&dir)), 0o600);
        commit(&dir).unwrap();
        assert!(exists(&dir));
        assert_eq!(mode(&private_path(&dir)), 0o600);
        let private = std::fs::read_to_string(private_path(&dir)).unwrap();
        assert!(private.starts_with("-----BEGIN OPENSSH PRIVATE KEY-----"));
        let fp = fingerprint(&dir).unwrap().unwrap();
        assert!(fp.starts_with("SHA256:") && fp.len() > 20, "{fp}");
    }

    #[test]
    fn the_private_key_has_no_passphrase() {
        let (_tmp, dir) = key_dir();
        let line = made(&dir);
        // `-y` reads the private key itself; `-P ""` offers the empty passphrase only.
        let out = std::process::Command::new("/usr/bin/ssh-keygen")
            .args(["-y", "-P", ""])
            .arg("-f")
            .arg(private_path(&dir))
            .env_clear()
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let derived = String::from_utf8_lossy(&out.stdout);
        let key = |l: &str| l.split_whitespace().take(2).collect::<Vec<_>>().join(" ");
        assert_eq!(key(&derived), key(&line));
    }

    #[test]
    fn a_new_key_is_in_place_only_once_committed() {
        let (_tmp, dir) = key_dir();
        generate(&dir).unwrap();
        assert!(!exists(&dir));
        assert!(!private_path(&dir).exists() && !public_path(&dir).exists());
        assert_eq!(fingerprint(&dir).unwrap(), None);
        commit(&dir).unwrap();
        assert!(exists(&dir));
        assert!(!pending_private_path(&dir).exists());
    }

    #[test]
    fn a_discarded_key_leaves_nothing() {
        let (_tmp, dir) = key_dir();
        generate(&dir).unwrap();
        discard(&dir).unwrap();
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    }

    #[test]
    fn a_failing_ssh_keygen_leaves_nothing_behind() {
        let (_tmp, dir) = key_dir();
        std::fs::create_dir(&dir).unwrap();
        // ssh-keygen writes the private key, then fails on the public one.
        let public = dir.join(format!("{KEY_FILE}.new.pub"));
        std::fs::create_dir(&public).unwrap();
        generate(&dir).unwrap_err();
        assert!(!pending_private_path(&dir).exists());
        assert!(!exists(&dir));
        // A later attempt is not blocked.
        std::fs::remove_dir(&public).unwrap();
        made(&dir);
        assert!(exists(&dir));
    }

    #[test]
    fn a_stale_pending_pair_is_replaced() {
        let (_tmp, dir) = key_dir();
        generate(&dir).unwrap();
        let first = std::fs::read(pending_private_path(&dir)).unwrap();
        // As if the app quit during the upload: the next attempt starts afresh.
        generate(&dir).unwrap();
        assert_ne!(std::fs::read(pending_private_path(&dir)).unwrap(), first);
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
        made(&dir);
        let before = std::fs::read(private_path(&dir)).unwrap();
        let err = generate(&dir).unwrap_err();
        assert_eq!(err.message, EXISTS);
        assert_eq!(std::fs::read(private_path(&dir)).unwrap(), before);
    }

    #[test]
    fn a_lone_public_half_is_not_a_key_and_the_next_key_replaces_it() {
        // As after a crash between the commit's two renames.
        let (_tmp, dir) = key_dir();
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(public_path(&dir), "left over").unwrap();
        assert!(!exists(&dir));
        let line = generate(&dir).unwrap();
        assert!(!public_path(&dir).exists());
        commit(&dir).unwrap();
        assert!(exists(&dir));
        assert_eq!(
            std::fs::read_to_string(public_path(&dir)).unwrap().trim(),
            line
        );
    }

    #[test]
    fn a_commit_that_fails_says_the_key_is_listed_on_github() {
        let (_tmp, dir) = key_dir();
        let line = generate(&dir).unwrap();
        // The private key's name is taken by a folder that cannot be replaced.
        std::fs::create_dir_all(private_path(&dir).join("x")).unwrap();
        let err = commit(&dir).unwrap_err();
        let shown = format!("{} {}", err.message, err.detail.unwrap_or_default());
        assert!(
            err.message.ends_with(
                "The key is still listed on GitHub. Delete it there: github.com/settings/keys."
            ),
            "{shown}"
        );
        let key = line.split_whitespace().nth(1).unwrap();
        assert!(!shown.contains(key), "{shown}");
        assert!(!shown.contains("PRIVATE KEY"), "{shown}");
    }

    #[test]
    fn a_commit_never_replaces_nor_deletes_a_key_put_in_place_meanwhile() {
        let (_tmp, dir) = key_dir();
        generate(&dir).unwrap();
        // Another memegit committed its own key in between.
        std::fs::write(private_path(&dir), "theirs").unwrap();
        let err = commit(&dir).unwrap_err();
        assert!(err.message.ends_with(STILL_LISTED), "{}", err.message);
        assert_eq!(
            std::fs::read_to_string(private_path(&dir)).unwrap(),
            "theirs"
        );
        assert!(
            !public_path(&dir).exists(),
            "this pair's public half is not left"
        );
        assert!(!pending_private_path(&dir).exists());

        // The public half's name taken: not replaced either.
        let (_tmp, dir) = key_dir();
        generate(&dir).unwrap();
        std::fs::write(public_path(&dir), "theirs").unwrap();
        commit(&dir).unwrap_err();
        assert_eq!(
            std::fs::read_to_string(public_path(&dir)).unwrap(),
            "theirs"
        );
        assert!(!exists(&dir));
    }

    #[test]
    fn removal_deletes_both_files() {
        let (_tmp, dir) = key_dir();
        made(&dir);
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
