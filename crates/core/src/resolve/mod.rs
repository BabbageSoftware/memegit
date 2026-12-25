//! Automatic conflict resolution: a conflicted file merged again, by function, class
//! and key, from the three versions Git stored, by the vendored `weave-core` library
//! behind strict guards (see `vendor/README.md` and the design,
//! `docs/superpowers/specs/2026-12-25-optimize-document-auto-resolve-design.md`).
//!
//! - [`pure`]: the merge and its guards, with no file system and no Git: three texts and
//!   a path in, a [`Verdict`] out.
//! - [`ops`]: the writes ([`RepoWriter::auto_resolve`](crate::write::RepoWriter::auto_resolve),
//!   [`RepoWriter::auto_accept`](crate::write::RepoWriter::auto_accept),
//!   [`RepoWriter::auto_put_back`](crate::write::RepoWriter::auto_put_back)) and the read
//!   [`auto_resolved`](ops::auto_resolved), on the repository's writer like the other
//!   conflict operations.
//! - `store`: what a run keeps under the git directory (`memegit/auto-resolve/`): each
//!   file's bytes from before it was written, and a record of what was written.
//!
//! Nothing here runs at launch, in the status read or in the references read; the
//! library's statics are built on the first resolve.

pub mod ops;
pub mod pure;
mod store;

pub use ops::{
    ACCEPT_REFUSED, AcceptFailed, AutoAccept, AutoFile, AutoOutcome, AutoResolveRun, AutoResolved,
    NOT_CONFLICTED, NotTried, PutBack,
};
pub use pure::{
    Kept, KeptKind, KeptSide, LeftReason, MAX_SIDE_BYTES, Verdict, has_marker_line, resolve,
    resolve_within,
};
