//! The undo of an added remote looks only at the repository's own configuration, as
//! `git remote remove` changes only that: a setting naming the remote in the global
//! configuration does not refuse it. Its own test binary: it points this process's
//! `GIT_CONFIG_GLOBAL` at the test's file, so the core's in-process reads see it, and no
//! other test may share that.

mod common;

use common::{TestRepo, undo_newest};

#[tokio::test(flavor = "current_thread")]
async fn a_global_setting_naming_the_remote_does_not_refuse_its_undo() {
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
    repo.git(&["config", "--global", "branch.main.remote", "origin"]);
    repo.git(&["config", "--global", "branch.main.pushRemote", "origin"]);
    repo.git(&["config", "--global", "remote.pushDefault", "origin"]);

    let (writer, _) = repo.writer();
    writer
        .remote_add("origin", "https://github.com/o/r.git")
        .await
        .unwrap();
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.git(&["remote"]), "");
    assert_eq!(
        repo.git(&["config", "--global", "branch.main.remote"]),
        "origin"
    );
    assert_eq!(
        repo.git(&["config", "--global", "remote.pushDefault"]),
        "origin"
    );
}
