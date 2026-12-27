//! An open repository: where it lives, what HEAD is, and safe paths inside it.

use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use crate::platform::{self, GitLocation};
use crate::{CoreError, ErrorKind, Result};

/// An open, non-bare repository. Cheap to clone and safe to share between threads;
/// [`Repo::gix_for_read`] hands out a `gix::Repository` of its own for one read.
#[derive(Clone)]
pub struct Repo {
    /// Shared by every clone; nothing in it changes after the repository is opened.
    inner: Arc<Inner>,
}

/// What opening the repository settled once. The paths are canonical, so `resolve_inside`
/// can compare a canonicalized path against them as a prefix.
struct Inner {
    /// The repository as discovered, kept only for the options it was opened with, so that
    /// [`Repo::gix_for_read`] opens it again the same way. Never used to read objects: its
    /// object store would keep every pack it loads mapped until the repository is closed.
    sync: gix::ThreadSafeRepository,
    /// Canonical working tree root.
    workdir: PathBuf,
    /// Canonical `.git` directory (or the worktree's git dir).
    git_dir: PathBuf,
    /// Canonical common git directory: the main worktree's `.git`, the same for every
    /// worktree of the repository.
    common_dir: PathBuf,
}

/// What HEAD points at.
#[derive(serde::Serialize, specta::Type, Clone, PartialEq, Debug)]
pub enum HeadState {
    /// On a branch that has commits: its short name.
    Branch(String),
    /// Not on a branch: the commit id in hex.
    Detached(String),
    /// On a branch with no commits yet: its short name.
    Unborn(String),
}

/// Environment for a `git` child that must never wait on a person: no terminal prompt, no
/// editor, Git's messages in English. Used where a child is started outside the write
/// runner, which sets these itself along with its askpass variables.
pub(crate) const NO_PROMPT_ENV: [(&str, &str); 6] = [
    ("GIT_TERMINAL_PROMPT", "0"),
    ("SSH_ASKPASS_REQUIRE", "force"),
    ("GIT_EDITOR", "true"),
    ("GIT_SEQUENCE_EDITOR", "true"),
    ("GIT_MERGE_AUTOEDIT", "no"),
    ("LC_MESSAGES", "C"),
];

impl Repo {
    /// Opens the repository containing `path`, searching upward from it.
    ///
    /// `NotARepo` when no repository contains `path`; `BareRepo` when it has no working tree.
    pub fn open(path: &Path) -> Result<Repo> {
        Repo::opened(path, gix::ThreadSafeRepository::discover(path))
    }

    /// Tests and benches: [`Repo::open`] reading no configuration but the repository's own
    /// and the files it includes (`include.path`, `includeIf`, as the app follows them),
    /// with no system, global or XDG file and no environment, so the developer's
    /// configuration cannot change what a test or bench reads in-process.
    #[cfg(any(test, feature = "test-support"))]
    pub fn open_isolated(path: &Path) -> Result<Repo> {
        let mut permissions = gix::open::Permissions::isolated();
        permissions.config.includes = true;
        let found = gix::ThreadSafeRepository::discover_opts(path, Default::default(), |_, _| {
            gix::open::Options::isolated().permissions(permissions)
        });
        Repo::opened(path, found)
    }

    /// The repository [`Repo::open`] found at `path`, or why there is none.
    fn opened(
        path: &Path,
        found: std::result::Result<gix::ThreadSafeRepository, impl std::fmt::Display>,
    ) -> Result<Repo> {
        let sync = found.map_err(|e| CoreError {
            kind: ErrorKind::NotARepo,
            message: format!("{} is not a Git repository.", path.display()),
            detail: Some(e.to_string()),
            log_entry: None,
            access: None,
        })?;
        let Some(workdir) = sync.work_dir() else {
            return Err(CoreError::new(
                ErrorKind::BareRepo,
                format!(
                    "{} is a bare repository, which has no working files to show.",
                    path.display()
                ),
            ));
        };
        let workdir = canonical(workdir)?;
        let git_dir = canonical(sync.git_dir())?;
        let common_dir = canonical(sync.to_thread_local().common_dir())?;
        Ok(Repo {
            inner: Arc::new(Inner {
                sync,
                workdir,
                git_dir,
                common_dir,
            }),
        })
    }

    /// Runs `git init` in the existing folder `path` and opens the result.
    pub fn init(path: &Path, git: &GitLocation) -> Result<Repo> {
        let mut cmd = Command::new(&git.path);
        platform::no_console(&mut cmd);
        let out = cmd
            .args(["init", "--quiet"])
            .current_dir(path)
            .envs(NO_PROMPT_ENV)
            .output()
            .map_err(|e| io_error(path, e))?;
        if !out.status.success() {
            return Err(CoreError {
                kind: ErrorKind::GitFailed,
                message: format!("git init failed in {}.", path.display()),
                detail: Some(crate::oplog::redact_anywhere(&String::from_utf8_lossy(
                    &out.stderr,
                ))),
                log_entry: None,
                access: None,
            });
        }
        Repo::open(path)
    }

    /// The working tree root, canonical.
    pub fn workdir(&self) -> &Path {
        &self.inner.workdir
    }

    /// The git directory, canonical.
    pub fn git_dir(&self) -> &Path {
        &self.inner.git_dir
    }

    /// The common git directory, canonical: the same for every worktree of the repository,
    /// so it names the repository itself.
    pub fn common_dir(&self) -> &Path {
        &self.inner.common_dir
    }

    /// The working tree folder's name, for tab titles.
    pub fn name(&self) -> String {
        match self.inner.workdir.file_name() {
            Some(name) => name.to_string_lossy().into_owned(),
            None => self.inner.workdir.display().to_string(),
        }
    }

    /// Where HEAD points now, read fresh from disk.
    pub fn head(&self) -> Result<HeadState> {
        head_state(&self.gix_for_read()?)
    }

    /// `user.email` as Git resolves it for this repository, trimmed; `None` when unset or empty.
    /// Read fresh each call: every scope Git reads (system, global, the repository's own),
    /// the repository's own value winning. `None` too when the repository cannot be read.
    pub fn user_email(&self) -> Option<String> {
        let gix = self.gix_for_read().ok()?;
        let config = gix.config_snapshot();
        let email = config.plumbing().string_by("user", None, "email")?;
        let email = gix::bstr::ByteSlice::to_str_lossy(email.as_slice());
        let email = email.trim();
        (!email.is_empty()).then(|| email.to_string())
    }

    /// Turns a repo-relative path from the interface into an absolute path that is
    /// guaranteed to stay inside the working tree, following existing symlinks.
    ///
    /// `PathOutsideRepo` for absolute paths, `..`, NUL bytes, the tree root itself (`""`, `.`),
    /// any `.git` component (any case), or a symlink that leaves the tree or leads into a `.git`.
    pub fn resolve_inside(&self, rel: &str) -> Result<PathBuf> {
        let outside = || {
            CoreError::new(
                ErrorKind::PathOutsideRepo,
                format!("{rel:?} is outside the repository."),
            )
        };
        if rel.contains('\0') {
            return Err(outside());
        }
        let rel_path = Path::new(rel);
        let mut named = 0;
        for c in rel_path.components() {
            match c {
                Component::CurDir => {}
                Component::Normal(name) if name.to_str().is_some_and(platform::name_allowed) => {
                    named += 1
                }
                _ => return Err(outside()),
            }
        }
        // "", "." and "./" name the working tree itself, not a path inside it.
        if named == 0 {
            return Err(outside());
        }
        let joined = self.inner.workdir.join(rel_path);
        // The deepest part of the path that exists decides where it really leads.
        let existing = joined
            .ancestors()
            .find(|p| p.symlink_metadata().is_ok())
            .ok_or_else(outside)?;
        let real = platform::canonical(existing).map_err(|_| outside())?;
        // Whole components of two canonical paths (Windows: only the drive or share ignores
        // case, so a case-sensitive folder's sibling `R` is not inside `r`); what is left
        // after the working tree's own components is the part inside it.
        if !platform::canonical_starts_with(&real, &self.inner.workdir) {
            return Err(outside());
        }
        let inside: PathBuf = real
            .components()
            .skip(self.inner.workdir.components().count())
            .collect();
        // A symlink may lead into this repository's or a submodule's `.git`.
        if platform::path_starts_with(&real, &self.inner.git_dir)
            || inside.components().any(|c| is_dot_git(c.as_os_str()))
        {
            return Err(outside());
        }
        Ok(joined)
    }

    /// Checks, by its text alone, that a repo-relative path from the interface names something
    /// inside the working tree. Touches no file system and follows no symlink, so a tracked
    /// symlink that points outside the repository still passes; use [`Repo::resolve_inside`]
    /// before writing file content.
    ///
    /// `PathOutsideRepo` for an empty or absolute path, a NUL byte, or any component that is
    /// empty, `.`, `..` or `.git` in any letter case, or that the system's own rule refuses
    /// (Windows: `\` separates components too; reserved names and characters).
    pub fn check_relative(&self, rel: &str) -> Result<()> {
        let valid = !rel.is_empty() && !rel.contains('\0') && platform::path_allowed(rel);
        if valid {
            Ok(())
        } else {
            Err(CoreError::new(
                ErrorKind::PathOutsideRepo,
                format!("{rel:?} is outside the repository."),
            ))
        }
    }

    /// A new `gix` handle with an object store of its own, opened with the options the
    /// repository was first opened with. Take one per read and drop it when the read ends:
    /// the pack and index files the read maps are unmapped with it, so no read leaves them
    /// resident. A read that looks up many objects uses one handle for all of them.
    ///
    /// `Io` when the repository can no longer be opened (moved, deleted, or its
    /// configuration made unreadable).
    pub fn gix_for_read(&self) -> Result<gix::Repository> {
        #[cfg(test)]
        HANDLES_OPENED.with(|n| n.set(n.get() + 1));
        let mut gix = self.inner.sync.to_thread_local();
        gix.reload().map_err(|e| CoreError {
            kind: ErrorKind::Io,
            message: format!(
                "Could not open the repository at {}.",
                self.inner.workdir.display()
            ),
            detail: Some(e.to_string()),
            log_entry: None,
            access: None,
        })?;
        Ok(gix)
    }
}

#[cfg(test)]
thread_local! {
    /// How many handles [`Repo::gix_for_read`] opened on this thread, for tests that count
    /// them.
    pub(crate) static HANDLES_OPENED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl std::fmt::Debug for Repo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Repo")
            .field("workdir", &self.inner.workdir)
            .finish_non_exhaustive()
    }
}

/// Whether `name` can be a local branch's short name, checked in-process without Git:
/// `refs/heads/<name>` is a valid reference name, and `name` is not empty, not `HEAD`,
/// and does not start with `-` (Git could read it as an option) or `refs/`.
pub fn is_branch_name(name: &str) -> bool {
    !name.is_empty()
        && name != "HEAD"
        && !name.starts_with('-')
        && !name.starts_with("refs/")
        && gix::refs::FullName::try_from(format!("refs/heads/{name}")).is_ok()
}

/// Whether `name` can be a tag's short name, checked in-process without Git:
/// `refs/tags/<name>` is a valid reference name, and `name` is not empty and does not
/// start with `-` (Git could read it as an option).
pub fn is_tag_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && gix::refs::FullName::try_from(format!("refs/tags/{name}")).is_ok()
}

/// Where HEAD points in `repo`.
pub(crate) fn head_state(repo: &gix::Repository) -> Result<HeadState> {
    let head = repo.head().map_err(|e| CoreError {
        kind: ErrorKind::Io,
        message: "Could not read HEAD.".into(),
        detail: Some(e.to_string()),
        log_entry: None,
        access: None,
    })?;
    let short = |name: &gix::refs::FullNameRef| name.shorten().to_string();
    Ok(match (head.referent_name(), head.id()) {
        (Some(name), _) if head.is_unborn() => HeadState::Unborn(short(name)),
        (Some(name), _) => HeadState::Branch(short(name)),
        (None, Some(id)) => HeadState::Detached(id.to_string()),
        (None, None) => {
            return Err(CoreError::new(ErrorKind::Io, "HEAD points at nothing."));
        }
    })
}

/// `.git` in any letter case: the file system on macOS ignores case.
fn is_dot_git(name: &std::ffi::OsStr) -> bool {
    name.eq_ignore_ascii_case(".git")
}

/// `path` with every symlink resolved; `Io` naming the path when it cannot be.
fn canonical(path: &Path) -> Result<PathBuf> {
    platform::canonical(path).map_err(|e| io_error(path, e))
}

/// An `Io` error that names `path`, with the system's reason as its detail.
fn io_error(path: &Path, e: std::io::Error) -> CoreError {
    CoreError {
        kind: ErrorKind::Io,
        message: format!("Could not access {}.", path.display()),
        detail: Some(e.to_string()),
        log_entry: None,
        access: None,
    }
}

#[cfg(test)]
mod tests {
    use super::is_tag_name;

    #[test]
    fn a_tag_name_is_a_reference_name_git_cannot_read_as_an_option() {
        assert!(is_tag_name("v1.4.0"));
        assert!(is_tag_name("release/1.0"));
        assert!(!is_tag_name("-x"));
        assert!(!is_tag_name(""));
        assert!(!is_tag_name("a..b"));
        assert!(!is_tag_name("a b"));
    }
}
