//! The app's own SSH key pair: `perseus_ed25519` and `perseus_ed25519.pub` in a folder of
//! the app's (next to its settings), the folder mode `0700`, the private key `0600`. Made
//! by `/usr/bin/ssh-keygen -t ed25519` with no passphrase and the comment `GitPerseus`;
//! never made over an existing key.
//!
//! A new pair is made under pending names of its own (`perseus_ed25519.new.<pid>-<random>`
//! and that with `.pub`), unique to the run that makes it, and takes the key's names only
//! by [`Pending::commit`], once GitHub has accepted its public half. Each file is linked
//! into place by a call that fails when the name exists, never renamed over one: of two
//! copies of the app committing at once, one wins and the other removes its own pending
//! files only. So a file at the key's name is the app's record that a key was made and
//! added: the runner offers that one and nothing else. A pending pair is never offered;
//! nothing deletes a file this run did not create.

use std::path::{Path, PathBuf};

use crate::platform::github as os;
use crate::{CoreError, ErrorKind, Result};

/// The key's folder, inside the app's configuration folder.
pub const KEY_FOLDER: &str = "ssh";

/// The private key's file name; the public key adds `.pub`.
pub const KEY_FILE: &str = "perseus_ed25519";

/// The start of a pending pair's private key's file name; the run's own part follows.
const PENDING_FILE: &str = "perseus_ed25519.new";

/// The key's comment.
const COMMENT: &str = "GitPerseus";

/// The longest public key file read.
const MAX_PUBLIC: u64 = 4096;

/// Said when the key's private file is there already: a new key is never made over one.
pub const EXISTS: &str = "GitPerseus already has an SSH key. Remove it first to make a new one.";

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

/// Whether the committed private key is in `dir`, as a file (a link does not count).
pub fn exists(dir: &Path) -> bool {
    std::fs::symlink_metadata(private_path(dir)).is_ok_and(|m| m.is_file())
}

/// A file error: the app's `message`, with the system's text of `e` as the detail.
fn io(message: impl Into<String>, e: std::io::Error) -> CoreError {
    CoreError {
        kind: ErrorKind::Io,
        message: message.into(),
        detail: Some(e.to_string()),
        log_entry: None,
        access: None,
    }
}

/// Deletes `path`; one already gone is not an error.
fn remove_file(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

/// Said when a half of the key is left from a run that stopped between its two placements:
/// the key may be listed on GitHub, and the file is the person's to delete.
fn half_left(path: &Path) -> String {
    format!(
        "Half of GitPerseus's SSH key is left from before: {}, without its private key. \
         The key may still be listed on GitHub: github.com/settings/keys. Delete the file \
         to make a new key.",
        path.display()
    )
}

/// Said of a file this run made and could not remove.
fn leftover(path: &Path) -> String {
    format!(
        "A leftover file could not be removed: {}. GitPerseus does not use it; you can delete it.",
        path.display()
    )
}

/// A key pair made by [`generate`] under this run's own pending names, not yet the key.
#[derive(Debug)]
pub struct Pending {
    /// The key's folder; the committed names are made in it.
    dir: PathBuf,
    /// The pending private key, a name of this run's own; the private file `discard`
    /// deletes.
    private: PathBuf,
    /// The pending public key, the private one's name with `.pub`.
    public: PathBuf,
}

/// Makes a pending key pair in `dir` (created with mode `0700` when missing) under pending
/// names of this run's own, and returns it with its public key's line; [`Pending::commit`]
/// puts it in place, [`Pending::discard`] deletes it. Refused, touching nothing, when the
/// private key is there already (even as a link), or when the public key is there alone
/// (a run stopped between its two placements: the refusal names the file). On any failure
/// nothing of the new pair is left.
pub fn generate(dir: &Path) -> Result<(Pending, String)> {
    if std::fs::symlink_metadata(private_path(dir)).is_ok() {
        return Err(CoreError::new(ErrorKind::Busy, EXISTS));
    }
    let public = public_path(dir);
    if std::fs::symlink_metadata(&public).is_ok() {
        return Err(CoreError::new(ErrorKind::Busy, half_left(&public)));
    }
    os::private_folder(dir)
        .map_err(|e| io("Could not create GitPerseus's folder for its SSH key.", e))?;
    let own = own_pending_name()?;
    let pending = Pending {
        dir: dir.to_path_buf(),
        private: dir.join(&own),
        public: dir.join(format!("{own}.pub")),
    };
    let line = os::ssh_keygen_ed25519(&pending.private, COMMENT).and_then(|()| {
        os::owner_only(&pending.private, 0o600)
            .map_err(|e| io("Could not make the new SSH key private.", e))?;
        read_public(&pending.public)
    });
    match line {
        Ok(line) => Ok((pending, line)),
        Err(e) => {
            let _ = pending.discard();
            Err(e)
        }
    }
}

/// This run's pending private key's file name: `perseus_ed25519.new.<pid>-<random>`.
fn own_pending_name() -> Result<String> {
    #[cfg(test)]
    if let Some(name) = tests::NEXT_PENDING.with(|n| n.borrow_mut().take()) {
        return Ok(name);
    }
    let mut random = [0u8; 8];
    crate::platform::random_bytes(&mut random)?;
    Ok(format!(
        "{PENDING_FILE}.{}-{}",
        std::process::id(),
        u64::from_le_bytes(random)
    ))
}

impl Pending {
    /// The pending private key's path.
    pub fn private_path(&self) -> &Path {
        &self.private
    }

    /// Puts the pair in place as the key: the public half first, so the private key (what
    /// makes a key exist) arrives last. Each half is linked to the key's name by a call
    /// that fails when the name exists: a file put there meanwhile, by another GitPerseus for
    /// one, is never replaced nor deleted. The pending names go once both are in place.
    /// Called once GitHub has accepted the key: a failure says it is listed there, and
    /// leaves nothing this run made, or names what it could not remove. With the key in
    /// place, a pending name that could not be removed is no failure: the answer is the
    /// notice that names it (`GitPerseus's new SSH key is in place. A leftover file could not
    /// be removed: PATH. …`).
    pub fn commit(self) -> Result<Option<String>> {
        let (public, private) = (public_path(&self.dir), private_path(&self.dir));
        let mut left = Vec::new();
        let placed = std::fs::hard_link(&self.public, &public).and_then(|()| {
            std::fs::hard_link(&self.private, &private).inspect_err(|_| {
                // The public half this commit put in place: this run's own.
                if remove_file(&public).is_err() {
                    left.push(public.clone());
                }
            })
        });
        if let Err(e) = placed {
            left.extend(self.discard().err().unwrap_or_default());
            let mut message =
                format!("Could not put GitPerseus's new SSH key in place. {STILL_LISTED}");
            for path in &left {
                message.push(' ');
                message.push_str(&leftover(path));
            }
            return Err(io(message, e));
        }
        Ok(self.discard().err().map(|left| {
            let mut notice = String::from("GitPerseus's new SSH key is in place.");
            for path in &left {
                notice.push(' ');
                notice.push_str(&leftover(path));
            }
            notice
        }))
    }

    /// Deletes this pending pair; files already gone are not an error. The files that could
    /// not be removed, when any.
    pub fn discard(&self) -> std::result::Result<(), Vec<PathBuf>> {
        #[cfg(not(windows))]
        let paths: [&PathBuf; 2] = [&self.private, &self.public];
        // Windows' `owner_only` leaves `<private>.owner-only` only when it could not remove
        // it; the name holds this run's random pending name, so it is never another's file.
        // The suffix is the one `platform/github/windows.rs` `owner_only` adds.
        #[cfg(windows)]
        let copy: PathBuf = {
            let mut name: std::ffi::OsString = self.private.clone().into_os_string();
            name.push(".owner-only");
            PathBuf::from(name)
        };
        #[cfg(windows)]
        let paths: [&PathBuf; 3] = [&self.private, &self.public, &copy];
        let left: Vec<PathBuf> = paths
            .into_iter()
            .filter(|p| remove_file(p).is_err())
            .cloned()
            .collect();
        if left.is_empty() { Ok(()) } else { Err(left) }
    }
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
            "ssh-keygen made a public key GitPerseus does not recognise.",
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

/// Deletes both files of the key pair; a file already gone is not an error. A pending
/// pair of another run is never touched.
pub fn remove(dir: &Path) -> Result<()> {
    for path in [private_path(dir), public_path(dir)] {
        remove_file(&path).map_err(|e| io("Could not delete GitPerseus's SSH key.", e))?;
    }
    Ok(())
}

/// The title the key gets on GitHub: `GitPerseus (YYYY-MM-DD)`, today's local date.
pub fn title() -> String {
    format!("GitPerseus ({})", os::local_date())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    thread_local! {
        /// The pending name the next [`generate`] on this thread takes, when set.
        pub(super) static NEXT_PENDING: std::cell::RefCell<Option<String>> =
            const { std::cell::RefCell::new(None) };
    }

    /// A key folder inside a fresh temporary folder, its path holding a space as the
    /// app's does (`Application Support`).
    fn key_dir() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("Application Support").join("ssh");
        std::fs::create_dir_all(dir.parent().unwrap()).unwrap();
        (tmp, dir)
    }

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    /// The file names in `dir`, sorted.
    fn names(dir: &Path) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        out.sort();
        out
    }

    /// A key made and committed, as after GitHub accepted it.
    fn made(dir: &Path) -> String {
        let (pending, line) = generate(dir).unwrap();
        pending.commit().unwrap();
        line
    }

    #[test]
    fn generates_an_ed25519_pair_with_private_modes() {
        let (_tmp, dir) = key_dir();
        let (pending, line) = generate(&dir).unwrap();
        assert!(line.starts_with("ssh-ed25519 "), "{line}");
        assert!(line.ends_with(" GitPerseus"), "{line}");
        #[cfg(unix)]
        assert_eq!(mode(&dir), 0o700);
        #[cfg(unix)]
        assert_eq!(mode(pending.private_path()), 0o600);
        pending.commit().unwrap();
        assert!(exists(&dir));
        #[cfg(unix)]
        assert_eq!(mode(&private_path(&dir)), 0o600);
        assert_eq!(
            names(&dir),
            [KEY_FILE.to_string(), format!("{KEY_FILE}.pub")]
        );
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
        // Windows: the one on PATH, with this environment (Windows' OpenSSH needs some of it).
        let mut keygen = if cfg!(windows) {
            std::process::Command::new("ssh-keygen")
        } else {
            let mut unix = std::process::Command::new("/usr/bin/ssh-keygen");
            unix.env_clear();
            unix
        };
        let out = keygen
            .args(["-y", "-P", ""])
            .arg("-f")
            .arg(private_path(&dir))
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
        let (pending, _) = generate(&dir).unwrap();
        assert!(!exists(&dir));
        assert!(!private_path(&dir).exists() && !public_path(&dir).exists());
        assert_eq!(fingerprint(&dir).unwrap(), None);
        let own = pending.private_path().to_path_buf();
        pending.commit().unwrap();
        assert!(exists(&dir));
        assert!(!own.exists());
    }

    #[test]
    fn a_discarded_key_leaves_nothing() {
        let (_tmp, dir) = key_dir();
        let (pending, _) = generate(&dir).unwrap();
        pending.discard().unwrap();
        assert_eq!(names(&dir), Vec::<String>::new());
    }

    #[test]
    fn a_failing_ssh_keygen_leaves_nothing_behind() {
        let (_tmp, dir) = key_dir();
        std::fs::create_dir(&dir).unwrap();
        // ssh-keygen writes the private key, then fails on the public one.
        NEXT_PENDING.with(|n| *n.borrow_mut() = Some(format!("{PENDING_FILE}.t")));
        let public = dir.join(format!("{PENDING_FILE}.t.pub"));
        std::fs::create_dir(&public).unwrap();
        generate(&dir).unwrap_err();
        assert!(!dir.join(format!("{PENDING_FILE}.t")).exists());
        std::fs::remove_dir(&public).unwrap();
        assert_eq!(names(&dir), Vec::<String>::new());
        // A later attempt is not blocked.
        made(&dir);
        assert!(exists(&dir));
    }

    #[test]
    fn two_runs_pend_under_names_of_their_own_and_one_key_wins() {
        let (_tmp, dir) = key_dir();
        let (first, first_line) = generate(&dir).unwrap();
        let (second, _) = generate(&dir).unwrap();
        assert_ne!(first.private_path(), second.private_path());
        // A pending pair left by another run is never touched.
        let foreign = dir.join(format!("{PENDING_FILE}.1-2"));
        std::fs::write(&foreign, "theirs").unwrap();
        first.commit().unwrap();
        let err = second.commit().unwrap_err();
        assert!(err.message.contains(STILL_LISTED), "{}", err.message);
        assert_eq!(
            std::fs::read_to_string(public_path(&dir)).unwrap().trim(),
            first_line
        );
        assert_eq!(
            names(&dir),
            [
                KEY_FILE.to_string(),
                format!("{PENDING_FILE}.1-2"),
                format!("{KEY_FILE}.pub")
            ]
        );
    }

    #[cfg(unix)]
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
    fn a_lone_public_half_is_named_and_kept() {
        // As after a crash between the commit's two placements.
        let (_tmp, dir) = key_dir();
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(public_path(&dir), "left over").unwrap();
        assert!(!exists(&dir));
        let err = generate(&dir).unwrap_err();
        assert_eq!(
            err.message,
            format!(
                "Half of GitPerseus's SSH key is left from before: {}, without its private key. \
                 The key may still be listed on GitHub: github.com/settings/keys. Delete the \
                 file to make a new key.",
                public_path(&dir).display()
            )
        );
        assert_eq!(
            std::fs::read_to_string(public_path(&dir)).unwrap(),
            "left over"
        );
        assert_eq!(names(&dir), [format!("{KEY_FILE}.pub")]);
    }

    #[test]
    fn a_commit_that_fails_says_the_key_is_listed_on_github() {
        let (_tmp, dir) = key_dir();
        let (pending, line) = generate(&dir).unwrap();
        // The private key's name is taken by a folder.
        std::fs::create_dir_all(private_path(&dir).join("x")).unwrap();
        let err = pending.commit().unwrap_err();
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
        // The public half it placed, and its pending pair, are gone; the folder stays.
        assert_eq!(names(&dir), [KEY_FILE.to_string()]);
    }

    #[test]
    fn a_commit_never_replaces_nor_deletes_a_key_put_in_place_meanwhile() {
        let (_tmp, dir) = key_dir();
        let (pending, _) = generate(&dir).unwrap();
        // Another GitPerseus committed its own key in between.
        std::fs::write(private_path(&dir), "theirs").unwrap();
        let err = pending.commit().unwrap_err();
        assert!(err.message.ends_with(STILL_LISTED), "{}", err.message);
        assert_eq!(
            std::fs::read_to_string(private_path(&dir)).unwrap(),
            "theirs"
        );
        assert_eq!(names(&dir), [KEY_FILE.to_string()]);

        // The public half's name taken: not replaced either.
        let (_tmp, dir) = key_dir();
        let (pending, _) = generate(&dir).unwrap();
        std::fs::write(public_path(&dir), "theirs").unwrap();
        pending.commit().unwrap_err();
        assert_eq!(
            std::fs::read_to_string(public_path(&dir)).unwrap(),
            "theirs"
        );
        assert_eq!(names(&dir), [format!("{KEY_FILE}.pub")]);
    }

    #[cfg(unix)]
    #[test]
    fn a_pending_file_that_cannot_be_removed_is_named() {
        let (_tmp, dir) = key_dir();
        let (pending, _) = generate(&dir).unwrap();
        let own = pending.private_path().to_path_buf();
        // The folder can no longer be written: the links fail, and so does the removal.
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o500)).unwrap();
        let err = pending.commit().unwrap_err();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(
            err.message.contains(&format!(
                "A leftover file could not be removed: {}. GitPerseus does not use it; you can \
                 delete it.",
                own.display()
            )),
            "{}",
            err.message
        );
        assert!(err.message.contains(STILL_LISTED), "{}", err.message);
        assert!(own.exists(), "never removed behind the message");
        assert!(!exists(&dir));
    }

    #[cfg(unix)]
    #[test]
    fn a_key_in_place_with_a_pending_file_left_is_a_success_with_a_notice() {
        let (_tmp, dir) = key_dir();
        // The pending pair in a folder of its own, which can be read but not changed once
        // made: the links into the key's folder work, the removals do not.
        std::fs::create_dir_all(dir.join("pend")).unwrap();
        NEXT_PENDING.with(|n| *n.borrow_mut() = Some(format!("pend/{PENDING_FILE}.t")));
        let (pending, line) = generate(&dir).unwrap();
        let own = pending.private_path().to_path_buf();
        let pend = dir.join("pend");
        std::fs::set_permissions(&pend, std::fs::Permissions::from_mode(0o500)).unwrap();
        let notice = pending.commit();
        std::fs::set_permissions(&pend, std::fs::Permissions::from_mode(0o700)).unwrap();
        let notice = notice.unwrap().expect("a notice");
        assert!(
            notice.starts_with(&format!(
                "GitPerseus's new SSH key is in place. A leftover file could not be removed: {}. \
                 GitPerseus does not use it; you can delete it.",
                own.display()
            )),
            "{notice}"
        );
        assert!(exists(&dir));
        assert_eq!(
            std::fs::read_to_string(public_path(&dir)).unwrap().trim(),
            line
        );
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

    #[cfg(unix)]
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
            .strip_prefix("GitPerseus (")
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
