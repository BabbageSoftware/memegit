//! Undo of the reference steps: commit, amend, soft reset, branch create, switch, check
//! out, rename and delete, merge, pull, rebase, cherry-pick, revert, stash and drop. Each
//! step is made through the writer on a real repository and undone; the state before the
//! step must come back exactly, and every check must refuse, changing nothing, when what
//! the undo would overwrite moved after the step.

use crate::common::{TestRepo, newest, undo_newest, write_executable};
use memegit_core::read::status::OpKind;
use memegit_core::steps::{CannotUndo, RenamedBranch, StepKind, UndoLine, UndoState, UndoTarget};
use memegit_core::write::progress::Progress;
use memegit_core::write::remote_ops::PullMode;
use memegit_core::write::{
    CancelToken, ConflictSide, FastForward, OpOutcome, RepoWriter, ResetMode,
};

const DATA_GONE: &str = "Cannot be undone: the data is gone (Git removed it).";
const GC_HELD: &str =
    "memegit keeps Git's automatic gc off in this repository while this step can be undone";

fn ignore() -> impl Fn(Progress) + Send + 'static {
    |_| {}
}

fn short(id: &str) -> &str {
    &id[..7]
}

fn line(text: &str) -> UndoLine {
    UndoLine {
        text: text.into(),
        paths: Vec::new(),
    }
}

/// The plan's lines, as text.
async fn plan_lines(writer: &RepoWriter) -> Vec<String> {
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    plan.lines.into_iter().map(|l| l.text).collect()
}

/// The newest step is the undo, which cannot be undone, and step `number` is undone.
fn assert_undone(writer: &RepoWriter, number: u32) {
    let steps = writer.steps().steps;
    assert_eq!(steps[0].kind, StepKind::Undo);
    assert_eq!(steps[0].undo, UndoState::Cannot(CannotUndo::UndoOfUndo));
    let step = steps.iter().find(|s| s.number == number).expect("the step");
    assert_eq!(step.undo, UndoState::Undone, "{step:?}");
}

/// The undo plan and the undo itself refuse with `sentence`, and nothing changes.
async fn assert_refused(repo: &TestRepo, writer: &RepoWriter, sentence: &str) {
    let moved = repo.state();
    assert_eq!(
        writer.undo_plan().await.unwrap().refusal.as_deref(),
        Some(sentence)
    );
    let err = undo_newest(writer).await.unwrap_err();
    assert_eq!(err.message, sentence);
    assert_eq!(repo.state(), moved);
}

/// `main` with `a.txt` committed as "base".
fn based() -> TestRepo {
    let repo = TestRepo::new();
    repo.write("a.txt", b"base\n");
    repo.commit("base");
    repo
}

/// `main` with `files` at "base", a branch `other` that changed each of them, and `main`
/// changed each of them differently.
fn diverged(files: &[&str]) -> TestRepo {
    let repo = TestRepo::new();
    for f in files {
        repo.write(f, b"base\n");
    }
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    for f in files {
        repo.write(f, format!("other {f}\n").as_bytes());
    }
    repo.commit("other change");
    repo.git(&["switch", "-q", "main"]);
    for f in files {
        repo.write(f, format!("main {f}\n").as_bytes());
    }
    repo.commit("main change");
    repo
}

/// A bare remote whose `main` has one commit adding `a.txt` = "base".
fn remote_with_commit() -> TestRepo {
    let remote = TestRepo::new_bare();
    let seed = TestRepo::clone_from(&remote);
    seed.write("a.txt", b"base\n");
    seed.commit("base");
    seed.git(&["push", "-q", "origin", "main"]);
    remote
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_commit_puts_the_state_before_back_and_returns_its_message() {
    let repo = based();
    let base = repo.git(&["rev-parse", "HEAD"]);
    repo.write("a.txt", b"fixed\n");
    repo.git(&["add", "a.txt"]);
    let before = repo.state();
    let (writer, _) = repo.writer();
    writer.commit("fix typo\n\nbody\n", false).await.unwrap();

    assert_eq!(
        plan_lines(&writer).await,
        [
            format!(
                "Moves main back to {}; the changes stay staged.",
                short(&base)
            ),
            "The message goes back to the commit box if it is empty.".into(),
        ]
    );
    let done = undo_newest(&writer).await.unwrap();
    assert_eq!(done.commit_message.as_deref(), Some("fix typo\n\nbody\n"));
    assert_eq!(done.title, "Commit: fix typo");
    assert_eq!(repo.state(), before);
    assert_eq!(repo.index_content("a.txt"), b"fixed\n");
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn first_commit_undo_leaves_an_unborn_branch_and_the_index() {
    let repo = TestRepo::new();
    repo.write("a.txt", b"a\n");
    repo.git(&["add", "a.txt"]);
    let staged = repo.git(&["ls-files", "-s"]);
    let before = repo.state();
    let (writer, _) = repo.writer();
    writer.commit("first", false).await.unwrap();

    assert_eq!(
        plan_lines(&writer).await[0],
        "Removes the first commit of main; the changes stay staged."
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert_eq!(repo.state().head, "refs/heads/main");
    assert!(!repo.try_git(&["rev-parse", "--verify", "-q", "HEAD"]));
    assert_eq!(repo.git(&["ls-files", "-s"]), staged);
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_amend_puts_the_amended_commit_back() {
    let repo = based();
    repo.write("a.txt", b"one\n");
    let one = repo.commit("one");
    repo.write("b.txt", b"b\n");
    repo.git(&["add", "b.txt"]);
    let before = repo.state();
    let (writer, _) = repo.writer();
    writer.commit("one, reworded", true).await.unwrap();

    assert_eq!(
        plan_lines(&writer).await,
        [format!(
            "Moves main back to {}, the commit before the amend; the changes stay staged.",
            short(&one)
        )]
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_a_commit_on_a_detached_head_puts_head_back() {
    let repo = based();
    let base = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&["switch", "-q", "--detach", &base]);
    repo.write("a.txt", b"detached\n");
    repo.git(&["add", "a.txt"]);
    let before = repo.state();
    let (writer, _) = repo.writer();
    writer.commit("on a detached head", false).await.unwrap();

    assert_eq!(
        plan_lines(&writer).await[0],
        format!(
            "Moves the detached HEAD back to {}; the changes stay staged.",
            short(&base)
        )
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_reset_soft_puts_the_branch_back() {
    let repo = based();
    let base = repo.git(&["rev-parse", "HEAD"]);
    repo.write("a.txt", b"second\n");
    let second = repo.commit("second");
    let before = repo.state();
    let (writer, _) = repo.writer();
    writer.reset(&base, ResetMode::Soft).await.unwrap();

    assert_eq!(
        plan_lines(&writer).await,
        [format!("Moves main back to {}.", short(&second))]
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_create_branch_deletes_it() {
    let repo = based();
    let before = repo.state();
    let (writer, _) = repo.writer();
    writer.branch_create("feat", "main", false).await.unwrap();

    assert_eq!(plan_lines(&writer).await, ["Deletes the branch feat."]);
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_create_and_switch_switches_back_then_deletes_it() {
    let repo = based();
    let before = repo.state();
    let (writer, _) = repo.writer();
    writer.branch_create("feat", "main", true).await.unwrap();

    assert_eq!(
        plan_lines(&writer).await,
        ["Switches back to main.", "Deletes the branch feat."]
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_switch_switches_back_and_carries_local_changes() {
    let repo = based();
    repo.write("b.txt", b"b\n");
    repo.commit("b");
    repo.git(&["switch", "-q", "-c", "feat"]);
    repo.write("b.txt", b"feat b\n");
    repo.commit("feat b");
    repo.git(&["switch", "-q", "main"]);
    repo.write("a.txt", b"local change\n");
    let before = repo.state();
    let (writer, _) = repo.writer();
    writer.branch_switch("feat").await.unwrap();
    assert_eq!(repo.read("a.txt"), b"local change\n");

    assert_eq!(plan_lines(&writer).await, ["Switches back to main."]);
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert_eq!(repo.read("a.txt"), b"local change\n");
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_a_switch_to_a_remote_branch_deletes_the_branch_it_created() {
    let remote = remote_with_commit();
    let seed = TestRepo::clone_from(&remote);
    seed.git(&["switch", "-q", "-c", "x"]);
    seed.write("x.txt", b"x\n");
    seed.commit("x");
    seed.git(&["push", "-q", "origin", "x"]);
    let repo = TestRepo::clone_from(&remote);
    let before = repo.state();
    let (writer, _) = repo.writer();
    writer.branch_switch("origin/x").await.unwrap();
    assert_eq!(repo.git(&["config", "branch.x.remote"]), "origin");

    assert_eq!(
        plan_lines(&writer).await,
        [
            "Switches back to main.",
            "Deletes the branch x, which the switch created."
        ]
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert!(!repo.try_git(&["config", "--get-regexp", r"^branch\.x\."]));
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_check_out_returns_to_the_branch() {
    let repo = based();
    let base = repo.git(&["rev-parse", "HEAD"]);
    repo.write("a.txt", b"second\n");
    repo.commit("second");
    let before = repo.state();
    let (writer, _) = repo.writer();
    writer.checkout_detached(&base).await.unwrap();

    assert_eq!(plan_lines(&writer).await, ["Switches back to main."]);
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_rename_renames_back() {
    let repo = based();
    repo.git(&["branch", "feat"]);
    repo.git(&["config", "branch.feat.description", "the feature"]);
    let before = repo.state();
    let (writer, _) = repo.writer();
    writer.branch_rename("feat", "feature").await.unwrap();
    assert_eq!(
        repo.git(&["config", "branch.feature.description"]),
        "the feature"
    );

    assert_eq!(plan_lines(&writer).await, ["Renames feature back to feat."]);
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn l13_delete_undo_restores_every_branch_setting() {
    let repo = based();
    let base = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&["branch", "feat"]);
    let config = repo.path().join(".git/config");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str(
        "[branch \"feat\"]\n\tremote = origin\n\tmerge = refs/heads/feat\n\
         \tdescription = -starts with a dash\n\tpushRemote = origin\n\trebase\n",
    );
    std::fs::write(&config, text).unwrap();
    let settings = || repo.git(&["config", "--local", "--get-regexp", r"^branch\.feat\."]);
    let listed = settings();
    assert!(
        listed.lines().any(|l| l == "branch.feat.rebase"),
        "{listed}"
    );
    let before = repo.state();
    let (writer, _) = repo.writer();
    writer.branch_delete("feat", true).await.unwrap();
    assert!(!repo.try_git(&["config", "--get-regexp", r"^branch\.feat\."]));

    assert_eq!(
        plan_lines(&writer).await,
        [
            format!(
                "Brings back the branch feat at {}, with its settings.",
                short(&base)
            ),
            "Its reflog is not brought back.".into(),
        ]
    );
    undo_newest(&writer).await.unwrap();
    // A setting written without a value comes back as `true`.
    let normalised: Vec<String> = listed
        .lines()
        .map(|l| match l {
            "branch.feat.rebase" => "branch.feat.rebase true".to_string(),
            other => other.to_string(),
        })
        .collect();
    let now: Vec<String> = settings().lines().map(str::to_string).collect();
    assert_eq!(now, normalised);
    let after = repo.state();
    assert_eq!(
        (after.head, after.refs, after.index, after.files),
        (before.head, before.refs, before.index, before.files)
    );
    assert_undone(&writer, 1);
}

/// A deleted branch's upstream whose values fail the shape rule: the undo brings the
/// branch back with its other settings, does not write that upstream back, and its
/// sentence neither quotes it nor says the settings come back.
#[tokio::test(flavor = "current_thread")]
async fn delete_undo_does_not_put_back_an_upstream_outside_the_rule() {
    let repo = based();
    let base = repo.git(&["rev-parse", "HEAD"]);
    for (remote, merge) in [
        ("ghp_made_up\u{202e}", "refs/heads/feat"),
        ("origin", "feat\u{202e}"),
    ] {
        repo.git(&["branch", "feat"]);
        repo.git(&["config", "branch.feat.remote", remote]);
        repo.git(&["config", "branch.feat.merge", merge]);
        repo.git(&["config", "branch.feat.description", "the feature"]);
        let (writer, oplog) = repo.writer();
        writer.branch_delete("feat", true).await.unwrap();
        assert_eq!(newest(&writer).undo, UndoState::CanBeUndone);
        let lines = plan_lines(&writer).await;
        assert_eq!(
            lines,
            [
                format!("Brings back the branch feat at {}.", short(&base)),
                "Its reflog is not brought back.".into(),
            ]
        );
        undo_newest(&writer).await.unwrap();
        assert_eq!(repo.git(&["rev-parse", "feat"]), base);
        assert_eq!(
            repo.git(&["config", "branch.feat.description"]),
            "the feature"
        );
        assert!(!repo.try_git(&["config", "--get", "branch.feat.remote"]));
        assert!(!repo.try_git(&["config", "--get", "branch.feat.merge"]));
        for entry in oplog.list() {
            assert!(!entry.command.contains('\u{202e}'), "{}", entry.command);
            assert!(!entry.command.contains("ghp_made_up"), "{}", entry.command);
        }
        // Deleting the branch with Git also removes its section.
        repo.git(&["branch", "-D", "feat"]);
    }
}

/// Settings for the deleted branch were written again after the delete: the undo refuses
/// with its own line instead of adding the saved ones a second time.
#[tokio::test(flavor = "current_thread")]
async fn delete_undo_refuses_when_branch_settings_exist_again() {
    let repo = based();
    repo.git(&["branch", "feat"]);
    repo.git(&["config", "branch.feat.remote", "origin"]);
    let (writer, _) = repo.writer();
    writer.branch_delete("feat", true).await.unwrap();
    repo.git(&["config", "branch.feat.remote", "upstream"]);

    let sentence = "Settings for the branch feat exist again in this repository's \
                    configuration; memegit does not add the saved ones a second time. \
                    Remove the section branch.feat first.";
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal.as_deref(), Some(sentence));
    let before = repo.state();
    let err = undo_newest(&writer).await.unwrap_err();
    assert_eq!(err.message, sentence);
    assert_eq!(repo.state(), before);
    assert_eq!(
        repo.git(&["config", "--get-all", "branch.feat.remote"]),
        "upstream"
    );

    repo.git(&["config", "--remove-section", "branch.feat"]);
    undo_newest(&writer).await.unwrap();
    assert_eq!(
        repo.git(&["config", "--get-all", "branch.feat.remote"]),
        "origin"
    );
}

/// The interface moves a renamed branch's place in the priority list back with the name.
#[tokio::test(flavor = "current_thread")]
async fn undoing_a_rename_says_which_branch_got_its_name_back() {
    let repo = based();
    repo.git(&["branch", "topic"]);
    let (writer, _) = repo.writer();
    writer.branch_rename("topic", "topic2").await.unwrap();
    let done = undo_newest(&writer).await.unwrap();
    assert_eq!(
        done.renamed_branch,
        Some(RenamedBranch {
            from: "topic2".into(),
            to: "topic".into(),
        })
    );

    writer.branch_create("feat", "main", false).await.unwrap();
    let done = undo_newest(&writer).await.unwrap();
    assert_eq!(done.renamed_branch, None);
    assert_eq!(done.removed_worktree, None);
}

#[tokio::test(flavor = "current_thread")]
async fn undo_plan_hides_credentials_of_a_restored_branch_setting() {
    let repo = based();
    repo.git(&["branch", "feat"]);
    repo.git(&[
        "config",
        "branch.feat.remote",
        "https://user:secret@example.com/r.git",
    ]);
    repo.git(&["config", "branch.feat.description", "the feature"]);
    let (writer, _) = repo.writer();
    writer.branch_delete("feat", true).await.unwrap();

    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None);
    assert!(
        plan.commands
            .iter()
            .any(|c| c.starts_with("git config --local --add -- ")),
        "{plan:?}"
    );
    // An address is not a remote's name: that upstream is not written back at all.
    assert!(
        plan.commands
            .iter()
            .all(|c| !c.contains("secret") && !c.contains("branch.feat.remote")),
        "{:?}",
        plan.commands
    );
}

/// A setting that is written back (not an upstream's) holding an address with a password:
/// the plan, the log and the steps show it without the password, and the undo still puts
/// the value back as it was.
#[tokio::test(flavor = "current_thread")]
async fn undo_hides_credentials_of_a_branch_setting_it_writes_back() {
    let repo = based();
    repo.git(&["branch", "feat"]);
    repo.git(&[
        "config",
        "branch.feat.pushRemote",
        "https://user:secret@example.com/r.git",
    ]);
    let (writer, oplog) = repo.writer();
    writer.branch_delete("feat", true).await.unwrap();

    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    assert!(
        plan.commands
            .iter()
            .any(|c| c.starts_with("git config --local --add -- ")
                && c.contains("branch.feat.pushRemote")),
        "{plan:?}"
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(
        repo.git(&["config", "--get", "branch.feat.pushRemote"]),
        "https://user:secret@example.com/r.git"
    );
    let shown = format!("{plan:?}\n{:?}\n{:?}", oplog.list(), writer.steps());
    assert!(!shown.contains("secret"), "{shown}");
}

/// A token-shaped word (a GitHub token's prefix and 36 letters), built from parts so that
/// no token-shaped literal sits in the source.
pub(crate) fn token_word() -> String {
    format!("{}{}{}", "gh", "p_", "abcdefghijklmnopqrstuvwxyzABCDEFGHIJ")
}

/// An scp-form address holding a password shape (`user:password@host:path`): the log's
/// scrub reads only words holding `://`, so it leaves this one as it is.
pub(crate) fn scp_with_password() -> String {
    format!(
        "{}:{}@{}:{}",
        "deploy",
        ["hunt", "er2-", "pass"].concat(),
        "git.example.com",
        "team/r.git"
    )
}

/// A writer like [`TestRepo::writer_with_env`] (its Git sees the clean environment plus
/// `extra`, as the app's Git sees the login shell's) whose operation log also hands every entry it adds
/// to the returned list, as the log's event does for the interface.
pub(crate) fn writer_hearing(
    repo: &TestRepo,
    extra: &[(&str, &str)],
) -> (
    RepoWriter,
    std::sync::Arc<memegit_core::oplog::OpLog>,
    std::sync::Arc<std::sync::Mutex<Vec<memegit_core::oplog::OpLogEntry>>>,
) {
    use std::sync::{Arc, Mutex};
    let heard = Arc::new(Mutex::new(Vec::new()));
    let sink = heard.clone();
    let oplog = Arc::new(memegit_core::oplog::OpLog::new(move |e| {
        sink.lock().unwrap().push(e.clone());
    }));
    let git = memegit_core::platform::locate_git().expect("locate git");
    let runner = memegit_core::write::GitRunner::new(
        git,
        memegit_core::write::EnvSource::fixed(repo.clean_env_with(extra)),
        oplog.clone(),
        None,
        None,
    );
    let writer = RepoWriter::new(repo.repo(), Arc::new(runner), 1);
    (writer, oplog, heard)
}

/// Every `branch.<name>.*` entry of the repository's own config file, as Git reads them
/// (`--null`: a value's newline stays a byte of the value).
pub(crate) fn branch_entries(repo: &TestRepo, name: &str) -> Vec<u8> {
    repo.git_bytes(&[
        "config",
        "--local",
        "--null",
        "--get-regexp",
        &format!("^branch\\.{}\\.", regex_quote(name)),
    ])
}

/// `text` with every character a regular expression reads as an operator escaped.
fn regex_quote(text: &str) -> String {
    let mut quoted = String::new();
    for c in text.chars() {
        if "\\^$.|?*+()[]{}".contains(c) {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted
}

/// sec-undo: a deleted branch's setting whose value begins with `-` and reads as an option
/// to Git (`--file=<another file>`): the undo writes it back with `--local` and `--` before
/// the key, as a value, byte for byte, and no other file is written.
#[tokio::test(flavor = "current_thread")]
async fn delete_undo_writes_a_value_that_looks_like_an_option_back_as_a_value() {
    let repo = based();
    let elsewhere = repo.path().parent().unwrap().join("elsewhere-config");
    let value = format!("--file={}", elsewhere.display());
    repo.git(&["branch", "feat"]);
    repo.git(&["config", "--add", "branch.feat.description", &value]);
    let before = branch_entries(&repo, "feat");
    let (writer, _) = repo.writer();
    writer.branch_delete("feat", true).await.unwrap();

    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    assert!(
        plan.commands
            .iter()
            .any(|c| c == "git config --local --add -- branch.feat.description <value>"),
        "{:?}",
        plan.commands
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(branch_entries(&repo, "feat"), before);
    assert_eq!(
        repo.git(&["config", "--get-all", "branch.feat.description"]),
        value
    );
    assert!(!elsewhere.exists(), "Git read the value as an option");
}

/// sec-undo: a deleted branch's settings holding a bare token and an scp-form address with a
/// password come back byte for byte, and neither value is in the plan, the operation log
/// (its entries and the event each one sends), the steps, or the error and the finishing
/// plan when the undo stops half-way at a write-back.
#[tokio::test(flavor = "current_thread")]
async fn delete_undo_never_shows_a_value_it_writes_back() {
    let repo = based();
    let (token, scp) = (token_word(), scp_with_password());
    repo.git(&["branch", "feat"]);
    repo.git(&["config", "--add", "branch.feat.description", &token]);
    repo.git(&["config", "--add", "branch.feat.pushRemote", &scp]);
    let before = branch_entries(&repo, "feat");
    let (writer, oplog, heard) = writer_hearing(&repo, &[]);
    writer.branch_delete("feat", true).await.unwrap();
    let hidden = |shown: &str, place: &str| {
        assert!(!shown.contains(&token), "{place}: {shown}");
        assert!(!shown.contains(&scp), "{place}: {shown}");
        assert!(!shown.contains("er2-pass"), "{place}: {shown}");
    };

    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    assert_eq!(
        plan.commands[1..],
        [
            "git config --local --add -- branch.feat.description <value>",
            "git config --local --add -- branch.feat.pushRemote <value>",
        ]
    );
    hidden(&format!("{plan:?}"), "plan");

    // The config file locked: the branch comes back, then the first write-back fails.
    let lock = repo.path().join(".git/config.lock");
    std::fs::write(&lock, b"").unwrap();
    let err = undo_newest(&writer).await.unwrap_err();
    assert!(
        err.message.starts_with("The undo stopped half-way: git config --local --add -- branch.feat.description <value> failed"),
        "{err:?}"
    );
    hidden(&format!("{err:?}"), "error");
    let finish = writer.undo_plan().await.unwrap();
    assert!(
        finish
            .title
            .as_deref()
            .is_some_and(|t| t.starts_with("Finish undo")),
        "{finish:?}"
    );
    hidden(&format!("{finish:?}"), "finishing plan");

    std::fs::remove_file(&lock).unwrap();
    undo_newest(&writer).await.unwrap();
    assert_eq!(branch_entries(&repo, "feat"), before);
    assert_eq!(repo.git(&["config", "branch.feat.description"]), token);
    assert_eq!(repo.git(&["config", "branch.feat.pushRemote"]), scp);
    assert_undone(&writer, 1);
    hidden(&format!("{:?}", oplog.list()), "log");
    hidden(&format!("{:?}", heard.lock().unwrap()), "log events");
    hidden(&format!("{:?}", writer.steps()), "steps");
}

/// sec-undo: several entries with one key come back in order and complete; an empty value
/// and one holding a newline come back as Git stored them (the record keeps each value as
/// Git reads it, and `git config --add` writes it escaped).
#[tokio::test(flavor = "current_thread")]
async fn delete_undo_puts_back_repeated_empty_and_multi_line_values_as_git_stored_them() {
    let repo = based();
    repo.git(&["branch", "feat"]);
    for value in ["one", "two", "", "three"] {
        repo.git(&["config", "--add", "branch.feat.note", value]);
    }
    repo.git(&["config", "--add", "branch.feat.empty", ""]);
    repo.git(&["config", "--add", "branch.feat.lines", "first\nsecond"]);
    let before = branch_entries(&repo, "feat");
    assert!(before.windows(13).any(|w| w == b"first\nsecond\0"));
    let (writer, _) = repo.writer();
    writer.branch_delete("feat", true).await.unwrap();
    undo_newest(&writer).await.unwrap();
    assert_eq!(
        String::from_utf8_lossy(&branch_entries(&repo, "feat")),
        String::from_utf8_lossy(&before)
    );
    assert_undone(&writer, 1);
}

/// sec-undo fix round 1 (M-4): values Git must quote or escape in the file (leading and
/// trailing spaces, a tab, `#`, `;`, double quotes, a backslash), and an inline comment and
/// a continued line read by Git, come back byte for byte as Git reads them.
#[tokio::test(flavor = "current_thread")]
async fn delete_undo_puts_back_values_git_quotes_and_escapes_byte_for_byte() {
    let repo = based();
    repo.git(&["branch", "feat"]);
    for value in [
        "  two spaces before and after  ",
        "a\ttab",
        "hash # and semi ; inside",
        "#leading hash",
        "say \"hi\"",
        "back\\slash \\n not a newline",
        " \t\"#;\\ all at once ; ",
    ] {
        repo.git(&["config", "--add", "branch.feat.note", value]);
    }
    // Written by hand: an inline comment after an unquoted value, and a continued line.
    let config = repo.path().join(".git/config");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text.push_str("[branch \"feat\"]\n\tcommented = kept ; dropped\n\tcontinued = one \\\n two\n");
    std::fs::write(&config, text).unwrap();
    let before = branch_entries(&repo, "feat");
    assert!(
        String::from_utf8_lossy(&before).contains("branch.feat.commented\nkept\0"),
        "{}",
        String::from_utf8_lossy(&before)
    );
    let (writer, _) = repo.writer();
    writer.branch_delete("feat", true).await.unwrap();
    undo_newest(&writer).await.unwrap();
    assert_eq!(
        String::from_utf8_lossy(&branch_entries(&repo, "feat")),
        String::from_utf8_lossy(&before)
    );
    assert_undone(&writer, 1);
}

/// sec-undo: a branch whose name holds a `"` and a `.` is written back into its own section
/// only: Git escapes the `"` in the section header, and reads the variable after the key's
/// last dot, which is the captured one (the planner refuses any other key).
#[tokio::test(flavor = "current_thread")]
async fn delete_undo_of_a_branch_named_with_a_quote_and_a_dot_writes_its_own_section_only() {
    let repo = based();
    let name = "we\"ird.x";
    repo.git(&["branch", name]);
    repo.git(&["branch", "we"]);
    repo.git(&["config", "branch.we.description", "the other one"]);
    repo.git(&["config", "branch.we\"ird.description", "a look-alike"]);
    repo.git(&["config", &format!("branch.{name}.description"), "mine"]);
    let all_before = repo.git(&["config", "--local", "--list"]);
    let (writer, _) = repo.writer();
    writer.branch_delete(name, true).await.unwrap();
    assert!(!repo.try_git(&["config", &format!("branch.{name}.description")]));
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.git(&["config", "--local", "--list"]), all_before);
    assert_eq!(
        repo.git(&["config", &format!("branch.{name}.description")]),
        "mine"
    );
    let file = std::fs::read_to_string(repo.path().join(".git/config")).unwrap();
    assert!(file.contains("[branch \"we\\\"ird.x\"]"), "{file}");
}

/// sec-undo: Git's `branch -D` leaves the section of a branch whose name holds a `]`, so the
/// undo of its delete refuses before writing anything, with the line of a section that
/// exists again.
#[tokio::test(flavor = "current_thread")]
async fn delete_undo_of_a_branch_named_with_a_bracket_refuses_before_writing() {
    let repo = based();
    let name = "q]z";
    repo.git(&["branch", name]);
    repo.git(&["config", &format!("branch.{name}.description"), "mine"]);
    let (writer, _) = repo.writer();
    writer.branch_delete(name, true).await.unwrap();
    let file = std::fs::read(repo.path().join(".git/config")).unwrap();
    assert_refused(
        &repo,
        &writer,
        "Settings for the branch q]z exist again in this repository's configuration; \
         memegit does not add the saved ones a second time. Remove the section branch.q]z \
         first.",
    )
    .await;
    assert_eq!(
        std::fs::read(repo.path().join(".git/config")).unwrap(),
        file
    );
    assert!(!repo.try_git(&["rev-parse", "--verify", "-q", "refs/heads/q]z"]));
}

/// sec-undo: with `GIT_CONFIG` naming another file in the environment the app hands on, the
/// runner removes it (as it removes `GIT_DIR`): the settings go back into the repository's
/// own file, the undo completes, and the other file is untouched.
#[tokio::test(flavor = "current_thread")]
async fn delete_undo_writes_settings_only_to_the_repositorys_own_file() {
    let repo = based();
    let elsewhere = repo.path().parent().unwrap().join("pointed-config");
    std::fs::write(&elsewhere, b"[core]\n\tbare = false\n").unwrap();
    repo.git(&["branch", "feat"]);
    repo.git(&["config", "branch.feat.description", "the feature"]);
    let (writer, _) = repo.writer_with_env(&[("GIT_CONFIG", elsewhere.to_str().unwrap())]);
    writer.branch_delete("feat", true).await.unwrap();
    undo_newest(&writer).await.unwrap();
    assert_undone(&writer, 1);
    assert_eq!(
        repo.git(&["config", "--local", "branch.feat.description"]),
        "the feature"
    );
    assert_eq!(
        std::fs::read(&elsewhere).unwrap(),
        b"[core]\n\tbare = false\n"
    );
}

/// Git's tracing, switched on in the environment the app hands on (the sign-in's worst
/// case): each of these prints the command's whole argument list on standard error.
pub(crate) const TRACING: [(&str, &str); 3] = [
    ("GIT_TRACE", "1"),
    ("GIT_TRACE2", "1"),
    ("GIT_TRACE2_EVENT", "1"),
];

/// sec-undo fix round 1 (I-1): with Git's tracing on in the environment the app hands on,
/// a deleted branch's value it writes back is in none of the log entries' commands and
/// outputs, the plan, or the half-way error's message and detail: the runner switches
/// Git's tracing off for every run.
#[tokio::test(flavor = "current_thread")]
async fn delete_undo_keeps_a_value_out_of_gits_trace() {
    let repo = based();
    let token = token_word();
    repo.git(&["branch", "feat"]);
    repo.git(&["config", "--add", "branch.feat.description", &token]);
    let before = branch_entries(&repo, "feat");
    let (writer, oplog, heard) = writer_hearing(&repo, &TRACING);
    writer.branch_delete("feat", true).await.unwrap();
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    assert!(!format!("{plan:?}").contains(&token), "{plan:?}");

    let lock = repo.path().join(".git/config.lock");
    std::fs::write(&lock, b"").unwrap();
    let err = undo_newest(&writer).await.unwrap_err();
    assert!(
        err.message.starts_with("The undo stopped half-way"),
        "{err:?}"
    );
    assert!(!err.message.contains(&token), "{}", err.message);
    let detail = err.detail.clone().unwrap_or_default();
    assert!(!detail.contains(&token), "{detail}");
    std::fs::remove_file(&lock).unwrap();
    undo_newest(&writer).await.unwrap();
    assert_eq!(branch_entries(&repo, "feat"), before);
    for entry in oplog.list().iter().chain(heard.lock().unwrap().iter()) {
        assert!(!entry.command.contains(&token), "{}", entry.command);
        assert!(!entry.output.contains(&token), "{}", entry.output);
    }
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_a_fast_forward_pull_is_not_refused_as_published() {
    let never = CancelToken::new();
    let remote = remote_with_commit();
    let repo = TestRepo::clone_from(&remote);
    let theirs = TestRepo::clone_from(&remote);
    theirs.write("b.txt", b"theirs\n");
    theirs.commit("theirs");
    theirs.git(&["push", "-q", "origin", "main"]);
    let main = repo.git(&["rev-parse", "main"]);
    let (writer, _) = repo.writer();
    assert_eq!(
        writer
            .pull(None, PullMode::FfIfPossible, ignore(), &never)
            .await
            .unwrap(),
        OpOutcome::Done
    );
    assert_ne!(repo.git(&["rev-parse", "main"]), main);

    assert_eq!(writer.undo_plan().await.unwrap().refusal, None);
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.git(&["rev-parse", "main"]), main);
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn a_partly_undone_create_and_switch_can_be_finished() {
    let repo = based();
    let before = repo.state();
    let (writer, _) = repo.writer();
    writer.branch_create("feat", "main", true).await.unwrap();
    // Refuses every reference change to `feat`: `git branch -D` fails, the switch back
    // (which changes HEAD only) does not.
    repo.hook(
        "reference-transaction",
        "#!/bin/sh\nwhile read old new name; do\n  \
         if [ \"$name\" = refs/heads/feat ]; then exit 1; fi\ndone\nexit 0\n",
    );

    let err = undo_newest(&writer).await.unwrap_err();
    assert!(
        err.message.starts_with("The undo stopped half-way"),
        "{err:?}"
    );
    let step = writer
        .steps()
        .steps
        .into_iter()
        .find(|s| s.number == 1)
        .unwrap();
    assert_eq!(step.undo, UndoState::PartlyUndone);
    assert_eq!(repo.state().head, "refs/heads/main");
    assert!(matches!(
        writer.steps().target,
        UndoTarget::Step {
            number: 1,
            finish: true,
            ..
        }
    ));

    std::fs::remove_file(repo.path().join(".git/hooks/reference-transaction")).unwrap();
    undo_newest(&writer).await.unwrap();
    assert!(!repo.try_git(&["rev-parse", "--verify", "-q", "refs/heads/feat"]));
    assert_eq!(repo.state(), before);
    assert_undone(&writer, 1);
}

/// A `pre-commit` hook that writes the `gc.auto` and `maintenance.auto` its commit sees
/// to `../gc.txt`.
fn gc_hook(repo: &TestRepo) -> std::path::PathBuf {
    write_executable(
        &repo.path().join(".git/hooks/pre-commit"),
        "#!/bin/sh\n{ echo \"$(git config --get gc.auto)\"; \
         echo \"$(git config --get maintenance.auto)\"; } > ../gc.txt\n",
    );
    repo.path().parent().unwrap().join("gc.txt")
}

/// The gc lines logged in step `number`.
fn gc_lines(oplog: &memegit_core::oplog::OpLog, number: u32) -> usize {
    oplog
        .list()
        .iter()
        .filter(|e| e.step == Some(number) && e.command == GC_HELD)
        .count()
}

#[tokio::test(flavor = "current_thread")]
async fn a_rebase_that_stopped_and_was_continued_holds_gc_off() {
    let repo = diverged(&["a.txt", "b.txt"]);
    let (writer, oplog) = repo.writer();
    assert_eq!(writer.rebase("other").await.unwrap(), OpOutcome::Conflicts);
    assert_eq!(newest(&writer).undo, UndoState::InProgress(OpKind::Rebase));
    assert_eq!(gc_lines(&oplog, 1), 0, "not logged while stopped");

    writer
        .conflict_take("a.txt", ConflictSide::Theirs)
        .await
        .unwrap();
    repo.write("b.txt", b"resolved\n");
    writer.conflict_mark_resolved("b.txt").await.unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    let rebase = writer
        .steps()
        .steps
        .into_iter()
        .find(|s| s.number == 1)
        .unwrap();
    assert_eq!(rebase.undo, UndoState::CanBeUndone);
    assert_eq!(gc_lines(&oplog, 1), 1, "logged by the continue");

    let gc = gc_hook(&repo);
    repo.write("c.txt", b"c\n");
    repo.git(&["add", "c.txt"]);
    writer.commit("after the rebase", false).await.unwrap();
    assert_eq!(std::fs::read_to_string(&gc).unwrap(), "0\nfalse\n");
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_a_fast_forward_merge_puts_the_branch_back() {
    let repo = based();
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.write("o.txt", b"other\n");
    repo.commit("other");
    repo.git(&["switch", "-q", "main"]);
    let base = repo.git(&["rev-parse", "HEAD"]);
    let before = repo.state();
    let (writer, _) = repo.writer();
    assert_eq!(
        writer
            .merge("other", FastForward::WhenPossible)
            .await
            .unwrap(),
        OpOutcome::Done
    );

    assert_eq!(
        plan_lines(&writer).await,
        [format!(
            "Moves main back to {}, where it was before the merge.",
            short(&base)
        )]
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_a_merge_commit_made_instead_of_a_fast_forward_puts_the_branch_back() {
    let repo = based();
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.write("o.txt", b"other\n");
    repo.commit("other");
    repo.git(&["switch", "-q", "main"]);
    let base = repo.git(&["rev-parse", "HEAD"]);
    let before = repo.state();
    let (writer, _) = repo.writer();
    assert_eq!(
        writer.merge("other", FastForward::Never).await.unwrap(),
        OpOutcome::Done
    );
    assert_eq!(repo.git(&["rev-list", "--count", "--merges", "HEAD"]), "1");

    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), base);
    assert_eq!(repo.state(), before);
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_a_merge_commit_puts_the_branch_back() {
    let repo = based();
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.write("o.txt", b"other\n");
    repo.commit("other");
    repo.git(&["switch", "-q", "main"]);
    repo.write("m.txt", b"main\n");
    repo.commit("main");
    let before = repo.state();
    let (writer, _) = repo.writer();
    assert_eq!(
        writer.merge("other", FastForward::Never).await.unwrap(),
        OpOutcome::Done
    );
    assert_eq!(repo.git(&["rev-list", "--count", "--merges", "HEAD"]), "1");

    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_cherry_pick_and_of_revert_put_the_branch_back() {
    let repo = based();
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.write("o.txt", b"other\n");
    let picked = repo.commit("other");
    repo.git(&["switch", "-q", "main"]);
    let before = repo.state();
    let (writer, _) = repo.writer();
    assert_eq!(writer.cherry_pick(&picked).await.unwrap(), OpOutcome::Done);
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert_undone(&writer, 1);

    repo.write("a.txt", b"second\n");
    let second = repo.commit("second");
    let before = repo.state();
    assert_eq!(writer.revert(&second).await.unwrap(), OpOutcome::Done);
    assert_eq!(
        plan_lines(&writer).await,
        [format!(
            "Moves main back to {}, where it was before the revert.",
            short(&second)
        )]
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert_undone(&writer, 3);
}

/// `main` at "base", and `topic` with `t1`, `t2` and `t3`, each adding its own file
/// (`f1.txt`, `f2.txt`, `f3.txt`); when `conflicting`, `main` then adds a different
/// `f2.txt`, so `t2` conflicts with it. `main` checked out; the ids newest first.
fn topic_of_three(conflicting: bool) -> (TestRepo, Vec<String>) {
    let repo = based();
    repo.git(&["switch", "-q", "-c", "topic"]);
    let mut ids = Vec::new();
    for n in 1..=3 {
        repo.write(&format!("f{n}.txt"), format!("t{n}\n").as_bytes());
        ids.insert(0, repo.commit(&format!("t{n}")));
    }
    repo.git(&["switch", "-q", "main"]);
    if conflicting {
        repo.write("f2.txt", b"main\n");
        repo.commit("main f2");
    }
    (repo, ids)
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_a_cherry_pick_run_puts_the_branch_back() {
    let (repo, run) = topic_of_three(false);
    let main = repo.git(&["rev-parse", "main"]);
    let before = repo.state();
    let (writer, _) = repo.writer();
    assert_eq!(writer.cherry_pick_run(&run).await.unwrap(), OpOutcome::Done);
    assert_eq!(newest(&writer).title, "Cherry-pick 3 commits");
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.git(&["rev-parse", "main"]), main);
    assert_eq!(repo.state(), before);
    assert_undone(&writer, 1);

    // Stopped by a conflict on the second, then continued: still one step, one undo.
    let (repo, run) = topic_of_three(true);
    let main = repo.git(&["rev-parse", "main"]);
    let before = repo.state();
    let (writer, _) = repo.writer();
    assert_eq!(
        writer.cherry_pick_run(&run).await.unwrap(),
        OpOutcome::Conflicts
    );
    repo.write("f2.txt", b"resolved\n");
    writer.conflict_mark_resolved("f2.txt").await.unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    let step = writer
        .steps()
        .steps
        .into_iter()
        .find(|s| s.number == 1)
        .expect("the run's step");
    assert_eq!(step.kind, StepKind::CherryPick);
    assert_eq!(step.undo, UndoState::CanBeUndone, "{step:?}");
    assert!(matches!(
        writer.steps().target,
        UndoTarget::Step { number: 1, .. }
    ));
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.git(&["rev-parse", "main"]), main);
    assert_eq!(repo.state(), before);
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_a_cherry_pick_run_after_a_skip_takes_back_everything() {
    // `t1`'s change is on `main` already: the run of `t2` and `t1` stops on `t1`, empty.
    let (repo, ids) = topic_of_three(false);
    repo.write("f1.txt", b"t1\n");
    repo.commit("main f1");
    let run = vec![ids[1].clone(), ids[2].clone()];
    let main = repo.git(&["rev-parse", "main"]);
    let before = repo.state();
    let (writer, _) = repo.writer();
    writer.cherry_pick_run(&run).await.unwrap_err();
    let status = crate::common::status(&repo.repo()).unwrap();
    assert_eq!(status.in_progress, Some(OpKind::CherryPick));

    // Skip goes on with `t2`, inside the run's own step.
    assert_eq!(writer.op_skip(false).await.unwrap(), OpOutcome::Done);
    assert_eq!(repo.git(&["log", "--format=%s", "-1"]), "t2");
    let step = writer
        .steps()
        .steps
        .into_iter()
        .find(|s| s.number == 1)
        .expect("the run's step");
    assert_eq!(step.kind, StepKind::CherryPick);
    assert_eq!(step.undo, UndoState::CanBeUndone, "{step:?}");

    // One undo: the branch at its old tip, nothing in progress.
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.git(&["rev-parse", "main"]), main);
    assert_eq!(repo.state(), before);
    let status = crate::common::status(&repo.repo()).unwrap();
    assert_eq!(status.in_progress, None);
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_a_rebase_that_stopped_and_was_continued_puts_the_branch_back() {
    let repo = diverged(&["a.txt", "b.txt"]);
    let main = repo.git(&["rev-parse", "main"]);
    let before = repo.state();
    let (writer, _) = repo.writer();
    assert_eq!(writer.rebase("other").await.unwrap(), OpOutcome::Conflicts);
    writer
        .conflict_take("a.txt", ConflictSide::Theirs)
        .await
        .unwrap();
    repo.write("b.txt", b"resolved\n");
    writer.conflict_mark_resolved("b.txt").await.unwrap();
    assert_eq!(writer.op_continue(false).await.unwrap(), OpOutcome::Done);
    assert!(matches!(
        writer.steps().target,
        UndoTarget::Step { number: 1, .. }
    ));

    assert_eq!(
        plan_lines(&writer).await,
        [format!(
            "Moves main back to {}, where it was before the rebase.",
            short(&main)
        )]
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.git(&["rev-parse", "main"]), main);
    assert_eq!(repo.state(), before);
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_pull_moves_the_branch_back_and_keeps_what_it_fetched() {
    let never = CancelToken::new();
    let remote = remote_with_commit();
    let repo = TestRepo::clone_from(&remote);
    let theirs = TestRepo::clone_from(&remote);
    theirs.write("b.txt", b"theirs\n");
    let fetched = theirs.commit("theirs");
    theirs.git(&["push", "-q", "origin", "main"]);
    let main = repo.git(&["rev-parse", "main"]);
    let (writer, _) = repo.writer();
    assert_eq!(
        writer
            .pull(None, PullMode::FfIfPossible, ignore(), &never)
            .await
            .unwrap(),
        OpOutcome::Done
    );

    let lines = plan_lines(&writer).await;
    assert_eq!(
        lines,
        [
            format!(
                "Moves main back to {}, where it was before the pull.",
                short(&main)
            ),
            "What the pull fetched stays.".into(),
        ]
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.git(&["rev-parse", "main"]), main);
    assert_eq!(
        repo.git(&["rev-parse", "refs/remotes/origin/main"]),
        fetched
    );
    assert_eq!(repo.read("a.txt"), b"base\n");
    assert!(!repo.path().join("b.txt").exists());
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn l10_rebase_undo_moves_back_every_branch_it_moved() {
    let repo = based();
    repo.git(&["config", "rebase.updateRefs", "true"]);
    repo.git(&["branch", "old"]);
    repo.git(&["switch", "-q", "-c", "feat"]);
    repo.write("f1.txt", b"f1\n");
    repo.commit("f1");
    repo.git(&["branch", "part"]);
    repo.write("f2.txt", b"f2\n");
    repo.commit("f2");
    repo.git(&["switch", "-q", "main"]);
    repo.write("m.txt", b"m\n");
    repo.commit("m");
    repo.git(&["switch", "-q", "feat"]);
    let part = repo.git(&["rev-parse", "part"]);
    let before = repo.state();
    let (writer, _) = repo.writer();
    assert_eq!(writer.rebase("main").await.unwrap(), OpOutcome::Done);
    assert_ne!(
        repo.git(&["rev-parse", "part"]),
        part,
        "updateRefs moved it"
    );

    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None);
    assert_eq!(
        plan.lines[1],
        UndoLine {
            text: "Also moves back:".into(),
            paths: vec!["part".into()],
        }
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_stash_save_with_untracked_files_puts_them_back() {
    let repo = based();
    repo.write("b.txt", b"b\n");
    repo.commit("b");
    repo.write("a.txt", b"staged\n");
    repo.git(&["add", "a.txt"]);
    repo.write("a.txt", b"staged, then edited\n");
    repo.write("b.txt", b"unstaged\n");
    repo.write("u.txt", b"untracked\n");
    let before = repo.state();
    let (writer, _) = repo.writer();
    writer.stash_save(None).await.unwrap();
    assert!(!repo.path().join("u.txt").exists());

    assert_eq!(
        writer.undo_plan().await.unwrap().lines,
        [line(
            "Puts the stashed changes back and removes the stash entry."
        )]
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert!(!repo.try_git(&["rev-parse", "--verify", "-q", "refs/stash"]));
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn stash_undo_keeps_an_edit_to_another_file() {
    let repo = based();
    repo.write("c.txt", b"c\n");
    repo.commit("c");
    repo.write("a.txt", b"staged\n");
    repo.git(&["add", "a.txt"]);
    let (writer, _) = repo.writer();
    writer.stash_save(Some("work")).await.unwrap();
    repo.write("c.txt", b"edited after\n");

    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.index_content("a.txt"), b"staged\n");
    assert_eq!(repo.read("a.txt"), b"staged\n");
    assert_eq!(repo.read("c.txt"), b"edited after\n");
    assert_eq!(repo.index_content("c.txt"), b"c\n");
    assert!(repo.state().stash.is_empty());
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn l11_stash_undo_refuses_when_an_untracked_path_of_the_stash_exists() {
    let repo = based();
    repo.write("a.txt", b"changed\n");
    repo.write("u", b"untracked\n");
    let (writer, _) = repo.writer();
    writer.stash_save(None).await.unwrap();
    repo.write("u", b"made again\n");

    assert_refused(
        &repo,
        &writer,
        "Files Git does not track are where the undo would write: u. Move them away first.",
    )
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_drop_stash_brings_the_entry_back_as_the_newest() {
    let repo = based();
    repo.write("a.txt", b"one\n");
    repo.git(&["stash", "push", "-q", "-m", "one"]);
    repo.write("a.txt", b"two\n");
    repo.git(&["stash", "push", "-q", "-m", "two"]);
    let newest_entry = repo.git(&["rev-parse", "stash@{0}"]);
    let before = repo.state();
    let (writer, _) = repo.writer();
    writer.stash_drop(0, &newest_entry).await.unwrap();

    assert_eq!(
        plan_lines(&writer).await,
        ["Brings back the stash “On main: two” as the newest entry."]
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.state(), before);
    assert_eq!(repo.git(&["rev-parse", "stash@{0}"]), newest_entry);
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn l1_commit_undo_refuses_after_head_moved_to_another_branch() {
    let repo = based();
    repo.git(&["branch", "feat"]);
    let feat = repo.git(&["rev-parse", "feat"]);
    repo.write("a.txt", b"change\n");
    repo.git(&["add", "a.txt"]);
    let (writer, _) = repo.writer();
    writer.commit("on main", false).await.unwrap();
    repo.git(&["switch", "-q", "feat"]);

    assert_refused(
        &repo,
        &writer,
        "You are on feat now; this step was made on main.",
    )
    .await;
    assert_eq!(repo.git(&["rev-parse", "feat"]), feat);
}

#[tokio::test(flavor = "current_thread")]
async fn commit_undo_refuses_when_the_branch_moved() {
    let repo = based();
    let base = repo.git(&["rev-parse", "HEAD"]);
    repo.write("a.txt", b"change\n");
    repo.git(&["add", "a.txt"]);
    let (writer, _) = repo.writer();
    let made = writer.commit("change", false).await.unwrap();
    repo.git(&["update-ref", "refs/heads/main", &base]);

    assert_refused(
        &repo,
        &writer,
        &format!(
            "main has moved since this step (it was {}, it is now {}).",
            short(&made),
            short(&base)
        ),
    )
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn undo_run_checks_again_and_refuses_what_moved_after_the_plan() {
    let repo = based();
    repo.write("a.txt", b"change\n");
    repo.git(&["add", "a.txt"]);
    let (writer, _) = repo.writer();
    let made = writer.commit("change", false).await.unwrap();
    assert_eq!(writer.undo_plan().await.unwrap().refusal, None);

    repo.git(&["commit", "-q", "--allow-empty", "-m", "in the terminal"]);
    let now = repo.git(&["rev-parse", "HEAD"]);
    let moved = repo.state();
    let err = undo_newest(&writer).await.unwrap_err();
    assert_eq!(
        err.message,
        format!(
            "main has moved since this step (it was {}, it is now {}).",
            short(&made),
            short(&now)
        )
    );
    assert_eq!(repo.state(), moved);
}

/// `main` tracks `.env`; `other` stops tracking it and ignores it.
fn env_branches() -> TestRepo {
    let repo = based();
    repo.write(".env", b"committed\n");
    repo.commit("env");
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.git(&["rm", "-q", ".env"]);
    repo.write(".gitignore", b".env\n");
    repo.commit("ignore env");
    repo.git(&["switch", "-q", "main"]);
    repo
}

#[tokio::test(flavor = "current_thread")]
async fn l2_merge_undo_refuses_when_an_ignored_file_is_in_the_way() {
    let repo = env_branches();
    let (writer, _) = repo.writer();
    assert_eq!(
        writer
            .merge("other", FastForward::WhenPossible)
            .await
            .unwrap(),
        OpOutcome::Done
    );
    assert!(!repo.path().join(".env").exists());
    repo.write(".env", b"mine\n");

    assert_refused(
        &repo,
        &writer,
        "Files Git does not track are where the undo would write: .env. Move them away first.",
    )
    .await;
    assert_eq!(repo.read(".env"), b"mine\n");
}

#[tokio::test(flavor = "current_thread")]
async fn l2_switch_undo_refuses_when_an_ignored_file_is_in_the_way() {
    let repo = env_branches();
    let (writer, _) = repo.writer();
    writer.branch_switch("other").await.unwrap();
    assert!(!repo.path().join(".env").exists());
    repo.write(".env", b"mine\n");

    assert_refused(
        &repo,
        &writer,
        "Files Git does not track are where the undo would write: .env. Move them away first.",
    )
    .await;
    assert_eq!(repo.read(".env"), b"mine\n");
}

#[tokio::test(flavor = "current_thread")]
async fn commit_undo_refuses_when_the_commit_is_on_the_upstream() {
    let remote = remote_with_commit();
    let repo = TestRepo::clone_from(&remote);
    repo.write("b.txt", b"b\n");
    repo.git(&["add", "b.txt"]);
    let (writer, _) = repo.writer();
    writer.commit("b", false).await.unwrap();
    assert_eq!(writer.undo_plan().await.unwrap().refusal, None);
    repo.git(&["push", "-q", "origin", "main"]);
    assert_refused(&repo, &writer, "This is already on origin/main.").await;

    // An upstream that is a local branch.
    let repo = based();
    repo.git(&["switch", "-q", "-c", "feat"]);
    repo.git(&["config", "branch.feat.remote", "."]);
    repo.git(&["config", "branch.feat.merge", "refs/heads/main"]);
    repo.write("f.txt", b"f\n");
    repo.git(&["add", "f.txt"]);
    let (writer, _) = repo.writer();
    writer.commit("f", false).await.unwrap();
    assert_eq!(writer.undo_plan().await.unwrap().refusal, None);
    repo.git(&["update-ref", "refs/heads/main", "feat"]);
    assert_refused(&repo, &writer, "This is already on main.").await;

    // A branch with no upstream when the step ended, pushed with `-u` afterwards.
    let repo = TestRepo::clone_from(&remote);
    repo.git(&["switch", "-q", "-c", "feat"]);
    repo.write("f.txt", b"f\n");
    repo.git(&["add", "f.txt"]);
    let (writer, _) = repo.writer();
    writer.commit("f", false).await.unwrap();
    assert_eq!(writer.undo_plan().await.unwrap().refusal, None);
    repo.git(&["push", "-q", "-u", "origin", "feat"]);
    assert_refused(&repo, &writer, "This is already on origin/feat.").await;
}

#[tokio::test(flavor = "current_thread")]
async fn commit_undo_refuses_when_the_upstream_was_changed_to_one_that_has_the_commit() {
    let remote = remote_with_commit();
    let repo = TestRepo::clone_from(&remote);
    repo.git(&["push", "-q", "origin", "main:a", "main:b"]);
    repo.git(&["fetch", "-q", "origin"]);
    repo.git(&["switch", "-q", "-c", "a", "--track", "origin/a"]);
    repo.write("a2.txt", b"a2\n");
    repo.git(&["add", "a2.txt"]);
    let (writer, _) = repo.writer();
    writer.commit("a2", false).await.unwrap();
    assert_eq!(writer.undo_plan().await.unwrap().refusal, None);

    repo.git(&["push", "-q", "origin", "a:b"]);
    repo.git(&["branch", "-q", "--set-upstream-to=origin/b"]);
    assert_refused(&repo, &writer, "This is already on origin/b.").await;
}

#[tokio::test(flavor = "current_thread")]
async fn l5_old_stash_dropped_then_pruned_says_the_data_is_gone() {
    let repo = based();
    let (writer, _) = repo.writer();
    writer.branch_create("kept", "main", false).await.unwrap();
    repo.write("a.txt", b"stashed\n");
    repo.git(&["stash", "push", "-q"]);
    let entry = repo.git(&["rev-parse", "stash@{0}"]);
    writer.stash_drop(0, &entry).await.unwrap();
    repo.git(&["reflog", "expire", "--expire-unreachable=now", "--all"]);
    repo.git(&["gc", "-q", "--prune=now"]);
    assert!(!repo.try_git(&["cat-file", "-e", &entry]), "pruned");

    assert_eq!(
        writer.undo_plan().await.unwrap().refusal.as_deref(),
        Some(DATA_GONE)
    );
    let drop = writer
        .steps()
        .steps
        .into_iter()
        .find(|s| s.number == 2)
        .unwrap();
    assert_eq!(drop.undo, UndoState::Cannot(CannotUndo::DataGone));
    assert!(matches!(
        writer.steps().target,
        UndoTarget::Step { number: 1, .. }
    ));
}

#[tokio::test(flavor = "current_thread")]
async fn l5_automatic_gc_is_off_for_the_apps_commands_while_a_dropped_stash_can_be_undone() {
    let repo = based();
    let gc = gc_hook(&repo);
    repo.write("a.txt", b"stashed\n");
    repo.git(&["stash", "push", "-q"]);
    let entry = repo.git(&["rev-parse", "stash@{0}"]);
    let (writer, oplog) = repo.writer();
    writer.stash_drop(0, &entry).await.unwrap();
    assert_eq!(gc_lines(&oplog, 1), 1);

    repo.write("b.txt", b"b\n");
    repo.git(&["add", "b.txt"]);
    writer.commit("while held", false).await.unwrap();
    assert_eq!(std::fs::read_to_string(&gc).unwrap(), "0\nfalse\n");

    undo_newest(&writer).await.unwrap();
    assert_undone(&writer, 2);
    undo_newest(&writer).await.unwrap();
    assert_undone(&writer, 1);
    assert_eq!(repo.git(&["rev-parse", "stash@{0}"]), entry);

    writer.commit("no longer held", false).await.unwrap();
    assert_eq!(std::fs::read_to_string(&gc).unwrap(), "\n\n");
}

/// `main` with a commit and the remote `origin` added through the writer.
async fn with_added_origin() -> (TestRepo, RepoWriter) {
    let repo = based();
    let (writer, _) = repo.writer();
    writer
        .remote_add("origin", "https://github.com/o/r.git")
        .await
        .unwrap();
    (repo, writer)
}

/// The repository's own `remote.*` settings.
fn remote_settings(repo: &TestRepo) -> String {
    if repo.try_git(&["config", "--local", "--get-regexp", r"^remote\."]) {
        repo.git(&["config", "--local", "--get-regexp", r"^remote\."])
    } else {
        String::new()
    }
}

#[tokio::test(flavor = "current_thread")]
async fn undo_of_add_remote_removes_it() {
    let repo = based();
    let before = repo.state();
    let (writer, _) = repo.writer();
    writer
        .remote_add("origin", "https://github.com/o/r.git")
        .await
        .unwrap();

    // The first remote: the add also made it the active remote, and the undo removes that
    // choice with it.
    assert_eq!(
        plan_lines(&writer).await,
        ["Removes the remote origin; the repository then has no remote."]
    );
    assert_eq!(
        writer.undo_plan().await.unwrap().commands,
        [
            "git config --local --unset-all -- memegit.activeRemote",
            "git remote remove -- origin"
        ]
    );
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.git(&["remote"]), "");
    assert_eq!(remote_settings(&repo), "");
    assert_eq!(repo.state(), before);
    assert_undone(&writer, 1);
}

#[tokio::test(flavor = "current_thread")]
async fn add_remote_undo_does_not_need_head_where_the_add_left_it() {
    let (repo, writer) = with_added_origin().await;
    repo.git(&["switch", "-q", "-c", "elsewhere"]);
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.git(&["remote"]), "");
}

#[tokio::test(flavor = "current_thread")]
async fn add_remote_undo_refuses_when_the_address_changed() {
    let (repo, writer) = with_added_origin().await;
    repo.git(&[
        "remote",
        "set-url",
        "origin",
        "https://github.com/o/other.git",
    ]);
    let settings = remote_settings(&repo);
    assert_refused(
        &repo,
        &writer,
        "The address of the remote origin has changed since this step; removing the remote \
         would lose it.",
    )
    .await;
    assert_eq!(remote_settings(&repo), settings);
    assert_eq!(
        repo.git(&["remote", "get-url", "origin"]),
        "https://github.com/o/other.git"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn add_remote_undo_refuses_when_another_setting_of_the_remote_changed() {
    let (repo, writer) = with_added_origin().await;
    repo.git(&["config", "remote.origin.prune", "true"]);
    let settings = remote_settings(&repo);
    assert_refused(
        &repo,
        &writer,
        "The settings of the remote origin have changed since this step; removing the remote \
         would lose them.",
    )
    .await;
    assert_eq!(remote_settings(&repo), settings);
}

#[tokio::test(flavor = "current_thread")]
async fn add_remote_undo_refuses_when_the_remote_is_gone() {
    let (repo, writer) = with_added_origin().await;
    repo.git(&["remote", "remove", "origin"]);
    assert_refused(
        &repo,
        &writer,
        "There is no remote named origin now; there is nothing to remove.",
    )
    .await;
}

#[tokio::test(flavor = "current_thread")]
async fn add_remote_undo_refuses_when_the_remote_has_fetched_branches() {
    let (repo, writer) = with_added_origin().await;
    let head = repo.git(&["rev-parse", "HEAD"]);
    // As a fetch would leave them.
    repo.git(&["update-ref", "refs/remotes/origin/main", &head]);
    repo.git(&["update-ref", "refs/remotes/origin/dev", &head]);
    assert_refused(
        &repo,
        &writer,
        "The remote origin has branches now (origin/dev, origin/main); removing the remote \
         would delete them.",
    )
    .await;
    assert_eq!(repo.git(&["rev-parse", "refs/remotes/origin/main"]), head);
    assert_eq!(
        repo.git(&["remote", "get-url", "origin"]),
        "https://github.com/o/r.git"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn add_remote_undo_is_not_refused_for_another_remotes_branches() {
    let (repo, writer) = with_added_origin().await;
    let head = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&["update-ref", "refs/remotes/origin-old/main", &head]);
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.git(&["remote"]), "");
    assert_eq!(
        repo.git(&["rev-parse", "refs/remotes/origin-old/main"]),
        head
    );
}

#[tokio::test(flavor = "current_thread")]
async fn add_remote_undo_refuses_when_a_branch_has_it_as_its_upstream() {
    let (repo, writer) = with_added_origin().await;
    repo.git(&["config", "branch.main.remote", "origin"]);
    repo.git(&["config", "branch.main.merge", "refs/heads/main"]);
    assert_refused(
        &repo,
        &writer,
        "The branch main has the remote origin as its upstream now; removing the remote \
         would remove that setting.",
    )
    .await;
    assert_eq!(repo.git(&["config", "branch.main.remote"]), "origin");
    assert_eq!(
        repo.git(&["remote", "get-url", "origin"]),
        "https://github.com/o/r.git"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn add_remote_undo_refuses_when_it_is_a_push_remote() {
    let (repo, writer) = with_added_origin().await;
    repo.git(&["config", "branch.main.pushRemote", "origin"]);
    assert_refused(
        &repo,
        &writer,
        "The branch main pushes to the remote origin now; removing the remote would remove \
         that setting.",
    )
    .await;
    repo.git(&["config", "--unset", "branch.main.pushRemote"]);
    repo.git(&["config", "remote.pushDefault", "origin"]);
    assert_refused(
        &repo,
        &writer,
        "The remote origin is the default remote to push to now (remote.pushDefault); \
         removing the remote would remove that setting.",
    )
    .await;
    assert_eq!(repo.git(&["config", "remote.pushDefault"]), "origin");
}

#[tokio::test(flavor = "current_thread")]
async fn a_refused_add_remote_changes_nothing_and_cannot_be_undone() {
    let (repo, writer) = with_added_origin().await;
    let settings = remote_settings(&repo);
    writer
        .remote_add("origin", "https://github.com/o/again.git")
        .await
        .unwrap_err();
    let steps = writer.steps().steps;
    assert_eq!(steps[0].undo, UndoState::Cannot(CannotUndo::NothingToUndo));
    assert_eq!(remote_settings(&repo), settings);
    // Cmd+Z still means the add that worked.
    assert!(matches!(
        writer.steps().target,
        UndoTarget::Step { number: 1, .. }
    ));
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.git(&["remote"]), "");
}

/// B155: an earlier upstream that is not text, or that holds a password, is not kept, and
/// the upstream step says so in the upstream's words, not the remote's.
#[tokio::test(flavor = "current_thread")]
async fn an_earlier_upstream_not_kept_is_said_in_the_upstreams_words() {
    let origin = TestRepo::new_bare();
    let seed = TestRepo::clone_from(&origin);
    seed.write("a.txt", b"base\n");
    seed.commit("base");
    seed.git(&["push", "-q", "origin", "main"]);
    let local = TestRepo::clone_from(&origin);
    local.git(&["branch", "feat", "main"]);
    let (writer, _) = local.writer();

    local.git(&[
        "config",
        "branch.feat.remote",
        "https://someone:made-up@example.invalid/r.git",
    ]);
    local.git(&["config", "branch.feat.merge", "refs/heads/main"]);
    writer.set_upstream("feat", "origin", "main").await.unwrap();
    assert_eq!(
        newest(&writer).undo,
        UndoState::Cannot(CannotUndo::UpstreamNotKept)
    );

    local.git(&["config", "--unset-all", "branch.feat.remote"]);
    local.git(&["config", "--unset-all", "branch.feat.merge"]);
    let config = local.path().join(".git/config");
    let mut bytes = std::fs::read(&config).unwrap();
    bytes.extend_from_slice(b"[branch \"feat\"]\n\tremote = origin\n\tmerge = refs/heads/\xff\n");
    std::fs::write(&config, bytes).unwrap();
    writer.unset_upstream("feat").await.unwrap();
    assert_eq!(
        newest(&writer).undo,
        UndoState::Cannot(CannotUndo::UpstreamNotKept)
    );
}

/// B40: a commit with a skewed time (years in the past) on top of the step's commit does
/// not hide that the step's commit is on the upstream.
#[tokio::test(flavor = "current_thread")]
async fn commit_undo_refuses_when_a_skewed_commit_on_the_upstream_holds_it() {
    let remote = remote_with_commit();
    let repo = TestRepo::clone_from(&remote);
    repo.write("b.txt", b"b\n");
    repo.git(&["add", "b.txt"]);
    let (writer, _) = repo.writer();
    writer.commit("b", false).await.unwrap();
    let made = repo.git(&["rev-parse", "HEAD"]);
    repo.commit_at("skewed", 631_152_000);
    repo.git(&["push", "-q", "origin", "main"]);
    repo.git(&["reset", "-q", "--keep", &made]);
    assert_refused(&repo, &writer, "This is already on origin/main.").await;
}

/// B199: an upstream whose remote is outside the name rule (Git accepts `we@ird`) is not
/// looked up: the already-published check is skipped and quotes nothing.
#[tokio::test(flavor = "current_thread")]
async fn an_upstream_outside_the_rule_is_neither_checked_nor_quoted() {
    let repo = based();
    repo.write("b.txt", b"b\n");
    repo.git(&["add", "b.txt"]);
    let (writer, _) = repo.writer();
    writer.commit("b", false).await.unwrap();
    let made = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&["config", "branch.main.remote", "we@ird"]);
    repo.git(&["config", "branch.main.merge", "refs/heads/main"]);
    repo.git(&["update-ref", "refs/remotes/we@ird/main", &made]);
    let plan = writer.undo_plan().await.unwrap();
    assert_eq!(plan.refusal, None, "{plan:?}");
    undo_newest(&writer).await.unwrap();
    assert_undone(&writer, 1);
}

/// B175: a fast-forward pull made no commit, so a later change of upstream to one that
/// holds the pulled commit does not make its undo refuse as published.
#[tokio::test(flavor = "current_thread")]
async fn a_fast_forward_pull_is_not_refused_after_its_upstream_changed() {
    let never = CancelToken::new();
    let remote = remote_with_commit();
    let repo = TestRepo::clone_from(&remote);
    let theirs = TestRepo::clone_from(&remote);
    theirs.write("b.txt", b"theirs\n");
    theirs.commit("theirs");
    theirs.git(&["push", "-q", "origin", "main", "main:other"]);
    let main = repo.git(&["rev-parse", "main"]);
    let (writer, _) = repo.writer();
    assert_eq!(
        writer
            .pull(None, PullMode::FfIfPossible, ignore(), &never)
            .await
            .unwrap(),
        OpOutcome::Done
    );
    repo.git(&["fetch", "-q", "origin"]);
    repo.git(&["branch", "-q", "--set-upstream-to", "origin/other"]);

    assert_eq!(writer.undo_plan().await.unwrap().refusal, None);
    undo_newest(&writer).await.unwrap();
    assert_eq!(repo.git(&["rev-parse", "main"]), main);
}

/// B258: the listener is told once, after the turn is free, when an undo finds its data
/// gone; and a timeline read after a write runs the target's planner once, not per read.
#[tokio::test(flavor = "current_thread")]
async fn the_listener_hears_once_outside_the_turn_and_reads_do_not_replan() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let repo = based();
    let (writer, _) = repo.writer();
    let writer = Arc::new(writer);
    writer.branch_create("kept", "main", false).await.unwrap();
    repo.write("a.txt", b"stashed\n");
    repo.git(&["stash", "push", "-q"]);
    let entry = repo.git(&["rev-parse", "stash@{0}"]);
    writer.stash_drop(0, &entry).await.unwrap();
    // Reads after a write: the planner runs for the first, not for the others.
    let runs = writer.planner_runs();
    for _ in 0..3 {
        writer.steps();
    }
    assert_eq!(writer.planner_runs() - runs, 1);

    repo.git(&["reflog", "expire", "--expire-unreachable=now", "--all"]);
    repo.git(&["gc", "-q", "--prune=now"]);
    let heard = Arc::new(AtomicUsize::new(0));
    let in_turn = Arc::new(AtomicBool::new(false));
    let weak = Arc::downgrade(&writer);
    let (count, held) = (heard.clone(), in_turn.clone());
    writer.on_steps_changed(move || {
        count.fetch_add(1, Ordering::SeqCst);
        if weak.upgrade().is_some_and(|w| w.turn_held()) {
            held.store(true, Ordering::SeqCst);
        }
    });
    let err = undo_newest(&writer).await.unwrap_err();
    assert_eq!(err.message, DATA_GONE);
    assert_eq!(heard.load(Ordering::SeqCst), 1, "told once");
    assert!(
        !in_turn.load(Ordering::SeqCst),
        "told after the turn is free"
    );
}

/// sec-address round 2: a branch name with an `@` (as Dependabot makes them) in
/// `branch.<b>.merge` is a ref, not an address: setting and unsetting that branch's
/// upstream keep the earlier merge value, and undo puts it back.
#[tokio::test(flavor = "current_thread")]
async fn an_upstream_naming_a_branch_with_an_at_is_kept_and_put_back() {
    const BRANCH: &str = "dependabot/npm_and_yarn/@types/node-20";
    let origin = TestRepo::new_bare();
    let seed = TestRepo::clone_from(&origin);
    seed.write("a.txt", b"base\n");
    seed.commit("base");
    seed.git(&["push", "-q", "origin", "main"]);
    seed.git(&["push", "-q", "origin", &format!("main:{BRANCH}")]);
    let local = TestRepo::clone_from(&origin);
    local.git(&["branch", "--track", BRANCH, &format!("origin/{BRANCH}")]);
    let merge_key = format!("branch.{BRANCH}.merge");
    let merge = format!("refs/heads/{BRANCH}");
    assert_eq!(local.git(&["config", &merge_key]), merge);
    let (writer, _) = local.writer();

    writer.set_upstream(BRANCH, "origin", "main").await.unwrap();
    assert_eq!(newest(&writer).undo, UndoState::CanBeUndone);
    assert_eq!(local.git(&["config", &merge_key]), "refs/heads/main");
    undo_newest(&writer).await.unwrap();
    assert_eq!(local.git(&["config", &merge_key]), merge);

    writer.unset_upstream(BRANCH).await.unwrap();
    assert_eq!(newest(&writer).undo, UndoState::CanBeUndone);
    assert!(!local.try_git(&["config", &merge_key]));
    undo_newest(&writer).await.unwrap();
    assert_eq!(local.git(&["config", &merge_key]), merge);
    assert_eq!(
        local.git(&["config", &format!("branch.{BRANCH}.remote")]),
        "origin"
    );
}
