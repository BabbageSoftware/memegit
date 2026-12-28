//! The active remote is read from the repository's own configuration only: a value in the
//! global configuration is not the person's choice for this repository, and does not
//! refuse the undo of a choice. Its own test binary: it points this process's
//! `GIT_CONFIG_GLOBAL` at the test's file, so the core's in-process reads see it, and no
//! other test may share that.

mod common;

use common::{TestRepo, undo_newest};
use perseus_core::read::refs;
use perseus_core::read::upstream::home_remote;

#[tokio::test(flavor = "current_thread")]
async fn a_global_value_is_not_the_active_remote_and_does_not_refuse_the_undo() {
    // Its in-process reads read this process's environment, set below.
    let repo = TestRepo::new().reading_process_config();
    repo.write("a.txt", b"base\n");
    repo.commit("base");
    let env = repo.clean_env();
    // SAFETY: the only test in this binary, set before anything reads the environment.
    unsafe {
        for key in [
            "GIT_CONFIG_GLOBAL",
            "GIT_CONFIG_NOSYSTEM",
            "HOME",
            "XDG_CONFIG_HOME",
        ] {
            std::env::set_var(key, &env[key]);
        }
    }
    for name in ["a", "origin"] {
        repo.git(&["remote", "add", name, "https://github.com/o/r.git"]);
    }
    repo.git(&["config", "--global", "perseus.activeRemote", "a"]);
    // Nor does the key of the app before its rename (memegit), read while the new key is
    // absent from the repository's own configuration.
    repo.git(&["config", "--global", "memegit.activeRemote", "a"]);

    assert_eq!(
        refs::list(&repo.repo()).unwrap().active_remote.as_deref(),
        Some("origin")
    );
    // The remote a first push and pull requests default to agrees.
    assert_eq!(
        home_remote(&repo.repo(), Some("main")).unwrap().as_deref(),
        Some("origin")
    );
    let (writer, _) = repo.writer();

    writer.remote_set_active("a").await.unwrap();
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    undo_newest(&writer).await.unwrap();
    assert!(!repo.try_git(&["config", "--local", "--get", "perseus.activeRemote"]));
    assert_eq!(
        repo.git(&["config", "--global", "perseus.activeRemote"]),
        "a"
    );
    assert_eq!(
        refs::list(&repo.repo()).unwrap().active_remote.as_deref(),
        Some("origin")
    );
}
