//! What a run that talks to a server (a fetch, a push, a clone) is started with, decided by
//! the core just before the run, in the same turn: settings that go last on its command
//! line, arguments its kind needs, variables removed from its environment, and whether its
//! prompt token is marked for the GitHub sign-in. Every such run is built as
//! `net_plan(…).await.apply(cmd)`.
//!
//! A run is eligible for the sign-in only when all of these hold, else its
//! plan is plain and it starts exactly as before, with the person's own credential helpers
//! and prompts and no token:
//!
//! 1. GitHub is connected and the Keychain gives a token (asked of the prompt hub's
//!    sign-in source; the token is dropped at once).
//! 2. Every address the run will use is exactly `https://github.com/OWNER/REPO`, with an
//!    optional `.git`, and passes the GitHub address check: for a fetch the remote's one
//!    `url`; for a push each `pushurl` when there is one, else the one `url`; for a clone
//!    the checked address. Git's own rewrites (`url.<base>.insteadOf`, and for a push
//!    without a `pushurl` `url.<base>.pushInsteadOf`) from the configuration Git reads are
//!    applied first, as Git applies them. A remote with more than one `url` is not
//!    eligible.
//! 3. The repository's own configuration (its local and per-worktree files and every file
//!    they include) sets none of the few settings the run's own settings cannot take back:
//!    certificates trusted beyond the system's (`http.sslCAInfo`, `http.sslCAPath`,
//!    generally or for any address), a partial clone (`extensions.partialClone`,
//!    `remote.<name>.promisor`, `.partialCloneFilter`), a remote helper
//!    (`remote.<name>.vcs`) or bundle URIs (any key under `bundle.`, `fetch.bundleURI`,
//!    `transfer.bundleURI`). Everything else in it is allowed, because
//!    [`sign_in_settings`] go last on the command line and win: its credential helpers,
//!    proxies, extra headers, `url.` rewrites (applied before condition 2), filesystem
//!    monitor, includes and the rest. A clone has no such file. The person's global and
//!    system settings are honoured.
//!
//! The run must also be started by a Git that honours `http.proactiveAuth` (2.46 or newer,
//! [`MIN_SIGN_IN_GIT`]), as read by `git version` when the app found Git; with an older
//! Git the plan is plain, with no notice.
//!
//! The addresses and condition 3 come from one fresh `git config` read, started where and
//! as the run will be. An eligible plan carries [`sign_in_settings`], the arguments of its
//! kind, the removal of [`SIGN_IN_ENV_REMOVE`] and the sign-in mark. A plain plan may carry
//! a notice ([`SignInNotice`]) the runner raises before a foreground run: not connected
//! (condition 1 failed for an eligible address), the repository's settings (conditions 1
//! and 2 passed, condition 3 failed), or the push hooks (below).
//!
//! The run's one answer is spent first: `http.proactiveAuth=basic` makes Git's transport
//! ask its password question before its first request, even when the server never asks
//! for credentials (a public repository). Only that first question is answered, so any
//! program the run starts later gets nothing.
//!
//! No program other than Git's own transport may ask inside a sign-in run either:
//!
//! - A fetch runs no hook (`core.hooksPath` set to [`crate::platform::no_hooks_path`]:
//!   `/dev/null` on Unix; when the system cannot give one, the run starts plain on Unix and
//!   is refused with the reason on Windows), no submodule fetch and no
//!   maintenance (`maintenance.auto=false`, `gc.auto=0`: auto-maintenance would run gc,
//!   which runs programs the configuration names).
//! - A push is not eligible when the effective hooks folder (as `git rev-parse --git-path
//!   hooks` resolves it: `core.hooksPath` from any scope, else the common Git folder's
//!   `hooks`) holds an entry named `pre-push` or `reference-transaction`, executable or
//!   not: those run inside the push. Checked after conditions 1 and 2, with condition 3
//!   (whose notice wins when both fail).
//! - A clone runs with `--no-checkout`, `--no-recurse-submodules`, no hooks and no
//!   maintenance, so no filter, hook or gc runs inside it; [`check_out_cloned`] then checks
//!   the files out in a
//!   second, plain run (the person's own helpers and prompts).

use std::path::Path;

use crate::prompt::{PromptContext, SignInNotice};
use crate::write::github_remote::GithubRemote;
use crate::write::{CancelToken, GitCmd, GitRunner};
use crate::{CoreError, Result};

/// The hooks that run inside a push; either in the hooks folder keeps a push plain.
const PUSH_HOOKS: [&str; 2] = ["pre-push", "reference-transaction"];

/// The kind of run that talks to a server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetRun {
    /// A fetch from one listed remote (also the fetch inside a pull): its one `url`.
    Fetch,
    /// A push to one listed remote: each `pushurl` when there is one, else its `url`.
    Push,
    /// A clone of a checked address, with no repository yet.
    Clone,
}

/// What a run talks to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetTarget<'a> {
    /// A configured remote, by its listed name (a fetch, a push).
    Remote(&'a str),
    /// An address, as checked (a clone).
    Address(&'a str),
}

/// What a run that talks to a server is started with. Plain (the default) for every run the
/// sign-in does not answer: no settings, no arguments, nothing removed, `sign_in: false`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetPlan {
    /// Settings (`key`, `value`) placed on the command line after every setting the command
    /// already carries, so they win: Git takes the last value of a key. Never a secret: the
    /// token reaches Git only as the answer to its password question, through the prompt
    /// helper, never on a command line.
    pub config: Vec<(String, String)>,
    /// Arguments the run's kind needs, placed before the command's `--`.
    pub args: Vec<String>,
    /// Variables removed from the run's inherited environment (see
    /// [`GitCmd::env_remove`]: an entry ending in `*` is a prefix).
    pub env_remove: Vec<String>,
    /// The run's prompt token is marked "sign-in" (see [`GitCmd::sign_in`]).
    pub sign_in: bool,
    /// A notice to raise before the run, when it is a foreground run (see
    /// [`GitCmd::sign_in_notice`]). Only on a plain plan.
    pub notice: Option<SignInNotice>,
    /// Why the run is refused before Git starts, a sentence the person sees as its error
    /// (see [`GitCmd::refusal`]): only when the sign-in would answer the run but no hooks
    /// path where no hook can be found can be had, on a system where that can fail
    /// ([`crate::platform::REFUSES_WITHOUT_HOOKS_PATH`]: Windows, whose empty hooks folder
    /// can hold something). `None` otherwise, and always on Unix. Only on a plain plan.
    pub refusal: Option<String>,
}

/// The username Git is told for `https://github.com`, so its one question is the password
/// question [`SIGN_IN_QUESTION`](crate::prompt::SIGN_IN_QUESTION).
const USERNAME: &str = "x-access-token";

/// Variables removed from a sign-in run's inherited environment (never from what the app
/// sets), beyond Git's tracing, which every run loses
/// ([`TRACE_VARS`](crate::write::runner::TRACE_VARS): a trace writes the request's
/// `Authorization` header, the token in base64, to standard error and the log):
/// `GIT_SSL_NO_VERIFY` (the token is never sent unchecked); `SSLKEYLOGFILE` (curl would
/// write the connection's TLS keys to that file, so a capture of the request could be read,
/// token and all); and configuration injected through the environment
/// (`GIT_CONFIG_COUNT`, `GIT_CONFIG_KEY_*`, `GIT_CONFIG_VALUE_*`), which could set
/// `http.*` or `url.*` past condition 3.
pub const SIGN_IN_ENV_REMOVE: [&str; 5] = [
    "GIT_SSL_NO_VERIFY",
    "SSLKEYLOGFILE",
    "GIT_CONFIG_COUNT",
    "GIT_CONFIG_KEY_*",
    "GIT_CONFIG_VALUE_*",
];

/// The keys the one configuration read asks for: the rewrites and remote addresses
/// (condition 2) and condition 3's keys. Git lowercases section and key names (never a
/// subsection) before matching.
const CONFIG_KEYS: &str = r"^(url\.|bundle\.|http\..*sslca(info|path)$|extensions\.partialclone$|(fetch|transfer)\.bundleuri$|remote\..*\.(url|pushurl|promisor|partialclonefilter|vcs)$)";

/// Condition 3's `http.` variables, generally or for any address (`http.<url>.<variable>`),
/// lowercased: certificates trusted beyond the system's, which would let whoever holds them
/// read the request, token and all. No setting on the command line can take them back.
const BLOCKING_HTTP_VARIABLES: [&str; 2] = ["sslcainfo", "sslcapath"];

/// Condition 3's key families, as prefixes of a lowercased key: bundle URIs, which fetch
/// from other servers, whose questions the run's one answer cannot meet.
const BLOCKING_PREFIXES: [&str; 1] = ["bundle."];

/// Condition 3's single keys, lowercased: a partial clone (whose missing objects a second
/// fetch brings, asking a second question the sign-in refuses) and bundle URIs.
const BLOCKING_KEYS: [&str; 3] = [
    "extensions.partialclone",
    "fetch.bundleuri",
    "transfer.bundleuri",
];

/// Condition 3's variables of a remote (`remote.<any name>.<variable>`), lowercased: a
/// partial clone's, and `vcs`, which hands the address to a remote helper instead of Git's
/// own transport.
const BLOCKING_REMOTE_VARIABLES: [&str; 3] = ["promisor", "partialclonefilter", "vcs"];

/// The oldest Git that honours `http.proactiveAuth` (added in Git 2.46.0), so the run's one
/// answer is spent before its first request; an older Git's runs are plain.
pub const MIN_SIGN_IN_GIT: (u32, u32, u32) = (2, 46, 0);

/// The plan for a `run` to `target`, from the repository at `repo_dir` (`None` for a clone,
/// which has no repository yet), started by `runner`: see the module. Plain when `runner`
/// has no prompt hub, or when the configuration cannot be read.
pub async fn net_plan(
    runner: &GitRunner,
    repo_dir: Option<&Path>,
    run: NetRun,
    target: NetTarget<'_>,
) -> NetPlan {
    let Some(hub) = runner.prompt_hub() else {
        return NetPlan::default();
    };
    if runner.git_version() < MIN_SIGN_IN_GIT {
        return NetPlan::default();
    }
    // A clone has no repository: read where no repository is, for the global settings.
    let cwd = repo_dir.unwrap_or(Path::new("/"));
    let remove: Vec<String> = SIGN_IN_ENV_REMOVE.map(String::from).to_vec();
    let read = runner
        .probe(
            cwd,
            &["config", "-z", "--show-scope", "--get-regexp", CONFIG_KEYS],
            &remove,
        )
        .await;
    let mut entries = match read {
        Some((0, out)) => parse_entries(&out),
        // Nothing set.
        Some((1, _)) => Vec::new(),
        // Any doubt: started as before.
        _ => return NetPlan::default(),
    };
    if repo_dir.is_none() {
        entries.retain(|e| !e.is_repository_own());
    }
    let Some(addresses) = run_addresses(&entries, run, target) else {
        return NetPlan::default();
    };
    let forced = runner.sign_in_forced();
    if addresses.is_empty() || !addresses.iter().all(|a| forced || is_eligible_address(a)) {
        return NetPlan::default();
    }
    let hub = hub.clone();
    let connected = tokio::task::spawn_blocking(move || hub.sign_in_available())
        .await
        .unwrap_or(false);
    if !connected {
        return NetPlan {
            notice: Some(SignInNotice::NotConnected),
            ..NetPlan::default()
        };
    }
    if entries.iter().any(Entry::blocks_sign_in) {
        return NetPlan {
            notice: Some(SignInNotice::RepoSettings),
            ..NetPlan::default()
        };
    }
    if run == NetRun::Push {
        match runs_push_hooks(runner, cwd, &remove).await {
            Some(false) => {}
            Some(true) => {
                return NetPlan {
                    notice: Some(SignInNotice::PushHooks),
                    ..NetPlan::default()
                };
            }
            // The hooks folder could not be told: started as before.
            None => return NetPlan::default(),
        }
    }
    // A hooks path that cannot be made safe: started as before (Unix), or refused with the
    // reason (Windows).
    sign_in_plan(run, &addresses)
        .unwrap_or_else(|why| without_hooks_path(why, crate::platform::REFUSES_WITHOUT_HOOKS_PATH))
}

/// The plan of a run the sign-in would answer when no hooks path can be had (`why`, the
/// sentence that says so): plain, as before, unless the system `refuses` such a run, when
/// it is refused with `why` and Git never starts.
fn without_hooks_path(why: String, refuses: bool) -> NetPlan {
    NetPlan {
        refusal: refuses.then_some(why),
        ..NetPlan::default()
    }
}

/// Whether the hooks folder Git uses in `cwd` (with the environment a run gets, less
/// `remove`) holds an entry named as one of [`PUSH_HOOKS`]; `None` when Git cannot say.
async fn runs_push_hooks(runner: &GitRunner, cwd: &Path, remove: &[String]) -> Option<bool> {
    let (code, out) = runner
        .probe(cwd, &["rev-parse", "--git-path", "hooks"], remove)
        .await?;
    if code != 0 {
        return None;
    }
    let text = String::from_utf8(out).ok()?;
    let folder = cwd.join(text.strip_suffix('\n').unwrap_or(&text));
    Some(
        PUSH_HOOKS
            .iter()
            .any(|hook| std::fs::symlink_metadata(folder.join(hook)).is_ok()),
    )
}

/// The words a checkout after a sign-in clone fails with; Git's own message is its detail.
fn not_checked_out(dest: &Path) -> String {
    format!(
        "The repository was cloned into {}, but its files could not be checked out.",
        dest.display()
    )
}

/// The second run of a clone the sign-in answered (whose first run used `--no-checkout`):
/// checks the default branch's files out into `dest` with `git reset --hard --quiet`, a
/// plain run (no plan, no mark: the person's own helpers, prompts, filters and hooks, as
/// before this work), logged as any run is. Nothing runs when the clone has no commit (an
/// empty repository). A failure says the repository was cloned and its files were not
/// checked out, with Git's own message as its detail; the folder is kept.
pub async fn check_out_cloned(
    runner: &GitRunner,
    dest: &Path,
    context: PromptContext,
    cancel: &CancelToken,
) -> Result<()> {
    match runner
        .probe(dest, &["rev-parse", "--verify", "--quiet", "HEAD"], &[])
        .await
    {
        Some((0, _)) => {}
        // No commit: nothing to check out.
        Some((1, _)) => return Ok(()),
        _ => {
            return Err(CoreError::new(
                crate::ErrorKind::GitFailed,
                not_checked_out(dest),
            ));
        }
    }
    let cmd = GitCmd::new(["reset", "--hard", "--quiet"]);
    runner
        .run(dest, cmd, context, cancel)
        .await
        .map(drop)
        .map_err(|e| CoreError {
            message: not_checked_out(dest),
            ..e
        })
}

/// The settings that keep auto-maintenance (and the gc it runs, with the programs the
/// configuration names for gc) out of a fetch or a clone the sign-in answers.
const NO_MAINTENANCE: [(&str, &str); 2] = [("maintenance.auto", "false"), ("gc.auto", "0")];

/// The plan of an eligible `run` whose addresses are `addresses`; `Err` with the sentence
/// that says why when no hooks path where no hook can be found
/// ([`crate::platform::no_hooks_path`]) can be had.
fn sign_in_plan(run: NetRun, addresses: &[String]) -> std::result::Result<NetPlan, String> {
    let no_hooks = || -> std::result::Result<String, String> {
        let path = crate::platform::no_hooks_path().map_err(|e| e.message)?;
        path.to_str()
            .map(str::to_string)
            .ok_or_else(|| "Could not prepare the empty hooks folder.".to_string())
    };
    let mut config = sign_in_settings(addresses);
    let mut args = Vec::new();
    match run {
        NetRun::Fetch => {
            config.push(("core.hooksPath".into(), no_hooks()?));
            config.extend(NO_MAINTENANCE.map(|(k, v)| (k.to_string(), v.to_string())));
            args.push("--no-recurse-submodules".into());
        }
        NetRun::Push => config.push(("push.recurseSubmodules".into(), "no".into())),
        NetRun::Clone => {
            // No filter, hook or gc inside the run; the files come in a plain second run.
            config.push(("core.hooksPath".into(), no_hooks()?));
            config.extend(NO_MAINTENANCE.map(|(k, v)| (k.to_string(), v.to_string())));
            args.push("--no-checkout".into());
            args.push("--no-recurse-submodules".into());
        }
    }
    Ok(NetPlan {
        config,
        args,
        env_remove: SIGN_IN_ENV_REMOVE.map(String::from).to_vec(),
        sign_in: true,
        notice: None,
        refusal: None,
    })
}

/// The settings every eligible run gets, in this order: the list of credential helpers
/// emptied (none is asked, none is told the token), the path left out of the credential
/// (generally and for `https://github.com`), the username `x-access-token` for
/// `https://github.com`, no filesystem monitor (it would start a program inside the run);
/// then, generally and for each of `addresses` exactly, certificate checks on, credentials
/// sent before the first request (`proactiveAuth=basic`, so the run's one answer is spent
/// first), no empty credentials (`emptyAuth=false`, which would turn `proactiveAuth` off)
/// and the list of extra headers emptied (a CI checkout leaves an `Authorization` header in
/// the repository's file, which would be sent beside the token's). An address-specific
/// setting, of the person's or of the repository's own file, would otherwise beat a general
/// one: Git takes the most specific address match, and the last of equals, and these come
/// last. So the repository's own `credential.`, `http.` (but its certificates), `url.`,
/// `core.fsmonitor` and the rest cannot change how the token is sent.
pub fn sign_in_settings(addresses: &[String]) -> Vec<(String, String)> {
    let mut config: Vec<(String, String)> = vec![
        ("credential.helper".into(), String::new()),
        ("credential.useHttpPath".into(), "false".into()),
        (
            "credential.https://github.com.useHttpPath".into(),
            "false".into(),
        ),
        (
            "credential.https://github.com.username".into(),
            USERNAME.into(),
        ),
        ("core.fsmonitor".into(), "false".into()),
    ];
    let generic = std::iter::once(String::new());
    let exact = addresses.iter().map(|a| format!("{a}."));
    for scope in generic.chain(exact) {
        for (name, value) in HTTP_SETTINGS {
            let setting = (format!("http.{scope}{name}"), value.to_string());
            if !config.contains(&setting) {
                config.push(setting);
            }
        }
    }
    config
}

/// The `http.` settings an eligible run gets generally and for each of its addresses.
const HTTP_SETTINGS: [(&str, &str); 4] = [
    ("sslVerify", "true"),
    ("proactiveAuth", "basic"),
    ("emptyAuth", "false"),
    // An empty value empties the list (Git's documented reset).
    ("extraHeader", ""),
];

/// Whether `address` is exactly `https://github.com/OWNER/REPO` with an optional `.git`:
/// the host in lower case, no user, no port, no trailing `/`, accepted by the GitHub
/// address check.
pub fn is_eligible_address(address: &str) -> bool {
    let Ok(remote) = GithubRemote::parse(address) else {
        return false;
    };
    let exact = format!("https://github.com/{}/{}", remote.owner, remote.repo);
    address == exact || address.strip_suffix(".git") == Some(exact.as_str())
}

/// One setting of the configuration read: its scope (`global`, `local`, `worktree`, …),
/// its key (section and name lowercased) and its value (`None` for a bare key).
#[derive(Clone, Debug, PartialEq, Eq)]
struct Entry {
    /// Where Git found it, as `--show-scope` names it; only `local` and `worktree` are the
    /// repository's own (condition 3).
    scope: String,
    /// The key with section and name lowercased by Git; a subsection keeps its case.
    key: String,
    /// The value, `None` for a key set with no `=`.
    value: Option<String>,
}

impl Entry {
    /// Set in the repository's own files: local, per-worktree, or a file they include.
    fn is_repository_own(&self) -> bool {
        self.scope == "local" || self.scope == "worktree"
    }

    /// Whether this setting, in the repository's own configuration, keeps a run from the
    /// sign-in (condition 3).
    fn blocks_sign_in(&self) -> bool {
        if !self.is_repository_own() {
            return false;
        }
        let key = self.key.as_str();
        if BLOCKING_PREFIXES.iter().any(|p| key.starts_with(p)) || BLOCKING_KEYS.contains(&key) {
            return true;
        }
        // `http.<variable>` or `http.<url>.<variable>` (a URL holds dots).
        if key
            .strip_prefix("http.")
            .map(|rest| rest.rsplit_once('.').map_or(rest, |(_, variable)| variable))
            .is_some_and(|variable| BLOCKING_HTTP_VARIABLES.contains(&variable))
        {
            return true;
        }
        // `remote.<name>.<variable>`, of any remote (a name may hold dots).
        key.strip_prefix("remote.")
            .and_then(|rest| rest.rsplit_once('.'))
            .is_some_and(|(_, variable)| BLOCKING_REMOTE_VARIABLES.contains(&variable))
    }
}

/// Whether `key` is `remote.<name>.<variable>` for exactly this `name`.
fn remote_key(key: &str, name: &str, variable: &str) -> bool {
    key.strip_prefix("remote.")
        .and_then(|rest| rest.strip_suffix(variable))
        .and_then(|rest| rest.strip_suffix('.'))
        == Some(name)
}

/// The settings of `git config -z --show-scope --get-regexp` output: `scope NUL key LF
/// value NUL`, or `scope NUL key NUL` for a bare key.
fn parse_entries(out: &[u8]) -> Vec<Entry> {
    let text = String::from_utf8_lossy(out);
    let mut fields = text.split('\0');
    let mut entries = Vec::new();
    while let (Some(scope), Some(setting)) = (fields.next(), fields.next()) {
        let (key, value) = match setting.split_once('\n') {
            Some((key, value)) => (key, Some(value.to_string())),
            None => (setting, None),
        };
        entries.push(Entry {
            scope: scope.to_string(),
            key: key.to_string(),
            value,
        });
    }
    entries
}

/// The values of `remote.<name>.<variable>` in `entries`, in the order Git reads them.
fn remote_values<'a>(entries: &'a [Entry], name: &str, variable: &str) -> Vec<&'a str> {
    entries
        .iter()
        .filter(|e| remote_key(&e.key, name, variable))
        .filter_map(|e| e.value.as_deref())
        .collect()
}

/// The rewrites `url.<base>.<variable>` (`insteadof` or `pushinsteadof`) in `entries`:
/// (the prefix replaced, the base it becomes), in the order Git reads them.
fn rewrites<'a>(entries: &'a [Entry], variable: &str) -> Vec<(&'a str, &'a str)> {
    entries
        .iter()
        .filter_map(|e| {
            let base = e
                .key
                .strip_prefix("url.")?
                .strip_suffix(variable)?
                .strip_suffix('.')?;
            Some((e.value.as_deref()?, base))
        })
        .collect()
}

/// `address` with the longest prefix one of `rules` replaces replaced, as Git rewrites
/// it; `None` when no rule applies.
fn rewritten(address: &str, rules: &[(&str, &str)]) -> Option<String> {
    let mut best: Option<(&str, &str)> = None;
    for &(prefix, base) in rules {
        if address.starts_with(prefix) && best.is_none_or(|(p, _)| prefix.len() > p.len()) {
            best = Some((prefix, base));
        }
    }
    best.map(|(prefix, base)| format!("{base}{}", &address[prefix.len()..]))
}

/// The addresses `run` to `target` will use, after Git's rewrites; `None` when a remote
/// has not exactly one `url`.
fn run_addresses(entries: &[Entry], run: NetRun, target: NetTarget<'_>) -> Option<Vec<String>> {
    let instead = rewrites(entries, "insteadof");
    let rewrite = |a: &str| rewritten(a, &instead).unwrap_or_else(|| a.to_string());
    let name = match target {
        NetTarget::Address(address) => return Some(vec![rewrite(address)]),
        NetTarget::Remote(name) => name,
    };
    let urls = remote_values(entries, name, "url");
    let [url] = urls.as_slice() else {
        return None;
    };
    if run != NetRun::Push {
        return Some(vec![rewrite(url)]);
    }
    let push_urls = remote_values(entries, name, "pushurl");
    if !push_urls.is_empty() {
        return Some(push_urls.iter().map(|a| rewrite(a)).collect());
    }
    let push_instead = rewrites(entries, "pushinsteadof");
    Some(vec![
        rewritten(url, &push_instead).unwrap_or_else(|| rewrite(url)),
    ])
}

impl NetPlan {
    /// `cmd` started as this plan says: each setting as `-c key=value` after the command's
    /// own leading `-c` settings (the last place a setting can go, so it wins), each
    /// argument just before the first `--` (at the end when there is none), the variables
    /// to remove added to [`GitCmd::env_remove`], and the sign-in mark and notice carried
    /// to [`GitCmd::sign_in`] and [`GitCmd::sign_in_notice`]. A plain plan without a notice
    /// returns `cmd` unchanged.
    pub fn apply(self, mut cmd: GitCmd) -> GitCmd {
        let NetPlan {
            config,
            args,
            env_remove,
            sign_in,
            notice,
            refusal,
        } = self;
        let mut at = 0;
        while cmd.args.get(at).is_some_and(|a| a == "-c") {
            at += 2;
        }
        let at = at.min(cmd.args.len());
        let settings = config
            .into_iter()
            .flat_map(|(key, value)| ["-c".to_string(), format!("{key}={value}")]);
        cmd.args.splice(at..at, settings);
        let end = cmd
            .args
            .iter()
            .position(|a| a == "--")
            .unwrap_or(cmd.args.len());
        cmd.args.splice(end..end, args);
        cmd.env_remove.extend(env_remove);
        cmd.sign_in = sign_in;
        cmd.sign_in_notice = notice;
        cmd.refusal = refusal;
        cmd
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    const FETCH: [&str; 9] = [
        "-c",
        "protocol.ext.allow=never",
        "-c",
        "protocol.fd.allow=never",
        "fetch",
        "--prune",
        "--progress",
        "--",
        "origin",
    ];

    #[test]
    fn a_plain_plan_leaves_the_command_unchanged() {
        let mut cmd = GitCmd::new(FETCH);
        cmd.config = vec![("gc.auto".into(), "0".into())];
        cmd.extra_env = vec![("A".into(), "b".into())];
        let cmd = NetPlan::default().apply(cmd);
        assert_eq!(cmd.args, strings(&FETCH));
        assert_eq!(cmd.config, vec![("gc.auto".to_string(), "0".to_string())]);
        assert_eq!(cmd.extra_env, vec![("A".to_string(), "b".to_string())]);
        assert!(cmd.env_remove.is_empty());
    }

    #[test]
    fn settings_go_after_every_setting_on_the_command_line_and_arguments_before_the_separator() {
        let plan = NetPlan {
            config: vec![
                ("credential.helper".into(), String::new()),
                ("http.sslVerify".into(), "true".into()),
            ],
            args: strings(&["--no-recurse-submodules"]),
            env_remove: strings(&["GIT_SSL_NO_VERIFY"]),
            sign_in: false,
            notice: None,
            refusal: None,
        };
        let cmd = plan.apply(GitCmd::new(FETCH));
        assert_eq!(
            cmd.args,
            strings(&[
                "-c",
                "protocol.ext.allow=never",
                "-c",
                "protocol.fd.allow=never",
                "-c",
                "credential.helper=",
                "-c",
                "http.sslVerify=true",
                "fetch",
                "--prune",
                "--progress",
                "--no-recurse-submodules",
                "--",
                "origin",
            ])
        );
        assert_eq!(cmd.env_remove, strings(&["GIT_SSL_NO_VERIFY"]));
    }

    #[test]
    fn without_a_separator_arguments_go_last_and_without_settings_settings_go_first() {
        let plan = NetPlan {
            config: vec![("a.b".into(), "c".into())],
            args: strings(&["--x"]),
            ..NetPlan::default()
        };
        let cmd = plan.apply(GitCmd::new(["fetch", "--all"]));
        assert_eq!(cmd.args, strings(&["-c", "a.b=c", "fetch", "--all", "--x"]));
    }

    /// Without a hooks path a run the sign-in would answer starts plain where the system
    /// does not refuse it (Unix: as before, with no word), and is refused with the reason
    /// where it does (Windows); the refusal reaches the command.
    #[test]
    fn without_a_hooks_path_the_run_is_plain_or_refused_with_the_reason() {
        let why = "GitPerseus's empty hooks folder is not empty: C:\\x\\no-hooks".to_string();
        assert_eq!(without_hooks_path(why.clone(), false), NetPlan::default());
        let refused = without_hooks_path(why.clone(), true);
        assert_eq!(refused.refusal.as_deref(), Some(why.as_str()));
        assert!(!refused.sign_in && refused.config.is_empty() && refused.notice.is_none());
        assert_eq!(refused.apply(GitCmd::new(FETCH)).refusal, Some(why));
    }
}
