//! Setting up git flow: its settings (`gitflow.*`) written to the repository's own
//! configuration, one `git config` per key, as one step, and the check of them the
//! interface asks for first; the merge a finish runs, which first checks HEAD is where
//! the plan merges; and the delete that ends a finish, which first checks the branch is
//! merged everywhere git flow merges it. The `git flow` command line is never run.
//!
//! Every branch name and prefix comes from the interface and is checked in-process
//! before any Git command runs; each value is passed after `--`, so none can be read as
//! an option.

use gix::hash::ObjectId;
use serde::Deserialize;

use crate::read::flow::{self, CONTAINS_LIMIT, Contains, kind_of, under_prefix};
use crate::repo::{is_branch_name, is_tag_name};
use crate::steps::StepKind;
use crate::steps::engine::blocking;
use crate::steps::spec::{StepArgs, StepSpec};
use crate::write::branch_ops::{delete_branch, has_ref};
use crate::write::history_ops::{merge_in_turn, refused};
use crate::write::{FastForward, GitCmd, OpOutcome, RepoWriter, WriteTurn};
use crate::{HeadState, Repo, Result};

/// The git flow settings the person chose: the two branches and the prefixes.
#[derive(Deserialize, specta::Type, Clone, Debug)]
pub struct FlowSettings {
    /// The production branch (`gitflow.branch.master`): a local branch that exists.
    pub production: String,
    /// The development branch (`gitflow.branch.develop`): a local branch that exists.
    pub development: String,
    /// The prefix of feature branches (`gitflow.prefix.feature`).
    pub feature: String,
    /// The prefix of release branches (`gitflow.prefix.release`).
    pub release: String,
    /// The prefix of hotfix branches (`gitflow.prefix.hotfix`).
    pub hotfix: String,
    /// The prefix of version tags (`gitflow.prefix.versiontag`); may be empty.
    pub version_tag: String,
}

/// The keys the `git flow` command line expects that the app does not ask for, with its
/// defaults: written only when unset in every scope.
const UNASKED: [(&str, &str); 2] = [("bugfix", "bugfix/"), ("support", "support/")];

impl RepoWriter {
    /// Writes `settings` to the repository's own configuration as git flow's keys, in the
    /// order `gitflow.branch.master`, `gitflow.branch.develop`, then the feature,
    /// release, hotfix and version tag prefixes, each replacing every value it had; then
    /// `gitflow.prefix.bugfix` and `gitflow.prefix.support` with the command line's
    /// defaults, each only when unset in every scope. One step, which cannot be undone.
    ///
    /// Refused before any Git command runs: a repository with no commits; the same branch
    /// twice; a branch that is not a local branch that exists; a prefix that is empty,
    /// cannot begin a branch name, or begins with another (or is begun by one); a branch
    /// that begins with a prefix; a version tag prefix that cannot begin a tag name.
    pub async fn flow_setup(&self, settings: &FlowSettings) -> Result<()> {
        let spec = StepSpec {
            kind: StepKind::FlowSetup,
            args: StepArgs::None,
        };
        self.step(spec, async |turn| {
            check(turn.repo(), settings, Development::MustExist)?;
            let unset = unset_keys(turn)?;
            let values = [
                ("gitflow.branch.master", settings.production.as_str()),
                ("gitflow.branch.develop", settings.development.as_str()),
                ("gitflow.prefix.feature", settings.feature.as_str()),
                ("gitflow.prefix.release", settings.release.as_str()),
                ("gitflow.prefix.hotfix", settings.hotfix.as_str()),
                ("gitflow.prefix.versiontag", settings.version_tag.as_str()),
            ];
            let defaults = unset.iter().map(|(key, value)| (key.as_str(), *value));
            for (key, value) in values.into_iter().chain(defaults) {
                turn.run(GitCmd::new([
                    "config",
                    "--local",
                    "--replace-all",
                    "--",
                    key,
                    value,
                ]))
                .await?;
            }
            Ok(())
        })
        .await
    }
}

/// What set up would refuse in `repo` with `settings`, read before the interface creates
/// a development branch that does not exist yet: every refusal of
/// [`RepoWriter::flow_setup`] but that one. A read: it takes no write turn and runs no Git
/// command.
pub fn flow_setup_check(repo: &Repo, settings: &FlowSettings) -> Result<()> {
    check(repo, settings, Development::MayBeMissing)
}

impl RepoWriter {
    /// Merges `rev` (the flow branch's full reference name, from the finish plan) into
    /// `into` (a short name) as a finish does: always a merge commit, whatever the
    /// fast-forward setting says. Inside the turn, before any Git command runs, refused
    /// unless HEAD is the local branch `into`: `NAME is not the current branch any more.
    /// Finish again: it carries on from where things are.` Otherwise
    /// [`RepoWriter::merge`]'s own step and body: its title, record, undo and conflicts.
    pub async fn flow_merge(&self, rev: &str, into: &str) -> Result<OpOutcome> {
        let spec = StepSpec {
            kind: StepKind::Merge,
            args: StepArgs::Rev(rev.into()),
        };
        self.step(spec, async |turn| {
            match turn.repo().head()? {
                HeadState::Branch(name) if name == into => {}
                _ => {
                    return Err(refused(format!(
                        "{into} is not the current branch any more. Finish again: it carries \
                         on from where things are."
                    )));
                }
            }
            merge_in_turn(turn, rev, FastForward::Never).await
        })
        .await
    }
}

impl RepoWriter {
    /// Deletes the feature, release or hotfix branch `branch` at the end of a finish: a
    /// step, `Delete branch NAME`, with the record and undo of [`RepoWriter::branch_delete`].
    /// Inside the turn, before any Git command runs, the settings are read and the branch
    /// is refused when it is no flow branch, or when a branch it must be merged into (the
    /// development branch; for a release or hotfix the production branch first) does not
    /// contain its tip: `NAME is not merged into TARGET yet.` Then every check of
    /// [`RepoWriter::branch_delete`], then a forced delete: Git's own check compares the
    /// branch with its upstream, which is not the question here.
    pub async fn flow_delete(&self, branch: &str) -> Result<()> {
        self.step(delete_spec(branch), async |turn| {
            delete_merged(turn, branch, CONTAINS_LIMIT).await
        })
        .await
    }

    /// [`RepoWriter::flow_delete`] with walks of at most `limit` commits, for the tests of
    /// a walk that gives up.
    #[cfg(test)]
    async fn flow_delete_within(&self, branch: &str, limit: usize) -> Result<()> {
        self.step(delete_spec(branch), async |turn| {
            delete_merged(turn, branch, limit).await
        })
        .await
    }
}

/// The flow delete's step: `Delete branch NAME`, forced.
fn delete_spec(branch: &str) -> StepSpec {
    StepSpec {
        kind: StepKind::BranchDelete,
        args: StepArgs::Delete {
            name: branch.into(),
            force: true,
        },
    }
}

/// The flow delete's body, within `turn`: [`check_merged`] with walks of at most `limit`
/// commits, then the forced delete.
async fn delete_merged(turn: &WriteTurn<'_>, branch: &str, limit: usize) -> Result<()> {
    check_merged(turn, branch, limit).await?;
    delete_branch(turn, branch, true).await
}

/// Refuses `branch` when it is no flow branch under the settings as they are now, or a
/// branch it must be merged into does not contain its tip. A branch that does not exist
/// is left to [`delete_branch`]'s own refusal.
///
/// The walks of [`flow::merged_into`] (at most `limit` commits each) run on the blocking
/// pool. Where one gives up, Git is asked: `git merge-base --is-ancestor`, with the two
/// commit ids; any answer but yes or no refuses.
async fn check_merged(turn: &WriteTurn<'_>, branch: &str, limit: usize) -> Result<()> {
    let repo = turn.repo().clone();
    let owned = branch.to_string();
    let found = blocking(move || -> Result<Option<Walked>> {
        let branch = owned.as_str();
        let gix = repo.gix_for_read()?;
        let settings = flow::read_settings(&gix);
        let Some((flow, kind)) = settings.as_ref().and_then(|settings| {
            is_branch_name(branch)
                .then(|| kind_of(settings, branch))
                .flatten()
                .map(|(kind, _)| (settings, kind))
        }) else {
            return Err(flow::not_a_flow_branch(branch));
        };
        let Some(tip) = flow::local_tip(&gix, branch) else {
            return Ok(None);
        };
        Ok(Some((
            tip,
            flow::merged_into(&gix, flow, kind, tip, limit)?,
        )))
    })
    .await??;
    let Some((tip, targets)) = found else {
        return Ok(());
    };
    for (target, contains) in targets {
        let merged = match contains {
            Contains::Yes => true,
            Contains::No => false,
            Contains::Unknown(at) => is_ancestor(turn, tip, at).await?,
        };
        if !merged {
            return Err(refused(format!(
                "{branch} is not merged into {target} yet."
            )));
        }
    }
    Ok(())
}

/// The flow branch's tip, and each branch it must be merged into with whether it
/// contains that tip.
type Walked = (ObjectId, Vec<(String, Contains)>);

/// Whether commit `ancestor` is reachable from commit `of`, from `git merge-base
/// --is-ancestor` (exit 0 yes, 1 no; any other exit is an error).
async fn is_ancestor(turn: &WriteTurn<'_>, ancestor: ObjectId, of: ObjectId) -> Result<bool> {
    let (ancestor, of) = (ancestor.to_string(), of.to_string());
    let mut cmd = GitCmd::new([
        "merge-base",
        "--is-ancestor",
        ancestor.as_str(),
        of.as_str(),
    ]);
    cmd.ok_codes = vec![0, 1];
    Ok(turn.run(cmd).await?.code == 0)
}

/// Whether [`check`] requires the development branch to exist.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Development {
    /// Set up writes the settings: the development branch must be a local branch now.
    MustExist,
    /// The interface creates it when the check passes.
    MayBeMissing,
}

/// Refuses `settings`, in the order the interface shows the reasons, or a repository
/// with no commits.
fn check(repo: &Repo, settings: &FlowSettings, development: Development) -> Result<()> {
    if matches!(repo.head()?, HeadState::Unborn(_)) {
        return Err(refused("Make a first commit before setting up git flow."));
    }
    if settings.production == settings.development {
        return Err(refused(
            "The production and development branches must be two different branches.",
        ));
    }
    let branches = [
        (&settings.production, true),
        (&settings.development, development == Development::MustExist),
    ];
    for (branch, must_exist) in branches {
        if !is_branch_name(branch)
            || (must_exist && !has_ref(repo, &format!("refs/heads/{branch}")))
        {
            return Err(refused(format!("There is no branch named “{branch}”.")));
        }
    }
    let prefixes = [
        ("feature", &settings.feature),
        ("release", &settings.release),
        ("hotfix", &settings.hotfix),
    ];
    for (kind, prefix) in prefixes {
        if prefix.is_empty() || !is_branch_name(&format!("{prefix}x")) {
            return Err(refused(format!(
                "“{prefix}” cannot be the prefix of {kind} branches."
            )));
        }
    }
    for (i, (a, first)) in prefixes.iter().enumerate() {
        for (b, second) in &prefixes[i + 1..] {
            if first.starts_with(second.as_str()) || second.starts_with(first.as_str()) {
                return Err(refused(format!(
                    "The {a} and {b} prefixes overlap: one begins with the other."
                )));
            }
        }
    }
    let words = prefixes.map(|(kind, _)| kind);
    let prefixes = prefixes.map(|(_, prefix)| prefix.as_str());
    for (role, branch) in [
        ("production", &settings.production),
        ("development", &settings.development),
    ] {
        if let Some((at, _)) = under_prefix(&prefixes, branch) {
            return Err(refused(format!(
                "The {role} branch cannot begin with the {} prefix.",
                words[at]
            )));
        }
    }
    let tag = &settings.version_tag;
    if !tag.is_empty() && !is_tag_name(&format!("{tag}1")) {
        return Err(refused(format!("“{tag}” cannot begin a tag name.")));
    }
    Ok(())
}

/// The keys of [`UNASKED`] unset in every scope, with their defaults, read in-process.
fn unset_keys(turn: &WriteTurn<'_>) -> Result<Vec<(String, &'static str)>> {
    let gix = turn.repo().gix_for_read()?;
    let config = gix.config_snapshot();
    let plumbing = config.plumbing();
    Ok(UNASKED
        .into_iter()
        .filter(|(key, _)| {
            plumbing
                .string_by("gitflow", Some("prefix".into()), key)
                .is_none()
        })
        .map(|(key, value)| (format!("gitflow.prefix.{key}"), value))
        .collect())
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use crate::oplog::OpLog;
    use crate::platform;
    use crate::write::{EnvSource, GitRunner, RepoWriter};
    use crate::{ErrorKind, Repo};

    /// `git args` in `dir` with no user or system configuration; returns trimmed stdout.
    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_ALLOW_PROTOCOL", "file")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8_lossy(&out.stdout).trim_end().to_string()
    }

    /// A repository on `develop` with git flow's defaults in its own configuration and
    /// `feature/login`, a commit ahead of `main`, merged into `develop` when `merged`.
    fn repository(merged: bool) -> (tempfile::TempDir, std::path::PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().canonicalize().unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        for (key, value) in [
            ("user.name", "Test"),
            ("user.email", "test@example.com"),
            ("commit.gpgsign", "false"),
            ("gitflow.branch.master", "main"),
            ("gitflow.branch.develop", "develop"),
            ("gitflow.prefix.feature", "feature/"),
            ("gitflow.prefix.release", "release/"),
            ("gitflow.prefix.hotfix", "hotfix/"),
            ("gitflow.prefix.versiontag", ""),
        ] {
            git(&dir, &["config", key, value]);
        }
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "first"]);
        git(&dir, &["branch", "develop"]);
        git(&dir, &["switch", "-q", "-c", "feature/login"]);
        git(&dir, &["commit", "-q", "--allow-empty", "-m", "login"]);
        git(&dir, &["switch", "-q", "develop"]);
        git(
            &dir,
            &["commit", "-q", "--allow-empty", "-m", "develop's own"],
        );
        if merged {
            git(
                &dir,
                &["merge", "-q", "--no-ff", "--no-edit", "feature/login"],
            );
        }
        (root, dir)
    }

    /// A writer of `dir` whose Git reads no user or system configuration, running `git`
    /// (the one found, by default).
    fn writer_with(dir: &Path, git: Option<PathBuf>) -> (RepoWriter, Arc<OpLog>) {
        let mut env: HashMap<String, String> = std::env::vars().collect();
        env.insert("GIT_CONFIG_NOSYSTEM".into(), "1".into());
        env.insert("GIT_CONFIG_GLOBAL".into(), "/dev/null".into());
        env.insert("GIT_ALLOW_PROTOCOL".into(), "file".into());
        let mut location = platform::locate_git().unwrap();
        if let Some(path) = git {
            location.path = path;
        }
        let oplog = Arc::new(OpLog::new(|_| {}));
        let runner = GitRunner::new(location, EnvSource::fixed(env), oplog.clone(), None, None);
        let writer = RepoWriter::new(Repo::open(dir).unwrap(), Arc::new(runner), 1);
        (writer, oplog)
    }

    fn writer(dir: &Path) -> (RepoWriter, Arc<OpLog>) {
        writer_with(dir, None)
    }

    fn has_branch(dir: &Path, name: &str) -> bool {
        std::process::Command::new("git")
            .args(["rev-parse", "--verify", "--quiet", name])
            .current_dir(dir)
            .output()
            .unwrap()
            .status
            .success()
    }

    /// Whether Git was asked, from the operation log.
    fn asked_git(oplog: &OpLog) -> bool {
        oplog
            .list()
            .iter()
            .any(|e| e.command.starts_with("git merge-base --is-ancestor "))
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_merged_branch_whose_walk_gives_up_is_deleted_once_git_says_so() {
        let (_root, dir) = repository(true);
        let (writer, oplog) = writer(&dir);
        writer.flow_delete_within("feature/login", 0).await.unwrap();
        assert!(asked_git(&oplog));
        assert!(!has_branch(&dir, "refs/heads/feature/login"));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn an_unmerged_branch_whose_walk_gives_up_is_refused() {
        let (_root, dir) = repository(false);
        let (writer, oplog) = writer(&dir);
        let e = writer
            .flow_delete_within("feature/login", 0)
            .await
            .unwrap_err();
        assert_eq!(e.message, "feature/login is not merged into develop yet.");
        assert_eq!(e.kind, ErrorKind::GitFailed);
        assert!(asked_git(&oplog));
        assert!(has_branch(&dir, "refs/heads/feature/login"));
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "current_thread")]
    async fn a_failed_answer_from_git_refuses() {
        let (_root, dir) = repository(true);
        // A `git` that runs the real one but fails `merge-base`, as a broken repository would.
        let bin = tempfile::tempdir().unwrap();
        let fake = bin.path().join("git");
        let real = platform::locate_git().unwrap().path;
        std::fs::write(
            &fake,
            format!(
                "#!/bin/sh\ncase \" $* \" in *\" merge-base \"*) echo broken >&2; exit 128;; esac\nexec '{}' \"$@\"\n",
                real.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
        let (writer, oplog) = writer_with(&dir, Some(fake));
        let e = writer
            .flow_delete_within("feature/login", 0)
            .await
            .unwrap_err();
        assert_eq!(e.kind, ErrorKind::GitFailed);
        assert!(e.log_entry.is_some(), "Git's own failure: {}", e.message);
        assert!(asked_git(&oplog));
        assert!(has_branch(&dir, "refs/heads/feature/login"));
    }
}
