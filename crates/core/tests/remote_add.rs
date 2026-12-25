//! Adding a GitHub remote: the write, its step, the names it refuses before Git runs and
//! what reaches the operation log. Nothing here contacts a server: `git remote add`
//! only writes the repository's configuration.

mod common;

use common::{TestRepo, newest};
use memegit_core::oplog::OpLog;
use memegit_core::read::refs;
use memegit_core::steps::{CannotUndo, StepKind, UndoState};
use memegit_core::write::RepoWriter;

const URL: &str = "https://github.com/o/r.git";

/// The configured remotes, from `git remote`.
fn remotes(repo: &TestRepo) -> Vec<String> {
    repo.git(&["remote"])
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

/// Every `remote.*` setting of the repository's own configuration.
fn remote_config(repo: &TestRepo) -> String {
    if repo.try_git(&["config", "--local", "--get-regexp", r"^remote\."]) {
        repo.git(&["config", "--local", "--get-regexp", r"^remote\."])
    } else {
        String::new()
    }
}

/// Every command and output in the operation log, as one text.
fn logged(oplog: &OpLog) -> String {
    oplog
        .list()
        .iter()
        .map(|e| format!("{}\n{}\n", e.command, e.output))
        .collect()
}

/// The newest step is a refusal that changed nothing.
fn assert_changed_nothing(writer: &RepoWriter) {
    let step = newest(writer);
    assert_eq!(step.kind, StepKind::RemoteAdd);
    assert!(!step.ok, "{step:?}");
    assert_eq!(
        step.undo,
        UndoState::Cannot(CannotUndo::NothingToUndo),
        "{step:?}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn adds_a_remote_and_lists_it_before_anything_is_fetched() {
    let repo = TestRepo::new();
    let (writer, _) = repo.writer();
    writer.remote_add("origin", URL).await.unwrap();

    assert_eq!(repo.git(&["remote", "get-url", "origin"]), URL);
    assert_eq!(
        repo.git(&["config", "remote.origin.fetch"]),
        "+refs/heads/*:refs/remotes/origin/*"
    );
    assert_eq!(refs::list(&repo.repo()).unwrap().remote_names, ["origin"]);
    let step = newest(&writer);
    assert_eq!(step.kind, StepKind::RemoteAdd);
    assert_eq!(step.title, "Add remote origin");
    assert!(step.ok);
    assert_eq!(step.undo, UndoState::CanBeUndone);
    assert_eq!(
        step.main_command.as_deref(),
        Some("git remote add -- origin https://github.com/o/r.git")
    );
}

#[tokio::test(flavor = "current_thread")]
async fn a_second_remote_is_listed_beside_the_first() {
    let repo = TestRepo::new();
    let (writer, _) = repo.writer();
    writer.remote_add("origin", URL).await.unwrap();
    writer
        .remote_add("upstream", "git@github.com:other/r.git")
        .await
        .unwrap();
    assert_eq!(
        refs::list(&repo.repo()).unwrap().remote_names,
        ["origin", "upstream"]
    );
    assert_eq!(
        repo.git(&["remote", "get-url", "upstream"]),
        "git@github.com:other/r.git"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn the_same_name_again_is_refused_and_nothing_changes() {
    let repo = TestRepo::new();
    let (writer, _) = repo.writer();
    writer.remote_add("origin", URL).await.unwrap();
    let before = remote_config(&repo);

    let err = writer
        .remote_add("origin", "https://github.com/o/other")
        .await
        .unwrap_err();
    assert_eq!(err.message, "A remote named \"origin\" already exists.");
    assert_eq!(remote_config(&repo), before);
    assert_changed_nothing(&writer);
}

/// The refusal of a name outside the rule, the name shown as `shown`.
fn invalid(shown: &str) -> String {
    format!("{shown} is not a valid remote name: use letters, digits, \".\", \"_\" and \"-\".")
}

/// The refusal of a name outside the rule that may hold an address, so is not quoted: one
/// longer than 40 characters, or with `@`, `:`, `/`, whitespace or a control character.
const UNQUOTED: &str =
    "That is not a valid remote name: use letters, digits, \".\", \"_\" and \"-\".";

#[tokio::test(flavor = "current_thread")]
async fn a_name_outside_the_rule_is_refused_before_git_runs() {
    let long = "a".repeat(300);
    // 40 characters are quoted; 41 are not.
    let forty = "a]".repeat(20);
    let quoted_forty = format!("{forty:?}");
    let forty_one = format!("{forty}]");
    let names: Vec<(&str, String)> = vec![
        ("a]b", r#""a]b""#.into()),
        ("x\"]", r#""x\"]""#.into()),
        ("a[b", r#""a[b""#.into()),
        ("a b", UNQUOTED.into()),
        ("a\"b", r#""a\"b""#.into()),
        ("a\\b", r#""a\\b""#.into()),
        ("a\nb", UNQUOTED.into()),
        ("a\tb", UNQUOTED.into()),
        ("o\u{202e}x", r#""o\u{202e}x""#.into()),
        ("HEAD", r#""HEAD""#.into()),
        ("head", r#""head""#.into()),
        ("@", UNQUOTED.into()),
        ("origin.", r#""origin.""#.into()),
        (".x", r#"".x""#.into()),
        ("x.lock", r#""x.lock""#.into()),
        ("a..b", r#""a..b""#.into()),
        ("-f", r#""-f""#.into()),
        ("--mirror=push", r#""--mirror=push""#.into()),
        ("a/b", UNQUOTED.into()),
        ("..", r#""..""#.into()),
        ("", r#""""#.into()),
        (long.as_str(), UNQUOTED.into()),
        (forty.as_str(), quoted_forty),
        (forty_one.as_str(), UNQUOTED.into()),
        ("a\u{7f}b", UNQUOTED.into()),
        (".hidden", r#"".hidden""#.into()),
        ("a:b", UNQUOTED.into()),
        ("a~1", r#""a~1""#.into()),
        ("--", r#""--""#.into()),
        ("-", r#""-""#.into()),
        ("é", r#""é""#.into()),
    ];
    for (name, shown) in names {
        let repo = TestRepo::new();
        let (writer, oplog) = repo.writer();
        let err = writer.remote_add(name, URL).await.unwrap_err();
        let expected = if shown == UNQUOTED {
            shown
        } else {
            invalid(&shown)
        };
        assert_eq!(err.message, expected, "{name:?}");
        // A name outside the rule is not kept in the step.
        assert_eq!(newest(&writer).title, "Add remote", "{name:?}");
        assert_eq!(remotes(&repo), Vec::<String>::new(), "{name:?}");
        assert_eq!(remote_config(&repo), "", "{name:?}");
        assert!(
            oplog.list().is_empty(),
            "{name:?}: no Git command runs: {}",
            logged(&oplog)
        );
        assert_changed_nothing(&writer);
        assert_eq!(writer.steps().steps.len(), 1);
    }
}

#[tokio::test(flavor = "current_thread")]
async fn every_name_the_rule_accepts_can_be_added_and_undone() {
    let longest = "a".repeat(255);
    for name in ["origin", "my.remote_2-x", "A1.b-c_d", longest.as_str()] {
        let repo = TestRepo::new();
        let (writer, _) = repo.writer();
        writer.remote_add(name, URL).await.unwrap();
        assert_eq!(remotes(&repo), [name], "{name:?}");
        common::undo_newest(&writer).await.unwrap();
        assert_eq!(remotes(&repo), Vec::<String>::new(), "{name:?}");
        assert_eq!(remote_config(&repo), "", "{name:?}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_name_git_accepts_is_added_as_given() {
    let repo = TestRepo::new();
    let (writer, _) = repo.writer();
    for name in ["my-fork", "fork.2", "Team_A"] {
        writer.remote_add(name, URL).await.unwrap();
    }
    assert_eq!(
        refs::list(&repo.repo()).unwrap().remote_names,
        ["Team_A", "fork.2", "my-fork"]
    );
}

#[tokio::test(flavor = "current_thread")]
async fn an_address_that_is_not_github_is_refused_with_the_parsers_sentence() {
    for url in [
        "https://gitlab.com/o/r",
        "github-work:o/r.git",
        "-ohttps://github.com/o/r",
        "ext::sh -c touch% /tmp/pwned",
        "",
    ] {
        let repo = TestRepo::new();
        let (writer, oplog) = repo.writer();
        let err = writer.remote_add("origin", url).await.unwrap_err();
        let parsed = memegit_core::write::remote_ops::GithubRemote::parse(url).unwrap_err();
        assert_eq!(err.message, parsed.message, "{url:?}");
        assert!(err.message.starts_with("This address cannot be added: "));
        assert_eq!(remotes(&repo), Vec::<String>::new());
        assert!(
            oplog.list().is_empty(),
            "{url:?}: no Git command runs: {}",
            logged(&oplog)
        );
        assert_changed_nothing(&writer);
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_password_or_token_reaches_no_log_line_no_step_and_no_error() {
    let secrets = ["ghp_abc", "u:p", "p@", "s3cret"];
    for url in [
        "https://ghp_abc@github.com/o/r",
        "https://u:p@github.com/o/r",
        "https://u@github.com/o/r",
        "ssh://git:s3cret@github.com/o/r",
        "git@github.com:o/r@s3cret",
    ] {
        let repo = TestRepo::new();
        let (writer, oplog) = repo.writer();
        let err = writer.remote_add("origin", url).await.unwrap_err();
        let shown = format!(
            "{}\n{}\n{}\n{:?}",
            err.message,
            err.detail.as_deref().unwrap_or(""),
            logged(&oplog),
            writer.steps()
        );
        for secret in secrets {
            assert!(!shown.contains(secret), "{url}: {secret} in {shown}");
        }
        assert_eq!(remotes(&repo), Vec::<String>::new());
    }
    // The same forms pasted into the name, with an address that is accepted: the name is
    // not kept in the step (titled `Add remote`) and the refusal does not quote it.
    for name in [
        "https://ghp_abc@github.com/o/r",
        "https://u:p@github.com/o/r",
        "https://u@github.com/o/r",
        "ssh://git:s3cret@github.com/o/r",
        "git@github.com:o/r@s3cret",
    ] {
        let repo = TestRepo::new();
        let (writer, oplog) = repo.writer();
        let err = writer.remote_add(name, URL).await.unwrap_err();
        assert_eq!(err.message, UNQUOTED, "{name}");
        let step = newest(&writer);
        assert_eq!(step.title, "Add remote", "{name}");
        let shown = format!(
            "{}\n{}\n{}\n{:?}",
            err.message,
            err.detail.as_deref().unwrap_or(""),
            logged(&oplog),
            writer.steps()
        );
        assert!(!shown.contains(name), "{name} in {shown}");
        for secret in secrets {
            assert!(!shown.contains(secret), "{name}: {secret} in {shown}");
        }
        assert_eq!(remotes(&repo), Vec::<String>::new());
    }
}

#[tokio::test(flavor = "current_thread")]
async fn the_log_line_of_an_accepted_address_holds_the_address_and_no_password() {
    let repo = TestRepo::new();
    let (writer, oplog) = repo.writer();
    let accepted = [
        "https://github.com/o/r",
        "https://github.com/o/r.git",
        "https://GitHub.com/o/r/",
        "git@github.com:o/r.git",
        "git@github.com:o/r",
        "ssh://git@github.com/o/r.git",
    ];
    for (at, url) in accepted.iter().enumerate() {
        let name = format!("r{at}");
        writer.remote_add(&name, url).await.unwrap();
        let line = oplog
            .list()
            .into_iter()
            .rfind(|e| e.command.starts_with("git remote add"))
            .expect("the add's line");
        // The log takes the user out of a URL, as it does for every command, and marks
        // where it was.
        let shown = url.replace("ssh://git@", "ssh://[…]@");
        assert_eq!(line.command, format!("git remote add -- {name} {shown}"));
        assert_eq!(line.exit_code, Some(0));
        assert_eq!(repo.git(&["remote", "get-url", &name]), *url);
    }
    for entry in oplog.list() {
        let text = format!("{} {}", entry.command, entry.output);
        assert!(!text.contains(":p@") && !text.contains("ghp_"), "{text}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_name_that_differs_only_in_letter_case_is_refused() {
    let repo = TestRepo::new();
    let (writer, _) = repo.writer();
    writer.remote_add("origin", URL).await.unwrap();
    let before = remote_config(&repo);
    let err = writer.remote_add("Origin", URL).await.unwrap_err();
    assert_eq!(
        err.message,
        "A remote named \"origin\" already exists; names that differ only in letter case \
         would share its branches."
    );
    assert_eq!(remote_config(&repo), before);
    assert_changed_nothing(&writer);
}
