//! The two sides of a conflicted file, for the conflict editor's side-by-side view.

use gix::bstr::ByteSlice;
use gix::index::entry::Stage;
use serde::Serialize;

use super::diff::{self, MAX_DIFF_BYTES};
use super::read_error;
use crate::write::history_ops::refused;
use crate::{Repo, Result};

/// One side of a conflicted file, as the side-by-side view shows it.
#[derive(Serialize, specta::Type, Clone, PartialEq, Eq, Debug)]
pub enum SideText {
    /// The side's content, exactly as stored (line endings and a missing final newline
    /// kept).
    Text(String),
    /// The side has no such file: it deleted it, or never had it.
    Absent,
    /// The side's content cannot be shown as text; the sentence says why (binary, too
    /// large, not UTF-8, a symbolic link or a submodule).
    CannotShow(String),
}

/// A conflicted file as each side has it: `ours` is index stage 2, `theirs` stage 3
/// (Git's meaning, as in [`ConflictSide`](crate::write::ConflictSide)).
#[derive(Serialize, specta::Type, Clone, PartialEq, Eq, Debug)]
pub struct ConflictSides {
    /// Index stage 2: the side of the branch checked out (for a merge).
    pub ours: SideText,
    /// Index stage 3: the side being brought in (for a merge).
    pub theirs: SideText,
}

/// The two sides of the conflicted `path`, read in-process from the index and the
/// object store; no Git process is started and no filter or conversion runs, so the
/// text is the side as stored.
///
/// `path` is acted on only when it is, byte for byte, a path the index lists as
/// conflicted when it is read now (the same entries the status reports as conflicted);
/// otherwise the read is refused and nothing else is read. Each side is bounded by
/// [`MAX_DIFF_BYTES`], checked in the object's header before it is decoded.
pub fn conflict_sides(repo: &Repo, path: &str) -> Result<ConflictSides> {
    repo.check_relative(path)?;
    let gix = repo.gix_for_read()?;
    // A refusal, made as the core makes every refusal (the same one `conflict_take` gives).
    let not_conflicted = || refused(format!("{path:?} has no conflict to resolve."));
    if !gix.index_path().exists() {
        return Err(not_conflicted());
    }
    let index = gix
        .open_index()
        .map_err(|e| read_error("Could not read the index.", e))?;
    let listed = index
        .entries()
        .iter()
        .any(|e| e.stage() != Stage::Unconflicted && e.path(&index) == path.as_bytes());
    if !listed {
        return Err(not_conflicted());
    }
    let side = |stage| {
        let found = index
            .entry_by_path_and_stage(path.as_bytes().as_bstr(), stage)
            .map(|e| (e.mode, e.id));
        side_text(&gix, found)
    };
    Ok(ConflictSides {
        ours: side(Stage::Ours)?,
        theirs: side(Stage::Theirs)?,
    })
}

/// The side whose index entry is `entry` (`None`: the side has no such file). A
/// submodule or symbolic link is never read; a blob is read only after its header shows
/// it within `MAX_DIFF_BYTES`.
fn side_text(
    gix: &gix::Repository,
    entry: Option<(gix::index::entry::Mode, gix::ObjectId)>,
) -> Result<SideText> {
    use gix::index::entry::Mode;
    let Some((mode, id)) = entry else {
        return Ok(SideText::Absent);
    };
    let cannot = |why: &str| Ok(SideText::CannotShow(why.to_owned()));
    if mode.contains(Mode::COMMIT) {
        return cannot("It is a submodule on this side, so it cannot be shown as text.");
    }
    if mode.contains(Mode::SYMLINK) {
        return cannot("It is a symbolic link on this side, so it cannot be shown as text.");
    }
    let message = || format!("Could not read object {id}.");
    let size = gix
        .find_header(id)
        .map_err(|e| read_error(message(), e))?
        .size();
    if size > MAX_DIFF_BYTES {
        return Ok(SideText::CannotShow(format!(
            "It is too large to show on this side: {size} bytes, more than the {} MiB limit.",
            MAX_DIFF_BYTES / (1024 * 1024)
        )));
    }
    let mut blob = gix.find_blob(id).map_err(|e| read_error(message(), e))?;
    let data = std::mem::take(&mut blob.data);
    if diff::is_binary(&data) {
        return cannot("It is a binary file on this side, so it cannot be shown as text.");
    }
    match String::from_utf8(data) {
        Ok(text) => Ok(SideText::Text(text)),
        Err(_) => cannot("It is not valid UTF-8 text on this side, so it cannot be shown here."),
    }
}
