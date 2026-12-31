//! Tags: making an annotated tag, and pushing one tag to the active remote. Both are
//! steps; the tag can be undone, the push cannot (it ends undo as Push does).
//!
//! A tag's name comes from the interface and is checked in-process
//! ([`is_tag_name`]) before any Git command runs: it never begins with `-`, and it is
//! passed after `--end-of-options` or inside a full reference name. What a tag tags is
//! passed as [`revision_arg`] gives it, followed by `^{commit}`, after
//! `--end-of-options`.

use crate::repo::is_tag_name;
use crate::steps::StepKind;
use crate::steps::spec::{StepArgs, StepSpec};
use crate::write::branch_ops::has_ref;
use crate::write::commit_ops::explain;
use crate::write::history_ops::{refused, revision_arg};
use crate::write::progress::Progress;
use crate::write::remote_ops::{
    NO_PROGRAM_TRANSPORTS, PushRefused, lacks_workflow_scope, push_remote, run_push, shown_summary,
};
use crate::write::{CancelToken, GitCmd, RepoWriter};
use crate::{CoreError, ErrorKind, Result};

impl RepoWriter {
    /// An annotated tag NAME on the commit `target` resolves to now, with `message`.
    ///
    /// `target` is a branch, remote branch, tag or full commit id, passed to Git as
    /// [`revision_arg`] gives it (a full `refs/heads/main` as `main` when that leads back to
    /// it) followed by `^{commit}`, so a tag as the target gives a tag on its commit. The
    /// message goes on standard input and is kept as written (`--cleanup=whitespace`: only
    /// blank space around it and trailing blank space on its lines go). No signing flag is passed: Git's own
    /// `tag.gpgSign` decides, and a signing failure gets the pinentry hint commit gives.
    ///
    /// Refused before Git runs: a name that is not a tag name (`“NAME” is not a valid tag
    /// name.`), a tag of that name that exists (`Tag NAME exists already.`), a message that
    /// is empty after trimming (`A tag needs a message.`), and a target that leads to no
    /// commit. A name that is not a tag name is not kept in the step (whose title is then
    /// `Make a tag`).
    pub async fn tag_create(&self, name: &str, target: &str, message: &str) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::Tag,
            args: StepArgs::Tag {
                name: kept_tag(name),
                target: target.into(),
            },
        };
        self.step(spec, async |turn| {
            check_tag_name(name)?;
            if has_ref(turn.repo(), &format!("refs/tags/{name}")) {
                return Err(refused(format!("Tag {name} exists already.")));
            }
            if message.trim().is_empty() {
                return Err(refused("A tag needs a message."));
            }
            // On the commit, also when the target is a tag: never a tag of a tag.
            let target = format!("{}^{{commit}}", revision_arg(turn.repo(), target)?);
            let mut cmd = GitCmd::new([
                "tag",
                "-a",
                // What the person wrote is what the tag says: only blank space around it
                // goes. Git's default for tags, `strip`, would drop lines starting with `#`.
                "--cleanup=whitespace",
                "-F",
                "-",
                "--end-of-options",
                name,
                target.as_str(),
            ]);
            cmd.stdin = Some(message.as_bytes().to_vec());
            turn.run(cmd).await.map_err(explain)?;
            Ok(())
        })
        .await
    }

    /// Pushes refs/tags/NAME to the active remote. No force.
    ///
    /// A Push step (`Push tag NAME`): it cannot be undone and, once it succeeds, ends undo
    /// for every step before it. The remote is chosen, and credentials, progress and
    /// cancelling work, as for [`RepoWriter::push`]; no upstream is set and no lease is
    /// used. Refused before Git runs: a name that is not a tag name, no tag of that name
    /// (`There is no tag named “NAME”.`), no remote (Push's own words). A tag the remote
    /// refuses (one of that name there already, say) fails as `The remote refused tag
    /// NAME: ` and Git's words from its status line, with Git's output in the detail.
    pub async fn push_tag(
        &self,
        op_id: Option<&str>,
        name: &str,
        on_progress: impl Fn(Progress) + Send + 'static,
        cancel: &CancelToken,
    ) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::Push,
            args: StepArgs::PushTag {
                name: kept_tag(name),
            },
        };
        self.step_cancellable(spec, cancel, async |turn| {
            check_tag_name(name)?;
            let full = format!("refs/tags/{name}");
            if !has_ref(turn.repo(), &full) {
                return Err(refused(format!("There is no tag named “{name}”.")));
            }
            let remote = push_remote(turn, cancel).await?;
            let mut args: Vec<String> = NO_PROGRAM_TRANSPORTS.map(String::from).to_vec();
            args.extend(
                [
                    "push",
                    "--progress",
                    "--porcelain",
                    "--no-follow-tags",
                    "--",
                ]
                .map(String::from),
            );
            args.extend([remote.clone(), format!("{full}:{full}")]);
            let Some(PushRefused { err, line }) = run_push(
                turn,
                args,
                &remote,
                (&full, &full),
                op_id,
                on_progress,
                cancel,
            )
            .await?
            else {
                return Ok(());
            };
            // A refusal for the `workflow` permission keeps the runner's own sentence.
            let Some((_, summary)) =
                line.filter(|(flag, summary)| flag == "!" && !lacks_workflow_scope(flag, summary))
            else {
                return Err(err);
            };
            Err(CoreError {
                kind: ErrorKind::GitFailed,
                message: format!(
                    "The remote refused tag {name}: {}",
                    shown_summary(reason(&summary))
                ),
                detail: err.detail,
                log_entry: err.log_entry,
                access: None,
            })
        })
        .await
    }
}

/// `name` as a step keeps it: a tag name, which holds no password or token; empty
/// otherwise.
fn kept_tag(name: &str) -> String {
    if is_tag_name(name) {
        name.into()
    } else {
        String::new()
    }
}

/// Refuses a name that is not a tag name.
fn check_tag_name(name: &str) -> Result<()> {
    if is_tag_name(name) {
        Ok(())
    } else {
        Err(refused(format!("“{name}” is not a valid tag name.")))
    }
}

/// Git's words in a status line's summary: `already exists` from `[rejected] (already
/// exists)`; the whole summary when it is not of that form.
fn reason(summary: &str) -> &str {
    summary
        .split_once(" (")
        .filter(|(flag, _)| flag.starts_with('[') && flag.ends_with(']'))
        .and_then(|(_, rest)| rest.strip_suffix(')'))
        .unwrap_or(summary)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reason_is_read_from_the_summary() {
        assert_eq!(reason("[rejected] (already exists)"), "already exists");
        assert_eq!(reason("[remote rejected] (hook declined)"), "hook declined");
        assert_eq!(reason("[rejected]"), "[rejected]");
        assert_eq!(reason("something else"), "something else");
    }
}
