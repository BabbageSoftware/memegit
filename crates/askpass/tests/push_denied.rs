//! A push GitHub refuses for want of permission, through `RepoWriter::push`: the app's
//! sentence exactly, with nothing of Git's or the server's, even when Git exits with 1 and
//! prints the ref's status line.
//!
//! No Git command here can reach a network host: `git` is a wrapper script that stands in
//! for every `push` (it raises Git's question with `git credential fill`, which contacts
//! nothing, prints what GitHub's refusal prints and exits 1); every other command is the
//! real Git, with `GIT_ALLOW_PROTOCOL=file`. The remote's address reads as GitHub only so
//! the run is a sign-in run. The token is a made-up string.
//!
//! Unix only: the wrapper is a `#!/bin/sh` script, which Windows cannot start as a program.

#![cfg(unix)]

#[path = "../../core/tests/common/mod.rs"]
mod common;

use std::sync::Arc;

use common::{TestRepo, write_executable};
use perseus_core::ErrorKind;
use perseus_core::github::Secret;
use perseus_core::oplog::OpLog;
use perseus_core::platform::{GitLocation, locate_git};
use perseus_core::prompt::PromptHub;
use perseus_core::write::runner::PUSH_DENIED;
use perseus_core::write::{CancelToken, EnvSource, GitRunner, RepoWriter};

const HELPER: &str = env!("CARGO_BIN_EXE_perseus-askpass");

/// Made up; never a real token.
const TOKEN: &str = "gho_madeUpPushDeniedToken0123456789ABCD";

#[test]
fn a_denied_push_that_exits_1_with_a_status_line_says_the_sentence_alone() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.commit("a");
    repo.git(&["remote", "add", "origin", "https://github.com/o/r"]);
    repo.git(&["config", "branch.main.remote", "origin"]);
    repo.git(&["config", "branch.main.merge", "refs/heads/main"]);
    let dir = tempfile::tempdir().unwrap();
    let real = locate_git().unwrap();
    let wrapper = dir.path().join("git");
    write_executable(
        &wrapper,
        &format!(
            "#!/bin/sh\ncase \" $* \" in *\" push \"*)\n\
             printf 'protocol=https\\nhost=github.com\\nusername=x-access-token\\n\\n' | '{real}' credential fill > /dev/null\n\
             echo 'remote: Permission to o/r.git denied to someone.' >&2\n\
             printf 'To https://github.com/o/r\\n!\\trefs/heads/main:refs/heads/main\\t[remote rejected] (the server says no)\\nDone\\n'\n\
             exit 1;;\nesac\nexec '{real}' \"$@\"\n",
            real = real.path.display()
        ),
    );
    let hub = PromptHub::start(&dir.path().join("p"), |_| {}).unwrap();
    hub.use_sign_in(|| Some(Secret::new(TOKEN.to_string())));
    let oplog = Arc::new(OpLog::new(|_| {}));
    let runner = GitRunner::new(
        GitLocation {
            path: wrapper,
            version: real.version,
        },
        EnvSource::fixed(repo.clean_env()),
        oplog.clone(),
        Some(HELPER.into()),
        Some(hub.clone()),
    );
    let writer = RepoWriter::new(repo.repo(), Arc::new(runner), 1);
    let err = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(writer.push(None, None, None, None, |_| {}, &CancelToken::new()))
        .unwrap_err();
    hub.shutdown();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert_eq!(err.message, PUSH_DENIED);
    assert_eq!(err.detail, None, "nothing of Git's or the server's");
    assert!(err.log_entry.is_some());
    assert!(!format!("{err:?}").contains(TOKEN));
}
