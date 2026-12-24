//! What a run that talks to a server (a fetch, a push, a clone) is started with, decided by
//! the core just before the run, in the same turn: settings that go last on its command
//! line, arguments its kind needs, variables removed from its environment, and whether its
//! prompt token is marked for the GitHub sign-in. Every such run is built as
//! `net_plan(…).await.apply(cmd)`.
//!
//! A run is eligible for the sign-in (design, Part 2) only when all of these hold, else its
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
//!    they include) sets no key under `http.`, `url.`, `credential.`, `include.`,
//!    `includeIf.`, `protocol.`; none of `core.askPass`, `core.gitProxy`,
//!    `core.sshCommand`, `core.alternateRefsCommand`, `core.fsmonitor`; no
//!    `remote.<name>.proxy` or `remote.<name>.vcs` of the run's remote. A clone has no such
//!    file. The person's global and system settings are honoured.
//!
//! The addresses and condition 3 come from one fresh `git config` read, started where and
//! as the run will be. An eligible plan carries [`sign_in_settings`], the arguments of its
//! kind, the removal of [`SIGN_IN_ENV_REMOVE`] and the sign-in mark. A plain plan may carry
//! a notice ([`SignInNotice`]) the runner raises before a foreground run: not connected
//! (condition 1 failed for an eligible address), the repository's settings (conditions 1
//! and 2 passed, condition 3 failed), or the push hooks (below).
//!
//! No program other than Git's own transport may ask inside a sign-in run:
//!
//! - A fetch runs no hook (`core.hooksPath=/dev/null`) and no submodule fetch.
//! - A push is not eligible when the effective hooks folder (as `git rev-parse --git-path
//!   hooks` resolves it: `core.hooksPath` from any scope, else the common Git folder's
//!   `hooks`) holds an entry named `pre-push` or `reference-transaction`, executable or
//!   not: those run inside the push. Checked after conditions 1 and 2, with condition 3
//!   (whose notice wins when both fail).
//! - A clone runs with `--no-checkout`, `--no-recurse-submodules` and no hooks, so no
//!   filter or hook runs inside it; [`check_out_cloned`] then checks the files out in a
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
    Fetch,
    Push,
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
    /// already carries, so they win: Git takes the last value of a key.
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
}

/// The username Git is told for `https://github.com`, so its one question is the password
/// question [`SIGN_IN_QUESTION`](crate::prompt::SIGN_IN_QUESTION).
const USERNAME: &str = "x-access-token";

/// Variables removed from a sign-in run's inherited environment (never from what the app
/// sets): every `GIT_TRACE*` and `GIT_CURL_VERBOSE` (a trace writes the request's
/// `Authorization` header, the token in base64, to standard error and the log);
/// `GIT_SSL_NO_VERIFY` (the token is never sent unchecked); `SSLKEYLOGFILE` (curl would
/// write the connection's TLS keys to that file, so a capture of the request could be read,
/// token and all); and configuration injected through the environment
/// (`GIT_CONFIG_COUNT`, `GIT_CONFIG_KEY_*`, `GIT_CONFIG_VALUE_*`), which could set
/// `http.*` or `url.*` past condition 3.
pub const SIGN_IN_ENV_REMOVE: [&str; 7] = [
    "GIT_TRACE*",
    "GIT_CURL_VERBOSE",
    "GIT_SSL_NO_VERIFY",
    "SSLKEYLOGFILE",
    "GIT_CONFIG_COUNT",
    "GIT_CONFIG_KEY_*",
    "GIT_CONFIG_VALUE_*",
];

/// The keys the one configuration read asks for: condition 3's families and the remote
/// addresses. Git lowercases section and key names (never a subsection) before matching.
const CONFIG_KEYS: &str = r"^(http\.|url\.|credential\.|include\.|includeif\.|protocol\.|core\.(askpass|gitproxy|sshcommand|alternaterefscommand|fsmonitor)$|remote\..*\.(url|pushurl|proxy|vcs)$)";

/// Condition 3's key families, as prefixes of a lowercased key.
const BLOCKING_PREFIXES: [&str; 6] = [
    "http.",
    "url.",
    "credential.",
    "include.",
    "includeif.",
    "protocol.",
];

/// Condition 3's single keys, lowercased.
const BLOCKING_KEYS: [&str; 5] = [
    "core.askpass",
    "core.gitproxy",
    "core.sshcommand",
    "core.alternaterefscommand",
    "core.fsmonitor",
];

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
    if addresses.is_empty() || !addresses.iter().all(|a| is_eligible_address(a)) {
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
    let remote = match target {
        NetTarget::Remote(name) => Some(name),
        NetTarget::Address(_) => None,
    };
    if entries.iter().any(|e| e.blocks_sign_in(remote)) {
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
    sign_in_plan(run, &addresses)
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

/// The plan of an eligible `run` whose addresses are `addresses`.
fn sign_in_plan(run: NetRun, addresses: &[String]) -> NetPlan {
    let mut config = sign_in_settings(addresses);
    let mut args = Vec::new();
    match run {
        NetRun::Fetch => {
            config.push(("core.hooksPath".into(), "/dev/null".into()));
            args.push("--no-recurse-submodules".into());
        }
        NetRun::Push => config.push(("push.recurseSubmodules".into(), "no".into())),
        NetRun::Clone => {
            // No filter or hook inside the run; the files come in a plain second run.
            config.push(("core.hooksPath".into(), "/dev/null".into()));
            args.push("--no-checkout".into());
            args.push("--no-recurse-submodules".into());
        }
    }
    NetPlan {
        config,
        args,
        env_remove: SIGN_IN_ENV_REMOVE.map(String::from).to_vec(),
        sign_in: true,
        notice: None,
    }
}

/// The settings every eligible run gets, in this order: the list of credential helpers
/// emptied (none is asked, none is told the token), the path left out of the credential
/// (generally and for `https://github.com`), the username `x-access-token` for
/// `https://github.com`, and certificate checks on, generally and for each of `addresses`
/// exactly (an address-specific setting of the person's would otherwise beat the general
/// one: Git takes the most specific address match, and the last of equals).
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
        ("http.sslVerify".into(), "true".into()),
    ];
    for address in addresses {
        let setting = (format!("http.{address}.sslVerify"), "true".to_string());
        if !config.contains(&setting) {
            config.push(setting);
        }
    }
    config
}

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
    scope: String,
    key: String,
    value: Option<String>,
}

impl Entry {
    /// Set in the repository's own files: local, per-worktree, or a file they include.
    fn is_repository_own(&self) -> bool {
        self.scope == "local" || self.scope == "worktree"
    }

    /// Whether this setting, in the repository's own configuration, keeps a run to the
    /// remote `remote` (`None`: a clone) from the sign-in (condition 3).
    fn blocks_sign_in(&self, remote: Option<&str>) -> bool {
        if !self.is_repository_own() {
            return false;
        }
        let key = self.key.as_str();
        if BLOCKING_PREFIXES.iter().any(|p| key.starts_with(p)) || BLOCKING_KEYS.contains(&key) {
            return true;
        }
        remote.is_some_and(|name| remote_key(key, name, "proxy") || remote_key(key, name, "vcs"))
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
}
