//! Renaming a remote, changing its address and removing it: the writes, their steps and
//! undo, the refusals made before Git runs, the look the removal dialog takes, and the
//! addresses the references read gives for the tips. Nothing here contacts a server:
//! every remote is configuration and references written in place.

use crate::common::{TestRepo, newest, undo_newest};
use memegit_core::oplog::OpLog;
use memegit_core::read::refs::{self, RemoteAddress};
use memegit_core::steps::{CannotUndo, StepKind, UndoState};
use memegit_core::write::RepoWriter;
use memegit_core::write::remote_manage::{self, RemoteLook, STALE};

const URL: &str = "https://github.com/o/r.git";

/// A refused call: its two arguments, what the repository gets first, and the refusal.
type Case<'a> = (&'a str, &'a str, &'a dyn Fn(&TestRepo), String);

/// A repository on `main` with one commit and remote `origin` (a GitHub address) whose
/// branches `main` and `feat` and symbolic `HEAD` are there as if fetched; `main` tracks
/// `origin/main`. Returns the repository and the commit.
fn with_origin() -> (TestRepo, String) {
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    let commit = repo.commit("first");
    repo.git(&["remote", "add", "origin", URL]);
    repo.git(&["update-ref", "refs/remotes/origin/main", &commit]);
    repo.git(&["update-ref", "refs/remotes/origin/feat", &commit]);
    repo.git(&[
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/main",
    ]);
    repo.git(&["config", "branch.main.remote", "origin"]);
    repo.git(&["config", "branch.main.merge", "refs/heads/main"]);
    (repo, commit)
}

/// Every reference with its target (`refname objectname symref`), one per line.
fn all_refs(repo: &TestRepo) -> String {
    repo.git(&[
        "for-each-ref",
        "--format=%(refname) %(objectname) %(symref)",
    ])
}

/// The repository's own configuration, as `git config --list --local` prints it.
fn local_config(repo: &TestRepo) -> String {
    repo.git(&["config", "--list", "--local"])
}

/// Every command and output in the operation log, as one text.
fn logged(oplog: &OpLog) -> String {
    oplog
        .list()
        .iter()
        .map(|e| format!("{}\n{}\n", e.command, e.output))
        .collect()
}

/// The newest step is `kind`, failed, and changed nothing.
fn assert_changed_nothing(writer: &RepoWriter, kind: StepKind) {
    let step = newest(writer);
    assert_eq!(step.kind, kind);
    assert!(!step.ok, "{step:?}");
    assert_eq!(
        step.undo,
        UndoState::Cannot(CannotUndo::NothingToUndo),
        "{step:?}"
    );
}

/// The refusal of the undo the newest step's undo plan shows.
async fn undo_refusal(writer: &RepoWriter) -> String {
    writer
        .undo_plan()
        .await
        .unwrap()
        .refusal
        .expect("a refusal")
}

fn look(repo: &TestRepo, name: &str) -> RemoteLook {
    remote_manage::look(&repo.repo(), name).unwrap()
}

// ----- the references read -----

#[test]
fn the_references_read_gives_each_remote_its_address_cut_of_secrets() {
    let repo = TestRepo::new();
    for (name, url) in [
        ("a-plain", "https://github.com/o/r.git"),
        ("b-token", "https://ghp_zq9@github.com/o/r.git"),
        ("c-password", "https://u:p4ss@github.com/o/r.git"),
        ("d-scp", "git@github.com:o/r.git"),
        ("e-ssh", "ssh://git@github.com/o/r.git"),
        ("f-query", "https://github.com/o/r.git?private_token=zq9"),
        ("g-scp-password", "git:zq9@github.com:o/r.git"),
        ("h-ssh-user", "ssh://deploy@example.com/r.git"),
    ] {
        repo.git(&["remote", "add", name, url]);
    }
    repo.git(&[
        "config",
        "remote.a-plain.pushurl",
        "git@github.com:o/push.git",
    ]);
    repo.git(&[
        "config",
        "remote.i-no-url.fetch",
        "+refs/heads/*:refs/remotes/i-no-url/*",
    ]);
    let read = refs::list(&repo.repo()).unwrap();
    // `holds_secret`: the stored address holds a password or token, which the one shown
    // leaves out (a change of address removes it).
    let address = |name: &str, address: Option<&str>, separate_push: bool, holds_secret: bool| {
        RemoteAddress {
            name: name.into(),
            address: address.map(str::to_string),
            separate_push,
            holds_secret,
            drops_user: false,
        }
    };
    assert_eq!(
        read.remote_addresses,
        [
            address("a-plain", Some("https://github.com/o/r.git"), true, false),
            address("b-token", Some("https://github.com/o/r.git"), false, true),
            address(
                "c-password",
                Some("https://github.com/o/r.git"),
                false,
                true
            ),
            address("d-scp", Some("git@github.com:o/r.git"), false, false),
            address("e-ssh", Some("ssh://git@github.com/o/r.git"), false, false),
            address("f-query", Some("https://github.com/o/r.git"), false, true),
            address("g-scp-password", Some("github.com:o/r.git"), false, true),
            RemoteAddress {
                // A user name that is no secret, which a change of address drops.
                drops_user: true,
                ..address("h-ssh-user", Some("ssh://example.com/r.git"), false, false)
            },
            address("i-no-url", None, false, false),
        ]
    );
    let shown = format!("{read:?}");
    for secret in ["zq9", "p4ss", "u:", "deploy"] {
        assert!(!shown.contains(secret), "{secret} in {shown}");
    }
}

// ----- rename -----

#[tokio::test(flavor = "current_thread")]
async fn rename_moves_the_branches_and_upstreams_and_undo_moves_them_back() {
    let (repo, commit) = with_origin();
    repo.git(&["config", "branch.main.pushRemote", "origin"]);
    let (writer, _) = repo.writer();
    let before_refs = all_refs(&repo);
    let before_config = local_config(&repo);

    writer.remote_rename("origin", "up").await.unwrap();
    let step = newest(&writer);
    assert_eq!(step.kind, StepKind::RemoteRename);
    assert_eq!(step.title, "Rename remote origin to up");
    assert_eq!(step.undo, UndoState::CanBeUndone);
    assert_eq!(
        step.main_command.as_deref(),
        Some("git remote rename -- origin up")
    );
    assert_eq!(repo.git(&["rev-parse", "refs/remotes/up/main"]), commit);
    assert_eq!(repo.git(&["rev-parse", "refs/remotes/up/feat"]), commit);
    assert!(!repo.try_git(&[
        "rev-parse",
        "--verify",
        "--quiet",
        "refs/remotes/origin/main"
    ]));
    assert_eq!(repo.git(&["config", "branch.main.remote"]), "up");
    assert_eq!(repo.git(&["config", "branch.main.pushRemote"]), "up");
    assert_eq!(repo.git(&["remote", "get-url", "up"]), URL);
    let read = refs::list(&repo.repo()).unwrap();
    assert_eq!(read.remote_names, ["up"]);
    assert_eq!(read.active_remote.as_deref(), Some("up"));

    undo_newest(&writer).await.unwrap();
    assert_eq!(all_refs(&repo), before_refs);
    assert_eq!(local_config(&repo), before_config);
}

#[tokio::test(flavor = "current_thread")]
async fn the_active_remote_follows_the_rename_and_undo_puts_the_choice_back() {
    // Chosen by the key: the key follows.
    let (repo, _) = with_origin();
    repo.git(&["remote", "add", "fork", "https://github.com/f/r.git"]);
    repo.git(&["config", "memegit.activeRemote", "origin"]);
    let (writer, _) = repo.writer();
    writer.remote_rename("origin", "zz").await.unwrap();
    assert_eq!(repo.git(&["config", "memegit.activeRemote"]), "zz");
    assert_eq!(
        refs::list(&repo.repo()).unwrap().active_remote.as_deref(),
        Some("zz")
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.git(&["config", "memegit.activeRemote"]), "origin");

    // Active by the default (origin): the new name is written so it stays active.
    let (repo, _) = with_origin();
    repo.git(&["remote", "add", "fork", "https://github.com/f/r.git"]);
    let (writer, _) = repo.writer();
    writer.remote_rename("origin", "zz").await.unwrap();
    assert_eq!(repo.git(&["config", "memegit.activeRemote"]), "zz");
    undo_newest(&writer).await.unwrap();
    assert!(!repo.try_git(&["config", "memegit.activeRemote"]));
    assert_eq!(
        refs::list(&repo.repo()).unwrap().active_remote.as_deref(),
        Some("origin")
    );

    // A remote that is not active, renamed to origin, does not take the active one's place.
    let repo = TestRepo::new();
    repo.git(&["remote", "add", "fork", "https://github.com/f/r.git"]);
    repo.git(&["remote", "add", "upstream", "https://github.com/u/r.git"]);
    let (writer, _) = repo.writer();
    writer.remote_rename("upstream", "origin").await.unwrap();
    assert_eq!(
        refs::list(&repo.repo()).unwrap().active_remote.as_deref(),
        Some("fork")
    );
    undo_newest(&writer).await.unwrap();
    assert!(!repo.try_git(&["config", "memegit.activeRemote"]));
    assert_eq!(
        refs::list(&repo.repo()).unwrap().remote_names,
        ["fork", "upstream"]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_a_rename_that_rewrote_an_active_remote_it_cannot_restore_refuses_in_words() {
    // memegit gives back to Git only one value naming a configured remote; any other
    // earlier setting (several values, or one naming no remote) stops the undo, and the
    // key is left as the rename left it.
    let refusal = "Before this step, memegit.activeRemote was set by hand in a way memegit does \
                   not put back; this step cannot be undone.";
    for earlier in [&["fork", "origin"][..], &["nope"][..]] {
        let (repo, _) = with_origin();
        repo.git(&["remote", "add", "fork", "https://github.com/f/r.git"]);
        for value in earlier {
            repo.git(&["config", "--add", "memegit.activeRemote", value]);
        }
        let (writer, _) = repo.writer();
        writer.remote_rename("origin", "zz").await.unwrap();
        assert_eq!(
            repo.git(&["config", "memegit.activeRemote"]),
            "zz",
            "{earlier:?}"
        );
        assert_eq!(undo_refusal(&writer).await, refusal, "{earlier:?}");
        assert!(undo_newest(&writer).await.is_err());
        assert_eq!(repo.git(&["config", "memegit.activeRemote"]), "zz");
        assert_eq!(
            refs::list(&repo.repo()).unwrap().remote_names,
            ["fork", "zz"]
        );
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_rename_is_refused_in_words_and_changes_nothing() {
    let cases: Vec<Case<'_>> = vec![
        (
            "nope",
            "x",
            &|_| {},
            "There is no remote named \"nope\".".into(),
        ),
        ("origin", "origin", &|_| {}, "The name is unchanged.".into()),
        (
            "origin",
            "fork",
            &|r| {
                r.git(&["remote", "add", "fork", URL]);
            },
            "A remote named \"fork\" already exists.".into(),
        ),
        (
            "origin",
            "Origin",
            &|_| {},
            "\"Origin\" differs from \"origin\" only in letter case, which Git cannot rename \
             a remote to. Choose another name."
                .into(),
        ),
        (
            "origin",
            "a]b",
            &|_| {},
            "\"a]b\" is not a valid remote name: use letters, digits, \".\", \"_\" and \"-\"."
                .into(),
        ),
        (
            "origin",
            "up",
            &|r| {
                let id = r.git(&["rev-parse", "HEAD"]);
                r.git(&["update-ref", "refs/remotes/up/stray", &id]);
            },
            "There are branches under refs/remotes/up/ already; the branches of origin \
             cannot move there."
                .into(),
        ),
        (
            "origin",
            "up",
            &|r| {
                r.git(&[
                    "config",
                    "--add",
                    "remote.origin.fetch",
                    "+refs/tags/*:refs/tags/*",
                ]);
            },
            "The branches of origin would not follow the rename: its fetch setting \
             (remote.origin.fetch) was changed by hand, and Git renames only the usual one. \
             Rename it with git remote rename."
                .into(),
        ),
    ];
    for (old, new, prepare, message) in cases {
        let (repo, _) = with_origin();
        prepare(&repo);
        let (before_refs, before_config) = (all_refs(&repo), local_config(&repo));
        let (writer, _) = repo.writer();
        let err = writer.remote_rename(old, new).await.unwrap_err();
        assert_eq!(err.message, message, "{old} -> {new}");
        assert_eq!(all_refs(&repo), before_refs, "{old} -> {new}");
        assert_eq!(local_config(&repo), before_config, "{old} -> {new}");
        assert_changed_nothing(&writer, StepKind::RemoteRename);
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_remote_outside_this_repositorys_settings_or_starting_with_a_dash_is_refused() {
    let (repo, _) = with_origin();
    std::fs::write(
        repo.isolation_env()
            .iter()
            .find(|(k, _)| k == "GIT_CONFIG_GLOBAL")
            .map(|(_, v)| v.clone())
            .unwrap(),
        "[remote \"global\"]\n\turl = https://github.com/g/r.git\n",
    )
    .unwrap();
    repo.git(&["config", "remote.-x.url", URL]);
    let (writer, oplog) = repo.writer();
    let outside = "The remote \"global\" is set up outside this repository's own settings; \
                   memegit changes only this repository's.";
    let dash = "The remote \"-x\" cannot be used: its name starts with \"-\".";
    assert_eq!(
        writer
            .remote_rename("global", "g2")
            .await
            .unwrap_err()
            .message,
        outside
    );
    assert_eq!(
        writer
            .remote_set_address("global", "https://github.com/g/x")
            .await
            .unwrap_err()
            .message,
        outside
    );
    let seen = RemoteLook {
        branches: 0,
        tracking: Vec::new(),
        active: false,
        next_active: None,
        undoable: true,
        push_default: false,
        digest: String::new(),
    };
    assert_eq!(
        writer
            .remote_remove("global", &seen)
            .await
            .unwrap_err()
            .message,
        outside
    );
    assert_eq!(
        writer.remote_rename("-x", "y").await.unwrap_err().message,
        dash
    );
    assert_eq!(
        writer
            .remote_set_address("-x", "https://github.com/g/x")
            .await
            .unwrap_err()
            .message,
        dash
    );
    assert_eq!(
        writer.remote_remove("-x", &seen).await.unwrap_err().message,
        dash
    );
    // Only `git remote` ran: never a command with either name.
    for entry in oplog.list() {
        assert_eq!(entry.command, "git remote", "{}", logged(&oplog));
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_remote_from_a_file_the_repositorys_settings_include_is_refused() {
    // Git lists it, and `git remote rename/set-url/remove` say it does not exist: the
    // section is not in the repository's own file.
    let (repo, _) = with_origin();
    let extra = repo.path().join(".git").join("extra.config");
    std::fs::write(
        &extra,
        "[remote \"inc\"]\n\turl = https://github.com/i/r.git\n",
    )
    .unwrap();
    repo.git(&["config", "include.path", "extra.config"]);
    assert!(repo.git(&["remote"]).lines().any(|l| l == "inc"));
    let (writer, oplog) = repo.writer();
    let before = (
        all_refs(&repo),
        local_config(&repo),
        std::fs::read(&extra).unwrap(),
    );
    let outside = "The remote \"inc\" is set up outside this repository's own settings; \
                   memegit changes only this repository's.";
    assert_eq!(
        writer.remote_rename("inc", "i2").await.unwrap_err().message,
        outside
    );
    assert_eq!(
        writer
            .remote_set_address("inc", "https://github.com/i/x")
            .await
            .unwrap_err()
            .message,
        outside
    );
    let seen = look(&repo, "inc");
    assert_eq!(
        writer
            .remote_remove("inc", &seen)
            .await
            .unwrap_err()
            .message,
        outside
    );
    assert_eq!(
        (
            all_refs(&repo),
            local_config(&repo),
            std::fs::read(&extra).unwrap()
        ),
        before
    );
    for entry in oplog.list() {
        assert_eq!(entry.command, "git remote", "{}", logged(&oplog));
    }
    // Each step failed and has nothing to undo; the newest is the removal.
    assert_changed_nothing(&writer, StepKind::RemoteRemove);
    let steps = writer.steps().steps;
    assert_eq!(steps.len(), 3);
    assert!(steps.iter().all(|s| !s.ok), "{steps:?}");
}

#[tokio::test(flavor = "current_thread")]
async fn a_remote_with_no_fetch_setting_and_branches_is_not_renamed() {
    let (repo, _) = with_origin();
    repo.git(&["config", "--unset-all", "remote.origin.fetch"]);
    let before = (all_refs(&repo), local_config(&repo));
    let (writer, _) = repo.writer();
    let err = writer.remote_rename("origin", "up").await.unwrap_err();
    assert!(
        err.message
            .starts_with("The branches of origin would not follow"),
        "{err:?}"
    );
    assert_eq!((all_refs(&repo), local_config(&repo)), before);
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_a_rename_is_refused_once_the_old_name_is_taken_again() {
    let (repo, _) = with_origin();
    let (writer, _) = repo.writer();
    writer.remote_rename("origin", "up").await.unwrap();
    repo.git(&["remote", "add", "origin", "https://github.com/x/y.git"]);
    assert_eq!(
        undo_refusal(&writer).await,
        "There is a remote named origin again; up cannot be renamed back."
    );
    repo.git(&["remote", "remove", "origin"]);
    let id = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&["update-ref", "refs/remotes/origin/stray", &id]);
    assert_eq!(
        undo_refusal(&writer).await,
        "There are branches under refs/remotes/origin/ now; the branches of up cannot move \
         back there."
    );
    repo.git(&["update-ref", "-d", "refs/remotes/origin/stray"]);
    repo.git(&["remote", "rename", "up", "other"]);
    assert_eq!(
        undo_refusal(&writer).await,
        "There is no remote named up now; there is nothing to rename back."
    );
}

// ----- change address -----

#[tokio::test(flavor = "current_thread")]
async fn change_address_stores_the_accepted_form_and_leaves_the_push_address() {
    let (repo, _) = with_origin();
    repo.git(&[
        "config",
        "remote.origin.pushurl",
        "git@github.com:o/push.git",
    ]);
    let before_config = local_config(&repo);
    let (writer, _) = repo.writer();
    writer
        .remote_set_address("origin", "HTTPS://GitHub.com/o/new")
        .await
        .unwrap();
    assert_eq!(
        repo.git(&["config", "remote.origin.url"]),
        "https://GitHub.com/o/new"
    );
    assert_eq!(
        repo.git(&["config", "remote.origin.pushurl"]),
        "git@github.com:o/push.git"
    );
    let step = newest(&writer);
    assert_eq!(step.kind, StepKind::RemoteSetAddress);
    assert_eq!(step.title, "Change address of origin");
    assert_eq!(step.undo, UndoState::CanBeUndone);
    assert_eq!(
        step.main_command.as_deref(),
        Some("git remote set-url -- origin https://GitHub.com/o/new")
    );
    // Nothing is fetched: the remote's branches stay until the next fetch.
    assert!(repo.try_git(&[
        "rev-parse",
        "--verify",
        "--quiet",
        "refs/remotes/origin/main"
    ]));
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(
        plan.lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>(),
        ["Changes the address of origin back to https://github.com/o/r.git."]
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(local_config(&repo), before_config);
}

#[tokio::test(flavor = "current_thread")]
async fn change_address_is_refused_in_words_and_changes_nothing() {
    let parsed = |url: &str| {
        memegit_core::write::remote_ops::GithubRemote::parse(url)
            .unwrap_err()
            .message
    };
    let cases: Vec<Case<'_>> = vec![
        (
            "nope",
            "https://github.com/o/x",
            &|_| {},
            "There is no remote named \"nope\".".into(),
        ),
        (
            "origin",
            "https://gitlab.com/o/r",
            &|_| {},
            parsed("https://gitlab.com/o/r"),
        ),
        (
            "origin",
            "https://u:zq9@github.com/o/r",
            &|_| {},
            parsed("https://u:zq9@github.com/o/r"),
        ),
        ("origin", URL, &|_| {}, "The address is unchanged.".into()),
        (
            "origin",
            "https://github.com/o/x",
            &|r| {
                r.git(&[
                    "config",
                    "--add",
                    "remote.origin.url",
                    "https://github.com/o/2",
                ]);
            },
            "The remote \"origin\" has more than one address; memegit changes only a remote \
             with one."
                .into(),
        ),
    ];
    for (name, url, prepare, message) in cases {
        let (repo, _) = with_origin();
        prepare(&repo);
        let before = local_config(&repo);
        let (writer, oplog) = repo.writer();
        let err = writer.remote_set_address(name, url).await.unwrap_err();
        assert_eq!(err.message, message, "{name} {url}");
        assert_eq!(local_config(&repo), before, "{name} {url}");
        assert_changed_nothing(&writer, StepKind::RemoteSetAddress);
        assert!(!logged(&oplog).contains("zq9"));
        assert!(!format!("{:?}", writer.steps()).contains("zq9"));
    }
}

#[tokio::test(flavor = "current_thread")]
async fn an_old_address_with_a_password_is_not_kept_and_the_step_cannot_be_undone() {
    let repo = TestRepo::new();
    repo.git(&[
        "remote",
        "add",
        "origin",
        "https://u:zq9@github.com/o/r.git",
    ]);
    let (writer, oplog) = repo.writer();
    writer
        .remote_set_address("origin", "https://github.com/o/r.git")
        .await
        .unwrap();
    assert_eq!(
        repo.git(&["config", "remote.origin.url"]),
        "https://github.com/o/r.git"
    );
    let step = newest(&writer);
    assert_eq!(
        step.undo,
        UndoState::Cannot(CannotUndo::AddressHeldPassword)
    );
    let records = writer.step_records(step.number).unwrap();
    let shown = format!("{records}\n{}\n{:?}", logged(&oplog), writer.steps());
    assert!(!shown.contains("zq9"), "{shown}");
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_a_change_of_address_is_refused_once_the_address_changed_again() {
    let (repo, _) = with_origin();
    let (writer, _) = repo.writer();
    writer
        .remote_set_address("origin", "https://github.com/o/new")
        .await
        .unwrap();
    repo.git(&["remote", "set-url", "origin", "https://github.com/o/third"]);
    assert_eq!(
        undo_refusal(&writer).await,
        "The address of the remote origin has changed since this step; undoing it would lose \
         that change."
    );
}

// ----- remove -----

#[test]
fn the_look_counts_what_a_removal_takes_away() {
    let (repo, _) = with_origin();
    repo.git(&["branch", "feat"]);
    repo.git(&["config", "branch.feat.remote", "origin"]);
    repo.git(&["config", "branch.feat.merge", "refs/heads/feat"]);
    let seen = look(&repo, "origin");
    assert_eq!(seen.branches, 2, "the symbolic HEAD is not a branch");
    assert_eq!(seen.tracking, ["feat", "main"]);
    assert!(seen.active);
    assert_eq!(seen.next_active, None);

    repo.git(&["remote", "add", "fork", "https://github.com/f/r.git"]);
    let seen = look(&repo, "origin");
    assert_eq!(seen.next_active.as_deref(), Some("fork"));
    let other = look(&repo, "fork");
    assert_eq!(
        (other.branches, other.active, other.next_active),
        (0, false, None)
    );
    assert!(other.tracking.is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn remove_takes_everything_away_and_undo_brings_it_all_back() {
    let (repo, commit) = with_origin();
    repo.git(&["remote", "add", "fork", "https://github.com/f/r.git"]);
    repo.git(&[
        "config",
        "remote.origin.pushurl",
        "git@github.com:o/push.git",
    ]);
    repo.git(&["config", "remote.origin.tagOpt", "--no-tags"]);
    repo.git(&["branch", "feat"]);
    repo.git(&["config", "branch.feat.pushRemote", "origin"]);
    repo.git(&["config", "remote.pushDefault", "origin"]);
    repo.git(&["config", "memegit.activeRemote", "origin"]);
    let before_refs = all_refs(&repo);
    let before_config = local_config(&repo);
    let (writer, _) = repo.writer();

    let seen = look(&repo, "origin");
    assert_eq!(seen.tracking, ["feat", "main"]);
    writer.remote_remove("origin", &seen).await.unwrap();
    let step = newest(&writer);
    assert_eq!(step.kind, StepKind::RemoteRemove);
    assert_eq!(step.title, "Remove remote origin");
    assert_eq!(step.undo, UndoState::CanBeUndone);
    assert_eq!(
        step.main_command.as_deref(),
        Some("git remote remove -- origin")
    );
    let read = refs::list(&repo.repo()).unwrap();
    assert_eq!(read.remote_names, ["fork"]);
    assert_eq!(read.active_remote.as_deref(), Some("fork"));
    assert!(read.remotes.is_empty());
    assert!(!repo.try_git(&["config", "branch.main.remote"]));
    assert!(!repo.try_git(&["config", "memegit.activeRemote"]));

    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(
        plan.lines
            .iter()
            .map(|l| l.text.as_str())
            .collect::<Vec<_>>(),
        [
            "Brings back the remote origin with its settings.",
            "Brings back its 2 branches at the commits they were at.",
            "2 local branches get their upstream back: feat, main.",
            "origin is the active remote again.",
        ]
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(all_refs(&repo), before_refs);
    assert_eq!(repo.git(&["rev-parse", "refs/remotes/origin/feat"]), commit);
    // Every setting is back; the remote's section is written again in one place, its
    // settings in their order.
    let sorted = |text: String| {
        let mut lines: Vec<String> = text.lines().map(str::to_lowercase).collect();
        lines.sort();
        lines
    };
    assert_eq!(sorted(local_config(&repo)), sorted(before_config));
    assert_eq!(
        repo.git(&["config", "--local", "--get-regexp", r"^remote\.origin\."]),
        "remote.origin.url https://github.com/o/r.git\n\
         remote.origin.fetch +refs/heads/*:refs/remotes/origin/*\n\
         remote.origin.pushurl git@github.com:o/push.git\n\
         remote.origin.tagopt --no-tags"
    );
    assert_eq!(
        refs::list(&repo.repo()).unwrap().active_remote.as_deref(),
        Some("origin")
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_removal_whose_look_is_out_of_date_removes_nothing() {
    let (repo, commit) = with_origin();
    let (writer, _) = repo.writer();
    let seen = look(&repo, "origin");
    repo.git(&["update-ref", "refs/remotes/origin/new", &commit]);
    let before = (all_refs(&repo), local_config(&repo));
    let err = writer.remote_remove("origin", &seen).await.unwrap_err();
    assert_eq!(err.message, STALE);
    assert_eq!(
        STALE,
        "The remote changed since you confirmed. Open the dialog again."
    );
    assert_eq!((all_refs(&repo), local_config(&repo)), before);
    assert_changed_nothing(&writer, StepKind::RemoteRemove);

    // A branch that started tracking it.
    let seen = look(&repo, "origin");
    repo.git(&["branch", "other"]);
    repo.git(&["config", "branch.other.remote", "origin"]);
    assert_eq!(
        writer
            .remote_remove("origin", &seen)
            .await
            .unwrap_err()
            .message,
        STALE
    );
    // What the interface sends is only compared.
    let forged = RemoteLook {
        tracking: vec!["main".into()],
        ..look(&repo, "origin")
    };
    assert_eq!(
        writer
            .remote_remove("origin", &forged)
            .await
            .unwrap_err()
            .message,
        STALE
    );
    assert!(repo.try_git(&["config", "remote.origin.url"]));
}

#[tokio::test(flavor = "current_thread")]
async fn a_branch_with_two_upstream_settings_stops_a_removal() {
    // Git removes the remote and leaves the branch's two `merge` values, with a warning:
    // the undo could not tell what to put back. Refused before Git runs.
    let (repo, _) = with_origin();
    repo.git(&["config", "--add", "branch.main.merge", "refs/heads/other"]);
    let (writer, oplog) = repo.writer();
    let before = (all_refs(&repo), local_config(&repo));
    let err = writer
        .remote_remove("origin", &look(&repo, "origin"))
        .await
        .unwrap_err();
    assert_eq!(
        err.message,
        "The branch main has more than one upstream setting (branch.main.merge); Git would \
         not remove them with the remote. Nothing was changed."
    );
    assert_eq!((all_refs(&repo), local_config(&repo)), before);
    assert!(!logged(&oplog).contains("remote remove"));
    assert_changed_nothing(&writer, StepKind::RemoteRemove);
}

#[tokio::test(flavor = "current_thread")]
async fn the_branches_a_removal_counts_are_those_git_deletes() {
    // A remote whose fetch setting writes elsewhere: Git deletes what that setting names.
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    let commit = repo.commit("first");
    repo.git(&["remote", "add", "odd", URL]);
    repo.git(&[
        "config",
        "--replace-all",
        "remote.odd.fetch",
        "+refs/heads/*:refs/remotes/elsewhere/*",
    ]);
    repo.git(&["update-ref", "refs/remotes/elsewhere/a", &commit]);
    repo.git(&["update-ref", "refs/remotes/elsewhere/b", &commit]);
    repo.git(&["update-ref", "refs/remotes/odd/kept", &commit]);
    let seen = look(&repo, "odd");
    assert_eq!(seen.branches, 2);
    let (writer, _) = repo.writer();
    writer.remote_remove("odd", &seen).await.unwrap();
    assert!(!repo.try_git(&[
        "rev-parse",
        "--verify",
        "--quiet",
        "refs/remotes/elsewhere/a"
    ]));
    assert!(repo.try_git(&["rev-parse", "--verify", "--quiet", "refs/remotes/odd/kept"]));
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.git(&["rev-parse", "refs/remotes/elsewhere/b"]), commit);
}

#[tokio::test(flavor = "current_thread")]
async fn a_removed_address_with_a_token_is_not_kept_and_the_step_cannot_be_undone() {
    let repo = TestRepo::new();
    repo.git(&[
        "remote",
        "add",
        "origin",
        "https://ghp_zq9@github.com/o/r.git",
    ]);
    let (writer, oplog) = repo.writer();
    writer
        .remote_remove("origin", &look(&repo, "origin"))
        .await
        .unwrap();
    let step = newest(&writer);
    assert_eq!(
        step.undo,
        UndoState::Cannot(CannotUndo::AddressHeldPassword)
    );
    let records = writer.step_records(step.number).unwrap();
    let shown = format!("{records}\n{}\n{:?}", logged(&oplog), writer.steps());
    assert!(!shown.contains("zq9"), "{shown}");
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_a_removal_is_refused_once_the_name_or_a_branch_is_back() {
    let (repo, commit) = with_origin();
    let (writer, _) = repo.writer();
    writer
        .remote_remove("origin", &look(&repo, "origin"))
        .await
        .unwrap();
    repo.git(&["remote", "add", "origin", "https://github.com/x/y.git"]);
    assert_eq!(
        undo_refusal(&writer).await,
        "There is a remote named origin again; memegit does not add the saved one a second \
         time."
    );
    repo.git(&["remote", "remove", "origin"]);
    repo.git(&["update-ref", "refs/remotes/origin/feat", &commit]);
    assert_eq!(
        undo_refusal(&writer).await,
        "There is a branch named origin/feat now; this step had removed it."
    );
    repo.git(&["update-ref", "-d", "refs/remotes/origin/feat"]);
    assert!(undo_newest(&writer).await.is_ok());
}

// ----- a background fetch gives way -----

#[tokio::test(flavor = "current_thread")]
async fn a_background_fetch_never_fails_for_a_remote_renamed_or_removed() {
    use memegit_core::write::CancelToken;
    use memegit_core::write::background_fetch::BackgroundFetch;
    let remote = TestRepo::new_bare();
    let seed = TestRepo::clone_from(&remote);
    seed.write("a.txt", b"a\n");
    seed.commit("first");
    seed.git(&["push", "-q", "origin", "main"]);
    let local = TestRepo::clone_from(&remote);
    let (writer, _) = local.writer();
    let never = CancelToken::new();

    writer.remote_rename("origin", "up").await.unwrap();
    let outcome = writer.background_fetch(None, &never).await;
    assert!(
        matches!(
            outcome,
            BackgroundFetch::Unchanged | BackgroundFetch::Changed { .. }
        ),
        "{outcome:?}"
    );
    writer
        .remote_remove("up", &look(&local, "up"))
        .await
        .unwrap();
    let outcome = writer.background_fetch(None, &never).await;
    assert!(matches!(outcome, BackgroundFetch::NoRemote), "{outcome:?}");
}

#[tokio::test(flavor = "current_thread")]
async fn a_running_background_fetch_gives_way_to_each_of_the_three() {
    use memegit_core::write::CancelToken;
    use memegit_core::write::background_fetch::BackgroundFetch;
    let (local, _) = with_origin();
    // `origin` fetches from a server that never answers.
    let port = crate::common::silent_http_server();
    local.git(&[
        "remote",
        "set-url",
        "origin",
        &format!("http://127.0.0.1:{port}/x.git"),
    ]);
    let (writer, _) = local.writer_with_env(&[crate::common::ALLOW_LOCAL_HTTP]);
    let never = CancelToken::new();
    let (outcome, renamed) = tokio::join!(
        writer.background_fetch(None, &never),
        writer.remote_rename("origin", "up")
    );
    assert!(matches!(outcome, BackgroundFetch::Cancelled), "{outcome:?}");
    renamed.unwrap();
    let (outcome, changed) = tokio::join!(
        writer.background_fetch(None, &never),
        writer.remote_set_address("up", "https://github.com/o/new")
    );
    assert!(matches!(outcome, BackgroundFetch::Cancelled), "{outcome:?}");
    changed.unwrap();
    local.git(&[
        "remote",
        "set-url",
        "up",
        &format!("http://127.0.0.1:{port}/x.git"),
    ]);
    let seen = look(&local, "up");
    let (outcome, removed) = tokio::join!(
        writer.background_fetch(None, &never),
        writer.remote_remove("up", &seen)
    );
    assert!(matches!(outcome, BackgroundFetch::Cancelled), "{outcome:?}");
    removed.unwrap();
}

// ----- the final wave -----

/// The words a step that cannot be undone gives in the step list, as the core says them.
fn cannot(writer: &RepoWriter) -> CannotUndo {
    match newest(writer).undo {
        UndoState::Cannot(reason) => reason,
        other => panic!("can be undone: {other:?}"),
    }
}

#[tokio::test(flavor = "current_thread")]
async fn the_look_says_whether_the_removal_can_be_undone_and_the_turn_compares_it() {
    let (repo, _) = with_origin();
    assert!(look(&repo, "origin").undoable);
    let seen = look(&repo, "origin");
    // A token arrives in another setting after the look: the snapshot no longer holds.
    repo.git(&[
        "config",
        "remote.origin.pushurl",
        "https://u:zq9@github.com/o/r.git",
    ]);
    assert!(!look(&repo, "origin").undoable);
    let (writer, _) = repo.writer();
    assert_eq!(
        writer
            .remote_remove("origin", &seen)
            .await
            .unwrap_err()
            .message,
        STALE
    );
    assert!(repo.try_git(&["config", "remote.origin.url"]));
}

#[tokio::test(flavor = "current_thread")]
async fn a_secret_in_any_setting_of_the_remote_makes_each_step_final_and_keeps_no_value() {
    // Not shaped like an address: an option for the server with a token in it.
    for (key, value) in [
        ("remote.origin.proxy", "http://u:zq9@proxy.example/"),
        (
            "remote.origin.uploadpack",
            "git-upload-pack --token=https://u:zq9@x/",
        ),
    ] {
        let (repo, _) = with_origin();
        repo.git(&["config", key, value]);
        assert!(!look(&repo, "origin").undoable, "{key}");
        let (writer, oplog) = repo.writer();
        writer
            .remote_set_address("origin", "https://github.com/o/new")
            .await
            .unwrap();
        assert_eq!(cannot(&writer), CannotUndo::AddressHeldPassword, "{key}");
        writer
            .remote_remove("origin", &look(&repo, "origin"))
            .await
            .unwrap();
        assert_eq!(cannot(&writer), CannotUndo::AddressHeldPassword, "{key}");
        let mut shown = logged(&oplog);
        for step in writer.steps().steps {
            shown.push_str(&writer.step_records(step.number).unwrap());
        }
        assert!(!shown.contains("zq9"), "{shown}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_setting_that_is_not_text_makes_the_removal_final_in_words() {
    let (repo, _) = with_origin();
    let config = repo.path().join(".git/config");
    let mut bytes = std::fs::read(&config).unwrap();
    bytes.extend_from_slice(b"[remote \"origin\"]\n\tuploadpack = /opt/\xff/upload-pack\n");
    std::fs::write(&config, bytes).unwrap();
    assert!(!look(&repo, "origin").undoable);
    let (writer, _) = repo.writer();
    writer
        .remote_remove("origin", &look(&repo, "origin"))
        .await
        .unwrap();
    assert_eq!(cannot(&writer), CannotUndo::SettingNotText);
}

#[tokio::test(flavor = "current_thread")]
async fn a_remote_named_outside_the_name_rule_is_listed_and_its_steps_are_final_in_words() {
    let (repo, _) = with_origin();
    repo.git(&["remote", "add", "team/fork", "https://github.com/t/f.git"]);
    assert!(
        refs::list(&repo.repo())
            .unwrap()
            .remote_names
            .contains(&"team/fork".to_string())
    );
    let seen = look(&repo, "team/fork");
    assert!(!seen.undoable);
    let (writer, _) = repo.writer();
    writer
        .remote_set_address("team/fork", "https://github.com/t/g")
        .await
        .unwrap();
    assert_eq!(cannot(&writer), CannotUndo::NameOutsideRule);
    writer.remote_rename("team/fork", "tf").await.unwrap();
    assert_eq!(cannot(&writer), CannotUndo::NameOutsideRule);
    repo.git(&["remote", "rename", "tf", "team/fork"]);
    writer
        .remote_remove("team/fork", &look(&repo, "team/fork"))
        .await
        .unwrap();
    assert_eq!(cannot(&writer), CannotUndo::NameOutsideRule);
    assert!(!repo.git(&["remote"]).contains("team/fork"));
}

#[tokio::test(flavor = "current_thread")]
async fn a_refused_change_or_removal_of_a_remote_with_a_token_has_nothing_to_undo() {
    let repo = TestRepo::new();
    repo.git(&[
        "remote",
        "add",
        "origin",
        "https://u:zq9@github.com/o/r.git",
    ]);
    let (writer, _) = repo.writer();
    let err = writer
        .remote_set_address("origin", "https://gitlab.com/o/r")
        .await
        .unwrap_err();
    assert!(err.message.starts_with("This address cannot be added: "));
    assert_changed_nothing(&writer, StepKind::RemoteSetAddress);
    let mut stale = look(&repo, "origin");
    stale.branches += 1;
    writer.remote_remove("origin", &stale).await.unwrap_err();
    assert_changed_nothing(&writer, StepKind::RemoteRemove);
}

#[tokio::test(flavor = "current_thread")]
async fn undo_logs_the_keys_it_puts_back_and_never_their_stored_values() {
    let (repo, _) = with_origin();
    repo.git(&[
        "config",
        "remote.origin.proxy",
        "http://proxy.internal:3128",
    ]);
    let (writer, oplog) = repo.writer();
    writer
        .remote_set_address("origin", "git@github.com:o/new.git")
        .await
        .unwrap();
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.git(&["config", "remote.origin.url"]), URL);
    writer
        .remote_remove("origin", &look(&repo, "origin"))
        .await
        .unwrap();
    let plan = writer.undo_plan().await.unwrap();
    undo_newest(&writer).await.unwrap();
    assert_eq!(
        repo.git(&["config", "remote.origin.proxy"]),
        "http://proxy.internal:3128"
    );
    assert_eq!(repo.git(&["config", "remote.origin.url"]), URL);
    let shown = format!("{}\n{:?}\n{:?}", logged(&oplog), plan, writer.steps());
    for stored in ["proxy.internal", "github.com/o/r"] {
        assert!(!shown.contains(stored), "{stored} in {shown}");
    }
    assert!(
        logged(&oplog).contains("git config --local --add -- remote.origin.proxy <value>"),
        "{}",
        logged(&oplog)
    );
    assert!(
        logged(&oplog).contains("git remote set-url -- origin <value>"),
        "{}",
        logged(&oplog)
    );
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_a_removal_gives_an_upstream_back_only_to_a_branch_still_there_without_one() {
    let (repo, _) = with_origin();
    repo.git(&["branch", "feat"]);
    repo.git(&["config", "branch.feat.remote", "origin"]);
    repo.git(&["config", "branch.feat.merge", "refs/heads/feat"]);
    repo.git(&["branch", "gone"]);
    repo.git(&["config", "branch.gone.remote", "origin"]);
    repo.git(&["config", "branch.gone.merge", "refs/heads/gone"]);
    let (writer, _) = repo.writer();
    writer
        .remote_remove("origin", &look(&repo, "origin"))
        .await
        .unwrap();
    // Since: `gone` deleted; `main` given another upstream; `feat` untouched.
    repo.git(&["branch", "-D", "gone"]);
    repo.git(&["remote", "add", "fork", "https://github.com/f/r.git"]);
    repo.git(&["config", "branch.main.remote", "fork"]);
    repo.git(&["config", "branch.main.merge", "refs/heads/x"]);
    let plan = writer.undo_plan().await.unwrap();
    let lines: Vec<String> = plan.lines.iter().map(|l| l.text.clone()).collect();
    assert!(
        lines.contains(&"1 local branch gets its upstream back: feat.".to_string()),
        "{lines:?}"
    );
    // B134: the branches skipped are named, not left out without a word.
    assert!(
        lines.contains(
            &"2 local branches do not get their upstream back, since they are gone or \
              have another upstream now: gone, main."
                .to_string()
        ),
        "{lines:?}"
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.git(&["config", "branch.feat.remote"]), "origin");
    assert_eq!(repo.git(&["config", "branch.main.remote"]), "fork");
    assert_eq!(repo.git(&["config", "branch.main.merge"]), "refs/heads/x");
    assert!(!repo.try_git(&["config", "branch.gone.remote"]));
    assert!(!repo.try_git(&["config", "branch.gone.merge"]));
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_a_removal_is_refused_through_the_active_remote_it_cannot_restore() {
    let (repo, _) = with_origin();
    repo.git(&["remote", "add", "fork", "https://github.com/f/r.git"]);
    repo.git(&["config", "--add", "memegit.activeRemote", "fork"]);
    repo.git(&["config", "--add", "memegit.activeRemote", "origin"]);
    let (writer, _) = repo.writer();
    writer
        .remote_remove("origin", &look(&repo, "origin"))
        .await
        .unwrap();
    assert!(!repo.try_git(&["config", "memegit.activeRemote"]));
    let before = (all_refs(&repo), local_config(&repo));
    assert_eq!(
        undo_refusal(&writer).await,
        "Before this step, memegit.activeRemote was set by hand in a way memegit does not \
         put back; this step cannot be undone."
    );
    assert!(undo_newest(&writer).await.is_err());
    assert_eq!((all_refs(&repo), local_config(&repo)), before);
}

#[tokio::test(flavor = "current_thread")]
async fn undo_after_other_steps_works_newest_first() {
    // Rename, then remove: both undone, newest first, back to the start.
    let (repo, _) = with_origin();
    let start = (all_refs(&repo), local_config(&repo));
    let (writer, _) = repo.writer();
    writer.remote_rename("origin", "up").await.unwrap();
    writer
        .remote_remove("up", &look(&repo, "up"))
        .await
        .unwrap();
    undo_newest(&writer).await.unwrap();
    undo_newest(&writer).await.unwrap();
    assert_eq!((all_refs(&repo), local_config(&repo)), start);

    // Change the address, then rename: both undone, newest first.
    let (repo, _) = with_origin();
    let start = (all_refs(&repo), local_config(&repo));
    let (writer, _) = repo.writer();
    writer
        .remote_set_address("origin", "https://github.com/o/new")
        .await
        .unwrap();
    writer.remote_rename("origin", "up").await.unwrap();
    undo_newest(&writer).await.unwrap();
    undo_newest(&writer).await.unwrap();
    assert_eq!((all_refs(&repo), local_config(&repo)), start);

    // Renamed by another program since the change: refused in words, nothing touched.
    let (repo, _) = with_origin();
    let (writer, _) = repo.writer();
    writer
        .remote_set_address("origin", "https://github.com/o/new")
        .await
        .unwrap();
    repo.git(&["remote", "rename", "origin", "up"]);
    let before = (all_refs(&repo), local_config(&repo));
    assert_eq!(
        undo_refusal(&writer).await,
        "There is no remote named origin now."
    );
    assert!(undo_newest(&writer).await.is_err());
    assert_eq!((all_refs(&repo), local_config(&repo)), before);
}

#[tokio::test(flavor = "current_thread")]
async fn a_removal_that_can_be_undone_keeps_automatic_gc_off() {
    let (repo, _) = with_origin();
    crate::common::write_executable(
        &repo.path().join(".git/hooks/pre-commit"),
        "#!/bin/sh\n{ echo \"$(git config --get gc.auto)\"; \
         echo \"$(git config --get maintenance.auto)\"; } > ../gc.txt\n",
    );
    let gc = repo.path().parent().unwrap().join("gc.txt");
    let (writer, oplog) = repo.writer();
    writer
        .remote_remove("origin", &look(&repo, "origin"))
        .await
        .unwrap();
    assert_eq!(newest(&writer).undo, UndoState::CanBeUndone);
    assert!(
        oplog.list().iter().any(|e| e.command
            == "memegit keeps Git's automatic gc off in this repository while this step can be undone"),
        "{}",
        logged(&oplog)
    );
    repo.write("b.txt", b"b\n");
    repo.git(&["add", "b.txt"]);
    writer.commit("while held", false).await.unwrap();
    assert_eq!(std::fs::read_to_string(&gc).unwrap(), "0\nfalse\n");
}

// ----- follow-up: every reason a removal is final is in the look -----

#[tokio::test(flavor = "current_thread")]
async fn the_look_knows_a_repository_where_no_step_can_be_undone() {
    // Sparse checkout, split index: every step there is filed as not supported.
    for key in ["core.sparseCheckout", "core.splitIndex"] {
        let (repo, _) = with_origin();
        let seen = look(&repo, "origin");
        assert!(seen.undoable, "{key}");
        repo.git(&["config", key, "true"]);
        assert!(!look(&repo, "origin").undoable, "{key}");
        let (writer, _) = repo.writer();
        // The look from before no longer holds: compared at the press.
        assert_eq!(
            writer
                .remote_remove("origin", &seen)
                .await
                .unwrap_err()
                .message,
            STALE,
            "{key}"
        );
        writer
            .remote_remove("origin", &look(&repo, "origin"))
            .await
            .unwrap();
        assert_eq!(cannot(&writer), CannotUndo::NotSupported, "{key}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn the_look_knows_an_operation_in_progress() {
    let (repo, commit) = with_origin();
    let seen = look(&repo, "origin");
    std::fs::write(repo.path().join(".git/MERGE_HEAD"), format!("{commit}\n")).unwrap();
    assert!(!look(&repo, "origin").undoable);
    let (writer, _) = repo.writer();
    assert_eq!(
        writer
            .remote_remove("origin", &seen)
            .await
            .unwrap_err()
            .message,
        STALE
    );
    writer
        .remote_remove("origin", &look(&repo, "origin"))
        .await
        .unwrap();
    assert_eq!(
        cannot(&writer),
        CannotUndo::MadeDuringOperation(memegit_core::read::status::OpKind::Merge)
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_removal_whose_record_cannot_be_made_is_refused_and_removes_nothing() {
    let (repo, _) = with_origin();
    let memegit = repo.repo().git_dir().join("memegit");
    std::fs::create_dir_all(&memegit).unwrap();
    std::fs::write(memegit.join("undo"), b"in the way").unwrap();
    let (writer, _) = repo.writer();
    let before = (all_refs(&repo), local_config(&repo));
    let err = writer
        .remote_remove("origin", &look(&repo, "origin"))
        .await
        .unwrap_err();
    assert!(
        err.message
            .starts_with("memegit could not keep what undo needs, so nothing was changed."),
        "{err:?}"
    );
    assert_eq!((all_refs(&repo), local_config(&repo)), before);
    assert!(writer.steps().steps.is_empty());
}

/// B178 (core): the look says when the repository's own `remote.pushDefault` names the
/// remote byte for byte, which Git removes with it; any other value says nothing.
#[tokio::test(flavor = "current_thread")]
async fn the_look_says_when_push_default_names_the_remote() {
    let (repo, _) = with_origin();
    repo.git(&["remote", "add", "fork", "https://github.com/f/r.git"]);
    assert!(!look(&repo, "origin").push_default);
    repo.git(&["config", "remote.pushDefault", "origin"]);
    assert!(look(&repo, "origin").push_default);
    assert!(!look(&repo, "fork").push_default);
    for other in ["Origin", "origin ", "fork"] {
        repo.git(&["config", "remote.pushDefault", other]);
        assert!(!look(&repo, "origin").push_default, "{other:?}");
    }
    // The removal still compares the whole look.
    repo.git(&["config", "remote.pushDefault", "origin"]);
    let seen = look(&repo, "origin");
    let (writer, _) = repo.writer();
    writer.remote_remove("origin", &seen).await.unwrap();
    assert!(!repo.try_git(&["config", "remote.pushDefault"]));
}

/// B262: Remove remote's checks in its turn (the remote is configured here, the look
/// is still the confirmed one, the upstream settings) read through one repository handle.
#[tokio::test]
async fn a_removal_checks_through_one_handle() {
    use memegit_core::write::history_ops::check_opens;
    let (repo, _) = with_origin();
    let seen = look(&repo, "origin");
    let (writer, _) = repo.writer();
    let git_dir = repo.path().join(".git");
    let before = check_opens(&git_dir);
    writer.remote_remove("origin", &seen).await.unwrap();
    assert_eq!(check_opens(&git_dir) - before, 1);
    assert_eq!(repo.git(&["remote"]), "");
}

/// sec-address round 2: a refspec naming a branch with an `@` is a ref, not an address with
/// a user part: the remote is removed and put back by undo with the refspec restored.
#[tokio::test(flavor = "current_thread")]
async fn a_refspec_naming_a_branch_with_an_at_is_kept_by_the_removal_and_put_back() {
    let (repo, _) = with_origin();
    repo.git(&[
        "config",
        "--add",
        "remote.origin.fetch",
        "+refs/heads/a@b:refs/remotes/origin/a@b",
    ]);
    repo.git(&[
        "config",
        "branch.main.merge",
        "refs/heads/dependabot/npm_and_yarn/@types/node-20",
    ]);
    let before_config = local_config(&repo);
    let (writer, _) = repo.writer();
    let seen = look(&repo, "origin");
    writer.remote_remove("origin", &seen).await.unwrap();
    assert_eq!(newest(&writer).undo, UndoState::CanBeUndone);
    assert!(!repo.try_git(&["config", "remote.origin.fetch"]));
    undo_newest(&writer).await.unwrap();
    assert_eq!(
        repo.git(&["config", "--get-all", "remote.origin.fetch"]),
        "+refs/heads/*:refs/remotes/origin/*\n+refs/heads/a@b:refs/remotes/origin/a@b"
    );
    let sorted = |text: String| {
        let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
        lines.sort();
        lines
    };
    assert_eq!(sorted(local_config(&repo)), sorted(before_config));
}

/// sec-undo fix round 1 (I-1): with Git's tracing on in the environment the app hands on, a
/// removed remote's setting the undo puts back (`put_back`) is in none of the log entries'
/// commands and outputs, nor the error's message and detail when the write-back fails.
#[tokio::test(flavor = "current_thread")]
async fn remote_undo_keeps_a_value_it_puts_back_out_of_gits_trace() {
    let (repo, _) = with_origin();
    let token = crate::undo_refs::token_word();
    repo.git(&["config", "remote.origin.note", &token]);
    let (writer, oplog) = repo.writer_with_env(&crate::undo_refs::TRACING);
    writer
        .remote_remove("origin", &look(&repo, "origin"))
        .await
        .unwrap();
    let lock = repo.path().join(".git/config.lock");
    std::fs::write(&lock, b"").unwrap();
    let err = undo_newest(&writer).await.unwrap_err();
    assert!(!format!("{err:?}").contains(&token), "{err:?}");
    std::fs::remove_file(&lock).unwrap();
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.git(&["config", "remote.origin.note"]), token);
    let shown = logged(&oplog);
    assert!(!shown.contains(&token), "{shown}");
}
