//! A working-tree file's text, for the conflict editor.

use super::diff::{self, Content, Disk, MAX_DIFF_BYTES};
use crate::{CoreError, ErrorKind, Repo, Result};

/// The text of the working-tree file at the repo-relative `path`, exactly as on disk:
/// line endings are kept (`\r\n` stays `\r\n`), so writing the edited text back with
/// [`RepoWriter::file_write`](crate::write::RepoWriter::file_write) changes only what
/// was edited.
///
/// Read as the diff reader reads (no symbolic link followed anywhere on the way, no
/// blocking on a special file) and within its limit. An `Io` error, with a message that
/// says why, for a symbolic link, a folder or anything that is not a regular file, a
/// missing file, a file larger than [`MAX_DIFF_BYTES`], binary content (Git's test), or
/// text that is not valid UTF-8, which is never decoded lossily: saving a lossy copy
/// would corrupt the file.
pub fn file_text(repo: &Repo, path: &str) -> Result<String> {
    repo.check_relative(path)?;
    repo.resolve_inside(path)?;
    let refuse = |why: String| CoreError::new(ErrorKind::Io, format!("{path:?} {why}"));
    let data = match diff::read_worktree(repo.workdir(), path)? {
        Disk::File(Content::Bytes(data)) => data,
        Disk::File(Content::TooLarge(bytes)) => {
            return Err(refuse(format!(
                "is too large to edit here: {bytes} bytes, more than the {} MiB limit.",
                MAX_DIFF_BYTES / (1024 * 1024)
            )));
        }
        Disk::Absent | Disk::File(Content::Absent) => {
            return Err(refuse("is not in the working tree.".into()));
        }
        Disk::Link(_) => return Err(refuse("is a symbolic link, not a file.".into())),
        Disk::Folder => return Err(refuse("is a folder, not a file.".into())),
        Disk::Special | Disk::File(Content::Special) => {
            return Err(refuse("is not a regular file.".into()));
        }
    };
    if diff::is_binary(&data) {
        return Err(refuse(
            "is a binary file and cannot be edited as text.".into(),
        ));
    }
    String::from_utf8(data).map_err(|_| {
        refuse("is not valid UTF-8 text, so it cannot be edited here without changing it.".into())
    })
}
