//! Clone, fetch, pull and push: the operations that talk to servers.
//!
//! Each runs one long `git` command with `--progress`, whose updates are parsed (see
//! [`progress`](crate::write::progress)) and paced before they reach `on_progress`.
//! Each can be cancelled through its [`CancelToken`], and a credential prompt that is
//! refused ends it as `PromptRefused` (the runner decides that).
//!
//! Every command here runs with `-c protocol.ext.allow=never -c protocol.fd.allow=never`,
//! so neither a pasted address nor one stored in a repository's configuration (or a
//! submodule's) can reach Git's program-running transports. Names read from the
//! repository (branches, remotes) are passed after `--` or inside full refspecs, so
//! none can be read as an option.
//!
//! The methods on [`RepoWriter`] hold one write turn for their checks, their command and
//! the reading of the outcome. Configuration is read with `git` inside that turn, not
//! from `gix`'s snapshot taken when the repository was opened, so a setting changed since
//! is seen.

use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::write::history_ops::{OpOutcome, ensure_not_stopped, refused, run_may_stop_cancellable};
use crate::write::progress::{Progress, Throttle, parse_line};
use crate::write::{CancelToken, GitCmd, GitRunner, RepoWriter, WriteTurn};
use crate::{CoreError, ErrorKind, HeadState, Repo, Result};

/// Placed before the subcommand of every command here.
const NO_PROGRAM_TRANSPORTS: [&str; 4] = [
    "-c",
    "protocol.ext.allow=never",
    "-c",
    "protocol.fd.allow=never",
];

/// The URL forms a clone accepts, besides `user@host:path`.
const SCHEMES: [&str; 5] = ["https://", "http://", "ssh://", "git://", "file://"];

/// Clones `url` into the folder `dest`, which must not exist (its parent must) or must
/// be an empty folder that is not a symbolic link. Checks `url` first with
/// [`check_clone_url`]. Submodules are not cloned.
///
/// On failure or cancellation, removes what this call created and nothing else: `dest`
/// itself when it did not exist before, otherwise only what is now inside it. Symbolic
/// links met while removing are removed, never followed.
///
/// A URL with `user:password@` is passed to Git as given; Git stores it as given in the
/// new repository's `remote.origin.url`, as `git clone` on the command line does. The
/// operation log, errors and progress never show the password.
pub async fn clone(
    runner: &GitRunner,
    url: &str,
    dest: &Path,
    on_progress: impl Fn(Progress) + Send + 'static,
    cancel: &CancelToken,
) -> Result<Repo> {
    check_clone_url(url)?;
    let dest_arg = dest
        .to_str()
        .ok_or_else(|| refused("The destination folder's path is not valid UTF-8."))?;
    let parent = dest
        .parent()
        .filter(|_| dest.is_absolute() && dest.file_name().is_some())
        .ok_or_else(|| refused("The destination must be a full path to a folder."))?;
    let made = prepare_destination(dest)?;

    let mut args: Vec<&str> = NO_PROGRAM_TRANSPORTS.to_vec();
    args.extend(["clone", "--progress", "--", url, dest_arg]);
    let (cmd, pacer) = with_progress(GitCmd::new(args), on_progress);
    let result = runner.run(parent, cmd, cancel).await;
    flush(&pacer);
    match result {
        // A finished clone is kept even if it cannot be opened: the error says why.
        Ok(_) => Repo::open(dest),
        Err(mut err) => {
            if let Err(e) = remove_created(dest, made) {
                let note = format!(
                    "Could not remove the partly cloned files in {}: {e}",
                    dest.display()
                );
                err.detail = Some(match err.detail {
                    Some(detail) => format!("{detail}\n{note}"),
                    None => note,
                });
            }
            Err(err)
        }
    }
}

/// Refuses, before Git runs, an address that is not one of the allowed forms:
/// `https://`, `http://`, `ssh://`, `git://` and `file://` URLs (scheme in any case),
/// and `user@host:path`.
///
/// Also refused: an empty address; one starting with `-`; one containing a control
/// character (a line break, tab or NUL among them); a `<transport>::address` form such
/// as `ext::…` or `fd::…`; a URL whose host part starts with `-`; a `file://` URL with a
/// host.
///
/// `user@host:path` is read as an SSH address only when the text before the first `:`
/// contains an `@` and no `/` or `\`, the user and host are not empty, the host is made
/// only of letters, digits, `.`, `-` and `_` and does not start with `-`, and the path is
/// not empty. So a local path (`./a@b:c`, `/x/y`) or a Windows path (`C:\x`, which has
/// no `@`) is never taken for one; it is refused.
pub fn check_clone_url(url: &str) -> Result<()> {
    let bad = |why: &str| refused(format!("This address cannot be cloned: {why}"));
    if url.is_empty() {
        return Err(bad("it is empty."));
    }
    if url.starts_with('-') {
        return Err(bad("it starts with \"-\"."));
    }
    if url.chars().any(char::is_control) {
        return Err(bad(
            "it contains a line break or another control character.",
        ));
    }
    if is_transport_form(url) {
        return Err(bad(
            "addresses of the form \"<transport>::…\" run other programs and are not allowed.",
        ));
    }
    if let Some((scheme, rest)) = split_scheme(url) {
        let authority = &rest[..rest.find('/').unwrap_or(rest.len())];
        let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        if scheme == "file://" {
            return if authority.is_empty() && rest.len() > 1 {
                Ok(())
            } else {
                Err(bad("a file:// address must be file:///path/to/repository."))
            };
        }
        if host.is_empty() || host.starts_with('-') || authority.starts_with('-') {
            return Err(bad("its host is missing or starts with \"-\"."));
        }
        return Ok(());
    }
    if is_scp_form(url) {
        return Ok(());
    }
    Err(bad(
        "use an https://, http://, ssh://, git:// or file:// address, or user@host:path.",
    ))
}

/// The name of the folder a clone of `url` goes into, as Git chooses it: the last part
/// of the address's path, without a trailing `/`, a trailing `/.git`, or a `.git`
/// ending (`https://host/team/app.git` → `app`, `git@host:app` → `app`). Refused when
/// that is empty, `.` or `..`, or contains `/` or `\`; also when `url` is not
/// accepted by [`check_clone_url`].
pub fn clone_folder_name(url: &str) -> Result<String> {
    check_clone_url(url)?;
    let path = match split_scheme(url) {
        Some((_, rest)) => {
            let rest = &rest[..rest.find(['?', '#']).unwrap_or(rest.len())];
            rest.find('/').map_or("", |i| &rest[i..])
        }
        // An accepted address without a scheme is `user@host:path`.
        None => url.split_once(':').map_or("", |(_, path)| path),
    };
    let path = path.trim_end_matches('/');
    let path = path
        .strip_suffix("/.git")
        .unwrap_or(path)
        .trim_end_matches('/');
    let last = path.rsplit('/').next().unwrap_or("");
    let name = last.strip_suffix(".git").unwrap_or(last);
    if name.is_empty() || name == "." || name == ".." || name.contains(['/', '\\']) {
        return Err(refused(format!(
            "Could not choose a folder name from the address {url:?}."
        )));
    }
    Ok(name.to_string())
}

impl RepoWriter {
    /// `git fetch --all --prune`: fetches every remote and removes remote branches that
    /// are gone from it. A repository with no remotes succeeds having done nothing.
    pub async fn fetch(
        &self,
        on_progress: impl Fn(Progress) + Send + 'static,
        cancel: &CancelToken,
    ) -> Result<()> {
        let turn = self.turn_cancellable(cancel).await?;
        if remote_names(&turn, cancel).await?.is_empty() {
            return Ok(());
        }
        let mut args: Vec<&str> = NO_PROGRAM_TRANSPORTS.to_vec();
        args.extend(["fetch", "--all", "--prune", "--progress"]);
        let (cmd, pacer) = with_progress(GitCmd::new(args), on_progress);
        let result = turn.run_cancellable(cmd, cancel).await;
        flush(&pacer);
        result.map(|_| ())
    }

    /// `git pull --progress`: the person's configuration (`pull.rebase`, `pull.ff`)
    /// decides between merge, rebase and fast-forward only; with none set and diverged
    /// histories, Git's own message is returned. `Conflicts` when it stops with
    /// conflicted paths; a stop without one is `GitFailed`, the operation left in
    /// progress as Git left it.
    ///
    /// Refused before Git runs on a detached HEAD, on a branch with no commits or no
    /// upstream, and while a merge, rebase, cherry-pick or revert is in progress.
    pub async fn pull(
        &self,
        on_progress: impl Fn(Progress) + Send + 'static,
        cancel: &CancelToken,
    ) -> Result<OpOutcome> {
        let turn = self.turn_cancellable(cancel).await?;
        let branch = match turn.repo().head()? {
            HeadState::Branch(name) => name,
            HeadState::Detached(_) => {
                return Err(refused(
                    "HEAD is detached (not on a branch), so there is no upstream to pull \
                     from. Switch to a branch first.",
                ));
            }
            HeadState::Unborn(name) => {
                return Err(refused(format!(
                    "The branch {name:?} has no commits yet. Fetch, then switch to a remote \
                     branch instead."
                )));
            }
        };
        if upstream_of(&turn, &branch, cancel).await?.is_none() {
            return Err(refused(format!(
                "The branch {branch:?} has no upstream branch to pull from. Push it first, \
                 or set its upstream."
            )));
        }
        ensure_not_stopped(turn.repo()).await?;
        let mut args: Vec<&str> = NO_PROGRAM_TRANSPORTS.to_vec();
        args.extend(["pull", "--progress"]);
        let (cmd, pacer) = with_progress(GitCmd::new(args), on_progress);
        let result = run_may_stop_cancellable(&turn, cmd, cancel).await;
        flush(&pacer);
        result
    }

    /// Pushes the current branch; never tags.
    ///
    /// The remote is `branch.<name>.pushRemote`, else `remote.pushDefault`, else the
    /// upstream's remote, else `origin`, else the only remote; with none of these it fails
    /// with "no remote to push to". To the upstream's remote the branch goes to the
    /// upstream branch; to any other remote, to the branch of the same name. With no
    /// upstream, the push also sets one (`-u`).
    ///
    /// `force_with_lease` replaces the remote branch only if it is still where this
    /// repository last saw it: `--force-with-lease=<remote ref>:<id>`, with `<id>` read in
    /// this turn from the remote-tracking branch (the upstream, or
    /// `refs/remotes/<remote>/<name>`); refused when there is none. Never `--force`.
    pub async fn push(
        &self,
        force_with_lease: bool,
        on_progress: impl Fn(Progress) + Send + 'static,
        cancel: &CancelToken,
    ) -> Result<()> {
        let turn = self.turn_cancellable(cancel).await?;
        let branch = match turn.repo().head()? {
            HeadState::Branch(name) => name,
            HeadState::Detached(_) => {
                return Err(refused(
                    "HEAD is detached (not on a branch), so there is no branch to push. \
                     Switch to a branch, or create one here, first.",
                ));
            }
            HeadState::Unborn(name) => {
                return Err(refused(format!(
                    "The branch {name:?} has no commits yet, so there is nothing to push."
                )));
            }
        };
        let upstream = upstream_of(&turn, &branch, cancel).await?;
        let remotes = remote_names(&turn, cancel).await?;
        let push_remote = config_value(&turn, &format!("branch.{branch}.pushRemote"), cancel)
            .await?
            .or(config_value(&turn, "remote.pushDefault", cancel).await?);
        let remote = push_remote
            .or_else(|| upstream.as_ref().map(|u| u.remote.clone()))
            .or_else(|| remotes.iter().find(|r| *r == "origin").cloned())
            .or_else(|| (remotes.len() == 1).then(|| remotes[0].clone()))
            .ok_or_else(|| refused("There is no remote to push to. Add a remote first."))?;
        if !remotes.contains(&remote) {
            return Err(refused(format!(
                "There is no remote named {remote:?} to push to."
            )));
        }

        let source = format!("refs/heads/{branch}");
        let (target, tracking) = match &upstream {
            Some(up) if up.remote == remote => (up.merge.clone(), up.tracking.clone()),
            _ => (source.clone(), format!("refs/remotes/{remote}/{branch}")),
        };
        let mut args: Vec<String> = NO_PROGRAM_TRANSPORTS.map(String::from).to_vec();
        args.extend(["push", "--progress", "--no-follow-tags"].map(String::from));
        if upstream.is_none() {
            args.push("--set-upstream".into());
        }
        if force_with_lease {
            let Some(expected) = ref_id(&turn, &tracking, cancel).await? else {
                return Err(refused(format!(
                    "Cannot force push safely: there is no remote-tracking branch {} to \
                     compare the remote with. Fetch first.",
                    tracking.strip_prefix("refs/remotes/").unwrap_or(&tracking)
                )));
            };
            args.push(format!("--force-with-lease={target}:{expected}"));
        }
        args.extend(["--".to_string(), remote, format!("{source}:{target}")]);
        let (cmd, pacer) = with_progress(GitCmd::new(args), on_progress);
        let result = turn.run_cancellable(cmd, cancel).await;
        flush(&pacer);
        result.map(|_| ())
    }
}

/// A local branch's upstream, from its configuration.
struct Upstream {
    /// `branch.<name>.remote`; `.` for a local upstream.
    remote: String,
    /// `branch.<name>.merge`: the branch on the remote, e.g. `refs/heads/main`.
    merge: String,
    /// Where this repository keeps its copy, e.g. `refs/remotes/origin/main`; empty when
    /// the remote's fetch refspecs keep none.
    tracking: String,
}

/// The upstream configured for local branch `branch`, read with `git for-each-ref`;
/// `None` when it has none.
async fn upstream_of(
    turn: &WriteTurn<'_>,
    branch: &str,
    cancel: &CancelToken,
) -> Result<Option<Upstream>> {
    let full = format!("refs/heads/{branch}");
    let out = turn
        .run_cancellable(
            GitCmd::new([
                "for-each-ref",
                "--format=%(refname)%00%(upstream:remotename)%00%(upstream:remoteref)%00%(upstream)",
                full.as_str(),
            ]),
            cancel,
        )
        .await?;
    let text = String::from_utf8_lossy(&out.stdout);
    // The pattern also matches names below it (`x/y` for `x`): take the exact one.
    let found = text.lines().find_map(|line| {
        let fields: Vec<&str> = line.split('\0').collect();
        match fields.as_slice() {
            [name, remote, merge, tracking] if *name == full => Some(Upstream {
                remote: remote.to_string(),
                merge: merge.to_string(),
                tracking: tracking.to_string(),
            }),
            _ => None,
        }
    });
    Ok(found.filter(|u| !u.remote.is_empty() && !u.merge.is_empty()))
}

/// The names of the configured remotes, from `git remote`.
async fn remote_names(turn: &WriteTurn<'_>, cancel: &CancelToken) -> Result<Vec<String>> {
    let out = turn
        .run_cancellable(GitCmd::new(["remote"]), cancel)
        .await?;
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect())
}

/// The value of configuration `key`, from `git config --get`; `None` when unset.
async fn config_value(
    turn: &WriteTurn<'_>,
    key: &str,
    cancel: &CancelToken,
) -> Result<Option<String>> {
    let mut cmd = GitCmd::new(["config", "--get", key]);
    cmd.ok_codes = vec![0, 1];
    let out = turn.run_cancellable(cmd, cancel).await?;
    let value = String::from_utf8_lossy(&out.stdout).trim_end().to_string();
    Ok((out.code == 0 && !value.is_empty()).then_some(value))
}

/// The commit id reference `full_name` points at now; `None` when it does not exist.
async fn ref_id(
    turn: &WriteTurn<'_>,
    full_name: &str,
    cancel: &CancelToken,
) -> Result<Option<String>> {
    if !full_name.starts_with("refs/") {
        return Ok(None);
    }
    let mut cmd = GitCmd::new([
        "rev-parse",
        "--verify",
        "--quiet",
        "--end-of-options",
        full_name,
    ]);
    cmd.ok_codes = vec![0, 1];
    let out = turn.run_cancellable(cmd, cancel).await?;
    let id = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok((out.code == 0 && !id.is_empty()).then_some(id))
}

/// Paces the progress updates of one command; shared with its stderr callback.
type Pacer<F> = Arc<Mutex<Throttle<F>>>;

/// `cmd` with its standard error read as progress, delivered to `on_progress` through a
/// [`Throttle`]. Call [`flush`] on the result once the command has ended.
fn with_progress<F: Fn(Progress) + Send + 'static>(
    mut cmd: GitCmd,
    on_progress: F,
) -> (GitCmd, Pacer<F>) {
    let pacer = Arc::new(Mutex::new(Throttle::new(on_progress)));
    let feed = pacer.clone();
    cmd.on_stderr_line = Some(Box::new(move |line: &str| {
        if let Some(update) = parse_line(line) {
            feed.lock().unwrap_or_else(|e| e.into_inner()).push(update);
        }
    }));
    (cmd, pacer)
}

/// Delivers the last progress update held back.
fn flush<F: Fn(Progress)>(pacer: &Mutex<Throttle<F>>) {
    pacer.lock().unwrap_or_else(|e| e.into_inner()).flush();
}

/// What [`prepare_destination`] found, so a failed clone removes only its own work.
#[derive(Clone, Copy)]
enum Made {
    /// The folder did not exist; this call created it.
    Folder,
    /// The folder existed and was empty; only its contents are this call's.
    Contents,
}

/// Checks `dest` and creates it when missing.
fn prepare_destination(dest: &Path) -> Result<Made> {
    let io = |message: String, e: std::io::Error| CoreError {
        kind: ErrorKind::Io,
        message,
        detail: Some(e.to_string()),
    };
    match std::fs::symlink_metadata(dest) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // Fails when the parent is missing, or when something appeared meanwhile.
            std::fs::create_dir(dest).map_err(|e| {
                io(
                    format!("Could not create the folder {}.", dest.display()),
                    e,
                )
            })?;
            Ok(Made::Folder)
        }
        Err(e) => Err(io(format!("Could not read {}.", dest.display()), e)),
        Ok(meta) if meta.file_type().is_symlink() => Err(refused(format!(
            "{} is a link to another place. Choose a folder that does not exist yet, or an \
             empty folder.",
            dest.display()
        ))),
        Ok(meta) if !meta.is_dir() => Err(refused(format!(
            "{} exists and is not a folder.",
            dest.display()
        ))),
        Ok(_) => {
            let mut entries = std::fs::read_dir(dest)
                .map_err(|e| io(format!("Could not read the folder {}.", dest.display()), e))?;
            if entries.next().is_some() {
                return Err(refused(format!(
                    "The folder {} is not empty. Choose a folder that does not exist yet, or \
                     an empty folder.",
                    dest.display()
                )));
            }
            Ok(Made::Contents)
        }
    }
}

/// Removes what a failed clone into `dest` left, as recorded by `made`. Does nothing
/// when `dest` is no longer a real folder (replaced by a link, for example).
fn remove_created(dest: &Path, made: Made) -> std::io::Result<()> {
    match std::fs::symlink_metadata(dest) {
        Ok(meta) if meta.is_dir() => {}
        _ => return Ok(()),
    }
    match made {
        // `remove_dir_all` removes links it meets; it never follows them.
        Made::Folder => std::fs::remove_dir_all(dest),
        Made::Contents => {
            for entry in std::fs::read_dir(dest)? {
                let entry = entry?;
                // The entry's own type: a link to a folder is a link, removed as a file.
                if entry.file_type()?.is_dir() {
                    std::fs::remove_dir_all(entry.path())?;
                } else {
                    std::fs::remove_file(entry.path())?;
                }
            }
            Ok(())
        }
    }
}

/// `ext::sh -c x`, `fd::3`, or any `<transport>::address` Git hands to a helper program:
/// letters, digits, `+`, `-` and `.` up to the first `::`.
fn is_transport_form(url: &str) -> bool {
    url.find("::").is_some_and(|i| {
        i > 0
            && url[..i]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

/// The allowed scheme (lower case) and the rest, when `url` starts with one.
fn split_scheme(url: &str) -> Option<(&'static str, &str)> {
    SCHEMES.iter().find_map(|scheme| {
        let head = url.get(..scheme.len())?;
        head.eq_ignore_ascii_case(scheme)
            .then(|| (*scheme, &url[scheme.len()..]))
    })
}

/// `user@host:path`, as described at [`check_clone_url`].
fn is_scp_form(url: &str) -> bool {
    let Some((head, path)) = url.split_once(':') else {
        return false;
    };
    if head.contains(['/', '\\']) || path.is_empty() {
        return false;
    }
    let Some((user, host)) = head.rsplit_once('@') else {
        return false;
    };
    !user.is_empty()
        && !host.is_empty()
        && !host.starts_with('-')
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}
