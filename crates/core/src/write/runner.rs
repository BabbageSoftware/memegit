//! Runs one `git` command: explicit argument vector and working directory, never a
//! shell; a fixed environment so no prompt or editor can open, and in which no command
//! but a fetch, a push and a few others reaches into a submodule's working tree
//! ([`KEEPS_SUBMODULE_RECURSE`]); cancellable, ending every process the command started;
//! logged in the operation log.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout};
use tokio::sync::Notify;

use crate::oplog::{EntryTag, OpLog};
use crate::platform::{self, GitLocation};
use crate::prompt::{PromptAsker, PromptContext, PromptHub, PromptOperation, SignInNotice};
use crate::steps::scope;
use crate::write::env::EnvSource;
use crate::{CoreError, ErrorKind, Result};

/// Variables that would point Git at another repository, index, object store or
/// configuration file (`GIT_CONFIG`: `git config` with no location option would read and
/// write only that file, while every other command reads the repository's own).
/// Removed from the inherited environment; [`GitCmd::extra_env`] may set them.
pub(crate) const REDIRECT_VARS: [&str; 8] = [
    "GIT_CONFIG",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
];

/// Variables Git sets for its own children (hooks, aliases). Inherited when
/// GitPerseus is started from inside one, they would change what Git does; removed
/// unless [`GitCmd::extra_env`] sets them.
pub(crate) const GIT_CHILD_VARS: [&str; 5] = [
    "GIT_CONFIG_PARAMETERS",
    "GIT_EXEC_PATH",
    "GIT_QUARANTINE_PATH",
    "GIT_PREFIX",
    "GIT_REFLOG_ACTION",
];

/// Git's own tracing, removed from every run's inherited environment (never from what the
/// app sets, [`GitCmd::extra_env`]): every `GIT_TRACE*` (`GIT_TRACE`, `GIT_TRACE_PACKET`,
/// `GIT_TRACE_CURL`, `GIT_TRACE2*` among them) and `GIT_CURL_VERBOSE`. A trace writes the
/// command's whole argument list, and for a sign-in run the request's `Authorization`
/// header, to standard error, which the log keeps as the command's output and an error
/// shows as its detail: a value an undo puts back as `<value>`, or the token, would be
/// there in full. An entry ending in `*` is a prefix ([`is_removed`]).
pub(crate) const TRACE_VARS: [&str; 2] = ["GIT_TRACE*", "GIT_CURL_VERBOSE"];

/// Trace2's targets, set to `0` for every run (after [`TRACE_VARS`] removed the inherited
/// ones): a value in the environment wins over a `trace2.normalTarget`, `eventTarget` or
/// `perfTarget` in the person's global or system configuration, which could name standard
/// error too.
const TRACE2_OFF: [&str; 3] = ["GIT_TRACE2", "GIT_TRACE2_EVENT", "GIT_TRACE2_PERF"];

/// The Git subcommands that keep the person's `submodule.recurse`; every other command
/// the runner starts gets `submodule.recurse=false` ([`command_config`]).
///
/// With `submodule.recurse=true` Git makes the commands that write the working tree
/// (`switch`, `checkout`, `restore`, `reset`, `read-tree`, a merge's or a cherry-pick's
/// `--abort`) write inside each submodule's working tree too: a switch puts back a file
/// edited there, a restore of the submodule's entry empties its index. GitPerseus's questions
/// never name a file inside a submodule and its undo keeps no copy of one, so that work
/// would be lost with no way back. The rule is the other way round from a list of the
/// commands that write, so a command added later, or one whose Git learns to recurse, is
/// covered without anyone remembering it: only the commands here keep the setting.
///
/// Each of them never writes a working tree, and for each the setting is the person's to
/// keep: `fetch` and `push` (`submodule.recurse` is their default for fetching the
/// submodules' new commits and for checking them before a push; an explicit `false`
/// would also turn off Git's on-demand fetching of the commits a superproject's new
/// commits record, which a pull then lacks), `ls-remote`, and `config` (a setting given
/// this way would be read back as the person's own). `clone` is not here: it writes a
/// working tree, and Git's clone does not read `submodule.recurse` at all, so the setting
/// it gets changes nothing.
const KEEPS_SUBMODULE_RECURSE: [&str; 4] = ["fetch", "push", "ls-remote", "config"];

/// Git's global options that take no value, which may come before the subcommand.
const VALUELESS_GLOBAL_OPTIONS: [&str; 9] = [
    "--literal-pathspecs",
    "--glob-pathspecs",
    "--noglob-pathspecs",
    "--icase-pathspecs",
    "--no-pager",
    "--no-replace-objects",
    "--no-optional-locks",
    "--no-lazy-fetch",
    "--no-advice",
];

/// Whether `git args` keeps the person's `submodule.recurse` (see
/// [`KEEPS_SUBMODULE_RECURSE`]), decided from its subcommand alone. The subcommand is
/// the first argument after `-c <setting>`, `-C <folder>`, `--<option>=<value>` and the
/// [`VALUELESS_GLOBAL_OPTIONS`]; behind any other option (`--git-dir <folder>`) it cannot
/// be told, and the command does not keep the setting.
fn keeps_submodule_recurse(args: &[String]) -> bool {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-c" | "-C" => {
                iter.next();
            }
            a if VALUELESS_GLOBAL_OPTIONS.contains(&a) => {}
            a if a.starts_with("--") && a.contains('=') => {}
            a if a.starts_with('-') => return false,
            a => return KEEPS_SUBMODULE_RECURSE.contains(&a),
        }
    }
    false
}

/// Git's options before the subcommand that take their value as the next argument (Git
/// 2.54 `git.c`, `handle_options`); each also has a `--name=value` form but `-C` and `-c`.
const GLOBAL_OPTIONS_WITH_VALUE: [&str; 7] = [
    "-C",
    "--git-dir",
    "--work-tree",
    "--namespace",
    "--shallow-file",
    "--attr-source",
    "--config-env",
];

/// Git's options before the subcommand that take no value: [`VALUELESS_GLOBAL_OPTIONS`],
/// and those no GitPerseus command uses but that may still lead one.
const OTHER_VALUELESS_GLOBAL_OPTIONS: [&str; 11] = [
    "-p",
    "--paginate",
    "-P",
    "--bare",
    "--no-literal-pathspecs",
    "--exec-path",
    "--html-path",
    "--man-path",
    "--info-path",
    "--version",
    "--help",
];

/// Git's options before the subcommand whose value only follows an `=`.
const GLOBAL_OPTIONS_WITH_EQUALS: [&str; 8] = [
    "--git-dir",
    "--work-tree",
    "--namespace",
    "--shallow-file",
    "--attr-source",
    "--exec-path",
    "--list-cmds",
    "--config-env",
];

/// Whether `git args` may set `submodule.recurse` itself, before its subcommand: `-c
/// submodule.recurse[=…]` or `--config-env[=| ]submodule.recurse=…`, the key in any case,
/// wherever it comes among Git's options before the subcommand (after `--git-dir <dir>`,
/// say). An option there that Git's own list does not hold cannot be told apart, so it
/// counts as setting it: refused, not guessed. Git reads such a setting after the
/// environment's, so it would win over the runner's `false`; [`GitRunner::run`] refuses
/// such a command. Arguments after the subcommand are the subcommand's, never looked at.
fn sets_submodule_recurse(args: &[String]) -> bool {
    let is_key = |setting: &str| {
        let key = setting.split_once('=').map_or(setting, |(key, _)| key);
        key.eq_ignore_ascii_case("submodule.recurse")
    };
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        let a = arg.as_str();
        if !a.starts_with('-') {
            return false;
        }
        if a == "-c" || a == "--config-env" {
            if iter.next().is_none_or(|setting| is_key(setting)) {
                return true;
            }
        } else if GLOBAL_OPTIONS_WITH_VALUE.contains(&a) {
            iter.next();
        } else if let Some(value) = a.strip_prefix("--config-env=") {
            if is_key(value) {
                return true;
            }
        } else if VALUELESS_GLOBAL_OPTIONS.contains(&a)
            || OTHER_VALUELESS_GLOBAL_OPTIONS.contains(&a)
            || a.split_once('=')
                .is_some_and(|(name, _)| GLOBAL_OPTIONS_WITH_EQUALS.contains(&name))
        {
        } else {
            return true;
        }
    }
    false
}

/// What [`GitRunner::run`] answers, with nothing run, for a command whose own arguments
/// set `submodule.recurse` ([`sets_submodule_recurse`]): a mistake in GitPerseus.
const SETS_SUBMODULE_RECURSE: &str =
    "GitPerseus refused to run a Git command that sets submodule.recurse itself. Nothing was run.";

/// The settings `git args` gets through the environment: the command's own `config`,
/// then `submodule.recurse=false` unless the command keeps the person's setting
/// ([`keeps_submodule_recurse`]). Last, so it holds over a `submodule.recurse` in the
/// command's `config` and in every configuration file. A `-c` in the arguments would
/// hold over it (Git reads those after the environment): [`GitRunner::run`] refuses a
/// command whose arguments set it.
fn command_config(args: &[String], mut config: Vec<(String, String)>) -> Vec<(String, String)> {
    if !keeps_submodule_recurse(args) {
        config.push(("submodule.recurse".into(), "false".into()));
    }
    config
}

/// Where the askpass helper finds the prompt socket, and the token it presents.
const ASKPASS_SOCK: &str = "PERSEUS_ASKPASS_SOCK";
/// The variable holding the run's prompt token, which the askpass helper presents with
/// each question; the hub refuses a question that comes with no live token. Set only from
/// the token issued for this run: an inherited value is always removed (`child_env`).
const ASKPASS_TOKEN: &str = "PERSEUS_ASKPASS_TOKEN";

/// What a sign-in run that failed after a refused or unexpected question ends with: the
/// design's sentence, with nothing of Git's.
pub const SIGN_IN_FAILED: &str = "GitPerseus could not sign in to GitHub for this run. Connect \
                                  again, or ask the organisation to allow GitPerseus.";

/// What an answered sign-in push ends with when GitHub refused it because the account may
/// not write to the repository: the app's sentence, with nothing of Git's.
pub const PUSH_DENIED: &str = "GitHub refused this push: your account cannot write to this \
                               repository. Fork it with Fork on GitHub\u{2026} on the remote's \
                               menu, then push to your fork.";

/// The error a sign-in run that failed after a refused or unexpected first question, or
/// with GitHub refusing its answer, ends with: the design's sentence, nothing of Git's.
pub(crate) fn sign_in_failure(log_entry: Option<u64>) -> CoreError {
    CoreError {
        kind: ErrorKind::SignInFailed,
        message: SIGN_IN_FAILED.to_string(),
        detail: None,
        log_entry,
        access: None,
    }
}

/// The error an answered sign-in push ends with when GitHub refused it for want of
/// permission: [`PUSH_DENIED`], `GitFailed`, nothing of Git's.
pub(crate) fn push_denied_failure(log_entry: Option<u64>) -> CoreError {
    CoreError {
        kind: ErrorKind::GitFailed,
        message: PUSH_DENIED.to_string(),
        detail: None,
        log_entry,
        access: None,
    }
}

/// Whether a run's standard error holds GitHub's line for an account that may not write to
/// the repository (`remote: Permission to OWNER/REPO.git denied to LOGIN.`): one line with
/// `Permission to ` and, after it, ` denied to `. Only matched, never shown.
fn permission_denied(stderr: &str) -> bool {
    stderr.lines().any(|line| {
        line.find("Permission to ")
            .is_some_and(|at| line[at..].contains(" denied to "))
    })
}

/// What Git prints when the server refused the credential it was given: a sign-in run
/// answered with the token that then fails with either ends as `SignInFailed` (a revoked
/// token, an organisation that restricts apps). The sign-in itself is kept.
const SIGN_IN_REJECTED: [&str; 2] = ["Authentication failed", "returned error: 403"];

/// Whether Git itself says the server refused the credential: Git's own exit 128 with one
/// of [`SIGN_IN_REJECTED`] in a line of Git's own that starts `fatal:`. A push that exits 1,
/// or the words in a hook's or the server's (`remote:`) line, is not that.
fn sign_in_rejected(exit_code: Option<i32>, stderr: &str) -> bool {
    exit_code == Some(128)
        && stderr.lines().any(|line| {
            line.starts_with("fatal:") && SIGN_IN_REJECTED.iter().any(|words| line.contains(words))
        })
}

/// How long output is still read after `git` exits, for a background process
/// that inherited its pipes and keeps them open.
const DRAIN_AFTER_EXIT: Duration = Duration::from_secs(1);

/// The length at which a line of standard error is dropped for the line callback: a line
/// of this many bytes or more is not delivered at all, since a piece of it could end inside
/// a secret that redaction would then miss.
const MAX_LINE_BYTES: usize = 64 * 1024;

/// How much of standard error is kept for [`GitOutput::stderr`] and the log: the first
/// [`STDERR_HEAD_BYTES`] and the last [`STDERR_TAIL_BYTES`], where Git puts its verdict.
const STDERR_HEAD_BYTES: usize = 256 * 1024;
/// How much of the end of standard error is kept; see `STDERR_HEAD_BYTES`.
const STDERR_TAIL_BYTES: usize = 768 * 1024;

/// Called with each line of a command's standard error.
pub type LineCallback = Box<dyn Fn(&str) + Send>;

/// One `git` invocation.
pub struct GitCmd {
    /// Arguments after `git`.
    pub args: Vec<String>,
    /// Written to standard input, which is then closed. `None`: no input.
    pub stdin: Option<Vec<u8>>,
    /// Exit codes that count as success. `[0]` by default.
    pub ok_codes: Vec<i32>,
    /// Called with each line of standard error as it arrives; `\r` also ends a line,
    /// so progress updates arrive one by one. Each line is redacted before the callback
    /// sees it. A line of 64 KiB or more (`MAX_LINE_BYTES`) is not delivered at all.
    pub on_stderr_line: Option<LineCallback>,
    /// Set last, over the required variables.
    pub extra_env: Vec<(String, String)>,
    /// Turns Git's automatic gc and maintenance off for this command, through the
    /// environment (`GIT_CONFIG_COUNT`), so the command as logged does not change. Set by
    /// the write queue while a step that can be undone depends on unreachable objects.
    pub hold_gc: bool,
    /// Settings for this command only, given to Git through the environment
    /// (`GIT_CONFIG_COUNT`, after the source's own and `hold_gc`'s) so the command as logged
    /// does not change. They override every configuration file. The runner adds
    /// `submodule.recurse=false` after them for every command but a few
    /// ([`KEEPS_SUBMODULE_RECURSE`]).
    pub config: Vec<(String, String)>,
    /// Git's output passes the subject filter (`without_subjects`: only whole lines of its
    /// message-free forms pass, every other line becomes fixed words) before it is logged
    /// or shown: for commands whose new messages must reach no log line or error. Both
    /// streams are logged filtered; of what the command returns, standard error (in
    /// [`GitOutput::stderr`] and in the error's message and detail) is filtered and
    /// standard output ([`GitOutput::stdout`]) is returned as Git printed it.
    pub hide_subjects: bool,
    /// Who answers a credential prompt the command raises: the person, by default.
    pub prompts: Prompts,
    /// The runner records nothing in the operation log (not even a cancellation or a
    /// failure to start); the caller records the command itself, if at all (see
    /// [`GitRunner::log_automatic`]). [`GitOutput::log_entry`] is then 0, and an error
    /// carries no `log_entry`.
    pub unlogged: bool,
    /// The addresses this command will contact (a clone's address, the remote's fetch and
    /// push addresses), for choosing whether it gets the app's own SSH key (see
    /// [`GitRunner::use_ssh_key`]). Empty for a command that contacts none.
    pub remote_addresses: Vec<String>,
    /// What the log records as the command's output, in place of what it printed: for a
    /// command whose output is not Git's own (a merge tool's) and must not be logged raw.
    /// [`GitOutput`] still holds what it printed.
    pub log_output_as: Option<String>,
    /// What the log records as the command, in place of its arguments: for a command one
    /// of whose arguments could hold a secret the scrub does not know (`<name>` in its
    /// place). The step's main command is matched against it. `None` by default.
    pub log_command_as: Option<String>,
    /// Inherited variables the command's environment does not get (see
    /// [`NetPlan`](crate::write::net::NetPlan)): removed from the source environment only,
    /// so a variable the runner or the command sets itself (`GIT_ASKPASS`,
    /// `GIT_TERMINAL_PROMPT`, the SSH command, [`GitCmd::extra_env`]) is always kept.
    /// Each entry is an exact name, or a prefix when it ends in `*` (`GIT_TRACE*`).
    /// Empty by default.
    pub env_remove: Vec<String>,
    /// The run is marked "sign-in" (set only by
    /// [`NetPlan::apply`](crate::write::net::NetPlan::apply)): its prompt token is a
    /// sign-in token ([`PromptHub::issue_sign_in_token`]), whatever [`GitCmd::prompts`]
    /// says, so its questions are answered by the hub alone and never shown. False by
    /// default.
    pub sign_in: bool,
    /// A notice about the GitHub sign-in to raise before the run starts, when it is a
    /// foreground run (its prompts go to the person: [`Prompts::Ask`]); set only by
    /// [`NetPlan::apply`](crate::write::net::NetPlan::apply). `None` by default.
    pub sign_in_notice: Option<SignInNotice>,
    /// The run is refused before Git starts, with this sentence as its error (`Io`): set
    /// only by [`NetPlan::apply`](crate::write::net::NetPlan::apply), when a run the
    /// sign-in would answer cannot be made safe on this system. Nothing is logged, no
    /// notice is raised and no prompt token is issued. `None` by default.
    pub refusal: Option<String>,
    /// The most bytes of standard output the run collects. Past it the command and
    /// everything it started are ended, as a cancel ends them, and the run answers with
    /// [`GitOutput::stdout_cut`] set and no output. `None` (the default): no limit.
    pub max_stdout: Option<usize>,
}

/// Who answers the credential prompts of one command.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Prompts {
    /// The prompt hub, which asks the person.
    #[default]
    Ask,
    /// Nobody: every prompt is refused at once. Git and SSH get the program that
    /// answers nothing as their askpass, the hub is never told, Git Credential Manager is
    /// told `GCM_INTERACTIVE=never`, and a command that contacts a remote runs SSH in batch
    /// mode (`-o BatchMode=yes`) unless the person has an SSH command of their own,
    /// which is kept as it is (see [`GitRunner::ssh_command`]); its prompts still go to
    /// the program that answers nothing.
    Refuse,
}

impl GitCmd {
    /// `git args…`, expecting exit code 0, with no input.
    pub fn new<I, S>(args: I) -> GitCmd
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        GitCmd {
            args: args.into_iter().map(Into::into).collect(),
            stdin: None,
            ok_codes: vec![0],
            on_stderr_line: None,
            extra_env: Vec::new(),
            hold_gc: false,
            config: Vec::new(),
            hide_subjects: false,
            prompts: Prompts::Ask,
            unlogged: false,
            remote_addresses: Vec::new(),
            log_output_as: None,
            log_command_as: None,
            env_remove: Vec::new(),
            sign_in: false,
            sign_in_notice: None,
            refusal: None,
            max_stdout: None,
        }
    }
}

/// What a finished command printed and how it exited.
///
/// `stdout` and `stderr` are Git's raw output, **not redacted**, for callers that
/// parse them. Never show, log or emit them without passing them through
/// [`RepoWriter::redact`](crate::write::RepoWriter::redact) (or [`OpLog::redact`]).
#[derive(Debug, Clone)]
pub struct GitOutput {
    /// The exit code; -1 when Git ended without one (killed by a signal).
    pub code: i32,
    /// Everything Git printed there: never cut, callers parse it.
    pub stdout: Vec<u8>,
    /// At most the first 256 KiB and the last 768 KiB, with a note where the middle
    /// was cut.
    pub stderr: String,
    /// True when a credential prompt of this command was cancelled or timed out. Only
    /// of use to a caller that accepts a failing exit code (see [`GitRunner::failure`]).
    /// Never set for a sign-in run, whose refused questions are not the person's.
    pub prompt_refused: bool,
    /// True when this sign-in run failed as [`GitRunner::run`] would report as
    /// `SignInFailed` (see [`sign_in_failure`]); for a caller that accepts a failing exit
    /// code, whose [`WriteTurn::failure`](crate::write::WriteTurn::failure) then gives
    /// that error. False for a run that succeeded or is not a sign-in run.
    pub sign_in_failed: bool,
    /// True when this answered sign-in push failed because GitHub said the account may
    /// not write to the repository; [`WriteTurn::failure`](crate::write::WriteTurn::failure)
    /// then gives [`push_denied_failure`]'s error. False otherwise.
    pub push_denied: bool,
    /// The operation log entry this command made.
    pub log_entry: u64,
    /// Standard output passed [`GitCmd::max_stdout`]: the command was ended, `stdout` is
    /// empty and `code` is -1, whatever [`GitCmd::ok_codes`] holds. Never set without a limit.
    pub stdout_cut: bool,
}

/// Asks a running command to stop. Cheap to clone; clones share the request.
#[derive(Clone, Default)]
pub struct CancelToken(Arc<CancelState>);

/// What the clones of one `CancelToken` share.
#[derive(Default)]
struct CancelState {
    /// Set once by `CancelToken::cancel` and never cleared: a token fires only once.
    cancelled: AtomicBool,
    /// Wakes every `CancelToken::cancelled` waiting when the token fires.
    notify: Notify,
}

impl CancelToken {
    /// A token that has not fired; it fires only when `CancelToken::cancel` is called.
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation. A command already running is killed with every
    /// process it started; one not yet started never starts.
    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::SeqCst);
        self.0.notify.notify_waiters();
    }

    /// Whether `CancelToken::cancel` has been called on this token or a clone of it.
    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::SeqCst)
    }

    /// Completes once [`CancelToken::cancel`] has been called.
    pub async fn cancelled(&self) {
        loop {
            // Registered before the check, so a cancel in between is not missed.
            let notified = self.0.notify.notified();
            if self.is_cancelled() {
                return;
            }
            notified.await;
        }
    }
}

/// Runs `git` children. Shared by every repository's write queue.
pub struct GitRunner {
    /// The Git program every child runs, and its version, as found at launch.
    git: GitLocation,
    /// The environment every child starts from (see `child_env` for what is removed and
    /// set on top of it).
    env: EnvSource,
    /// The operation log: every command not marked `unlogged` is recorded here. Its
    /// redactions are applied to the log, to the lines the runner hands the line callback
    /// and to the errors it builds from Git's output (`GitRunner::failure`; not
    /// `spawn_error`'s folder path and OS error); `GitOutput` is returned raw, for the
    /// caller to redact.
    oplog: Arc<OpLog>,
    /// The program Git and SSH ask for a credential: the prompt helper, or the program
    /// that answers nothing when the helper is missing.
    askpass: PathBuf,
    /// The hub the prompt helper asks, which issues each run's token; `None`: no prompt
    /// can be answered.
    prompts: Option<Arc<PromptHub>>,
    /// Set once the log has said the login shell's environment is not in use, so it says
    /// so only once per runner.
    fallback_logged: AtomicBool,
    /// The app's own SSH key (the private key's path), once set; see
    /// [`GitRunner::use_ssh_key`].
    ssh_key: OnceLock<PathBuf>,
    /// Git's exec path (`git --exec-path`), read once per runner: see
    /// [`GitRunner::exec_path_cache`].
    exec_path: OnceLock<String>,
    /// See [`GitRunner::force_sign_in_for_tests`].
    #[cfg(feature = "test-support")]
    sign_in_forced: AtomicBool,
}

impl GitRunner {
    /// `askpass`: the prompt helper; `None` until it exists, when prompts are
    /// answered by a program that answers nothing. `prompts`: the hub the helper
    /// asks; each command gets a token of its own, and secret answers are
    /// registered with `oplog`'s redactions.
    pub fn new(
        git: GitLocation,
        env: EnvSource,
        oplog: Arc<OpLog>,
        askpass: Option<PathBuf>,
        prompts: Option<Arc<PromptHub>>,
    ) -> GitRunner {
        if let Some(hub) = &prompts {
            hub.attach_log(oplog.clone());
        }
        GitRunner {
            git,
            env,
            oplog,
            askpass: askpass.unwrap_or_else(platform::no_answer_program),
            prompts,
            fallback_logged: AtomicBool::new(false),
            ssh_key: OnceLock::new(),
            exec_path: OnceLock::new(),
            #[cfg(feature = "test-support")]
            sign_in_forced: AtomicBool::new(false),
        }
    }

    /// Where Git's exec path (`git --exec-path`, which depends on the Git program only:
    /// `GIT_EXEC_PATH` is never passed on) is kept once read, so a session reads it once.
    pub(crate) fn exec_path_cache(&self) -> &OnceLock<String> {
        &self.exec_path
    }

    /// The value of `key` in the environment `git` children start from (before the
    /// variables each command sets).
    pub(crate) async fn source_var(&self, key: &str) -> Option<String> {
        self.env.get().await.get(key).cloned()
    }

    /// Lets commands that talk to a `github.com` SSH address use the private key at
    /// `private_key` while it exists (see [`ssh_command`](Self::ssh_command)). Later calls change nothing.
    pub fn use_ssh_key(&self, private_key: PathBuf) {
        let _ = self.ssh_key.set(private_key);
    }

    /// Runs `git cmd.args` in `cwd` and logs it. A credential prompt it raises carries
    /// `context`, which says which run is asking.
    ///
    /// `GitFailed` (stderr in `detail`) when the exit code is not in `ok_codes`;
    /// `PromptRefused` instead when a credential prompt of this command was
    /// cancelled or timed out; `SignInFailed` instead, with no text of Git's, when the
    /// command is a sign-in run and one of its questions was refused, or it was answered
    /// and Git's own `fatal:` line on exit 128 says the server refused the credential
    /// (`Authentication failed`, `returned error: 403`) (see [`SIGN_IN_FAILED`]); `GitFailed` with [`PUSH_DENIED`] instead, with no
    /// text of Git's, when such a run is a push GitHub refused for want of permission (its
    /// permission line, see [`permission_denied`]); `Cancelled` when `cancel` fires first;
    /// `Io` when `git` cannot start.
    ///
    /// The run's own future is boxed: it holds the child's pipes and an 8 KiB read buffer
    /// across its awaits (about 11 KB in all), and every write and read that runs Git would
    /// otherwise carry it inline, nested once per caller, into futures of tens of
    /// kilobytes that are built on the stack. One allocation per Git process.
    pub async fn run(
        &self,
        cwd: &Path,
        cmd: GitCmd,
        context: PromptContext,
        cancel: &CancelToken,
    ) -> Result<GitOutput> {
        Box::pin(self.run_unboxed(cwd, cmd, context, cancel)).await
    }

    /// [`GitRunner::run`], unboxed.
    async fn run_unboxed(
        &self,
        cwd: &Path,
        cmd: GitCmd,
        context: PromptContext,
        cancel: &CancelToken,
    ) -> Result<GitOutput> {
        if sets_submodule_recurse(&cmd.args) {
            return Err(CoreError::new(ErrorKind::Internal, SETS_SUBMODULE_RECURSE));
        }
        let env = tokio::select! {
            env = self.env.get() => env,
            _ = cancel.cancelled() => return Err(cancelled()),
        };
        self.log_env_fallback();
        if cancel.is_cancelled() {
            return Err(cancelled());
        }

        let GitCmd {
            args,
            stdin,
            ok_codes,
            on_stderr_line,
            mut extra_env,
            hold_gc,
            config,
            hide_subjects,
            prompts,
            unlogged,
            remote_addresses,
            log_output_as,
            log_command_as,
            env_remove,
            sign_in,
            sign_in_notice,
            refusal,
            max_stdout,
        } = cmd;
        let display = log_command_as.unwrap_or_else(|| display_command(&args));
        let started_ms = epoch_ms();
        let clock = Instant::now();
        let repo = match &context.asker {
            PromptAsker::Repository { id, .. } => Some(*id),
            PromptAsker::Clone { .. } => None,
        };
        let log = |exit_code: Option<i32>, output: &str| -> Option<u64> {
            if unlogged {
                return None;
            }
            let duration = u32::try_from(clock.elapsed().as_millis()).unwrap_or(u32::MAX);
            let tag = scope::tag_command(repo, &display);
            let seq = self
                .oplog
                .record(&display, started_ms, duration, exit_code, output, tag);
            if tag.main {
                scope::note_main(seq, self.oplog.redact(&display), exit_code);
            }
            Some(seq)
        };
        // Refused before Git starts: logged as a run that could not start is, with the
        // sentence (which names no secret) as its output.
        if let Some(sentence) = refusal {
            let mut err = CoreError::new(ErrorKind::Io, sentence);
            err.log_entry = log(None, err.message.as_str());
            return Err(err);
        }

        // Before a foreground run starts: once per repository (once for clones) per app run.
        if let (Some(notice), Prompts::Ask, Some(hub)) = (sign_in_notice, prompts, &self.prompts) {
            let place = repo.map(|_| cwd.to_path_buf());
            hub.notice(notice, place, &context);
        }
        let pushing = context.operation == PromptOperation::Push;
        // A run that would ask, when the hub can take no connection again (Windows only).
        if matches!((sign_in, prompts), (true, _) | (false, Prompts::Ask))
            && self.prompts.as_ref().is_some_and(|hub| hub.stopped())
        {
            return Err(CoreError {
                kind: ErrorKind::Io,
                message: "GitPerseus can no longer ask for passwords. Restart GitPerseus.".into(),
                detail: None,
                log_entry: None,
                access: None,
            });
        }
        // Valid while this command runs; dropped on every return below, which
        // withdraws any prompt it still has pending. None when nobody may be asked.
        // A sign-in run's token asks nobody: the hub answers its one question itself.
        let token = match (sign_in, prompts) {
            (true, _) => self
                .prompts
                .as_ref()
                .map(|hub| hub.issue_sign_in_token(context)),
            (false, Prompts::Ask) => self.prompts.as_ref().map(|hub| hub.issue_token(context)),
            (false, Prompts::Refuse) => None,
        };
        if prompts == Prompts::Refuse {
            // Git Credential Manager ignores askpass: told so, it opens no window.
            extra_env.push(("GCM_INTERACTIVE".to_string(), "never".to_string()));
        }
        let no_answer;
        let askpass = if prompts == Prompts::Ask || sign_in {
            &self.askpass
        } else {
            no_answer = platform::no_answer_program();
            &no_answer
        };
        let prompt_env = match (&self.prompts, &token) {
            (Some(hub), Some(token)) => vec![
                (
                    ASKPASS_SOCK.to_string(),
                    hub.socket_path().to_string_lossy().into_owned(),
                ),
                (ASKPASS_TOKEN.to_string(), token.value().to_string()),
            ],
            _ => Vec::new(),
        };
        // Ahead of the command's own variables, which win.
        let batch = prompts == Prompts::Refuse;
        if let Some(ssh) = self
            .ssh_command(cwd, &env, &args, &remote_addresses, batch)
            .await
        {
            extra_env.insert(0, ssh);
        }
        // What the child inherits: the source, less what the command removes.
        let mut command = tokio::process::Command::new(&self.git.path);
        command
            .args(&args)
            .current_dir(cwd)
            .env_clear()
            .envs(child_env(
                &env,
                &env_remove,
                askpass,
                prompt_env,
                extra_env,
                hold_gc,
                command_config(&args, config),
            ))
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        platform::lead_own_group(&mut command);
        let child = match command.spawn() {
            Ok(child) => child,
            Err(e) => {
                let mut err = spawn_error(cwd, &self.git.path, e);
                err.log_entry = log(None, err.message.as_str());
                return Err(err);
            }
        };
        let mut child = ChildGuard::new(child);
        let io = child.take_io(stdin);
        // Lines may become events the interface shows: redact each one first.
        let on_stderr_line = on_stderr_line.map(|f| {
            let oplog = self.oplog.clone();
            Box::new(move |line: &str| f(&oplog.redact(line))) as LineCallback
        });

        let finished = tokio::select! {
            done = child.run_io(io, on_stderr_line, max_stdout) => Some(done),
            _ = cancel.cancelled() => None,
        };
        if let Some(Ran::Cut) = finished {
            child.end_and_reap().await;
            let entry = log(None, "[ended: it printed more than GitPerseus reads]");
            return Ok(GitOutput {
                code: -1,
                stdout: Vec::new(),
                stderr: String::new(),
                prompt_refused: false,
                sign_in_failed: false,
                push_denied: false,
                log_entry: entry.unwrap_or(0),
                stdout_cut: true,
            });
        }
        let Some(Ran::Exited(exit_code, stdout, stderr)) = finished else {
            child.end_and_reap().await;
            let entry = log(
                None,
                "[cancelled: the command and everything it started were ended]",
            );
            return Err(CoreError {
                log_entry: entry,
                ..cancelled()
            });
        };
        child.disarm();

        // Git prints a commit's summary on stdout, and on stderr when a step fails.
        let stderr = if hide_subjects {
            without_subjects(&stderr)
        } else {
            stderr
        };
        let entry = match &log_output_as {
            Some(words) => log(exit_code, words),
            // The output's text is built only when it is logged.
            None if !unlogged => {
                let stdout_text = String::from_utf8_lossy(&stdout);
                let output = if hide_subjects {
                    format!("{}{stderr}", without_subjects(&stdout_text))
                } else {
                    format!("{stdout_text}{stderr}")
                };
                log(exit_code, &output)
            }
            None => None,
        };
        // GitHub refused the token the run was answered with, or the run's first question
        // was refused or not the expected one (a later question refused after an answer is
        // a child's, and the run fails for Git's own reason). Only for a failing run.
        // An answered push GitHub refused because the account may not write there is told
        // apart: the advice is a fork, not connecting again (see [`PUSH_DENIED`]).
        let answered = token.as_ref().is_some_and(|t| t.sign_in_answered());
        let failing = exit_code != Some(0);
        let push_denied = failing && answered && pushing && permission_denied(&stderr);
        let rejected = answered && !push_denied && sign_in_rejected(exit_code, &stderr);
        let first_refused = !answered && token.as_ref().is_some_and(|t| t.sign_in_refused());
        let sign_in_failed = failing && (rejected || first_refused);
        if let Some(code) = exit_code.filter(|c| ok_codes.contains(c)) {
            return Ok(GitOutput {
                code,
                stdout,
                stderr,
                prompt_refused: token.as_ref().is_some_and(|t| t.refused()),
                sign_in_failed,
                push_denied,
                log_entry: entry.unwrap_or(0),
                stdout_cut: false,
            });
        }
        if sign_in_failed {
            return Err(sign_in_failure(entry));
        }
        if push_denied {
            return Err(push_denied_failure(entry));
        }
        let refused = token.as_ref().is_some_and(|t| t.refused());
        Err(self.failure(&args, exit_code, &stderr, refused, entry))
    }

    /// The configuration Git reads in `cwd` for a run whose environment loses
    /// `env_remove` (see [`GitCmd::env_remove`]): `git args` started there with that
    /// environment, as a run would be, its exit code and standard output. Not logged, no
    /// prompt possible, no input. `None` when it cannot start or is ended by a signal.
    pub(crate) async fn probe(
        &self,
        cwd: &Path,
        args: &[&str],
        env_remove: &[String],
    ) -> Option<(i32, Vec<u8>)> {
        let env = self.env.get().await;
        let no_answer = platform::no_answer_program();
        let mut cmd = tokio::process::Command::new(&self.git.path);
        platform::no_console_tokio(&mut cmd);
        let out = cmd
            .args(args)
            .current_dir(cwd)
            .env_clear()
            .envs(child_env(
                &env,
                env_remove,
                &no_answer,
                Vec::new(),
                Vec::new(),
                false,
                Vec::new(),
            ))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .output()
            .await
            .ok()?;
        Some((out.status.code()?, out.stdout))
    }

    /// The prompt hub this runner's commands ask, if any.
    pub(crate) fn prompt_hub(&self) -> Option<&Arc<PromptHub>> {
        self.prompts.as_ref()
    }

    /// The version of the Git this runner starts, as `git version` gave it when the app
    /// found Git.
    pub(crate) fn git_version(&self) -> (u32, u32, u32) {
        self.git.version
    }

    /// Test seam: from now on every address passes the sign-in's address check (condition
    /// 2), so a test can decide an eligible plan for a local folder. Not in a build of the
    /// app (only with the `test-support` feature).
    #[cfg(feature = "test-support")]
    #[doc(hidden)]
    pub fn force_sign_in_for_tests(&self) {
        self.sign_in_forced.store(true, Ordering::SeqCst);
    }

    /// Whether [`GitRunner::force_sign_in_for_tests`] was called; always false in a build
    /// of the app.
    pub(crate) fn sign_in_forced(&self) -> bool {
        #[cfg(feature = "test-support")]
        return self.sign_in_forced.load(Ordering::SeqCst);
        #[cfg(not(feature = "test-support"))]
        false
    }

    /// The error a command `git args` that ended with `exit_code` and printed `stderr`
    /// fails with: `PromptRefused` when `prompt_refused`, else `GitFailed`, with Git's
    /// output redacted. What [`GitRunner::run`] returns for an exit code not in
    /// `ok_codes`; for a caller that accepted the code to read the output first.
    /// `log_entry` is the command's operation log entry.
    pub fn failure(
        &self,
        args: &[String],
        exit_code: Option<i32>,
        stderr: &str,
        prompt_refused: bool,
        log_entry: Option<u64>,
    ) -> CoreError {
        // Both are shown to the person: redact Git's output and the arguments.
        let shown = self.oplog.redact(stderr);
        if prompt_refused {
            return CoreError {
                kind: ErrorKind::PromptRefused,
                message: format!(
                    "git {} stopped: the credential prompt was cancelled or not answered in time.",
                    subcommand(args)
                ),
                detail: Some(shown),
                log_entry,
                access: None,
            };
        }
        CoreError {
            kind: ErrorKind::GitFailed,
            message: self.oplog.redact(&failure_message(args, exit_code, &shown)),
            detail: Some(shown),
            log_entry,
            access: None,
        }
    }

    /// The one `GIT_SSH_COMMAND` the app sets, for a command that contacts `addresses`
    /// from `cwd` with the environment `env`: `ssh`, then `-o BatchMode=yes` when `batch`
    /// (its prompts are refused, see [`Prompts::Refuse`]), then the app's own key when the
    /// key's path is a regular file (`symlink_metadata`: a symbolic link is not one) that
    /// `identity_option` can quote, and at least one address is a `github.com` SSH address
    /// by [`GithubRemote::parse`]. The option then holds for every host the command
    /// contacts, not only that address's. `None` when neither applies, or when the person
    /// has chosen an SSH command of their own (`GIT_SSH_COMMAND` or `GIT_SSH` in the environment,
    /// `core.sshCommand` in the configuration Git reads there or in `args`): the
    /// environment is then exactly what it was without the app. `None` at once, with no
    /// process started, for a command that contacts no remote (`addresses` empty).
    ///
    /// `core.sshCommand` is asked of Git itself (one `git config` process) and not read
    /// in-process: the child runs with the login shell's environment, whose `HOME`,
    /// `XDG_CONFIG_HOME`, `GIT_CONFIG_GLOBAL` or `GIT_CONFIG_NOSYSTEM` can name other
    /// configuration files than the app's own environment does.
    ///
    /// [`GithubRemote::parse`]: crate::write::github_remote::GithubRemote::parse
    async fn ssh_command(
        &self,
        cwd: &Path,
        env: &HashMap<String, String>,
        args: &[String],
        addresses: &[String],
        batch: bool,
    ) -> Option<(String, String)> {
        // A command that contacts no remote starts no SSH: nothing to add, no probe.
        if addresses.is_empty() || own_ssh_command(env, args) {
            return None;
        }
        let identity = self
            .ssh_key
            .get()
            .filter(|key| std::fs::symlink_metadata(key).is_ok_and(|m| m.is_file()))
            .and_then(|key| identity_option(key))
            .filter(|_| addresses.iter().any(|a| is_github_ssh(a)));
        if !batch && identity.is_none() {
            return None;
        }
        // Git's own answer, from the configuration it would read for this command.
        let mut cmd = tokio::process::Command::new(&self.git.path);
        platform::no_console_tokio(&mut cmd);
        let probe = cmd
            .args(["config", "--get", "core.sshCommand"])
            .current_dir(cwd)
            .env_clear()
            .envs(child_env(
                env,
                &[],
                &self.askpass,
                Vec::new(),
                Vec::new(),
                false,
                Vec::new(),
            ))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .status()
            .await;
        // 1: not set. Set, or any doubt: the person's setup stays as it is.
        if probe.ok()?.code() != Some(1) {
            return None;
        }
        Some((
            "GIT_SSH_COMMAND".to_string(),
            ssh_command_value(batch, identity.as_deref()),
        ))
    }

    /// Waits for the login shell's environment, then says why it is not in use, if it
    /// is not: the reason names the shell, never a variable's value.
    pub async fn env_fallback(&self) -> Option<String> {
        self.env.get().await;
        self.env.fallback_reason()
    }

    /// `text` with registered secrets and URL credentials removed.
    pub fn redact(&self, text: &str) -> String {
        self.oplog.redact(text)
    }

    /// How a status read runs `git status` when it may not read in-process: this
    /// runner's Git and environment.
    pub fn git_status(&self) -> crate::read::status::GitStatus {
        crate::read::status::GitStatus {
            git: self.git.clone(),
            env: self.env.clone(),
        }
    }

    /// Records `words`, a line about work GitPerseus did in-process, in the log as an entry of
    /// repository `repo` and of the current step (see [`scope`]); `action` when the line
    /// is one of an undo's actions, which may be the step's main entry. Returns its `seq`.
    pub(crate) fn log_line(
        &self,
        repo: Option<u32>,
        words: &str,
        exit_code: Option<i32>,
        output: &str,
        action: bool,
    ) -> u64 {
        let tag = scope::tag_line(repo, action);
        let seq = self
            .oplog
            .record(words, epoch_ms(), 0, exit_code, output, tag);
        if tag.main {
            scope::note_main(seq, self.oplog.redact(words), exit_code);
        }
        seq
    }

    /// Records `git args`, a background fetch of repository `repo` run
    /// [`unlogged`](GitCmd::unlogged), in the log as an automatic entry of no step,
    /// redacted as any command is; `replaces`: the `seq` of the entry it replaces. Returns
    /// its `seq`.
    // The fields of an entry, plus the entry it replaces.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn log_automatic(
        &self,
        repo: u32,
        args: &[String],
        started_ms: i64,
        duration_ms: u32,
        exit_code: Option<i32>,
        output: &str,
        replaces: Option<u64>,
    ) -> u64 {
        self.oplog.record_automatic(
            &display_command(args),
            started_ms,
            duration_ms,
            exit_code,
            output,
            repo,
            replaces,
        )
    }

    /// Says once in the log that the login shell's environment is not in use.
    fn log_env_fallback(&self) {
        let Some(reason) = self.env.fallback_reason() else {
            return;
        };
        if self.fallback_logged.swap(true, Ordering::SeqCst) {
            return;
        }
        self.oplog.record(
            "(read login shell environment)",
            epoch_ms(),
            0,
            None,
            &format!(
                "Could not read the login shell environment: {reason}\n\
                 Git commands run with the inherited environment instead, so hooks \
                 and tools installed for the shell may not be found."
            ),
            EntryTag::default(),
        );
    }
}

/// Whether `name` is one of `remove`: equal to an entry, or starting with an entry's text
/// before its final `*`.
fn is_removed(name: &str, remove: &[impl AsRef<str>]) -> bool {
    // Both sides as the system compares names (Windows: without case).
    let name = platform::env_name_key(name);
    remove.iter().any(|r| {
        let r = platform::env_name_key(r.as_ref());
        match r.strip_suffix('*') {
            Some(prefix) => name.starts_with(prefix),
            None => name == r,
        }
    })
}

/// [`GitRunner::probe`] for a caller off the async runtime that holds the Git and the
/// source environment rather than a runner (an undo's check, which runs on the blocking
/// pool): `git args` in `cwd` with the environment a run gets ([`child_env`], nothing
/// removed, the program that answers nothing as its askpass), no console, no input, not
/// logged. Its exit code and standard output; `None` when it cannot start or is ended by
/// a signal.
pub(crate) fn probe_blocking(
    git: &GitLocation,
    env: &HashMap<String, String>,
    cwd: &Path,
    args: &[&str],
) -> Option<(i32, Vec<u8>)> {
    let no_answer = platform::no_answer_program();
    let mut cmd = std::process::Command::new(&git.path);
    platform::no_console(&mut cmd);
    let out = cmd
        .args(args)
        .current_dir(cwd)
        .env_clear()
        .envs(child_env(
            env,
            &[],
            &no_answer,
            Vec::new(),
            Vec::new(),
            false,
            Vec::new(),
        ))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    Some((out.status.code()?, out.stdout))
}

/// The child's environment: the source less each variable `remove` names (an exact name,
/// or a prefix ending in `*`: [`is_removed`]), redirecting variables, Git's tracing
/// ([`TRACE_VARS`]) and any inherited prompt variables, then the required variables (trace2
/// off among them, [`TRACE2_OFF`]), then (with `hold_gc`)
/// `gc.auto=0` and `maintenance.auto=false` appended to the source's
/// `GIT_CONFIG_COUNT` settings, then `config` after them, then `prompt` (the socket and
/// token), then `extra`.
fn child_env(
    base: &HashMap<String, String>,
    remove: &[String],
    askpass: &Path,
    prompt: Vec<(String, String)>,
    extra: Vec<(String, String)>,
    hold_gc: bool,
    config: Vec<(String, String)>,
) -> Vec<(String, String)> {
    let mut env: Vec<(String, String)> = base
        .iter()
        .filter(|(k, _)| {
            // As the system compares names: on Windows `git_dir` is `GIT_DIR`.
            let k = platform::env_name_key(k);
            let k = k.as_ref();
            !REDIRECT_VARS.contains(&k)
                && !GIT_CHILD_VARS.contains(&k)
                && k != "LC_ALL"
                && k != ASKPASS_SOCK
                && k != ASKPASS_TOKEN
                && !is_removed(k, &TRACE_VARS)
                && !is_removed(k, remove)
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    // What the child inherits of `name`: nothing when the command removes it. Found as the
    // system compares names (Unix: exactly `name`; Windows: in any case).
    let inherited = |name: &str| {
        base.iter()
            .find(|(k, _)| platform::env_name_key(k) == name)
            .map(|(_, v)| v)
            .filter(|_| !is_removed(name, remove))
    };
    // LC_ALL would override LC_MESSAGES; keep its choice for everything else.
    if let Some(all) = inherited("LC_ALL") {
        env.push(("LANG".into(), all.clone()));
    }
    let askpass = askpass.to_string_lossy().into_owned();
    for (k, v) in [
        ("GIT_TERMINAL_PROMPT", "0"),
        ("GIT_ASKPASS", askpass.as_str()),
        ("SSH_ASKPASS", askpass.as_str()),
        ("SSH_ASKPASS_REQUIRE", "force"),
        ("GIT_EDITOR", "true"),
        ("GIT_SEQUENCE_EDITOR", "true"),
        ("GIT_MERGE_AUTOEDIT", "no"),
        ("LC_MESSAGES", "C"),
    ] {
        env.push((k.into(), v.into()));
    }
    for k in TRACE2_OFF {
        env.push((k.into(), "0".into()));
    }
    let mut settings: Vec<(String, String)> = Vec::new();
    if hold_gc {
        settings.push(("gc.auto".into(), "0".into()));
        settings.push(("maintenance.auto".into(), "false".into()));
    }
    settings.extend(config);
    if !settings.is_empty() {
        // Settings the source already passes this way keep their numbers.
        let n: u32 = inherited("GIT_CONFIG_COUNT")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        env.retain(|(k, _)| platform::env_name_key(k) != "GIT_CONFIG_COUNT");
        for (i, (key, value)) in settings.iter().enumerate() {
            let at = n + i as u32;
            env.push((format!("GIT_CONFIG_KEY_{at}"), key.clone()));
            env.push((format!("GIT_CONFIG_VALUE_{at}"), value.clone()));
        }
        env.push((
            "GIT_CONFIG_COUNT".into(),
            (n + settings.len() as u32).to_string(),
        ));
    }
    env.extend(prompt);
    env.extend(extra);
    env
}

/// `text` with nothing of a commit's subject or message left in it. A line passes only
/// when the whole of it is one of the forms Git prints during a rebase whose variable
/// parts are a path, a number or an abbreviated object id ([`fixed_form`],
/// [`path_form`]); any other line becomes fixed words ([`said_safely`]). Git prints a
/// subject only inside a line of its own, never alone at a line start: its subject has no
/// `\n`.
///
/// Lines end at `\n`; a `\r` inside one ends a piece of it. A piece after a `\r` passes
/// whole only in a form with no free text at all (a path-bearing form there is said in
/// fixed words), and after a piece that does not pass whole the rest of the line goes: so
/// neither a subject holding a `\r` nor text after Git's `Rebasing (n/m)\r` can pass,
/// whatever it looks like. The first fragment after the note [`CappedBytes`] puts where it
/// cut standard error starts mid-line, so it is dropped.
fn without_subjects(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut after_cut = false;
    for line in text.split_inclusive('\n') {
        let (body, end) = match line.strip_suffix('\n') {
            Some(body) => (body, "\n"),
            None => (line, ""),
        };
        if std::mem::take(&mut after_cut) {
            continue;
        }
        if is_cut_note(body) {
            out.push_str(line);
            after_cut = true;
            continue;
        }
        for (at, piece) in body.split_inclusive('\r').enumerate() {
            let words = piece.strip_suffix('\r').unwrap_or(piece);
            // Git clears a progress line with `\x1b[K`, or with spaces on a dumb terminal.
            let words = words.strip_prefix("\x1b[K").unwrap_or(words);
            if words.bytes().all(|b| b == b' ')
                || fixed_form(words)
                || (at == 0 && path_form(words))
            {
                out.push_str(words);
                if piece.ends_with('\r') {
                    out.push('\r');
                }
                continue;
            }
            out.push_str(&said_safely(words));
            break;
        }
        out.push_str(end);
    }
    out
}

/// Whether `line` is the note [`CappedBytes`] puts where it cut standard error:
/// `[GitPerseus: <n> bytes of Git's output were cut here]`.
fn is_cut_note(line: &str) -> bool {
    line.strip_prefix("[GitPerseus: ")
        .and_then(|l| l.strip_suffix(" bytes of Git's output were cut here]"))
        .is_some_and(is_number)
}

/// What stands for a hidden line.
const HIDDEN_LINE: &str = "(a line of Git's output that may hold a message: not shown)";

/// What stands for a subject after the id of the commit it belongs to.
const NOT_SHOWN: &str = "(message not shown)";

/// What stands for Git's line saying the rebase finished, which names a ref.
const FINISHED: &str = "Git finished the rebase.";

/// The kinds Git (merge-ort) names in `CONFLICT (<kind>): Merge conflict in <path>`.
const MERGE_CONFLICT_KINDS: [&str; 3] = ["content", "add/add", "submodule"];

/// Every kind Git (merge-ort, git 2.54) names in a `CONFLICT (<kind>)` line.
const CONFLICT_KINDS: [&str; 23] = [
    "content",
    "contents",
    "add/add",
    "binary",
    "delete/modify",
    "directory rename split",
    "directory rename suggested",
    "distinct modes",
    "distinct types",
    "file in way of directory rename",
    "file location",
    "file/directory",
    "implicit dir rename",
    "modify/delete",
    "rename involved in collision",
    "rename/delete",
    "rename/rename",
    "submodule",
    "submodule history not available",
    "submodule lacks merge base",
    "submodule may have rewinds",
    "submodule not initialized",
    "submodule with possible resolution",
];

/// Git's fixed sentences of a rebase that hold nothing variable, each a whole line.
const FIXED_LINES: [&str; 26] = [
    // A step Git stops on, or the end of a refused checkout.
    "Aborting",
    // `git rebase --continue` refusing over unstaged changes, on standard output.
    "You must edit all merge conflicts and then",
    "mark them as resolved using git add",
    // `git rebase` refusing to start.
    "error: cannot rebase: You have unstaged changes.",
    "error: additionally, your index contains uncommitted changes.",
    "error: Please commit or stash them.",
    // A commit the sequencer could not make.
    "error: could not commit staged changes.",
    "error: gpg failed to sign the data",
    "error: gpg failed to sign the data:",
    "error: Committing is not possible because you have unmerged files.",
    "fatal: failed to write commit object",
    // The advice after a stop (`advice.mergeConflict`) and after a rescheduled step.
    "hint:",
    "hint: Resolve all conflicts manually, mark them as resolved with",
    "hint: \"git add/rm <conflicted_files>\", then run \"git rebase --continue\".",
    "hint: You can instead skip this commit: run \"git rebase --skip\".",
    "hint: To abort and get back to the state before \"git rebase\", run \"git rebase --abort\".",
    "hint: Disable this message with \"git config set advice.mergeConflict false\"",
    "hint: Could not execute the todo command",
    "hint: It has been rescheduled; To edit the command before continuing, please",
    "hint: edit the todo list first:",
    "hint:     git rebase --edit-todo",
    "hint:     git rebase --continue",
    // unpack-trees' lists of paths in the way, opened and closed.
    "error: The following untracked working tree files would be overwritten by merge:",
    "error: Your local changes to the following files would be overwritten by merge:",
    "error: The following untracked working tree files would be overwritten by checkout:",
    "error: Your local changes to the following files would be overwritten by checkout:",
];

/// Whether all of `line`, one piece of a line of Git's output during a rebase, is a form
/// whose variable parts are only numbers and abbreviated object ids: no free text.
fn fixed_form(line: &str) -> bool {
    if line.is_empty() || FIXED_LINES.contains(&line) {
        return true;
    }
    // sequencer `Rebasing (%d/%d)`.
    if let Some((n, m)) = line
        .strip_prefix("Rebasing (")
        .and_then(|l| l.strip_suffix(')'))
        .and_then(|l| l.split_once('/'))
    {
        return is_number(n) && is_number(m);
    }
    // unpack-trees `Please move or remove them before you %s.` and `Please commit your
    // changes or stash them before you %s.`, with Git's own actions.
    for form in [
        "Please move or remove them before you ",
        "Please commit your changes or stash them before you ",
    ] {
        if let Some(action) = line.strip_prefix(form) {
            return action == "merge." || action == "switch branches.";
        }
    }
    // The todo line Git repeats when it reschedules one: `hint:     pick <id>` (the app
    // writes no subject into its todo list).
    if let Some((command, id)) = line
        .strip_prefix("hint:")
        .map(str::trim_start)
        .and_then(|l| l.split_once(' '))
    {
        return ["pick", "fixup", "reword", "drop"].contains(&command) && is_object_id(id);
    }
    // A commit summary's ` Date: %s` (Git's default date format) and diffstat
    // ` %d file(s) changed, …`.
    if let Some(date) = line.strip_prefix(" Date: ") {
        return is_git_date(date);
    }
    is_diffstat(line)
}

/// Whether all of `line`, the first piece of a line of Git's output during a rebase, is a
/// form whose one variable part is a path. A path is the one free text allowed: it is not
/// a message.
fn path_form(line: &str) -> bool {
    // merge-ort `Auto-merging %s`, `Removing %s`.
    if let Some(path) = line
        .strip_prefix("Auto-merging ")
        .or_else(|| line.strip_prefix("Removing "))
    {
        return !path.is_empty();
    }
    // merge-ort `CONFLICT (%s): Merge conflict in %s`, with `content`, `add/add` or
    // `submodule`: the only CONFLICT sentence that names no commit.
    if let Some((kind, path)) = line
        .strip_prefix("CONFLICT (")
        .and_then(|l| l.split_once("): Merge conflict in "))
    {
        return MERGE_CONFLICT_KINDS.contains(&kind) && !path.is_empty();
    }
    // unpack-trees' and the status hints' lists: `\t%s`, one path a line.
    if let Some(path) = line.strip_prefix('\t') {
        return !path.is_empty();
    }
    // lockfile `fatal: Unable to create '%s': File exists.`
    if let Some(path) = line
        .strip_prefix("fatal: Unable to create '")
        .and_then(|l| l.strip_suffix("': File exists."))
    {
        return !path.is_empty();
    }
    // A commit summary's ` create mode %06o %s` and ` delete mode %06o %s`.
    if let Some((mode, path)) = line
        .strip_prefix(" create mode ")
        .or_else(|| line.strip_prefix(" delete mode "))
        .and_then(|l| l.split_once(' '))
    {
        return mode.len() == 6
            && mode.bytes().all(|b| (b'0'..=b'7').contains(&b))
            && !path.is_empty();
    }
    false
}

/// What can be said safely of `line`, a piece of a line of Git's output that is not a
/// whole message-free form: the commit's id for a line that names a commit and its
/// subject, the kind for any other `CONFLICT` line, the lock for a held `index.lock`, the
/// app's words for the end of a rebase, [`HIDDEN_LINE`] for anything else.
fn said_safely(line: &str) -> String {
    // sequencer `error: could not apply %s... %.*s`, `Could not apply %s... %.*s`,
    // `Stopped at %s...  %.*s`.
    for form in ["error: could not apply ", "Could not apply ", "Stopped at "] {
        if let Some((id, _)) = line.strip_prefix(form).and_then(|l| l.split_once("..."))
            && is_object_id(id)
        {
            return format!("{form}{id}... {NOT_SHOWN}");
        }
    }
    // A commit summary: `[detached HEAD %s] %s`, `[detached HEAD (root-commit) %s] %s`.
    if let Some((head, _)) = line
        .strip_prefix("[detached HEAD ")
        .and_then(|l| l.split_once(']'))
    {
        let id = head.strip_prefix("(root-commit) ").unwrap_or(head);
        if is_object_id(id) {
            return format!("[detached HEAD {head}] {NOT_SHOWN}");
        }
    }
    // Any other CONFLICT line can name a commit by `<id> (<subject>)`: only its kind.
    if let Some((kind, _)) = line
        .strip_prefix("CONFLICT (")
        .and_then(|l| l.split_once(')'))
        && let Some(kind) = CONFLICT_KINDS.iter().find(|k| **k == kind)
    {
        return format!("CONFLICT ({kind})");
    }
    // A held lock after a `\r`: the lock is named, so the app can say what is in the way.
    if line.starts_with("fatal: Unable to create '") && line.ends_with("index.lock': File exists.")
    {
        return "fatal: Unable to create 'index.lock': File exists.".into();
    }
    // sequencer `Successfully rebased and updated %s.`
    if line.starts_with("Successfully rebased and updated ") && line.ends_with('.') {
        return FINISHED.into();
    }
    HIDDEN_LINE.into()
}

/// Whether `text` is a decimal number.
fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// Whether `text` is an object id, abbreviated or whole, as Git prints one.
fn is_object_id(text: &str) -> bool {
    (4..=64).contains(&text.len()) && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whether `text` is a date in Git's default format: `Mon Dec 24 10:00:00 2026 +0100`.
fn is_git_date(text: &str) -> bool {
    const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let parts: Vec<&str> = text.split(' ').collect();
    let [day, month, date, time, year, zone] = parts[..] else {
        return false;
    };
    DAYS.contains(&day)
        && MONTHS.contains(&month)
        && is_number(date)
        && time.split(':').count() == 3
        && time.split(':').all(is_number)
        && is_number(year)
        && zone.len() == 5
        && (zone.starts_with('+') || zone.starts_with('-'))
        && is_number(&zone[1..])
}

/// Whether `line` is Git's diffstat summary: ` %d file(s) changed`, then
/// `, %d insertion(s)(+)` and `, %d deletion(s)(-)`, each when there are some.
fn is_diffstat(line: &str) -> bool {
    let Some(rest) = line.strip_prefix(' ') else {
        return false;
    };
    let mut parts = rest.split(", ");
    let counted = |part: Option<&str>, words: [&str; 2]| {
        part.and_then(|p| p.split_once(' '))
            .is_some_and(|(n, w)| is_number(n) && words.contains(&w))
    };
    if !counted(parts.next(), ["file changed", "files changed"]) {
        return false;
    }
    // In this order, each at most once.
    let mut allowed = [
        ["insertion(+)", "insertions(+)"],
        ["deletion(-)", "deletions(-)"],
    ]
    .into_iter();
    parts.all(|part| allowed.any(|words| counted(Some(part), words)))
}

/// Whether the person set an SSH command of their own in the environment or the
/// command's `-c` options.
fn own_ssh_command(env: &HashMap<String, String>, args: &[String]) -> bool {
    env.contains_key("GIT_SSH_COMMAND")
        || env.contains_key("GIT_SSH")
        || args
            .iter()
            .any(|a| a.to_ascii_lowercase().starts_with("core.sshcommand"))
}

/// Whether `address` is a `github.com` SSH address by the app's own parser.
fn is_github_ssh(address: &str) -> bool {
    crate::write::github_remote::GithubRemote::parse(address)
        .is_ok_and(|remote| !remote.url.starts_with("https://"))
}

/// `-o 'IdentityFile="<key>"'`: single quotes for the shell Git runs the command with,
/// double quotes for ssh's own reading of the option, so a path with spaces stays one
/// path. `None` for a path neither quoting can carry as it is (a quote, a backslash, `%`
/// or `$`, which ssh expands, a control character, or text that is not UTF-8), or one the
/// system's own rule refuses ([`platform::identity_path_rule`]: on Windows the path is
/// written with `/` and must be a plain drive path).
fn identity_option(key: &Path) -> Option<String> {
    let path = platform::shell_word_path(key)?;
    if !key.is_absolute()
        || path
            .chars()
            .any(|c| c.is_control() || matches!(c, '\'' | '"' | '\\' | '%' | '$'))
        || !platform::identity_path_rule(&path)
    {
        return None;
    }
    Some(identity_word(&path))
}

/// The identity option for the checked key path text `path` (see [`identity_option`]).
fn identity_word(path: &str) -> String {
    format!("-o 'IdentityFile=\"{path}\"'")
}

/// `ssh`, with batch mode and then the identity option, each when given.
fn ssh_command_value(batch: bool, identity: Option<&str>) -> String {
    let mut command = String::from("ssh");
    if batch {
        command.push_str(" -o BatchMode=yes");
    }
    if let Some(identity) = identity {
        command.push(' ');
        command.push_str(identity);
    }
    command
}

/// How the child's pipes ended: at its exit, with the exit code (`None`: ended by a
/// signal), standard output and standard error; or cut, its output past the limit.
enum Ran {
    /// The child exited (or its output stopped arriving after the exit).
    Exited(Option<i32>, Vec<u8>, String),
    /// Standard output passed [`GitCmd::max_stdout`]; the child is still running.
    Cut,
}

/// The child's pipes, driven together so none can fill up and stall the others.
struct ChildIo {
    /// The input pipe and the bytes to write to it; `None` once all is written, when the
    /// child stopped reading, or when the command has no input.
    stdin: Option<(ChildStdin, Vec<u8>)>,
    /// Standard output, read whole: callers parse it.
    stdout: ChildStdout,
    /// Standard error, kept capped (`CappedBytes`) and cut into lines for the callback.
    stderr: ChildStderr,
}

impl ChildIo {
    /// Feeds stdin, collects stdout and stderr, and waits for the exit; returns the
    /// exit code (`None`: ended by a signal), stdout and stderr. Output still
    /// arriving [`DRAIN_AFTER_EXIT`] after the exit is not waited for. With a group, the
    /// child is reaped only after that drain, so a cancel during it can still end the
    /// processes it left running. Once standard output passes `max_stdout`, it stops
    /// at once with [`Ran::Cut`], leaving the child to the caller to end.
    async fn run(
        mut self,
        child: &mut Child,
        group: Option<&platform::ChildGroup>,
        on_line: Option<LineCallback>,
        max_stdout: Option<usize>,
    ) -> Ran {
        let (mut out, mut err) = (Vec::new(), CappedBytes::new());
        let mut lines = LineSplitter::new(on_line);
        let (mut out_open, mut err_open) = (true, true);
        let mut written = 0;
        let mut exited = false;
        let drain_deadline = tokio::time::sleep(Duration::MAX);
        tokio::pin!(drain_deadline);
        let mut chunk = [0u8; 8192];
        {
            // One watch for the whole loop: with a group it holds a blocking thread.
            let exit_watch = exited_unreaped(child, group);
            tokio::pin!(exit_watch);
            while out_open || err_open || !exited {
                tokio::select! {
                    n = write_some(&mut self.stdin, written), if self.stdin.is_some() => match n {
                        Some(n) => written += n,
                        None => self.stdin = None,
                    },
                    n = self.stdout.read_buf(&mut out), if out_open => {
                        out_open = matches!(n, Ok(1..));
                        if max_stdout.is_some_and(|max| out.len() > max) {
                            return Ran::Cut;
                        }
                    }
                    n = self.stderr.read(&mut chunk), if err_open => match n {
                        Ok(n @ 1..) => {
                            err.push(&chunk[..n]);
                            lines.push(&chunk[..n]);
                        }
                        _ => err_open = false,
                    },
                    () = &mut exit_watch, if !exited => {
                        exited = true;
                        drain_deadline
                            .as_mut()
                            .reset(tokio::time::Instant::now() + DRAIN_AFTER_EXIT);
                    }
                    () = &mut drain_deadline, if exited => break,
                }
            }
        }
        lines.finish();
        // A failed wait means the child is gone already, code unknown.
        let code = wait_for(child, group).await.ok().and_then(|s| s.code());
        Ran::Exited(code, out, err.into_string())
    }
}

/// Writes the next part of the input. `None` once all of it is written (the pipe is
/// then closed by dropping it) or the child stopped reading.
async fn write_some(stdin: &mut Option<(ChildStdin, Vec<u8>)>, written: usize) -> Option<usize> {
    let (pipe, data) = stdin.as_mut()?;
    if written >= data.len() {
        return None;
    }
    match pipe.write(&data[written..]).await {
        Ok(0) | Err(_) => None,
        Ok(n) => Some(n),
    }
}

/// Cuts standard error into lines at `\n` and `\r` for the callback.
struct LineSplitter {
    /// The command's line callback, already wrapped in redaction; `None`: nothing is
    /// collected.
    on_line: Option<LineCallback>,
    /// The bytes of the line not yet ended, always fewer than `MAX_LINE_BYTES`.
    pending: Vec<u8>,
    /// True while the rest of a line longer than [`MAX_LINE_BYTES`] is skipped.
    skipping: bool,
}

impl LineSplitter {
    /// A splitter that hands each line to `on_line`, if given.
    fn new(on_line: Option<LineCallback>) -> Self {
        Self {
            on_line,
            pending: Vec::new(),
            skipping: false,
        }
    }

    /// Takes the next bytes of standard error, delivering every line they end (at `\n`
    /// or `\r`, empty lines skipped) and dropping a line once it reaches
    /// `MAX_LINE_BYTES`.
    fn push(&mut self, bytes: &[u8]) {
        let Some(on_line) = &self.on_line else {
            return;
        };
        for &b in bytes {
            if b == b'\n' || b == b'\r' {
                if !self.pending.is_empty() {
                    on_line(&String::from_utf8_lossy(&self.pending));
                    self.pending.clear();
                }
                self.skipping = false;
            } else if !self.skipping {
                self.pending.push(b);
                if self.pending.len() >= MAX_LINE_BYTES {
                    // Too long to be a line the callback reads: none of it is delivered.
                    self.pending.clear();
                    self.skipping = true;
                }
            }
        }
    }

    /// Delivers the last line when standard error ended without a line end.
    fn finish(&mut self) {
        if let Some(on_line) = &self.on_line
            && !self.pending.is_empty()
        {
            on_line(&String::from_utf8_lossy(&self.pending));
            self.pending.clear();
        }
    }
}

/// Standard error as kept: the first [`STDERR_HEAD_BYTES`], and the last
/// [`STDERR_TAIL_BYTES`] of the rest; where bytes are cut, the partial lines on both sides
/// of the cut go too, so a secret or a URL (neither holds a line end) is kept whole or not
/// at all, and redaction, which runs on the kept text, sees the whole of it.
struct CappedBytes {
    /// The first `STDERR_HEAD_BYTES` bytes, as they came.
    head: Vec<u8>,
    /// Trimmed to its last [`STDERR_TAIL_BYTES`] whenever it grows to twice that.
    tail: Vec<u8>,
    /// Bytes dropped from the front of `tail` so far.
    dropped: u64,
    /// The first and the last byte dropped, once any was: whether the lines on both sides
    /// of the cut are whole.
    dropped_ends: Option<(u8, u8)>,
}

impl CappedBytes {
    /// Nothing kept yet.
    fn new() -> Self {
        Self {
            head: Vec::new(),
            tail: Vec::new(),
            dropped: 0,
            dropped_ends: None,
        }
    }

    /// Takes the next bytes: into `head` until it is full, then into `tail`, which is
    /// trimmed when it reaches twice `STDERR_TAIL_BYTES`, so memory stays bounded.
    fn push(&mut self, mut bytes: &[u8]) {
        if self.head.len() < STDERR_HEAD_BYTES {
            let take = bytes.len().min(STDERR_HEAD_BYTES - self.head.len());
            self.head.extend_from_slice(&bytes[..take]);
            bytes = &bytes[take..];
        }
        self.tail.extend_from_slice(bytes);
        if self.tail.len() >= 2 * STDERR_TAIL_BYTES {
            self.trim();
        }
    }

    /// Drops the front of `tail` beyond its last `STDERR_TAIL_BYTES`, counting the
    /// bytes in `dropped` and remembering the dropped run's first and last byte.
    fn trim(&mut self) {
        let excess = self.tail.len().saturating_sub(STDERR_TAIL_BYTES);
        if excess > 0 {
            let first = self.dropped_ends.map_or(self.tail[0], |(first, _)| first);
            self.dropped_ends = Some((first, self.tail[excess - 1]));
        }
        self.tail.drain(..excess);
        self.dropped += excess as u64;
    }

    /// The kept text, with one note where bytes were cut.
    fn into_string(mut self) -> String {
        self.trim();
        if let Some((first, last)) = self.dropped_ends {
            let line_end = |b: &u8| *b == b'\n' || *b == b'\r';
            let head_keep = if line_end(&first) {
                self.head.len()
            } else {
                self.head.iter().rposition(line_end).map_or(0, |i| i + 1)
            };
            let tail_from = if line_end(&last) {
                0
            } else {
                self.tail
                    .iter()
                    .position(line_end)
                    .map_or(self.tail.len(), |i| i + 1)
            };
            self.dropped += (self.head.len() - head_keep + tail_from) as u64;
            self.head.truncate(head_keep);
            self.tail.drain(..tail_from);
        }
        let mut text = String::from_utf8_lossy(&self.head).into_owned();
        if self.dropped > 0 {
            text.push_str(&format!(
                "\n[GitPerseus: {} bytes of Git's output were cut here]\n",
                self.dropped
            ));
        }
        text.push_str(&String::from_utf8_lossy(&self.tail));
        text
    }
}

/// Waits for `child` and reaps it, through `group` when it is registered.
/// Returns once `child` has exited: with a group, without reaping it
/// ([`platform::ChildGroup::exited`]); without one (it has no process id), reaped.
async fn exited_unreaped(child: &mut Child, group: Option<&platform::ChildGroup>) {
    match group {
        Some(group) => group.exited().await,
        None => {
            let _ = child.wait().await;
        }
    }
}

/// Waits for `child` to end and reaps it: through `group` when it has one, which reaps
/// only now (after the drain), so the group can still be ended until then.
async fn wait_for(
    child: &mut Child,
    group: Option<&platform::ChildGroup>,
) -> std::io::Result<std::process::ExitStatus> {
    match group {
        Some(group) => group.wait(child).await,
        None => child.wait().await,
    }
}

/// Owns a running child, registered with [`platform::ChildGroup`] so the exit hook ends
/// its group if the app exits while it runs. Dropped before [`ChildGuard::disarm`] (a
/// panic, or the caller abandoning the command), it kills the child's whole process
/// group; the runtime reaps the dropped child.
struct ChildGuard {
    /// Dropped (unregistered) before `child`, which the runtime may then reap.
    group: Option<platform::ChildGroup>,
    /// The running `git` process.
    child: Child,
    /// True until the child is known to be over (`ChildGuard::disarm` or
    /// `ChildGuard::end_and_reap`): while true, dropping the guard kills the group.
    armed: bool,
}

impl ChildGuard {
    /// Guards `child`, just started, registering its process group when it has a
    /// process id.
    fn new(child: Child) -> Self {
        Self {
            group: platform::ChildGroup::adopt(&child),
            child,
            armed: true,
        }
    }

    /// Takes the child's three pipes, with `stdin` the bytes to write (no input pipe when
    /// the command has none).
    fn take_io(&mut self, stdin: Option<Vec<u8>>) -> ChildIo {
        let pipe = self.child.stdin.take();
        ChildIo {
            stdin: pipe.zip(stdin),
            stdout: self.child.stdout.take().expect("stdout is piped"),
            stderr: self.child.stderr.take().expect("stderr is piped"),
        }
    }

    /// See [`ChildIo::run`].
    async fn run_io(
        &mut self,
        io: ChildIo,
        on_line: Option<LineCallback>,
        max_stdout: Option<usize>,
    ) -> Ran {
        io.run(&mut self.child, self.group.as_ref(), on_line, max_stdout)
            .await
    }

    /// Ends the child's group (`SIGTERM`, then `SIGKILL` after
    /// [`platform::CHILD_TERM_GRACE`]) and reaps the child.
    async fn end_and_reap(&mut self) {
        match &self.group {
            Some(group) => group.end(&mut self.child, platform::CHILD_TERM_GRACE).await,
            // No process id: it has been reaped already.
            None => {
                let _ = self.child.wait().await;
            }
        }
        self.armed = false;
    }

    /// The child ran to its exit and was reaped: dropping the guard no longer kills.
    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if self.armed
            && let Some(group) = &self.group
        {
            group.kill();
        }
    }
}

/// The error a cancelled wait or command ends with: `Cancelled`, the app's sentence.
fn cancelled() -> CoreError {
    CoreError::new(ErrorKind::Cancelled, "The Git command was cancelled.")
}

/// The `Io` error when `git` cannot start: the repository folder is gone, else Git could
/// not be run. The system's reason goes in the detail.
fn spawn_error(cwd: &Path, git: &Path, e: std::io::Error) -> CoreError {
    let message = if !cwd.is_dir() {
        format!("The repository folder {} no longer exists.", cwd.display())
    } else {
        format!("Could not run {}.", git.display())
    };
    CoreError {
        kind: ErrorKind::Io,
        message,
        detail: Some(e.to_string()),
        log_entry: None,
        access: None,
    }
}

/// A one-line summary of why Git failed: a clear note for a held index lock,
/// otherwise Git's own `fatal:` or `error:` line.
///
/// With no such line, the last non-empty line of standard error (which may be a hook's);
/// with no line at all, the exit code, or that there was none. Callers pass `stderr`
/// redacted.
fn failure_message(args: &[String], exit_code: Option<i32>, stderr: &str) -> String {
    if stderr.contains("index.lock") {
        return "Git could not lock the index: the file index.lock exists. Another Git \
                process may be running in this repository; if none is, delete index.lock \
                and try again."
            .into();
    }
    let sub = subcommand(args);
    let reason = stderr
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("fatal:") || l.starts_with("error:"))
        .or_else(|| stderr.lines().map(str::trim).rfind(|l| !l.is_empty()));
    match (reason, exit_code) {
        (Some(reason), _) => format!("git {sub} failed: {reason}"),
        (None, Some(code)) => format!("git {sub} failed with exit code {code}."),
        (None, None) => format!("git {sub} ended without an exit code."),
    }
}

/// The first argument that is not a global option (`-c x=y`, `-C dir`, `--flag`).
fn subcommand(args: &[String]) -> &str {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-c" | "-C" => {
                iter.next();
            }
            a if a.starts_with('-') => {}
            a => return a,
        }
    }
    args.first().map(String::as_str).unwrap_or("")
}

/// The command as a person would type it into a shell, for the log only.
pub(crate) fn display_command(args: &[String]) -> String {
    let mut out = String::from("git");
    for arg in args {
        out.push(' ');
        let plain = !arg.is_empty()
            && arg
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_=./:@,+%^".contains(c));
        if plain {
            out.push_str(arg);
        } else {
            out.push('\'');
            out.push_str(&arg.replace('\'', r"'\''"));
            out.push('\'');
        }
    }
    out
}

/// The arguments after `git` of a command as [`display_command`] wrote it: words
/// separated by one space, each plain or in single quotes with `'\''` for a quote.
/// `None` when `command` is not written that way.
pub fn split_display(command: &str) -> Option<Vec<String>> {
    let mut rest = command.strip_prefix("git")?;
    let mut args = Vec::new();
    while !rest.is_empty() {
        rest = rest.strip_prefix(' ')?;
        let mut arg = String::new();
        if let Some(mut quoted) = rest.strip_prefix('\'') {
            loop {
                let end = quoted.find('\'')?;
                arg.push_str(&quoted[..end]);
                quoted = &quoted[end + 1..];
                match quoted.strip_prefix(r"\''") {
                    Some(more) => {
                        arg.push('\'');
                        quoted = more;
                    }
                    None => break,
                }
            }
            rest = quoted;
        } else {
            let end = rest.find(' ').unwrap_or(rest.len());
            let word = &rest[..end];
            if word.is_empty() || word.contains('\'') {
                return None;
            }
            arg.push_str(word);
            rest = &rest[end..];
        }
        if !rest.is_empty() && !rest.starts_with(' ') {
            return None;
        }
        args.push(arg);
    }
    Some(args)
}

/// Now, in milliseconds since the Unix epoch, as the log records start times; 0 for a
/// clock set before 1970.
pub(crate) fn epoch_ms() -> i64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| s.to_string()).collect()
    }

    /// Only Git's own `fatal:` line, on Git's own exit 128, says the server refused
    /// the credential; a push that exits 1, or a hook or the server printing the words,
    /// does not.
    #[test]
    fn only_gits_own_fatal_line_on_exit_128_says_the_credential_was_refused() {
        let auth = "fatal: Authentication failed for 'https://github.com/o/r/'";
        let forbidden = "fatal: unable to access 'https://github.com/o/r/': The requested URL returned error: 403";
        assert!(sign_in_rejected(Some(128), auth));
        assert!(sign_in_rejected(
            Some(128),
            &format!("hint: x\n{forbidden}\n")
        ));
        // An answered push that exits 1 with the words in a hook's or the server's line.
        assert!(!sign_in_rejected(Some(1), auth));
        assert!(!sign_in_rejected(
            Some(1),
            "remote: Authentication failed for the build\nerror: failed to push some refs"
        ));
        // Exit 128 for another reason, with the words in a `remote:` line only.
        assert!(!sign_in_rejected(
            Some(128),
            "remote: Authentication failed\nfatal: the remote end hung up unexpectedly"
        ));
        assert!(!sign_in_rejected(None, auth));
    }

    #[test]
    fn git_refusing_continue_over_unstaged_changes_passes_whole() {
        let out =
            "You must edit all merge conflicts and then\nmark them as resolved using git add\n";
        assert_eq!(without_subjects(out), out);
    }

    #[test]
    fn display_quotes_only_what_needs_it() {
        let args = strings(&["commit", "-m", "it's done", "--", "a b.txt", ""]);
        assert_eq!(
            display_command(&args),
            r"git commit -m 'it'\''s done' -- 'a b.txt' ''"
        );
    }

    #[test]
    fn split_display_reverses_display_command() {
        for args in [
            vec!["stash", "apply", "stash@{0}"],
            vec!["commit", "-m", "it's done", "--", "a b.txt", ""],
        ] {
            let args: Vec<String> = args.into_iter().map(String::from).collect();
            assert_eq!(split_display(&display_command(&args)), Some(args));
        }
    }

    #[test]
    fn subcommand_skips_global_options() {
        assert_eq!(
            subcommand(&strings(&["-c", "a=b", "-C", "x", "--no-pager", "push"])),
            "push"
        );
        assert_eq!(subcommand(&strings(&["--version"])), "--version");
    }

    #[test]
    fn redirecting_variables_tracing_and_lc_all_are_replaced() {
        let base: HashMap<String, String> = [
            ("GIT_DIR", "/x"),
            ("GIT_COMMON_DIR", "/x"),
            ("GIT_CONFIG_PARAMETERS", "'a.b'='c'"),
            ("GIT_EXEC_PATH", "/x"),
            ("GIT_QUARANTINE_PATH", "/x"),
            ("GIT_PREFIX", "sub/"),
            ("GIT_REFLOG_ACTION", "pull"),
            ("GIT_SSH_COMMAND", "ssh -i key"),
            ("GIT_CONFIG_COUNT", "1"),
            ("LC_ALL", "de_DE.UTF-8"),
            ("HOME", "/home/me"),
            ("PERSEUS_ASKPASS_SOCK", "/elsewhere"),
            ("PERSEUS_ASKPASS_TOKEN", "inherited"),
            ("GIT_CONFIG", "/elsewhere/config"),
            ("GIT_TRACE", "1"),
            ("GIT_TRACE_PACKET", "1"),
            ("GIT_TRACE_CURL", "1"),
            ("GIT_TRACE2", "1"),
            ("GIT_TRACE2_EVENT", "/tmp/event"),
            ("GIT_TRACE2_PERF", "2"),
            ("GIT_CURL_VERBOSE", "1"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let env: HashMap<_, _> =
            child_env(&base, &[], Path::new("/ask"), vec![], vec![], false, vec![])
                .into_iter()
                .collect();
        assert!(!env.contains_key("GIT_CONFIG"));
        for var in [
            "GIT_TRACE",
            "GIT_TRACE_PACKET",
            "GIT_TRACE_CURL",
            "GIT_CURL_VERBOSE",
        ] {
            assert!(!env.contains_key(var), "{var}");
        }
        for var in TRACE2_OFF {
            assert_eq!(env[var], "0", "{var}");
        }
        assert!(!env.contains_key("GIT_DIR"));
        assert!(!env.contains_key("GIT_COMMON_DIR"));
        for var in GIT_CHILD_VARS {
            assert!(!env.contains_key(var), "{var}");
        }
        assert_eq!(env["GIT_SSH_COMMAND"], "ssh -i key");
        assert_eq!(env["GIT_CONFIG_COUNT"], "1");
        assert!(!env.contains_key("LC_ALL"));
        assert_eq!(env["LANG"], "de_DE.UTF-8");
        assert_eq!(env["LC_MESSAGES"], "C");
        assert_eq!(env["HOME"], "/home/me");
        assert!(!env.contains_key(ASKPASS_SOCK) && !env.contains_key(ASKPASS_TOKEN));
    }

    /// The child's environment with variables removed is exactly what it was when
    /// the source was first copied without them and then copied again: the removed ones
    /// (an exact name and a prefix) are gone, a removed `LC_ALL` sets no `LANG`, and a
    /// removed `GIT_CONFIG_COUNT` does not number the settings (as a sign-in run removes it).
    #[test]
    fn removed_variables_never_reach_the_child_and_nothing_else_changes() {
        let run = |base: &HashMap<String, String>, remove: &[String], config| {
            let mut env = child_env(
                base,
                remove,
                Path::new("/ask"),
                vec![("P".into(), "p".into())],
                vec![("X".into(), "x".into())],
                true,
                config,
            );
            env.sort();
            env
        };
        let base: HashMap<String, String> = [
            ("HOME", "/home/me"),
            ("PATH", "/bin"),
            ("GIT_TRACE", "1"),
            ("GIT_TRACE_PACKET", "1"),
            ("HTTP_ONE", "1"),
            ("HTTP_TWO", "1"),
            ("GIT_SSL_NO_VERIFY", "1"),
            ("GIT_CONFIG_COUNT", "2"),
            ("LC_ALL", "de_DE.UTF-8"),
            ("GIT_DIR", "/elsewhere"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let pairs = |list: &[(&str, &str)]| -> Vec<(String, String)> {
            let mut v: Vec<_> = list
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            v.sort();
            v
        };
        let fixed = [
            ("GIT_ASKPASS", "/ask"),
            ("GIT_EDITOR", "true"),
            ("GIT_MERGE_AUTOEDIT", "no"),
            ("GIT_SEQUENCE_EDITOR", "true"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("LC_MESSAGES", "C"),
            ("SSH_ASKPASS", "/ask"),
            ("SSH_ASKPASS_REQUIRE", "force"),
            ("GIT_TRACE2", "0"),
            ("GIT_TRACE2_EVENT", "0"),
            ("GIT_TRACE2_PERF", "0"),
            ("HOME", "/home/me"),
            ("PATH", "/bin"),
            ("P", "p"),
            ("X", "x"),
        ];
        // Nothing removed: the source's count numbers the settings, LC_ALL becomes LANG;
        // Git's tracing is never inherited.
        let mut all = fixed.to_vec();
        all.extend([
            ("HTTP_ONE", "1"),
            ("HTTP_TWO", "1"),
            ("GIT_SSL_NO_VERIFY", "1"),
            ("LANG", "de_DE.UTF-8"),
            ("GIT_CONFIG_KEY_2", "gc.auto"),
            ("GIT_CONFIG_VALUE_2", "0"),
            ("GIT_CONFIG_KEY_3", "maintenance.auto"),
            ("GIT_CONFIG_VALUE_3", "false"),
            ("GIT_CONFIG_KEY_4", "commit.cleanup"),
            ("GIT_CONFIG_VALUE_4", "verbatim"),
            ("GIT_CONFIG_COUNT", "5"),
        ]);
        let config = || vec![("commit.cleanup".to_string(), "verbatim".to_string())];
        assert_eq!(run(&base, &[], config()), pairs(&all));
        // Removed: a prefix, an exact name, the count and LC_ALL.
        let remove = strings(&["HTTP_*", "GIT_SSL_NO_VERIFY", "GIT_CONFIG_COUNT", "LC_ALL"]);
        let mut less = fixed.to_vec();
        less.extend([
            ("GIT_CONFIG_KEY_0", "gc.auto"),
            ("GIT_CONFIG_VALUE_0", "0"),
            ("GIT_CONFIG_KEY_1", "maintenance.auto"),
            ("GIT_CONFIG_VALUE_1", "false"),
            ("GIT_CONFIG_KEY_2", "commit.cleanup"),
            ("GIT_CONFIG_VALUE_2", "verbatim"),
            ("GIT_CONFIG_COUNT", "3"),
        ]);
        assert_eq!(run(&base, &remove, config()), pairs(&less));
        // No settings at all and the count removed: no count is added.
        let mut plain = child_env(
            &base,
            &remove,
            Path::new("/ask"),
            vec![],
            vec![],
            false,
            vec![],
        );
        plain.sort();
        let mut bare = fixed.to_vec();
        bare.retain(|(k, _)| *k != "P" && *k != "X");
        assert_eq!(plain, pairs(&bare));
    }

    #[test]
    fn settings_for_one_command_follow_the_sources_and_held_gc_ones() {
        let base: HashMap<String, String> = [("GIT_CONFIG_COUNT", "1")]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let config = vec![("commit.cleanup".to_string(), "verbatim".to_string())];
        let env: HashMap<_, _> =
            child_env(&base, &[], Path::new("/ask"), vec![], vec![], true, config)
                .into_iter()
                .collect();
        assert_eq!(env["GIT_CONFIG_KEY_3"], "commit.cleanup");
        assert_eq!(env["GIT_CONFIG_VALUE_3"], "verbatim");
        assert_eq!(env["GIT_CONFIG_COUNT"], "4");
    }

    /// Which commands keep the person's `submodule.recurse`: the allow-list's, found after
    /// any global option; every other command, and one whose subcommand cannot be told,
    /// gets `false`.
    #[test]
    fn only_the_allow_lists_commands_keep_submodule_recurse() {
        for (args, keeps) in [
            (&["fetch", "--prune", "--", "origin"][..], true),
            (&["-c", "protocol.ext.allow=never", "fetch", "origin"], true),
            (&["push", "origin", "main"], true),
            (&["ls-remote", "origin"], true),
            (&["clone", "--no-checkout", "--", "u", "d"], false),
            (&["clone", "--progress", "--", "u", "d"], false),
            (&["config", "--get", "user.name"], true),
            (&["switch", "--no-guess", "--end-of-options", "main"], false),
            (&["checkout", "main"], false),
            (&["restore", "--worktree"], false),
            (&["reset", "--hard"], false),
            (&["merge", "--abort"], false),
            (&["rebase", "--continue"], false),
            (&["cherry-pick", "--abort"], false),
            (&["revert", "x"], false),
            (&["stash", "pop", "stash@{0}"], false),
            (&["worktree", "add", "--", "p", "b"], false),
            (&["--literal-pathspecs", "rm", "--", "p"], false),
            (&["checkout-index", "--force"], false),
            (&["read-tree", "-u", "-m", "x"], false),
            (&["pull"], false),
            (&["submodule", "update"], false),
            (&["status"], false),
            (&["--no-pager", "--git-dir=/r", "-C", "/w", "push"], true),
            // Behind an option whose value is the next argument, the subcommand cannot be
            // told: not kept, even when the value looks like one on the list.
            (&["--git-dir", "fetch", "switch", "x"], false),
            (&["--unknown", "fetch"], false),
            (&["stash", "push"], false),
            (&["-C", "push", "switch"], false),
            (&["remote", "update"], false),
            (&[], false),
        ] {
            assert_eq!(keeps_submodule_recurse(&strings(args)), keeps, "{args:?}");
            let config = command_config(&strings(args), Vec::new());
            let off = vec![("submodule.recurse".to_string(), "false".to_string())];
            assert_eq!(config.is_empty(), keeps, "{args:?}");
            assert!(keeps || config == off, "{args:?}");
        }
    }

    /// A command whose own arguments set `submodule.recurse` before its subcommand, in
    /// any case, is told apart; the words after the subcommand are not options of Git's.
    #[test]
    fn a_command_setting_submodule_recurse_itself_is_told() {
        for (args, sets) in [
            (&["-c", "submodule.recurse=true", "switch", "x"][..], true),
            (&["-c", "Submodule.Recurse=1", "fetch"], true),
            (&["-c", "submodule.recurse", "merge"], true),
            (
                &[
                    "-C",
                    "/w",
                    "-c",
                    "a=b",
                    "-c",
                    "SUBMODULE.RECURSE=false",
                    "rm",
                ],
                true,
            ),
            (&["--config-env=submodule.recurse=V", "switch"], true),
            (&["--config-env", "submodule.recurse=V", "switch"], true),
            (&["--config-env", "SubModule.Recurse=V", "switch"], true),
            (
                &["--git-dir", "/r", "-c", "submodule.recurse=1", "switch"],
                true,
            ),
            (
                &["--git-dir=/r", "-c", "submodule.recurse=1", "switch"],
                true,
            ),
            (
                &["--work-tree", "/w", "-c", "submodule.recurse=1", "switch"],
                true,
            ),
            (
                &["--namespace", "n", "-c", "submodule.recurse=1", "switch"],
                true,
            ),
            (
                &[
                    "--super-prefix",
                    "p/",
                    "-c",
                    "submodule.recurse=1",
                    "switch",
                ],
                true,
            ),
            (
                &["--shallow-file", "f", "-c", "submodule.recurse=1", "switch"],
                true,
            ),
            (
                &[
                    "--attr-source",
                    "HEAD",
                    "-c",
                    "submodule.recurse=1",
                    "switch",
                ],
                true,
            ),
            (&["-C", "/w", "-c", "submodule.recurse=1", "switch"], true),
            (
                &["--bare", "-p", "-P", "-c", "submodule.recurse", "log"],
                true,
            ),
            (
                &["--exec-path=/x", "-c", "submodule.recurse=1", "switch"],
                true,
            ),
            // A `-c` or `--config-env` with nothing after it: refused, not guessed.
            (&["-c"], true),
            (&["--config-env"], true),
            // An option Git's list does not hold cannot be told apart: refused. Git 2.54
            // has no `--super-prefix`.
            (
                &["--unknown", "x", "-c", "submodule.recurse=1", "switch"],
                true,
            ),
            (&["--list", "switch"], true),
            // Other keys, values that only look like the key, and the subcommand's own words.
            (&["-c", "submodule.fetchJobs=4", "fetch"], false),
            (&["-c", "submodule.sm.update=none", "switch"], false),
            (&["-c", "submodule.recurseX=1", "switch"], false),
            (
                &["-c", "a=b", "switch", "-c", "submodule.recurse=true"],
                false,
            ),
            (&["switch", "--create", "submodule.recurse"], false),
            (&["-C", "submodule.recurse=true", "status"], false),
            (&["--git-dir", "-c", "status"], false),
            (&["--list-cmds=main", "help"], false),
            (
                &[
                    "--literal-pathspecs",
                    "--no-optional-locks",
                    "rm",
                    "--",
                    "p",
                ],
                false,
            ),
            (&["--exec-path"], false),
            (&["--config-env", "user.name=V", "commit"], false),
            (&[], false),
        ] {
            assert_eq!(sets_submodule_recurse(&strings(args)), sets, "{args:?}");
        }
    }

    /// `submodule.recurse=false` comes after every other setting and holds over the
    /// command's own: the source's settings, held gc's and the command's all arrive,
    /// numbered after one another.
    #[test]
    fn submodule_recurse_off_is_numbered_after_every_other_setting() {
        let base: HashMap<String, String> = [
            ("GIT_CONFIG_COUNT", "1"),
            ("GIT_CONFIG_KEY_0", "safe.directory"),
            ("GIT_CONFIG_VALUE_0", "/r"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let own = vec![
            ("protocol.allow".to_string(), "never".to_string()),
            ("submodule.recurse".to_string(), "true".to_string()),
        ];
        let config = command_config(&strings(&["switch", "main"]), own);
        let env: HashMap<_, _> =
            child_env(&base, &[], Path::new("/ask"), vec![], vec![], true, config)
                .into_iter()
                .collect();
        let settings: Vec<(&str, &str)> = (0..6)
            .map(|i| {
                (
                    env[&format!("GIT_CONFIG_KEY_{i}")].as_str(),
                    env[&format!("GIT_CONFIG_VALUE_{i}")].as_str(),
                )
            })
            .collect();
        assert_eq!(
            settings,
            [
                ("safe.directory", "/r"),
                ("gc.auto", "0"),
                ("maintenance.auto", "false"),
                ("protocol.allow", "never"),
                ("submodule.recurse", "true"),
                ("submodule.recurse", "false"),
            ]
        );
        assert_eq!(env["GIT_CONFIG_COUNT"], "6");
    }

    #[test]
    fn only_whole_lines_of_a_message_free_form_pass() {
        // A summary and a stop keep the id; the subject becomes fixed words.
        assert_eq!(
            without_subjects(
                "[detached HEAD 1ed56b0] typed words\n Date: Mon Dec 24 10:00:00 2026 +0100\n 1 file changed, 1 insertion(+), 2 deletions(-)\n create mode 100644 a b\n[main abc] last"
            ),
            format!(
                "[detached HEAD 1ed56b0] {NOT_SHOWN}\n Date: Mon Dec 24 10:00:00 2026 +0100\n 1 file changed, 1 insertion(+), 2 deletions(-)\n create mode 100644 a b\n{HIDDEN_LINE}"
            )
        );
        assert_eq!(
            without_subjects(
                "Auto-merging f\nerror: could not apply 1ed56b0... Secret subject\nhint: Could not execute the todo command\nCould not apply 2ab34cd... Other words\nStopped at 2ab34cd...  Words"
            ),
            format!(
                "Auto-merging f\nerror: could not apply 1ed56b0... {NOT_SHOWN}\nhint: Could not execute the todo command\nCould not apply 2ab34cd... {NOT_SHOWN}\nStopped at 2ab34cd... {NOT_SHOWN}"
            )
        );
        // A CR inside a subject does not start a piece that passes.
        assert_eq!(
            without_subjects(
                "Rebasing (2/5)\rerror: could not apply 1a2b3c4... Fix\rsecret words\n[detached HEAD 1a2b3c4] Typed\rAuto-merging rest\n"
            ),
            format!(
                "Rebasing (2/5)\rerror: could not apply 1a2b3c4... {NOT_SHOWN}\n[detached HEAD 1a2b3c4] {NOT_SHOWN}\n"
            )
        );
        // Anything not known to hold no message is replaced, a prefix of a form included.
        assert_eq!(
            without_subjects(
                "hint:     pick 1ed56b0\nhint:     pick 1ed56b0 words\nhint: typed words\nsome hook said this\nerror: could not commit staged changes. words\nRebasing (1/2) words\n"
            ),
            format!(
                "hint:     pick 1ed56b0\n{HIDDEN_LINE}\n{HIDDEN_LINE}\n{HIDDEN_LINE}\n{HIDDEN_LINE}\n{HIDDEN_LINE}\n"
            )
        );
    }

    #[test]
    fn a_conflict_line_passes_only_as_a_merge_conflict_in_a_path() {
        let label = "1a2b3c4 (Secret subject)";
        assert_eq!(
            without_subjects(&format!(
                "CONFLICT (content): Merge conflict in a b\n\
                 CONFLICT (add/add): Merge conflict in c\n\
                 CONFLICT (modify/delete): f deleted in HEAD and modified in {label}.  Version {label} of f left in tree.\n\
                 CONFLICT (rename/delete): g renamed to h in {label}, but deleted in HEAD.\n\
                 CONFLICT (file/directory): directory in the way of f from {label}; moving it to f~x instead.\n\
                 CONFLICT (rename/rename): a renamed to b in HEAD and to c in {label}.\n\
                 CONFLICT (modify/delete): Merge conflict in x\n\
                 CONFLICT (made up): Merge conflict in x\n\
                 CONFLICT (content): Merge conflict in \n"
            )),
            format!(
                "CONFLICT (content): Merge conflict in a b\n\
                 CONFLICT (add/add): Merge conflict in c\n\
                 CONFLICT (modify/delete)\n\
                 CONFLICT (rename/delete)\n\
                 CONFLICT (file/directory)\n\
                 CONFLICT (rename/rename)\n\
                 CONFLICT (modify/delete)\n\
                 {HIDDEN_LINE}\n\
                 CONFLICT (content)\n"
            )
        );
    }

    #[test]
    fn a_finished_run_says_so_after_git_clears_the_progress_line() {
        // Git clears the line with `\r\x1b[K`, or with spaces on a dumb terminal.
        assert_eq!(
            without_subjects(
                "Rebasing (2/2)\r\r\x1b[KSuccessfully rebased and updated refs/heads/main.\n"
            ),
            format!("Rebasing (2/2)\r\r{FINISHED}\n")
        );
        assert_eq!(
            without_subjects(
                "Rebasing (2/2)\r\r          \rSuccessfully rebased and updated refs/heads/main.\n"
            ),
            format!("Rebasing (2/2)\r\r          \r{FINISHED}\n")
        );
        // A cleared line is judged by what follows.
        assert_eq!(
            without_subjects("Rebasing (1/2)\r\x1b[Kwords\n"),
            format!("Rebasing (1/2)\r{HIDDEN_LINE}\n")
        );
    }

    #[test]
    fn line_splitting_lets_nothing_through() {
        // CRLF, no final newline, a tab, other control characters, invalid UTF-8 (already
        // U+FFFD), a very long line.
        assert_eq!(
            without_subjects("Auto-merging a\r\nzzz\r\n\tb\n\t\x01c\nwords\x0bAuto-merging d"),
            format!("Auto-merging a\r\n{HIDDEN_LINE}\n\tb\n\t\x01c\n{HIDDEN_LINE}")
        );
        assert_eq!(
            without_subjects("Could not apply 1a2b3c4\u{fffd}... words\nwords\tAuto-merging x\n"),
            format!("{HIDDEN_LINE}\n{HIDDEN_LINE}\n")
        );
        // After a `\r` a form carrying a path does not pass: a lock is named, the rest goes.
        assert_eq!(
            without_subjects(
                "Rebasing (1/2)\rAuto-merging x\nRebasing (1/2)\rfatal: Unable to create '/r/.git/index.lock': File exists.\n"
            ),
            format!(
                "Rebasing (1/2)\r{HIDDEN_LINE}\nRebasing (1/2)\rfatal: Unable to create 'index.lock': File exists.\n"
            )
        );
        let long = format!(
            "error: could not apply 1a2b3c4... {}\n",
            "w".repeat(1 << 20)
        );
        assert_eq!(
            without_subjects(&long),
            format!("error: could not apply 1a2b3c4... {NOT_SHOWN}\n")
        );
    }

    #[test]
    fn the_first_fragment_of_a_kept_tail_is_dropped() {
        assert_eq!(
            without_subjects(
                "Auto-merging a\n\n[GitPerseus: 12 bytes of Git's output were cut here]\nAuto-merging zqjv\nAuto-merging b\n"
            ),
            "Auto-merging a\n\n[GitPerseus: 12 bytes of Git's output were cut here]\nAuto-merging b\n"
        );
        // With nothing after the note, nothing is left to drop.
        assert_eq!(
            without_subjects("x\n[GitPerseus: 3 bytes of Git's output were cut here]\n"),
            format!("{HIDDEN_LINE}\n[GitPerseus: 3 bytes of Git's output were cut here]\n")
        );
    }

    /// Git's label for the commit being applied, `<id> (<subject>)`, and its other forms of
    /// a subject, put into every line shape Git prints in a rebase.
    fn shapes(s: &str) -> Vec<String> {
        let l = format!("1ed56b0 ({s})");
        vec![
            format!(
                "CONFLICT (modify/delete): f deleted in HEAD and modified in {l}.  Version {l} of f left in tree.\n"
            ),
            format!(
                "CONFLICT (modify/delete): f deleted in {l} and modified in HEAD.  Version HEAD of f left in tree.\n"
            ),
            format!("CONFLICT (rename/delete): a renamed to b in {l}, but deleted in HEAD.\n"),
            format!("CONFLICT (rename/delete): a renamed to b in HEAD, but deleted in {l}.\n"),
            format!(
                "CONFLICT (file/directory): directory in the way of f from {l}; moving it to f~x instead.\n"
            ),
            format!("CONFLICT (rename/rename): a renamed to b in HEAD and to c in {l}.\n"),
            format!(
                "CONFLICT (file location): a added in {l} inside a directory that was renamed in HEAD, suggesting it should perhaps be moved to b.\n"
            ),
            format!(
                "CONFLICT (file location): a renamed to b in {l}, inside a directory that was renamed in HEAD, suggesting it should perhaps be moved to c.\n"
            ),
            format!(
                "Auto-merging a b\nCONFLICT (content): Merge conflict in a b\nCould not apply 1ed56b0... {s}\n"
            ),
            format!(
                "Path updated: a added in {l} inside a directory that was renamed in HEAD; moving it to b.\n"
            ),
            format!("warning: Cannot merge binary files: f (HEAD vs. {l})\n"),
            format!(
                "Rebasing (2/5)\rRebasing (3/5)\rerror: could not apply 1ed56b0... {s}\nhint: Resolve all conflicts manually, mark them as resolved with\n"
            ),
            format!("Stopped at 1ed56b0...  {s}\n"),
            format!(
                "[detached HEAD 1ed56b0] {s}\n Date: Mon Dec 24 10:00:00 2026 +0100\n 1 file changed, 1 insertion(+)\n"
            ),
            format!("[main 1ed56b0] {s}\n"),
            format!("hint:     pick 1ed56b0 {s}\nhint: {s}\n"),
            format!("Rebasing (2/5)\r{s}\n"),
            format!("Rebasing (2/5)\r\x1b[K{s}\n"),
            format!(
                "x\n[GitPerseus: 9 bytes of Git's output were cut here]\n{s}\nAuto-merging f\n"
            ),
        ]
    }

    /// For random subjects and messages built from what could fool a filter (CR, tab,
    /// other control characters, the forms' own words, text shaped exactly like a line
    /// that passes), put into every line shape Git prints in a rebase, no secret run of 4
    /// or more characters is left. A message reaches Git's output only as a subject: its
    /// first line (a label) or its first paragraph joined by spaces (a summary); Git never
    /// prints a `\n` of it.
    #[test]
    fn no_run_of_a_subject_or_message_passes_whatever_it_holds() {
        let mut seed: u64 = 11;
        let mut next = |n: usize| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as usize % n
        };
        // Secret runs use letters none of Git's forms or the app's words hold together.
        const TRAPS: [&str; 22] = [
            "\r",
            "\t",
            "\x01",
            "\x0b",
            "\x1b[K",
            "\x1b[2K",
            " ",
            "] ",
            "... ",
            "...",
            ")",
            " (",
            "error: could not apply ",
            "Auto-merging ",
            "hint: ",
            "Rebasing (1/2)",
            "[detached HEAD 1a2b3c4] ",
            "\r\t",
            "\rAuto-merging x",
            "\rCONFLICT (content): Merge conflict in x",
            "Auto-merging x",
            "CONFLICT (content): Merge conflict in x",
        ];
        for round in 0..2000 {
            let mut secrets = Vec::new();
            let mut text = String::new();
            for _ in 0..1 + next(8) {
                match next(5) {
                    0 | 1 => {
                        let run: String = (0..4 + next(5))
                            .map(|_| ['q', 'z', 'j', 'w', 'k', 'v'][next(6)])
                            .collect();
                        text.push_str(&run);
                        secrets.push(run);
                    }
                    // Odd rounds are messages: lines and paragraphs.
                    2 if round % 2 == 1 => text.push_str(["\n", "\r\n", "\n\n"][next(3)]),
                    _ => text.push_str(TRAPS[next(TRAPS.len())]),
                }
            }
            let first_line = text.split('\n').next().unwrap_or_default().to_string();
            let paragraph = text
                .split("\n\n")
                .next()
                .unwrap_or_default()
                .split('\n')
                .collect::<Vec<_>>()
                .join(" ");
            for subject in [first_line, paragraph] {
                // Only the runs the subject holds can leak from it.
                let held: Vec<&String> = secrets
                    .iter()
                    .filter(|s| subject.contains(s.as_str()))
                    .collect();
                for shape in shapes(&subject) {
                    let shown = without_subjects(&shape);
                    for secret in &held {
                        assert!(!shown.contains(secret.as_str()), "{shape:?} gave {shown:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn one_ssh_command_carries_batch_mode_and_the_identity_each_when_given() {
        let id = "-o 'IdentityFile=\"/k\"'";
        assert_eq!(ssh_command_value(true, None), "ssh -o BatchMode=yes");
        assert_eq!(ssh_command_value(false, Some(id)), format!("ssh {id}"));
        assert_eq!(
            ssh_command_value(true, Some(id)),
            format!("ssh -o BatchMode=yes {id}")
        );
    }

    #[tokio::test]
    async fn held_gc_reaches_git_through_the_environment() {
        let base: HashMap<String, String> = [
            ("GIT_CONFIG_COUNT", "1"),
            ("GIT_CONFIG_KEY_0", "user.name"),
            ("GIT_CONFIG_VALUE_0", "x"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
        let env: HashMap<_, _> =
            child_env(&base, &[], Path::new("/ask"), vec![], vec![], true, vec![])
                .into_iter()
                .collect();
        assert_eq!(env["GIT_CONFIG_KEY_0"], "user.name");
        assert_eq!(env["GIT_CONFIG_VALUE_0"], "x");
        assert_eq!(env["GIT_CONFIG_KEY_1"], "gc.auto");
        assert_eq!(env["GIT_CONFIG_VALUE_1"], "0");
        assert_eq!(env["GIT_CONFIG_KEY_2"], "maintenance.auto");
        assert_eq!(env["GIT_CONFIG_VALUE_2"], "false");
        assert_eq!(env["GIT_CONFIG_COUNT"], "3");

        let dir = tempfile::tempdir().unwrap();
        // Built from nothing: no GIT_CONFIG_COUNT of this process's.
        let vars = crate::test_env::git_env(dir.path());
        let oplog = Arc::new(OpLog::new(|_| {}));
        let runner = GitRunner::new(
            platform::locate_git().unwrap(),
            EnvSource::fixed(vars),
            oplog.clone(),
            None,
            None,
        );
        let mut cmd = GitCmd::new(["config", "--get", "gc.auto"]);
        cmd.hold_gc = true;
        let context = PromptContext {
            op_id: None,
            operation: crate::prompt::PromptOperation::OtherGitCommand,
            asker: PromptAsker::Repository {
                id: 1,
                name: "x".into(),
            },
        };
        let out = runner
            .run(dir.path(), cmd, context, &CancelToken::new())
            .await
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim_end(), "0");
        let entry = oplog.list().pop().unwrap();
        assert_eq!(entry.command, "git config --get gc.auto");
        assert_eq!(entry.repo, Some(1));
    }

    /// The remove list is compared as the system compares names: with case on Unix, without
    /// it on Windows, entries and prefixes alike.
    #[test]
    fn the_remove_list_is_compared_as_the_system_compares_names() {
        let remove = ["SSLKEYLOGFILE", "GIT_CONFIG_KEY_*"];
        assert!(is_removed("SSLKEYLOGFILE", &remove));
        assert!(is_removed("GIT_CONFIG_KEY_0", &remove));
        assert!(!is_removed("SSLKEYLOG", &remove));
        let folded = cfg!(windows);
        assert_eq!(is_removed("SslKeyLogFile", &remove), folded);
        assert_eq!(is_removed("git_config_key_3", &remove), folded);
        assert_eq!(is_removed("SSLKEYLOGFILE", &["sslkeylogfile"]), folded);
    }

    /// A run refused before Git starts (Windows' hooks folder) fails with its sentence and
    /// writes it to the operation log, as a run that could not start does.
    #[tokio::test]
    async fn a_run_refused_before_git_starts_is_logged() {
        let dir = tempfile::tempdir().unwrap();
        let oplog = Arc::new(OpLog::new(|_| {}));
        let runner = GitRunner::new(
            platform::locate_git().unwrap(),
            EnvSource::fixed(crate::test_env::git_env(dir.path())),
            oplog.clone(),
            None,
            None,
        );
        let mut cmd = GitCmd::new(["fetch", "origin"]);
        let sentence = "GitPerseus's empty hooks folder is not empty: C:\\x\\hooks";
        cmd.refusal = Some(sentence.to_string());
        let context = PromptContext {
            op_id: None,
            operation: crate::prompt::PromptOperation::Fetch,
            asker: PromptAsker::Repository {
                id: 1,
                name: "x".into(),
            },
        };
        let err = runner
            .run(dir.path(), cmd, context, &CancelToken::new())
            .await
            .unwrap_err();
        assert_eq!(err.message, sentence);
        assert!(err.log_entry.is_some());
        let entry = oplog.list().pop().unwrap();
        assert_eq!(entry.command, "git fetch origin");
        assert_eq!(entry.exit_code, None);
        assert_eq!(entry.output, sentence);
    }

    #[tokio::test]
    async fn a_run_past_its_output_limit_is_ended_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let oplog = Arc::new(OpLog::new(|_| {}));
        let runner = GitRunner::new(
            platform::locate_git().unwrap(),
            EnvSource::fixed(crate::test_env::git_env(dir.path())),
            oplog.clone(),
            None,
            None,
        );
        let context = || PromptContext {
            op_id: None,
            operation: crate::prompt::PromptOperation::OtherGitCommand,
            asker: PromptAsker::Repository {
                id: 1,
                name: "x".into(),
            },
        };
        // `git help -a` prints far more than 64 bytes.
        let mut cmd = GitCmd::new(["help", "-a"]);
        cmd.unlogged = true;
        cmd.max_stdout = Some(64);
        let out = runner
            .run(dir.path(), cmd, context(), &CancelToken::new())
            .await
            .unwrap();
        assert!(out.stdout_cut);
        assert!(out.stdout.is_empty());
        // No limit: everything, as before.
        let mut cmd = GitCmd::new(["help", "-a"]);
        cmd.unlogged = true;
        let out = runner
            .run(dir.path(), cmd, context(), &CancelToken::new())
            .await
            .unwrap();
        assert!(!out.stdout_cut);
        assert!(out.stdout.len() > 64);
    }

    #[test]
    fn stderr_is_split_at_newlines_and_carriage_returns() {
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = seen.clone();
        let mut lines = LineSplitter::new(Some(Box::new(move |l| {
            sink.lock().unwrap().push(l.to_string())
        })));
        lines.push(b"Counting: 1%\rCount");
        lines.push(b"ing: 100%\r\nfatal: x");
        lines.finish();
        assert_eq!(
            *seen.lock().unwrap(),
            ["Counting: 1%", "Counting: 100%", "fatal: x"]
        );
    }

    #[test]
    fn a_line_longer_than_64_kib_is_not_delivered() {
        // A piece of a long line could end inside a secret, and redaction would then
        // miss what is left of it; so a line that outgrows the limit is not delivered.
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = seen.clone();
        let mut lines = LineSplitter::new(Some(Box::new(move |l| {
            sink.lock().unwrap().push(l.to_string())
        })));
        let mut long = vec![b'x'; MAX_LINE_BYTES - 10];
        long.extend_from_slice(b"https://me:hunter2@example.com/r");
        long.extend_from_slice(&[b'y'; 100_000]);
        for chunk in long.chunks(10_000) {
            lines.push(chunk);
        }
        assert!(seen.lock().unwrap().is_empty());
        assert!(lines.pending.len() < MAX_LINE_BYTES);
        lines.push(b" still the long line\nnext\r");
        lines.push(b"last");
        lines.finish();
        assert_eq!(*seen.lock().unwrap(), ["next", "last"]);
    }

    #[test]
    fn kept_stderr_is_capped_to_its_head_and_tail_with_one_note() {
        let mut small = CappedBytes::new();
        small.push(b"fatal: x\n");
        assert_eq!(small.into_string(), "fatal: x\n");

        // Lines of 1 KiB; the cut falls between lines, so nothing more goes.
        let line = |c: u8| {
            let mut l = vec![c; 1023];
            l.push(b'\n');
            l
        };
        let mut big = CappedBytes::new();
        for _ in 0..STDERR_HEAD_BYTES / 1024 {
            big.push(&line(b'h'));
        }
        for _ in 0..5 * 1024 {
            big.push(&line(b'm'));
        }
        for _ in 0..STDERR_TAIL_BYTES / 1024 - 1 {
            big.push(&line(b't'));
        }
        big.push(&[b't'; 1015]);
        big.push(b"fatal: x\n");
        let text = big.into_string();
        let cut = 5 * 1024 * 1024;
        let note = format!("\n[GitPerseus: {cut} bytes of Git's output were cut here]\n");
        assert_eq!(text.matches("were cut here").count(), 1);
        assert!(text.starts_with(&String::from_utf8(line(b'h')).unwrap()));
        assert!(text[STDERR_HEAD_BYTES..].starts_with(&note));
        assert!(text.ends_with(&format!("{}fatal: x\n", "t".repeat(1015))));
        assert_eq!(
            text.len(),
            STDERR_HEAD_BYTES + note.len() + STDERR_TAIL_BYTES
        );
    }

    #[test]
    fn kept_stderr_is_cut_only_at_line_ends_so_a_secret_across_a_cut_is_redacted() {
        // A URL with credentials, and a registered secret, each straddling one of the
        // two cuts. The partial lines at the cuts go, so redaction sees no half secret.
        let url = b"https://me:hunter2@example.com/r";
        let mut big = CappedBytes::new();
        big.push(b"first line\n");
        big.push(&vec![b'h'; STDERR_HEAD_BYTES - 11 - 10]);
        big.push(url);
        big.push(b"\n");
        big.push(&vec![b'm'; 3 * 1024 * 1024]);
        // The tail kept starts 12 bytes into this secret.
        big.push(b"token-b11-registered-secret\n");
        big.push(&vec![b't'; STDERR_TAIL_BYTES - 26]);
        big.push(b"\nfatal: x\n");
        let text = big.into_string();
        let shown = scrub_for_test(&text, "token-b11-registered-secret");
        for part in ["me:", "hunter", "unter2", "secret", "registered", "b11"] {
            assert!(!shown.contains(part), "{part} reached the text");
        }
        assert!(shown.starts_with("first line\n\n[GitPerseus: "));
        assert!(shown.ends_with("\nfatal: x\n"));
        assert_eq!(shown.matches("were cut here").count(), 1);
    }

    /// `text` as the log and an error show it, with `secret` registered.
    fn scrub_for_test(text: &str, secret: &str) -> String {
        let log = crate::oplog::OpLog::new(|_| {});
        log.add_redaction(secret.to_string());
        log.redact(text)
    }

    // Unix only: a macOS key path, run through `/bin/sh`.
    #[cfg(unix)]
    #[test]
    fn the_identity_survives_the_shell_and_ssh_with_a_space_in_its_path() {
        let key = Path::new(
            "/Users/me/Library/Application Support/com.gitperseus.app/ssh/perseus_ed25519",
        );
        let identity = identity_option(key).unwrap();
        for batch in [false, true] {
            let command = ssh_command_value(batch, Some(&identity));
            // As Git runs it: through `sh -c`, with ssh's own arguments after. `-G` prints
            // the configuration and connects nowhere; `-F /dev/null` reads no configuration.
            let out = std::process::Command::new("/bin/sh")
                .arg("-c")
                .arg(format!("{command} -G -F /dev/null github.com"))
                .stdin(Stdio::null())
                .output()
                .unwrap();
            let printed = String::from_utf8_lossy(&out.stdout);
            let files: Vec<&str> = printed
                .lines()
                .filter_map(|l| l.strip_prefix("identityfile "))
                .collect();
            assert_eq!(files, [key.to_str().unwrap()], "{printed}");
            let batch_mode = if batch { "yes" } else { "no" };
            assert!(
                printed
                    .lines()
                    .any(|l| l == format!("batchmode {batch_mode}")),
                "{printed}"
            );
        }
    }

    #[test]
    fn a_path_the_quoting_cannot_carry_gets_no_identity() {
        for bad in [
            "/a'b/k",
            "/a\"b/k",
            "/a\\b/k",
            "/a%d/k",
            "/a$HOME/k",
            "/a\nb/k",
            "rel/k",
        ] {
            assert_eq!(identity_option(Path::new(bad)), None, "{bad}");
        }
    }

    /// macOS keeps its rule exactly: a backtick (literal inside the shell's single quotes)
    /// and a path starting `//` still get the identity on Unix; only Windows refuses them.
    #[cfg(unix)]
    #[test]
    fn unix_keeps_its_identity_rule_unchanged() {
        for good in ["/a`b/k", "//srv/k", "/a b/c/k"] {
            assert_eq!(
                identity_option(Path::new(good)),
                Some(format!("-o 'IdentityFile=\"{good}\"'")),
                "{good}"
            );
        }
    }

    /// The Windows key path, written with `/` as `shell_word_path` writes it there, passes
    /// the Windows rule and survives the shell and ssh's own reading as one path, its space
    /// included (run here through this system's `sh` and `ssh`, the same quoting).
    #[cfg(unix)]
    #[test]
    fn a_windows_key_path_is_offered_with_forward_slashes() {
        let text = "C:/Users/a b/AppData/Local/com.gitperseus.app/ssh/perseus_ed25519";
        assert!(crate::platform::windows_identity_path_allowed(text));
        let command = ssh_command_value(true, Some(&identity_word(text)));
        let out = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(format!("{command} -G -F /dev/null github.com"))
            .stdin(Stdio::null())
            .output()
            .unwrap();
        let printed = String::from_utf8_lossy(&out.stdout);
        let files: Vec<&str> = printed
            .lines()
            .filter_map(|l| l.strip_prefix("identityfile "))
            .collect();
        assert_eq!(files, [text], "{printed}");
    }

    /// On Unix variable names keep their case: a lower-case `git_dir` is another variable
    /// there and is passed on (Windows drops it, see `platform::env_name_key`).
    #[cfg(unix)]
    #[test]
    fn unix_compares_variable_names_with_case() {
        let base: HashMap<String, String> = [("git_dir", "/x"), ("GIT_DIR", "/y")]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let env: HashMap<_, _> =
            child_env(&base, &[], Path::new("/ask"), vec![], vec![], false, vec![])
                .into_iter()
                .collect();
        assert_eq!(env.get("git_dir").map(String::as_str), Some("/x"));
        assert!(!env.contains_key("GIT_DIR"));
    }

    #[test]
    fn only_github_ssh_addresses_count_and_an_own_ssh_command_is_seen() {
        let none = HashMap::new();
        assert!(is_github_ssh("git@github.com:o/r.git"));
        assert!(is_github_ssh("ssh://git@github.com/o/r"));
        for other in [
            "https://github.com/o/r.git",
            "git@gitlab.com:o/r.git",
            "github:o/r",
            "file:///tmp/x",
        ] {
            assert!(!is_github_ssh(other), "{other}");
        }
        assert!(!own_ssh_command(&none, &[]));
        for var in ["GIT_SSH_COMMAND", "GIT_SSH"] {
            let own: HashMap<String, String> = [(var.to_string(), "ssh".to_string())].into();
            assert!(own_ssh_command(&own, &[]), "{var}");
        }
        let args = strings(&["-c", "core.sshCommand=ssh -v", "fetch"]);
        assert!(own_ssh_command(&none, &args));
    }
}
