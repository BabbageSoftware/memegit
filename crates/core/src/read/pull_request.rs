//! What the pull request dialog opens with: everything Git knows, in one read of the
//! repository. No `git` process, no request to GitHub, no write turn.
//!
//! The branch a push goes to and how the current branch stands against it are decided by
//! the push's own rule ([`push_destination`]), so the dialog says exactly what its push
//! does. The owner and repository come only from the address of the remote the current
//! branch pushes to ([`home_remote`](super::upstream::home_remote): its upstream's remote,
//! else the active remote) through the check a remote is added with ([`github_repo_of`]);
//! no address leaves this read.

use gix::hash::ObjectId;
use gix::revwalk::graph::Commit;
use serde::Serialize;

use super::refs::{self, WalkLimits, is_usable_remote};
use super::upstream::home_remote_in;
use super::{lossy, read_error};
use crate::github::pulls::GithubRepo;
use crate::write::github_remote::github_repo_of;
use crate::write::remote_ops::{current_push_branch, push_destination, tracking_ref};
use crate::{HeadState, Repo, Result};

/// The most characters the preset title has, as the dialog's title field allows.
const MAX_TITLE_CHARS: usize = 256;

/// The branches preset as the target, in this order, when the remote's own `HEAD` names
/// none that is listed.
const USUAL_TARGETS: [&str; 3] = ["main", "master", "develop"];

/// How the current branch stands against the branch a push goes to, as the repository has
/// that branch now (not the upstream's counts).
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// The repository has no copy of the branch a push goes to: never pushed, or its
    /// configured upstream is gone from the remote.
    NotOnRemote,
    /// Both are the same commit.
    Same,
    /// The remote branch lacks this many of the branch's commits and has none of its own.
    Ahead(u32),
    /// The remote branch has commits the branch lacks.
    BehindOrDiverged,
    /// The two could not be compared: the walk between them failed, or counted nothing
    /// between two different commits (a shallow clone missing the history between them).
    /// Only the dialog's standing line says so; the pull request can still be created.
    NotCompared,
}

/// Why there is no pull request to create from here.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub enum NoPull {
    /// HEAD is detached, or its branch has no commits: `Check out a branch first.`
    NoBranch,
    /// HEAD is on a branch the push refuses as it is: a link to another branch, or a name
    /// starting with `-`: `This branch cannot be pushed as it is: it links to another
    /// branch, or its name starts with "-".`
    BranchRefused,
    /// No remote the branch pushes to (its upstream's, else the active one), or its address
    /// is not a GitHub repository's: `This branch's remote is not a GitHub repository.`
    NotGithub,
}

/// What the pull request dialog opens with.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct PrPrepare {
    /// The current branch.
    pub branch: String,
    /// The remote the branch pushes to: its upstream's, else the active remote.
    pub remote: String,
    /// The branch a push of `branch` goes to on `remote`: its upstream there, else the
    /// same name.
    pub remote_branch: String,
    /// How `branch` stands against the repository's copy of `remote_branch`.
    pub standing: Standing,
    /// `remote`'s branches as the repository has them, short names (without
    /// `REMOTE/`), without `remote_branch` and the remote's `HEAD` pointer, sorted by name.
    pub targets: Vec<String>,
    /// The target chosen when the dialog opens: the branch `refs/remotes/REMOTE/HEAD`
    /// names, else the first of `main`, `master`, `develop`, when it is in `targets`.
    pub preset: Option<String>,
    /// The subject of the branch's newest commit, on one line without control characters,
    /// at most 256 characters.
    pub title: String,
}

/// Not serialized: what the commands need beside [`PrPrepare`].
pub struct PrContext {
    /// The owner and repository on GitHub, from `remote`'s address.
    pub repo: GithubRepo,
    /// What the dialog is sent.
    pub prepare: PrPrepare,
}

/// The small read: what a refresh of the chips, an opening and the hold after a create
/// need, decided by the same rules as [`pr_context`] (one source for the push target and
/// the address check), without counting commits, listing the remote's branches or reading
/// a commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrHead {
    /// The owner and repository on GitHub, from `remote`'s address.
    pub repo: GithubRepo,
    /// The current branch.
    pub branch: String,
    /// As [`PrPrepare::remote`].
    pub remote: String,
    /// As [`PrPrepare::remote_branch`].
    pub remote_branch: String,
    /// Whether the repository has its copy of `remote_branch`: [`PrPrepare::standing`] is
    /// not [`Standing::NotOnRemote`].
    pub on_remote: bool,
}

/// What the pull request dialog opens with, read from `repo` now; `Ok(Err(_))` when there
/// is no pull request to create from here. `Err` only when the repository cannot be read.
pub fn pr_context(repo: &Repo) -> Result<std::result::Result<PrContext, NoPull>> {
    context_of(&repo.gix_for_read()?)
}

/// The repository pull requests belong to: the home remote of the
/// current branch ([`home_remote`](super::upstream::home_remote): its upstream's remote,
/// else the active remote), when that remote's address is a GitHub repository's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullHome {
    /// The owner and repository on GitHub, from the remote's address.
    pub repo: GithubRepo,
    /// The remote, a listed name.
    pub remote: String,
}

/// [`PullHome`] of `repo` now; `None` when there is no remote, or its address is not a
/// GitHub repository's.
pub fn pull_home(repo: &Repo) -> Result<Option<PullHome>> {
    let gix = repo.gix_for_read()?;
    // The branch HEAD is on before its first commit counts as the branch: its upstream's
    // remote, as the interface's rule (`pullsRemote`) reads it.
    let branch = match crate::repo::head_state(&gix)? {
        HeadState::Branch(branch) | HeadState::Unborn(branch) => Some(branch),
        HeadState::Detached(_) => None,
    };
    Ok(home_github(&gix, branch.as_deref()).map(|(remote, repo)| PullHome { repo, remote }))
}

/// The home remote of the branch `local` ([`home_remote`](super::upstream::home_remote))
/// and the GitHub repository of its address, read on the one handle `gix`: only when the
/// remote is, byte for byte, one of the configured remotes' names that may reach Git, and
/// its address is a GitHub repository's. What [`pull_home`] and
/// [`home_repo`](crate::github::repos_write::home_repo) answer from.
pub(crate) fn home_github(
    gix: &gix::Repository,
    local: Option<&str>,
) -> Option<(String, GithubRepo)> {
    let remote = home_remote_in(gix, local)?;
    let listed = refs::remote_names(gix)
        .iter()
        .any(|n| *n == remote && is_usable_remote(n));
    if !listed {
        return None;
    }
    let address = refs::stored_address(gix.config_snapshot().plumbing(), &remote);
    let repo = address.as_deref().and_then(github_repo_of)?;
    Some((remote, repo))
}

/// The small read of `repo` now ([`PrHead`]); refuses as [`pr_context`] does.
pub fn pr_head(repo: &Repo) -> Result<std::result::Result<PrHead, NoPull>> {
    Ok(head_of(&repo.gix_for_read()?)?.map(|(head, _, _)| head))
}

/// Runs `f` with a check of whether a name is one of `remote`'s branches as
/// [`PrPrepare::targets`] lists them (`remote_branch` aside): the base of an open pull
/// request is kept only then. One handle on `repo` for every name `f` asks about.
pub fn with_targets<T>(
    repo: &Repo,
    remote: &str,
    f: impl FnOnce(&dyn Fn(&str) -> bool) -> T,
) -> Result<T> {
    let gix = repo.gix_for_read()?;
    let targets = Targets::new(&gix, remote);
    Ok(f(&|name| targets.has(name)))
}

/// The name a checkout of `remote`'s branch `name` switches to as a remote branch: this
/// repository's copy of it, where the remote's fetch refspec keeps it ([`tracking_ref`]),
/// without `refs/remotes/`, when [`with_targets`] lists `name`. `None` when the
/// repository does not have it there.
pub fn remote_branch_of(repo: &Repo, remote: &str, name: &str) -> Result<Option<String>> {
    let gix = repo.gix_for_read()?;
    let found = Targets::new(&gix, remote).tracking(name);
    Ok(found.and_then(|full| {
        full.strip_prefix("refs/remotes/")
            .filter(|short| short.contains('/'))
            .map(str::to_string)
    }))
}

/// [`PrHead`] on a `gix` handle, with the branch's commit and the full name of this
/// repository's copy of the branch a push goes to.
fn head_of(
    gix: &gix::Repository,
) -> Result<std::result::Result<(PrHead, ObjectId, String), NoPull>> {
    let HeadState::Branch(branch) = crate::repo::head_state(gix)? else {
        return Ok(Err(NoPull::NoBranch));
    };
    // A branch the push refuses (a link to another branch, a name starting with `-`) is
    // no branch to create a pull request from either.
    let Ok(local) = current_push_branch(gix, &branch) else {
        return Ok(Err(if refused_as_is(gix, &branch) {
            NoPull::BranchRefused
        } else {
            NoPull::NoBranch
        }));
    };
    let Some(remote) = home_remote_in(gix, Some(&branch)) else {
        return Ok(Err(NoPull::NotGithub));
    };
    let address = refs::stored_address(gix.config_snapshot().plumbing(), &remote);
    let Some(repo) = address.as_deref().and_then(github_repo_of) else {
        return Ok(Err(NoPull::NotGithub));
    };
    let (target, tracking) = push_destination(gix, &branch, &remote);
    let remote_branch = target
        .strip_prefix("refs/heads/")
        .unwrap_or(&target)
        .to_string();
    let on_remote = tracked(gix, &tracking).is_some();
    let head = PrHead {
        repo,
        branch,
        remote,
        remote_branch,
        on_remote,
    };
    Ok(Ok((head, local, tracking)))
}

/// Whether the push refuses the branch HEAD names for what it is, not for being gone:
/// the name HEAD points to (as [`current_push_branch`] reads it; `branch` when HEAD is not
/// symbolic) starts with `-`, or is a link to another branch (a symbolic reference).
fn refused_as_is(gix: &gix::Repository, branch: &str) -> bool {
    let direct = gix
        .find_reference("HEAD")
        .ok()
        .and_then(|head| match head.target() {
            gix::refs::TargetRef::Symbolic(to) => Some(to.as_bstr().to_string()),
            gix::refs::TargetRef::Object(_) => None,
        })
        .unwrap_or_else(|| format!("refs/heads/{branch}"));
    let short = direct.strip_prefix("refs/heads/").unwrap_or(&direct);
    short.starts_with('-')
        || gix
            .try_find_reference(direct.as_str())
            .ok()
            .flatten()
            .is_some_and(|r| r.target().try_id().is_none())
}

/// [`pr_context`], on a `gix` handle.
fn context_of(gix: &gix::Repository) -> Result<std::result::Result<PrContext, NoPull>> {
    let (head, local, tracking) = match head_of(gix)? {
        Ok(found) => found,
        Err(no) => return Ok(Err(no)),
    };
    let PrHead {
        repo,
        branch,
        remote,
        remote_branch,
        on_remote: _,
    } = head;
    let standing = standing(gix, local, &tracking);
    let prefix = format!("refs/remotes/{remote}/");
    let mut targets = remote_branches(gix, &prefix)?;
    targets.retain(|t| *t != remote_branch);
    let preset = preset(gix, &prefix, &targets);
    let title = title(gix, local)?;
    Ok(Ok(PrContext {
        repo,
        prepare: PrPrepare {
            branch,
            remote,
            remote_branch,
            standing,
            targets,
            preset,
            title,
        },
    }))
}

/// The commit `tracking` (a full reference name) is at, when the repository has it.
fn tracked(gix: &gix::Repository, tracking: &str) -> Option<ObjectId> {
    gix.try_find_reference(tracking)
        .ok()
        .flatten()
        .and_then(|mut r| r.peel_to_id().ok().map(|id| id.detach()))
}

/// The check [`with_targets`] gives: whether a branch of one remote is in this
/// repository, where the remote's fetch refspec keeps it ([`tracking_ref`], as delete and
/// set-upstream find it), each folder listed once, on the first name asked about there.
struct Targets<'a> {
    /// The repository whose references are listed.
    gix: &'a gix::Repository,
    /// The remote whose branches are asked about, by name: only used to find where its
    /// fetch refspec keeps them.
    remote: String,
    /// By folder (the full name of this repository's copy of a branch, up to its last
    /// `/`): the full names in it that are not symbolic references, as Git lists them.
    listed: std::cell::RefCell<std::collections::HashMap<String, Vec<Vec<u8>>>>,
}

impl<'a> Targets<'a> {
    /// Nothing listed yet: each folder is listed on the first name asked about in it.
    fn new(gix: &'a gix::Repository, remote: &str) -> Self {
        Targets {
            gix,
            remote: remote.to_string(),
            listed: std::cell::RefCell::default(),
        }
    }

    /// Whether `name` is one of the remote's branches as this repository has them: not
    /// `HEAD`, not a symbolic reference. Byte for byte a listed name, never a lookup by
    /// name (a file system that ignores case or Unicode normalisation finds `main` for
    /// `Main`).
    fn has(&self, name: &str) -> bool {
        self.tracking(name).is_some()
    }

    /// The full name of this repository's copy of the remote's branch `name`, when
    /// [`Targets::has`] it.
    fn tracking(&self, name: &str) -> Option<String> {
        if name.is_empty() || name == "HEAD" {
            return None;
        }
        let full = tracking_ref(self.gix, &self.remote, &format!("refs/heads/{name}"));
        let folder = &full[..=full.rfind('/')?];
        let mut listed = self.listed.borrow_mut();
        let names = listed
            .entry(folder.to_string())
            .or_insert_with(|| self.list(folder));
        names
            .iter()
            .any(|listed| listed.as_slice() == full.as_bytes())
            .then_some(full)
    }

    /// The full names under `prefix`; none when the references cannot be read.
    fn list(&self, prefix: &str) -> Vec<Vec<u8>> {
        let Ok(platform) = self.gix.references() else {
            return Vec::new();
        };
        let Ok(iter) = platform.prefixed(prefix.as_bytes()) else {
            return Vec::new();
        };
        // A ref file that cannot be read or decoded is skipped, as the references read does.
        iter.flatten()
            .filter(|r| r.target().try_name().is_none())
            .map(|r| r.name().as_bstr().to_vec())
            .collect()
    }
}

/// How the branch at `local` stands against `tracking` (the full name of this
/// repository's copy of the branch a push goes to). Counted as the branch list counts a
/// branch against its upstream ([`refs::walk`], no limit). Only the same commit is
/// [`Standing::Same`]: a walk that fails, or that counts nothing between two different
/// commits, is [`Standing::NotCompared`], never "up to date", and never stops the dialog.
fn standing(gix: &gix::Repository, local: ObjectId, tracking: &str) -> Standing {
    let Some(remote) = tracked(gix, tracking) else {
        return Standing::NotOnRemote;
    };
    if remote == local {
        return Standing::Same;
    }
    let cache = gix.commit_graph_if_enabled().ok().flatten();
    let mut graph = gix.revision_graph::<Commit<u8>>(cache.as_ref());
    match refs::walk(&mut graph, local, remote, WalkLimits::NONE) {
        Err(_) => Standing::NotCompared,
        Ok(walk) => match (walk.ahead, walk.behind) {
            (0, 0) => Standing::NotCompared,
            (ahead, 0) => Standing::Ahead(ahead),
            _ => Standing::BehindOrDiverged,
        },
    }
}

/// The remote's branches under `prefix` (`refs/remotes/REMOTE/`), short names, sorted;
/// without a symbolic reference (the remote's `HEAD` pointer), `HEAD` itself, and a name
/// that is not UTF-8.
fn remote_branches(gix: &gix::Repository, prefix: &str) -> Result<Vec<String>> {
    let platform = gix
        .references()
        .map_err(|e| read_error("Could not read the references.", e))?;
    let iter = platform
        .remote_branches()
        .map_err(|e| read_error("Could not read the remote branches.", e))?;
    let mut out = Vec::new();
    // A ref file that cannot be read or decoded is skipped, as the references read does.
    for reference in iter.flatten() {
        if reference.target().try_name().is_some() {
            continue;
        }
        let Some(short) = short_under(reference.name().as_bstr(), prefix) else {
            continue;
        };
        if short != "HEAD" {
            out.push(short);
        }
    }
    out.sort();
    Ok(out)
}

/// `full` without `prefix`, when it has it and the rest is UTF-8 and not empty.
fn short_under(full: &gix::bstr::BStr, prefix: &str) -> Option<String> {
    let short = full.strip_prefix(prefix.as_bytes())?;
    let short = std::str::from_utf8(short).ok()?;
    (!short.is_empty()).then(|| short.to_string())
}

/// The target preset: the branch the remote's `HEAD` pointer (`prefix` + `HEAD`, a
/// symbolic reference to a branch under `prefix`) names, else the first of
/// [`USUAL_TARGETS`]; either only when it is in `targets`.
fn preset(gix: &gix::Repository, prefix: &str, targets: &[String]) -> Option<String> {
    let listed = |name: &str| targets.iter().any(|t| t == name);
    let pointer = format!("{prefix}HEAD");
    let from_head = gix
        .try_find_reference(pointer.as_str())
        .ok()
        .flatten()
        .and_then(|r| match r.target() {
            gix::refs::TargetRef::Symbolic(to) => short_under(to.as_bstr(), prefix),
            gix::refs::TargetRef::Object(_) => None,
        });
    from_head.filter(|name| listed(name)).or_else(|| {
        USUAL_TARGETS
            .iter()
            .find(|name| listed(name))
            .map(|name| name.to_string())
    })
}

/// The subject of commit `id` (the branch's newest), on one line ([`one_line`]).
fn title(gix: &gix::Repository, id: ObjectId) -> Result<String> {
    let commit = gix
        .find_commit(id)
        .map_err(|e| read_error("Could not read the newest commit.", e))?;
    let message = commit
        .message()
        .map_err(|e| read_error("Could not read the newest commit.", e))?;
    Ok(one_line(&lossy(message.summary().as_ref())))
}

/// `subject` without control characters (line breaks, tabs, escapes), trimmed, cut to
/// [`MAX_TITLE_CHARS`] characters.
fn one_line(subject: &str) -> String {
    let kept: String = subject.chars().filter(|c| !c.is_control()).collect();
    kept.trim().chars().take(MAX_TITLE_CHARS).collect()
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;

    /// `git args` in `dir` with no user or system configuration; returns trimmed stdout.
    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("HOME", dir)
            .env("GIT_ALLOW_PROTOCOL", "file")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim_end().to_string()
    }

    /// A repository on `main` with one commit, and `origin`, a bare repository it pushed
    /// `main` to (so `origin/main` is there), whose address is then made
    /// `https://github.com/o/r`. The temp folder, the work tree, the bare repository.
    fn fixture() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let base = root.path().canonicalize().unwrap();
        let bare = base.join("remote.git");
        let dir = base.join("work");
        std::fs::create_dir(&bare).unwrap();
        std::fs::create_dir(&dir).unwrap();
        git(&bare, &["init", "-q", "--bare", "-b", "main"]);
        git(&dir, &["init", "-q", "-b", "main"]);
        for (key, value) in [
            ("user.name", "Test"),
            ("user.email", "test@example.com"),
            ("commit.gpgsign", "false"),
        ] {
            git(&dir, &["config", key, value]);
        }
        commit(&dir, "first");
        git(&dir, &["remote", "add", "origin", bare.to_str().unwrap()]);
        git(&dir, &["push", "-q", "origin", "main"]);
        github(&dir, "https://github.com/o/r");
        (root, dir, bare)
    }

    /// Points `origin` at `address` (only its address: nothing is fetched).
    fn github(dir: &Path, address: &str) {
        git(dir, &["remote", "set-url", "origin", address]);
    }

    fn commit(dir: &Path, message: &str) {
        git(dir, &["commit", "-q", "--allow-empty", "-m", message]);
    }

    /// The read, on a handle that reads the repository's own configuration only (never
    /// the user's or the system's).
    fn read(dir: &Path) -> std::result::Result<PrContext, NoPull> {
        let gix = gix::open_opts(dir, gix::open::Options::isolated()).unwrap();
        context_of(&gix).unwrap()
    }

    fn prepare(dir: &Path) -> PrPrepare {
        match read(dir) {
            Ok(context) => context.prepare,
            Err(no) => panic!("no pull request: {no:?}"),
        }
    }

    fn no_pull(dir: &Path) -> NoPull {
        match read(dir) {
            Ok(context) => panic!("a pull request from {:?}", context.prepare),
            Err(no) => no,
        }
    }

    #[test]
    fn a_detached_head_and_an_unborn_branch_have_no_pull_request() {
        let (_root, dir, _bare) = fixture();
        git(&dir, &["switch", "-q", "--detach"]);
        assert_eq!(no_pull(&dir), NoPull::NoBranch);
        git(&dir, &["switch", "-q", "--orphan", "fresh"]);
        assert_eq!(no_pull(&dir), NoPull::NoBranch);
        // Not a GitHub remote either: the branch is what is missing first.
        github(&dir, "https://gitlab.com/o/r");
        assert_eq!(no_pull(&dir), NoPull::NoBranch);
    }

    #[test]
    fn a_branch_the_push_refuses_has_no_pull_request() {
        let (_root, dir, _bare) = fixture();
        // HEAD on a branch that is a link to another: the push refuses it.
        git(
            &dir,
            &["symbolic-ref", "refs/heads/link", "refs/heads/main"],
        );
        git(&dir, &["symbolic-ref", "HEAD", "refs/heads/link"]);
        assert_eq!(no_pull(&dir), NoPull::BranchRefused);
        // A branch whose name starts with `-`.
        git(&dir, &["update-ref", "refs/heads/-dash", "refs/heads/main"]);
        git(&dir, &["symbolic-ref", "HEAD", "refs/heads/-dash"]);
        assert_eq!(no_pull(&dir), NoPull::BranchRefused);
    }

    #[test]
    fn no_active_remote_or_an_address_elsewhere_is_not_github() {
        let (_root, dir, bare) = fixture();
        for address in [
            "https://gitlab.com/o/r",
            bare.to_str().unwrap(),
            "https://github.com.evil.example/o/r",
            "https://ghp_secret@github.com/o/r",
            "https://github.com/o",
        ] {
            github(&dir, address);
            assert_eq!(no_pull(&dir), NoPull::NotGithub, "{address}");
        }
        git(&dir, &["remote", "remove", "origin"]);
        assert_eq!(no_pull(&dir), NoPull::NotGithub);
    }

    #[test]
    fn every_accepted_address_gives_the_same_owner_and_repository() {
        let (_root, dir, _bare) = fixture();
        for address in [
            "git@github.com:o/r.git",
            "git@github.com:o/r",
            "https://github.com/o/r",
            "https://github.com/o/r.git",
            "https://github.com/o/r/",
            "https://GitHub.com/o/r",
            "ssh://git@github.com/o/r.git",
            "ssh://git@github.com/o/r/",
        ] {
            github(&dir, address);
            let context = read(&dir).unwrap_or_else(|no| panic!("{address}: {no:?}"));
            assert_eq!(
                context.repo,
                GithubRepo {
                    owner: "o".into(),
                    name: "r".into()
                },
                "{address}"
            );
        }
    }

    #[test]
    fn the_active_remote_is_the_one_chosen() {
        let (_root, dir, bare) = fixture();
        git(&dir, &["remote", "add", "work", bare.to_str().unwrap()]);
        git(&dir, &["fetch", "-q", "work"]);
        git(
            &dir,
            &["remote", "set-url", "work", "git@github.com:team/app.git"],
        );
        assert_eq!(prepare(&dir).remote, "origin");
        git(&dir, &["config", "--local", "memegit.activeRemote", "work"]);
        let context = read(&dir).unwrap();
        assert_eq!(context.prepare.remote, "work");
        assert_eq!(context.repo.owner, "team");
        assert_eq!(context.repo.name, "app");
        assert_eq!(context.prepare.standing, Standing::Same);
    }

    #[test]
    fn standing_is_counted_against_the_branch_a_push_goes_to() {
        let (_root, dir, bare) = fixture();
        let fetch = |dir: &Path| {
            git(
                dir,
                &["remote", "set-url", "origin", bare.to_str().unwrap()],
            );
            git(dir, &["fetch", "-q", "--prune", "origin"]);
            github(dir, "https://github.com/o/r");
        };

        // No upstream and no same-named remote branch.
        git(&dir, &["switch", "-q", "-c", "topic"]);
        let p = prepare(&dir);
        assert_eq!(
            (
                p.branch.as_str(),
                p.remote.as_str(),
                p.remote_branch.as_str()
            ),
            ("topic", "origin", "topic")
        );
        assert_eq!(p.standing, Standing::NotOnRemote);

        // No upstream, but a same-named remote branch 2 behind the local one.
        git(&bare, &["branch", "topic", "main"]);
        fetch(&dir);
        commit(&dir, "one");
        commit(&dir, "two");
        let p = prepare(&dir);
        assert_eq!(p.remote_branch, "topic");
        assert_eq!(p.standing, Standing::Ahead(2));

        // Equal.
        git(&dir, &["switch", "-q", "main"]);
        assert_eq!(prepare(&dir).standing, Standing::Same);

        // An upstream of another name on the active remote: that is where a push goes.
        git(&bare, &["branch", "shared", "main"]);
        fetch(&dir);
        git(
            &dir,
            &["switch", "-q", "-c", "mine", "--track", "origin/shared"],
        );
        commit(&dir, "mine");
        let p = prepare(&dir);
        assert_eq!(
            (p.branch.as_str(), p.remote_branch.as_str()),
            ("mine", "shared")
        );
        assert_eq!(p.standing, Standing::Ahead(1));

        // Behind.
        git(&dir, &["reset", "-q", "--hard", "HEAD~1"]);
        let new_tip = git(
            &bare,
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit-tree",
                "-p",
                "shared",
                "-m",
                "theirs",
                "shared^{tree}",
            ],
        );
        git(&bare, &["update-ref", "refs/heads/shared", &new_tip]);
        fetch(&dir);
        assert_eq!(prepare(&dir).standing, Standing::BehindOrDiverged);

        // Diverged.
        commit(&dir, "ours");
        assert_eq!(prepare(&dir).standing, Standing::BehindOrDiverged);

        // An upstream configured whose remote branch is gone.
        git(&bare, &["branch", "-D", "shared"]);
        fetch(&dir);
        let p = prepare(&dir);
        assert_eq!(p.remote_branch, "shared");
        assert_eq!(p.standing, Standing::NotOnRemote);
    }

    /// The pull request belongs to the remote the branch pushes to: its upstream's.
    #[test]
    fn an_upstream_on_another_remote_is_where_the_pull_request_goes() {
        let (_root, dir, bare) = fixture();
        git(&dir, &["remote", "add", "other", bare.to_str().unwrap()]);
        git(&bare, &["branch", "elsewhere", "main"]);
        git(&dir, &["fetch", "-q", "other"]);
        git(
            &dir,
            &["switch", "-q", "-c", "topic", "--track", "other/elsewhere"],
        );
        // Read only from here on: no Git command contacts the address.
        git(
            &dir,
            &["remote", "set-url", "other", "https://github.com/me/r"],
        );
        let p = prepare(&dir);
        assert_eq!(
            (p.remote.as_str(), p.remote_branch.as_str()),
            ("other", "elsewhere")
        );
        assert_eq!(p.standing, Standing::Same);
        let gix = gix::open_opts(&dir, gix::open::Options::isolated()).unwrap();
        let head = head_of(&gix).unwrap().unwrap().0;
        assert_eq!(
            (head.repo.owner.as_str(), head.repo.name.as_str()),
            ("me", "r")
        );
    }

    /// A walk that cannot read a commit between two different commits is no "up to date".
    #[test]
    fn a_walk_that_fails_between_two_commits_is_not_the_same() {
        let (_root, dir, _bare) = fixture();
        commit(&dir, "local");
        // The remote branch at a commit whose parent's object cannot be read: the walk
        // fails part way.
        let other = git(&dir, &["commit-tree", "-m", "theirs", "HEAD^{tree}"]);
        let tip = git(
            &dir,
            &["commit-tree", "-p", &other, "-m", "tip", "HEAD^{tree}"],
        );
        git(&dir, &["update-ref", "refs/remotes/origin/main", &tip]);
        let object = dir.join(".git/objects").join(&other[..2]).join(&other[2..]);
        let mut perms = std::fs::metadata(&object).unwrap().permissions();
        #[expect(clippy::permissions_set_readonly_false, reason = "a test's own file")]
        perms.set_readonly(false);
        std::fs::set_permissions(&object, perms).unwrap();
        std::fs::write(&object, b"not an object").unwrap();
        // Only the standing line says so (M5): the dialog still opens and can create.
        let p = prepare(&dir);
        assert_eq!(p.standing, Standing::NotCompared);
        assert_eq!(p.branch, "main");
    }

    /// M5: a shallow clone whose remote branch was rewritten below the shallow boundary.
    /// The walk stops at the boundary (it does not fail): the dialog opens, and says the
    /// two have diverged.
    #[test]
    fn a_shallow_clone_rewritten_below_its_boundary_still_has_a_pull_request() {
        let (_root, seed, bare) = fixture();
        // Point origin back at the local folder before any command that could fetch.
        github(&seed, bare.to_str().unwrap());
        commit(&seed, "second");
        commit(&seed, "third");
        git(&seed, &["push", "-q", "origin", "main"]);
        let shallow = seed.parent().unwrap().join("shallow");
        let url = format!("file://{}", bare.display());
        git(
            seed.parent().unwrap(),
            &[
                "clone",
                "-q",
                "--depth",
                "1",
                &url,
                shallow.to_str().unwrap(),
            ],
        );
        for (key, value) in [
            ("user.name", "Test"),
            ("user.email", "test@example.com"),
            ("commit.gpgsign", "false"),
        ] {
            git(&shallow, &["config", key, value]);
        }
        commit(&shallow, "mine");
        // The remote branch is rewritten below the shallow boundary.
        git(&seed, &["reset", "-q", "--hard", "HEAD~2"]);
        commit(&seed, "theirs");
        git(&seed, &["push", "-q", "--force", "origin", "main"]);
        git(&shallow, &["fetch", "-q", "--depth", "1", "origin"]);
        // Only now the GitHub address: nothing is fetched from here on.
        github(&shallow, "https://github.com/o/r");
        let p = prepare(&shallow);
        assert_eq!(p.standing, Standing::BehindOrDiverged);
        assert_eq!(p.branch, "main");
    }

    #[test]
    fn targets_leave_out_the_head_and_the_remotes_head_pointer() {
        let (_root, dir, bare) = fixture();
        for branch in ["zeta", "develop", "feature/a", "alpha"] {
            git(&bare, &["branch", branch, "main"]);
        }
        git(
            &dir,
            &["remote", "set-url", "origin", bare.to_str().unwrap()],
        );
        git(&dir, &["fetch", "-q", "origin"]);
        git(&dir, &["remote", "set-head", "origin", "main"]);
        // Another remote's branches are its own.
        git(&dir, &["remote", "add", "other", bare.to_str().unwrap()]);
        git(&dir, &["fetch", "-q", "other"]);
        github(&dir, "https://github.com/o/r");
        git(
            &dir,
            &["switch", "-q", "-c", "develop", "--track", "origin/develop"],
        );
        let p = prepare(&dir);
        assert_eq!(p.remote_branch, "develop");
        assert_eq!(p.targets, ["alpha", "feature/a", "main", "zeta"]);
    }

    #[test]
    fn a_remote_branch_whose_name_is_not_utf8_is_skipped() {
        let (_root, dir, bare) = fixture();
        git(&bare, &["branch", "alpha", "main"]);
        git(
            &dir,
            &["remote", "set-url", "origin", bare.to_str().unwrap()],
        );
        git(&dir, &["fetch", "-q", "origin"]);
        github(&dir, "https://github.com/o/r");
        git(&dir, &["switch", "-q", "-c", "feature"]);
        let before = prepare(&dir);
        assert_eq!(before.targets, ["alpha", "main"]);
        // A file system may refuse such a file name, so the reference is a packed one.
        let oid = git(&dir, &["rev-parse", "main"]);
        let mut line = format!("{oid} refs/remotes/origin/caf").into_bytes();
        line.extend_from_slice(b"\xe9\n");
        std::fs::write(dir.join(".git/packed-refs"), line).unwrap();
        assert_eq!(prepare(&dir), before);
        // The small read is not changed by it either.
        let gix = gix::open_opts(&dir, gix::open::Options::isolated()).unwrap();
        let checks = Targets::new(&gix, "origin");
        assert!(checks.has("alpha") && checks.has("main"));
        assert!(!checks.has("HEAD") && !checks.has("gone"));
    }

    /// A remote whose fetch refspec keeps its branches elsewhere: its branches are found
    /// there, as delete and set-upstream find them.
    #[test]
    fn a_target_is_found_where_the_fetch_refspec_keeps_it() {
        let (_root, dir, bare) = fixture();
        git(&bare, &["branch", "feature", "main"]);
        git(
            &dir,
            &["remote", "set-url", "origin", bare.to_str().unwrap()],
        );
        git(
            &dir,
            &[
                "config",
                "remote.origin.fetch",
                "+refs/heads/*:refs/remotes/mirror/*",
            ],
        );
        git(&dir, &["update-ref", "-d", "refs/remotes/origin/main"]);
        git(&dir, &["fetch", "-q", "origin"]);
        github(&dir, "https://github.com/o/r");
        let gix = gix::open_opts(&dir, gix::open::Options::isolated()).unwrap();
        let checks = Targets::new(&gix, "origin");
        assert!(checks.has("feature") && checks.has("main"));
        assert!(!checks.has("gone") && !checks.has("HEAD") && !checks.has("Feature"));
        assert_eq!(
            checks.tracking("feature").as_deref(),
            Some("refs/remotes/mirror/feature")
        );
        let repo = Repo::open(&dir).unwrap();
        assert_eq!(
            remote_branch_of(&repo, "origin", "feature")
                .unwrap()
                .as_deref(),
            Some("mirror/feature")
        );
        assert_eq!(remote_branch_of(&repo, "origin", "gone").unwrap(), None);
    }

    #[test]
    fn a_target_is_a_listed_name_byte_for_byte_never_a_lookup() {
        let (_root, dir, bare) = fixture();
        // `café` with é as one code point (NFC).
        git(&bare, &["branch", "caf\u{e9}", "main"]);
        git(
            &dir,
            &["remote", "set-url", "origin", bare.to_str().unwrap()],
        );
        git(&dir, &["fetch", "-q", "origin"]);
        // Loose references: a file system that ignores case or Unicode normalisation
        // opens `Main` or `café` spelled with a combining accent (NFD) as these files.
        let refs = dir.join(".git/refs/remotes/origin");
        assert!(refs.join("main").is_file() && refs.join("caf\u{e9}").is_file());
        let gix = gix::open_opts(&dir, gix::open::Options::isolated()).unwrap();
        let checks = Targets::new(&gix, "origin");
        assert!(checks.has("main") && checks.has("caf\u{e9}"));
        assert!(!checks.has("Main") && !checks.has("MAIN"));
        assert!(!checks.has("cafe\u{301}") && !checks.has("CAF\u{c9}"));
    }

    #[test]
    fn the_small_read_agrees_with_the_dialogs_read() {
        let (_root, dir, bare) = fixture();
        git(&bare, &["branch", "trunk", "main"]);
        git(
            &dir,
            &["remote", "set-url", "origin", bare.to_str().unwrap()],
        );
        git(&dir, &["fetch", "-q", "origin"]);
        git(&dir, &["remote", "set-head", "origin", "main"]);
        github(&dir, "git@github.com:o/r.git");
        let small = |dir: &Path| {
            let gix = gix::open_opts(dir, gix::open::Options::isolated()).unwrap();
            head_of(&gix).unwrap().map(|(head, _, _)| head)
        };
        // Not pushed under its own name, then pushed under another (its upstream).
        git(&dir, &["switch", "-q", "-c", "feature"]);
        for pushed in [false, true] {
            if pushed {
                git(&dir, &["branch", "-q", "-u", "origin/trunk"]);
            }
            let full = read(&dir).unwrap();
            let head = small(&dir).unwrap();
            assert_eq!(head.repo, full.repo);
            assert_eq!(head.branch, full.prepare.branch);
            assert_eq!(head.remote, full.prepare.remote);
            assert_eq!(head.remote_branch, full.prepare.remote_branch);
            assert_eq!(
                head.on_remote,
                full.prepare.standing != Standing::NotOnRemote
            );
            assert_eq!(head.on_remote, pushed);
        }
        // The same refusals, in the same order.
        git(&dir, &["checkout", "-q", "--detach"]);
        assert_eq!(small(&dir), Err(NoPull::NoBranch));
        git(&dir, &["checkout", "-q", "feature"]);
        github(&dir, "https://example.com/o/r");
        assert_eq!(small(&dir), Err(NoPull::NotGithub));
    }

    #[test]
    fn the_preset_is_the_remotes_head_then_main_master_develop() {
        let (_root, dir, bare) = fixture();
        for branch in ["develop", "master", "trunk"] {
            git(&bare, &["branch", branch, "main"]);
        }
        git(
            &dir,
            &["remote", "set-url", "origin", bare.to_str().unwrap()],
        );
        git(&dir, &["fetch", "-q", "origin"]);
        github(&dir, "https://github.com/o/r");
        git(&dir, &["switch", "-q", "-c", "topic"]);

        // No HEAD pointer: main, then master, then develop.
        assert_eq!(prepare(&dir).preset.as_deref(), Some("main"));
        git(&dir, &["update-ref", "-d", "refs/remotes/origin/main"]);
        assert_eq!(prepare(&dir).preset.as_deref(), Some("master"));
        git(&dir, &["update-ref", "-d", "refs/remotes/origin/master"]);
        assert_eq!(prepare(&dir).preset.as_deref(), Some("develop"));

        // The remote's HEAD pointer comes first.
        git(
            &dir,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/origin/trunk",
            ],
        );
        assert_eq!(prepare(&dir).preset.as_deref(), Some("trunk"));

        // A pointer to a branch that is not listed (the head's own) is no preset from it.
        git(
            &dir,
            &["switch", "-q", "-c", "trunk", "--track", "origin/trunk"],
        );
        assert_eq!(prepare(&dir).preset.as_deref(), Some("develop"));

        // A pointer to another remote's branch is none either.
        git(&dir, &["switch", "-q", "topic"]);
        git(&dir, &["update-ref", "refs/remotes/else/trunk", "HEAD"]);
        git(
            &dir,
            &[
                "symbolic-ref",
                "refs/remotes/origin/HEAD",
                "refs/remotes/else/trunk",
            ],
        );
        assert_eq!(prepare(&dir).preset.as_deref(), Some("develop"));

        // Nothing listed of the three, and no pointer: none.
        git(&dir, &["update-ref", "-d", "refs/remotes/origin/develop"]);
        git(
            &dir,
            &["symbolic-ref", "--delete", "refs/remotes/origin/HEAD"],
        );
        assert_eq!(prepare(&dir).preset, None);
    }

    #[test]
    fn the_title_is_the_newest_subject_on_one_line() {
        let (_root, dir, _bare) = fixture();
        assert_eq!(prepare(&dir).title, "first");

        commit(&dir, "Fix the\ninvite radius\n\nThe body.");
        assert_eq!(prepare(&dir).title, "Fix the invite radius");

        commit(&dir, "Tab\there, bell\u{7} and escape\u{1b}[31m gone");
        assert_eq!(prepare(&dir).title, "Tabhere, bell and escape[31m gone");

        let long = "é".repeat(300);
        commit(&dir, &long);
        assert_eq!(prepare(&dir).title, "é".repeat(256));
    }

    #[test]
    fn pull_requests_belong_to_the_upstreams_remote_else_the_active_one() {
        let (_root, dir, bare) = fixture();
        let home = |dir: &Path| pull_home(&Repo::open(dir).unwrap()).unwrap();
        // No upstream: the active remote (the only one).
        assert_eq!(
            home(&dir),
            Some(PullHome {
                repo: GithubRepo {
                    owner: "o".into(),
                    name: "r".into()
                },
                remote: "origin".into()
            })
        );
        // An upstream on another remote: that remote's repository.
        git(&dir, &["remote", "add", "fork", bare.to_str().unwrap()]);
        git(&dir, &["fetch", "-q", "fork"]);
        git(
            &dir,
            &["remote", "set-url", "fork", "git@github.com:me/r.git"],
        );
        git(&dir, &["branch", "-q", "-u", "fork/main"]);
        let found = home(&dir).unwrap();
        assert_eq!(
            (found.repo.owner.as_str(), found.remote.as_str()),
            ("me", "fork")
        );
        // Its address not GitHub's: none, not the active remote's.
        git(
            &dir,
            &["remote", "set-url", "fork", "https://example.com/me/r"],
        );
        assert_eq!(home(&dir), None);
        // A detached HEAD: the active remote.
        git(&dir, &["switch", "-q", "--detach"]);
        assert_eq!(home(&dir).unwrap().remote, "origin");
        // The branch HEAD is on before its first commit: its upstream's remote too.
        git(&dir, &["switch", "-q", "--orphan", "fresh"]);
        git(&dir, &["config", "branch.fresh.remote", "fork"]);
        git(&dir, &["config", "branch.fresh.merge", "refs/heads/fresh"]);
        git(
            &dir,
            &["remote", "set-url", "fork", "git@github.com:me/r.git"],
        );
        assert_eq!(home(&dir).unwrap().remote, "fork");
        git(
            &dir,
            &["remote", "set-url", "fork", "https://example.com/me/r"],
        );
        // An upstream whose remote is gone counts as none: the active remote.
        git(&dir, &["switch", "-q", "main"]);
        git(&dir, &["config", "branch.main.remote", "gone"]);
        assert_eq!(home(&dir).unwrap().remote, "origin");
        // No remote at all.
        git(&dir, &["remote", "remove", "origin"]);
        git(&dir, &["remote", "remove", "fork"]);
        assert_eq!(home(&dir), None);
    }

    #[test]
    fn the_address_is_held_nowhere_in_what_is_read() {
        let (_root, dir, _bare) = fixture();
        github(&dir, "https://github.com/o/r.git");
        let p = prepare(&dir);
        let shown = format!("{p:?}");
        assert!(!shown.contains("github.com"), "{shown}");
    }

    /// The GitHub repository pull requests belong to is read on one handle: by
    /// [`pull_home`] and by [`home_repo`](crate::github::repos_write::home_repo) alike, with
    /// an upstream on another remote and with none (B271).
    #[test]
    fn the_home_repository_is_read_on_one_handle() {
        let (_root, dir, bare) = fixture();
        let repo = Repo::open(&dir).unwrap();
        let opened = || crate::repo::HANDLES_OPENED.with(|n| n.get());
        let count = |read: &dyn Fn()| {
            let before = opened();
            read();
            opened() - before
        };
        let pull = || assert!(pull_home(&repo).unwrap().is_some());
        let home = || {
            assert!(
                crate::github::repos_write::home_repo(&repo)
                    .unwrap()
                    .is_some()
            )
        };
        assert_eq!((count(&pull), count(&home)), (1, 1));
        git(&dir, &["remote", "add", "fork", bare.to_str().unwrap()]);
        git(&dir, &["fetch", "-q", "fork"]);
        git(
            &dir,
            &["remote", "set-url", "fork", "git@github.com:me/r.git"],
        );
        git(&dir, &["branch", "-q", "-u", "fork/main"]);
        assert_eq!((count(&pull), count(&home)), (1, 1));
    }
}
