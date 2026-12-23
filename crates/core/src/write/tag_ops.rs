//! Tags: making an annotated tag, and pushing one tag to the active remote. Both are
//! steps; the tag can be undone, the push cannot (it ends undo as Push does).
//!
//! A tag's name comes from the interface and is checked in-process
//! ([`is_tag_name`]) before any Git command runs: it never begins with `-`, and it is
//! passed after `--end-of-options` or inside a full reference name. What a tag tags is
//! passed as [`revision_arg`] gives it, after `--end-of-options`.

use crate::prompt::PromptOperation;
use crate::repo::is_tag_name;
use crate::steps::StepKind;
use crate::steps::spec::{StepArgs, StepSpec};
use crate::write::branch_ops::has_ref;
use crate::write::commit_ops::explain;
use crate::write::history_ops::{refused, revision_arg};
use crate::write::progress::Progress;
use crate::write::remote_ops::{
    NO_PROGRAM_TRANSPORTS, flush, push_remote, remote_addresses, shown_summary, status_line,
    with_progress,
};
use crate::write::{CancelToken, GitCmd, RepoWriter};
use crate::{CoreError, ErrorKind, Result};

impl RepoWriter {
    /// An annotated tag NAME on the commit `target` resolves to now, with `message`.
    ///
    /// `target` is a branch, remote branch, tag or full commit id, passed to Git as
    /// [`revision_arg`] gives it (a full `refs/heads/main` as `main` when that leads back to
    /// it). The message goes on standard input. No signing flag is passed: Git's own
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
            let target = revision_arg(turn.repo(), target)?;
            let mut cmd = GitCmd::new([
                "tag",
                "-a",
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
            let mut cmd = GitCmd::new(args.clone());
            // 1: the tag was not updated. Its status line is read before failing.
            cmd.ok_codes = vec![0, 1];
            cmd.remote_addresses = remote_addresses(turn, std::slice::from_ref(&remote))?;
            let (cmd, pacer) = with_progress(cmd, on_progress);
            let result = turn.run_as(cmd, PromptOperation::Push, op_id, cancel).await;
            flush(&pacer);
            let out = result?;
            if out.code == 0 {
                return Ok(());
            }
            let err = turn.failure(&out, &args);
            if err.kind != ErrorKind::GitFailed {
                return Err(err);
            }
            let Some((flag, summary)) = status_line(&out.stdout, &full, &full) else {
                return Err(err);
            };
            // The one line's summary joins the detail, as Push adds it: text from the server.
            let note = format!("Git's status for {full}: {}", shown_summary(&summary));
            let detail = match err.detail {
                Some(detail) if !detail.is_empty() => format!("{detail}\n{note}"),
                _ => note,
            };
            if flag != "!" {
                return Err(CoreError {
                    detail: Some(detail),
                    ..err
                });
            }
            Err(CoreError {
                kind: ErrorKind::GitFailed,
                message: format!(
                    "The remote refused tag {name}: {}",
                    shown_summary(reason(&summary))
                ),
                detail: Some(detail),
                log_entry: err.log_entry,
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
