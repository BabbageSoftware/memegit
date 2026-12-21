//! Staging, unstaging and discarding: what goes into the next commit, down to single
//! lines, and throwing working-tree changes away.
//!
//! Paths are always literal (`GIT_LITERAL_PATHSPECS=1`): a file named `*.txt`, `:(top)x`
//! or `--force` is that one file. Where the command can read them, paths go through
//! standard input, NUL-separated, so any number fit.

use std::path::Path;

use gix::bstr::ByteSlice;
use gix::objs::tree::EntryKind;

use crate::read::commits::ChangeKind;
use crate::read::diff::{self, FileDiff, WorktreeSide};
use crate::write::patch::{self, LineSelection};
use crate::write::{GitCmd, RepoWriter};
use crate::{CoreError, ErrorKind, HeadState, Repo, Result, platform};

/// Makes every pathspec Git reads a literal path.
const LITERAL: (&str, &str) = ("GIT_LITERAL_PATHSPECS", "1");

/// `git clean` cannot read paths from standard input: its arguments are sent in groups
/// of at most this many bytes, far below the system's limit.
const MAX_ARG_BYTES: usize = 128 * 1024;

impl RepoWriter {
    /// Stages `paths` as they are in the working tree: changes, new files, and deletions.
    /// A folder entry (a path ending in `/`) stages the files inside it that are not ignored.
    pub async fn stage(&self, paths: &[String]) -> Result<()> {
        self.check_all(paths)?;
        if paths.is_empty() {
            return Ok(());
        }
        self.run(from_stdin(&["add", "--all"], paths)).await?;
        Ok(())
    }

    /// Returns `paths` in the index to their state in HEAD; with no commits yet, removes
    /// them from the index. The working tree is not touched.
    pub async fn unstage(&self, paths: &[String]) -> Result<()> {
        self.check_all(paths)?;
        if paths.is_empty() {
            return Ok(());
        }
        // `restore` needs HEAD; `reset` also works on an unborn branch, but refreshes the
        // whole index afterwards, which costs tens of milliseconds in a large repository.
        let args: &[&str] = match self.repo().head()? {
            HeadState::Unborn(_) => &["reset", "--quiet"],
            _ => &["restore", "--staged"],
        };
        self.run(from_stdin(args, paths)).await?;
        Ok(())
    }

    /// Stages the chosen lines of `path`'s unstaged diff, read now.
    pub async fn stage_lines(&self, path: &str, selection: &[LineSelection]) -> Result<()> {
        self.apply_lines(path, selection, false).await
    }

    /// Unstages the chosen lines of `path`'s staged diff, read now.
    pub async fn unstage_lines(&self, path: &str, selection: &[LineSelection]) -> Result<()> {
        self.apply_lines(path, selection, true).await
    }

    /// Throws away working-tree changes. A tracked file returns to its content in the
    /// index (staged changes stay staged). An untracked file, symbolic link or folder entry
    /// (ending in `/`) named in `paths` is deleted: a named file even when it is ignored, but
    /// inside a named folder only files that are not ignored. A symbolic link is removed,
    /// never followed.
    ///
    /// Every path is checked first; if any is outside the repository, reached through a
    /// symbolic link, neither tracked nor present, or a separate repository, nothing is
    /// discarded and the error names it.
    pub async fn discard(&self, paths: &[String]) -> Result<()> {
        let repo = self.repo().clone();
        let owned = paths.to_vec();
        let plan = blocking(move || plan_discard(&repo, &owned)).await?;
        if !plan.tracked.is_empty() {
            self.run(from_stdin(&["restore", "--worktree"], &plan.tracked))
                .await?;
        }
        // A named file goes even when ignored (`-x`); a named folder keeps its ignored files.
        for group in arg_groups(&plan.files) {
            self.run(literal(clean_args(&["-x"], group))).await?;
        }
        for group in arg_groups(&plan.folders) {
            self.run(literal(clean_args(&["-d"], group))).await?;
        }
        Ok(())
    }

    /// Validates every path before any Git command runs.
    fn check_all(&self, paths: &[String]) -> Result<()> {
        for path in paths {
            self.repo().check_relative(folder_name(path).0)?;
        }
        Ok(())
    }

    async fn apply_lines(
        &self,
        path: &str,
        selection: &[LineSelection],
        reverse: bool,
    ) -> Result<()> {
        let repo = self.repo().clone();
        let (path, selection) = (path.to_owned(), selection.to_vec());
        let patch = blocking(move || line_patch(&repo, &path, &selection, reverse)).await?;
        let mut args = vec![
            "apply",
            "--cached",
            "--whitespace=nowarn",
            "--no-ignore-whitespace",
        ];
        if reverse {
            args.push("--reverse");
        }
        // Proven first, so a patch that does not apply leaves the index untouched.
        let mut check = args.clone();
        check.push("--check");
        for args in [check, args] {
            let mut cmd = GitCmd::new(args.iter().copied().chain(["-"]));
            cmd.stdin = Some(patch.text.clone().into_bytes());
            self.run(cmd)
                .await
                .map_err(|e| patch::not_exact(&patch.path, e.detail))?;
        }
        Ok(())
    }
}

/// A checked patch for one file's lines.
struct LinePatch {
    path: String,
    text: String,
}

/// Reads `path`'s diff now, builds the patch for `selection`, and proves it reproduces the
/// lines it names exactly.
fn line_patch(
    repo: &Repo,
    path: &str,
    selection: &[LineSelection],
    reverse: bool,
) -> Result<LinePatch> {
    let side = if reverse {
        WorktreeSide::Staged
    } else {
        WorktreeSide::Unstaged
    };
    let (diff, sides) = diff::worktree_file_sides(repo, path, side)?;
    let refuse = |message: String| Err(CoreError::new(ErrorKind::Internal, message));
    let plain = |kind: Option<EntryKind>| {
        matches!(
            kind,
            None | Some(EntryKind::Blob | EntryKind::BlobExecutable)
        )
    };
    if !plain(sides.old_kind) || !plain(sides.new_kind) {
        return refuse(format!(
            "{path:?} is a symbolic link or submodule; stage the whole file instead."
        ));
    }
    if reverse && diff.kind == ChangeKind::Deleted {
        return refuse(format!(
            "{path:?} is staged for deletion; unstage the whole file instead."
        ));
    }
    let mode = new_file_mode(repo, &diff)?;
    let text = patch::build_with_mode(&diff, selection, reverse, mode)?;
    patch::prove_exact(&diff, selection, reverse, &sides.old, &sides.new)?;
    Ok(LinePatch {
        path: path.to_owned(),
        text,
    })
}

/// The mode `git add` would give the untracked file `diff` describes.
fn new_file_mode(repo: &Repo, diff: &FileDiff) -> Result<&'static str> {
    if diff.kind != ChangeKind::Untracked {
        return Ok("100644");
    }
    let trust_executable_bit = repo
        .gix()
        .config_snapshot()
        .boolean("core.fileMode")
        .unwrap_or(true);
    let file = repo.resolve_inside(&diff.path)?;
    Ok(if trust_executable_bit && platform::is_executable(&file) {
        "100755"
    } else {
        "100644"
    })
}

/// What `discard` will do, every path already checked.
#[derive(Debug)]
struct DiscardPlan {
    tracked: Vec<String>,
    /// Untracked files and symbolic links.
    files: Vec<String>,
    /// Untracked folder entries, each ending in `/`.
    folders: Vec<String>,
}

fn plan_discard(repo: &Repo, paths: &[String]) -> Result<DiscardPlan> {
    let index = repo.gix().index_or_empty().map_err(|e| CoreError {
        kind: ErrorKind::Io,
        message: "Could not read the index.".into(),
        detail: Some(e.to_string()),
    })?;
    let mut plan = DiscardPlan {
        tracked: Vec::new(),
        files: Vec::new(),
        folders: Vec::new(),
    };
    let unknown = |path: &str| {
        CoreError::new(
            ErrorKind::Internal,
            format!(
                "{path:?} is neither a tracked file nor in the working tree; nothing was discarded."
            ),
        )
    };
    for path in paths {
        let (name, is_folder) = folder_name(path);
        repo.check_relative(name)?;
        let tracked = index.entry_by_path(name.as_bytes().as_bstr()).is_some();
        if tracked && !is_folder {
            plan.tracked.push(name.to_owned());
            continue;
        }
        match on_disk(repo.workdir(), name) {
            Some(OnDisk::Folder) if is_folder => {
                if repo
                    .workdir()
                    .join(name)
                    .join(".git")
                    .symlink_metadata()
                    .is_ok()
                {
                    return Err(CoreError::new(
                        ErrorKind::Internal,
                        format!(
                            "{path:?} is a separate Git repository; memegit does not delete \
                             it. Nothing was discarded."
                        ),
                    ));
                }
                plan.folders.push(format!("{name}/"));
            }
            Some(OnDisk::Other) if !is_folder => plan.files.push(name.to_owned()),
            _ => return Err(unknown(path)),
        }
    }
    Ok(plan)
}

enum OnDisk {
    /// A real folder, not a symbolic link to one.
    Folder,
    /// A file, symbolic link or other entry.
    Other,
}

/// What is at `rel` without following any symbolic link: `None` when nothing is there, or
/// when a folder on the way is a symbolic link (Git never looks beyond one).
fn on_disk(workdir: &Path, rel: &str) -> Option<OnDisk> {
    let mut full = workdir.to_path_buf();
    let mut names = rel.split('/').peekable();
    while let Some(name) = names.next() {
        full.push(name);
        let file_type = full.symlink_metadata().ok()?.file_type();
        if names.peek().is_some() {
            if !file_type.is_dir() {
                return None;
            }
        } else if file_type.is_dir() {
            return Some(OnDisk::Folder);
        } else {
            return Some(OnDisk::Other);
        }
    }
    None
}

/// `path` without one trailing `/`, and whether it had one (an untracked folder entry).
fn folder_name(path: &str) -> (&str, bool) {
    match path.strip_suffix('/') {
        Some(name) => (name, true),
        None => (path, false),
    }
}

/// `git <args> --pathspec-from-file=- --pathspec-file-nul --` with `paths` on standard
/// input, NUL-separated, read literally.
fn from_stdin(args: &[&str], paths: &[String]) -> GitCmd {
    let mut cmd = literal(GitCmd::new(args.iter().copied().chain([
        "--pathspec-from-file=-",
        "--pathspec-file-nul",
        "--",
    ])));
    let mut input = Vec::new();
    for path in paths {
        input.extend_from_slice(path.as_bytes());
        input.push(0);
    }
    cmd.stdin = Some(input);
    cmd
}

fn literal(mut cmd: GitCmd) -> GitCmd {
    cmd.extra_env.push((LITERAL.0.into(), LITERAL.1.into()));
    cmd
}

/// `git clean -f -q <extra> -- <paths>`.
fn clean_args(extra: &[&str], paths: &[String]) -> GitCmd {
    GitCmd::new(
        ["clean", "-f", "-q"]
            .into_iter()
            .chain(extra.iter().copied())
            .chain(["--"])
            .map(str::to_owned)
            .chain(paths.iter().cloned()),
    )
}

/// `paths` in consecutive groups of at most [`MAX_ARG_BYTES`] bytes each.
fn arg_groups(paths: &[String]) -> Vec<&[String]> {
    let mut groups = Vec::new();
    let (mut start, mut bytes) = (0, 0);
    for (i, path) in paths.iter().enumerate() {
        if i > start && bytes + path.len() + 1 > MAX_ARG_BYTES {
            groups.push(&paths[start..i]);
            (start, bytes) = (i, 0);
        }
        bytes += path.len() + 1;
    }
    if start < paths.len() {
        groups.push(&paths[start..]);
    }
    groups
}

/// Runs file-system work off the async threads.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| CoreError {
            kind: ErrorKind::Internal,
            message: "A repository read stopped unexpectedly.".into(),
            detail: Some(e.to_string()),
        })?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arg_groups_stay_under_the_limit_and_keep_every_path_in_order() {
        let paths: Vec<String> = (0..10_000)
            .map(|i| format!("dir/file-{i:05}.txt"))
            .collect();
        let groups = arg_groups(&paths);
        assert!(groups.len() > 1);
        for g in &groups {
            assert!(g.iter().map(|p| p.len() + 1).sum::<usize>() <= MAX_ARG_BYTES);
        }
        let joined: Vec<&String> = groups.iter().flat_map(|g| g.iter()).collect();
        assert_eq!(joined, paths.iter().collect::<Vec<_>>());
        assert!(arg_groups(&[]).is_empty());
    }

    #[test]
    fn folder_name_strips_one_slash() {
        assert_eq!(folder_name("dir/"), ("dir", true));
        assert_eq!(folder_name("dir"), ("dir", false));
        assert_eq!(folder_name("dir//"), ("dir/", true));
    }
}
