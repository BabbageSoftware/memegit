//! What a run that talks to a server (a fetch, a push, a clone) is started with, decided by
//! the core just before the run, in the same turn: settings that go last on its command
//! line, arguments its kind needs, variables removed from its environment, and whether its
//! prompt token is marked for the GitHub sign-in. Every such run is built as
//! `net_plan(…).await.apply(cmd)`.
//!
//! For now every plan is plain: nothing is added, nothing removed, no sign-in, so every run
//! is started exactly as before (`tests/net_runs.rs` pins their command lines).

use std::path::Path;

use crate::write::{GitCmd, GitRunner};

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

/// What a run that talks to a server is started with. In this task always plain: no settings, no arguments, nothing removed, `sign_in: false`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NetPlan {
    /// Settings (`key`, `value`) placed on the command line after every setting the command
    /// already carries, so they win: Git takes the last value of a key.
    pub config: Vec<(String, String)>,
    /// Arguments the run's kind needs, placed before the command's `--`.
    pub args: Vec<String>,
    /// Variables removed from the run's environment.
    pub env_remove: Vec<String>,
    /// The run's prompt token is marked "sign-in". Not carried by [`NetPlan::apply`] yet:
    /// the runner has no such mark until the sign-in task adds it.
    pub sign_in: bool,
}

/// The plan for a `run` to `target`, from the repository at `repo_dir` (`None` for a clone,
/// which has no repository yet), started by `runner`. Always plain for now.
pub async fn net_plan(
    runner: &GitRunner,
    repo_dir: Option<&Path>,
    run: NetRun,
    target: NetTarget<'_>,
) -> NetPlan {
    // Nothing decides yet: the sign-in reads these.
    let _ = (runner, repo_dir, run, target);
    NetPlan::default()
}

impl NetPlan {
    /// `cmd` started as this plan says: each setting as `-c key=value` after the command's
    /// own leading `-c` settings (the last place a setting can go, so it wins), each
    /// argument just before the first `--` (at the end when there is none), and the
    /// variables to remove added to [`GitCmd::env_remove`]. A plain plan returns `cmd`
    /// unchanged.
    pub fn apply(self, mut cmd: GitCmd) -> GitCmd {
        let NetPlan {
            config,
            args,
            env_remove,
            sign_in: _,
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
