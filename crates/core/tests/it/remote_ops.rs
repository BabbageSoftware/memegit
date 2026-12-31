//! Clone, fetch, pull and push against local bare repositories over `file://`, and a
//! local HTTP listener on 127.0.0.1 where a server that asks for a password or never
//! answers is needed. Nothing here reaches the network or the person's Git config.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::common::{
    ALLOW_LOCAL_HTTP, ALLOW_STAND_IN_SSH, TestRepo, http_401_server, silent_http_server,
};
use perseus_core::oplog::OpLog;
use perseus_core::write::progress::Progress;
use perseus_core::write::remote_ops::{
    self, CloneUrl, ForcedPush, PullMode, PushTarget, PushTo, check_clone_url, clone_folder_name,
};
use perseus_core::write::{CancelToken, OpOutcome};
use perseus_core::{CoreError, ErrorKind, HeadState, Repo};

/// Progress updates an operation delivered.
#[derive(Clone, Default)]
struct Seen(Arc<Mutex<Vec<Progress>>>);

impl Seen {
    fn sink(&self) -> impl Fn(Progress) + Send + 'static {
        let seen = self.0.clone();
        move |p| seen.lock().unwrap().push(p)
    }
    fn list(&self) -> Vec<Progress> {
        self.0.lock().unwrap().clone()
    }
}

fn ignore() -> impl Fn(Progress) + Send + 'static {
    |_| {}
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

/// A folder for clones to go into, removed on drop.
fn parent_dir() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = perseus_core::platform::canonical(dir.path()).unwrap();
    (dir, path)
}

fn entries(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn assert_refused(err: &CoreError, needle: &str) {
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert!(
        err.message.contains(needle),
        "expected {needle:?} in {:?}",
        err.message
    );
}

fn has_ref(repo: &TestRepo, name: &str) -> bool {
    repo.try_git(&["rev-parse", "--verify", "--quiet", name])
}

async fn clone_with(
    remote: &TestRepo,
    url: &str,
    dest: &Path,
    seen: Seen,
    cancel: &CancelToken,
) -> Result<Repo, CoreError> {
    let (runner, _) = remote.runner();
    remote_ops::clone(&runner, url, dest, seen.sink(), cancel).await
}

/// [`clone_with`] for an address on a local HTTP listener: `http` allowed too
/// ([`ALLOW_LOCAL_HTTP`]).
async fn clone_over_local_http(
    remote: &TestRepo,
    url: &str,
    dest: &Path,
    seen: Seen,
    cancel: &CancelToken,
) -> Result<Repo, CoreError> {
    let (runner, _) = remote.runner_with_env(&[ALLOW_LOCAL_HTTP]);
    remote_ops::clone(&runner, url, dest, seen.sink(), cancel).await
}

/// Cancels `cancel` once `ready` holds (polled), or after 20 s.
async fn cancel_when(cancel: CancelToken, ready: impl Fn() -> bool) {
    for _ in 0..400 {
        if ready() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    cancel.cancel();
}

// ---- clone ----

#[tokio::test(flavor = "current_thread")]
async fn clone_creates_an_openable_repository() {
    let remote = remote_with_commit();
    let (_dir, parent) = parent_dir();
    let dest = parent.join("copy");
    let seen = Seen::default();
    let repo = clone_with(
        &remote,
        &remote.url(),
        &dest,
        seen.clone(),
        &CancelToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(repo.workdir(), dest.as_path());
    assert_eq!(repo.head().unwrap(), HeadState::Branch("main".into()));
    assert_eq!(
        std::fs::read_to_string(dest.join("a.txt")).unwrap(),
        "base\n"
    );
    assert!(Repo::open_isolated(&dest).is_ok());
    let progress = seen.list();
    assert!(!progress.is_empty(), "no progress was delivered");
    assert!(
        progress
            .iter()
            .any(|p| p.phase == "Receiving objects" && p.percent == Some(100)),
        "the last update of a phase is delivered: {progress:?}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn clone_into_an_existing_empty_folder_uses_it() {
    let remote = remote_with_commit();
    let (_dir, parent) = parent_dir();
    let dest = parent.join("empty");
    std::fs::create_dir(&dest).unwrap();
    let repo = clone_with(
        &remote,
        &remote.url(),
        &dest,
        Seen::default(),
        &CancelToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(repo.head().unwrap(), HeadState::Branch("main".into()));
}

#[tokio::test(flavor = "current_thread")]
async fn clone_into_a_non_empty_folder_fails_cleanly() {
    let remote = remote_with_commit();
    let (_dir, parent) = parent_dir();
    let dest = parent.join("full");
    std::fs::create_dir(&dest).unwrap();
    std::fs::write(dest.join("keep.txt"), "mine").unwrap();
    let err = clone_with(
        &remote,
        &remote.url(),
        &dest,
        Seen::default(),
        &CancelToken::new(),
    )
    .await
    .unwrap_err();
    assert_refused(&err, "is not empty");
    assert_eq!(entries(&dest), ["keep.txt"]);
    assert_eq!(
        std::fs::read_to_string(dest.join("keep.txt")).unwrap(),
        "mine"
    );
}

#[cfg(unix)]
#[tokio::test(flavor = "current_thread")]
async fn clone_into_a_file_or_a_link_to_a_folder_is_refused() {
    let remote = remote_with_commit();
    let (_dir, parent) = parent_dir();
    let elsewhere = parent.join("elsewhere");
    std::fs::create_dir(&elsewhere).unwrap();
    let link = parent.join("link");
    std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
    let err = clone_with(
        &remote,
        &remote.url(),
        &link,
        Seen::default(),
        &CancelToken::new(),
    )
    .await
    .unwrap_err();
    assert_refused(&err, "is a link");
    assert!(entries(&elsewhere).is_empty());
    assert!(
        std::fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink()
    );

    let file = parent.join("file");
    std::fs::write(&file, "x").unwrap();
    let err = clone_with(
        &remote,
        &remote.url(),
        &file,
        Seen::default(),
        &CancelToken::new(),
    )
    .await
    .unwrap_err();
    assert_refused(&err, "is not a folder");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "x");
}

#[tokio::test(flavor = "current_thread")]
async fn failed_clone_removes_only_what_it_created() {
    let remote = remote_with_commit();
    let (_dir, parent) = parent_dir();
    std::fs::write(parent.join("sibling.txt"), "keep").unwrap();
    let missing = format!("{}-missing", remote.url());

    let fresh = parent.join("fresh");
    let err = clone_with(
        &remote,
        &missing,
        &fresh,
        Seen::default(),
        &CancelToken::new(),
    )
    .await
    .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert!(!fresh.exists(), "the folder this call created is removed");

    let empty = parent.join("empty");
    std::fs::create_dir(&empty).unwrap();
    clone_with(
        &remote,
        &missing,
        &empty,
        Seen::default(),
        &CancelToken::new(),
    )
    .await
    .unwrap_err();
    assert!(empty.is_dir(), "a folder that existed before is kept");
    assert!(entries(&empty).is_empty());
    assert_eq!(entries(&parent), ["empty", "sibling.txt"]);
}

#[tokio::test(flavor = "current_thread")]
async fn cancelled_clone_leaves_no_partial_folder() {
    let remote = remote_with_commit();
    let port = silent_http_server();
    let url = format!("http://127.0.0.1:{port}/team/repo.git");
    let (_dir, parent) = parent_dir();
    std::fs::write(parent.join("sibling.txt"), "keep").unwrap();
    let dest = parent.join("repo");
    let cancel = CancelToken::new();
    let watched = dest.clone();
    let (result, ()) = tokio::join!(
        clone_over_local_http(&remote, &url, &dest, Seen::default(), &cancel),
        // Git has started: it made the repository before connecting.
        cancel_when(cancel.clone(), move || watched.join(".git").exists()),
    );
    assert_eq!(result.unwrap_err().kind, ErrorKind::Cancelled);
    assert!(!dest.exists());
    assert_eq!(entries(&parent), ["sibling.txt"]);
}

#[tokio::test(flavor = "current_thread")]
async fn cancelled_clone_into_an_empty_folder_keeps_the_folder_and_empties_it() {
    let remote = remote_with_commit();
    let port = silent_http_server();
    let url = format!("http://127.0.0.1:{port}/repo.git");
    let (_dir, parent) = parent_dir();
    let dest = parent.join("mine");
    std::fs::create_dir(&dest).unwrap();
    let cancel = CancelToken::new();
    let watched = dest.clone();
    let (result, ()) = tokio::join!(
        clone_over_local_http(&remote, &url, &dest, Seen::default(), &cancel),
        cancel_when(cancel.clone(), move || watched.join(".git").exists()),
    );
    assert_eq!(result.unwrap_err().kind, ErrorKind::Cancelled);
    assert!(dest.is_dir());
    assert!(entries(&dest).is_empty());
}

/// A post-checkout hook (from the clone's template) puts links to a folder outside the
/// clone into the new working tree, then hangs; the clone is cancelled. The links are
/// removed, never followed: the outside folder keeps its file.
#[tokio::test(flavor = "current_thread")]
async fn cleanup_after_a_cancelled_clone_never_follows_links_out_of_the_folder() {
    let remote = remote_with_commit();
    let (_dir, parent) = parent_dir();
    let outside = parent.join("outside");
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(outside.join("precious.txt"), "keep").unwrap();
    let template = parent.join("template");
    crate::common::write_executable(
        &template.join("hooks/post-checkout"),
        &format!(
            "#!/bin/sh\nln -s '{0}' escape\nmkdir -p inner\nln -s '{0}' inner/escape\n\
             touch linked\nexec sleep 30\n",
            outside.display()
        ),
    );
    remote.git(&[
        "config",
        "--global",
        "init.templateDir",
        &template.to_string_lossy(),
    ]);

    for existed in [false, true] {
        let dest = parent.join(format!("clone-{existed}"));
        if existed {
            std::fs::create_dir(&dest).unwrap();
        }
        let cancel = CancelToken::new();
        let watched = dest.clone();
        let url = remote.url();
        let (result, ()) = tokio::join!(
            clone_with(&remote, &url, &dest, Seen::default(), &cancel),
            cancel_when(cancel.clone(), move || watched.join("linked").exists()),
        );
        assert_eq!(result.unwrap_err().kind, ErrorKind::Cancelled);
        assert_eq!(dest.exists(), existed);
        if existed {
            assert!(entries(&dest).is_empty());
        }
        assert_eq!(entries(&outside), ["precious.txt"]);
        assert_eq!(
            std::fs::read_to_string(outside.join("precious.txt")).unwrap(),
            "keep"
        );
    }
}

/// A clone whose future is dropped while Git runs (the app shutting down) leaves no partial
/// folder behind: a later clone into the same folder is not refused as not empty.
#[tokio::test(flavor = "current_thread")]
async fn a_clone_dropped_while_git_runs_removes_what_it_made() {
    let remote = remote_with_commit();
    let (_dir, parent) = parent_dir();
    let template = parent.join("template");
    // The hook's process id is kept, so the test ends the `sleep` it leaves behind.
    let pids = parent.join("pids");
    crate::common::write_executable(
        &template.join("hooks/post-checkout"),
        &format!(
            "#!/bin/sh\necho $$ >> '{}'\ntouch linked\nexec sleep 30\n",
            pids.display()
        ),
    );
    remote.git(&[
        "config",
        "--global",
        "init.templateDir",
        &template.to_string_lossy(),
    ]);
    for existed in [false, true] {
        let dest = parent.join(format!("dropped-{existed}"));
        if existed {
            std::fs::create_dir(&dest).unwrap();
        }
        let url = remote.url();
        let watched = dest.clone();
        let never = CancelToken::new();
        tokio::select! {
            _ = clone_with(&remote, &url, &dest, Seen::default(), &never) => {
                panic!("the clone ended")
            }
            () = async {
                while !watched.join("linked").exists() {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            } => {}
        }
        assert_eq!(dest.exists(), existed);
        if existed {
            assert!(entries(&dest).is_empty());
        }
    }
    for pid in std::fs::read_to_string(&pids).unwrap().split_whitespace() {
        let _ = std::process::Command::new("/bin/kill")
            .args(["-9", pid])
            .status();
    }
    remote.git(&["config", "--global", "--unset", "init.templateDir"]);
    let dest = parent.join("dropped-false");
    clone_with(
        &remote,
        &remote.url(),
        &dest,
        Seen::default(),
        &CancelToken::new(),
    )
    .await
    .unwrap();
}

#[tokio::test(flavor = "current_thread")]
async fn clone_url_starting_with_a_dash_is_refused() {
    let remote = remote_with_commit();
    let (_dir, parent) = parent_dir();
    let dest = parent.join("x");
    let (runner, oplog) = remote.runner();
    let err = remote_ops::clone(
        &runner,
        "--upload-pack=x",
        &dest,
        ignore(),
        &CancelToken::new(),
    )
    .await
    .unwrap_err();
    assert_refused(&err, "starts with \"-\"");
    assert!(!dest.exists());
    assert!(oplog.list().is_empty(), "Git never ran");
}

#[tokio::test(flavor = "current_thread")]
async fn clone_url_with_ext_transport_is_refused() {
    let remote = remote_with_commit();
    let (_dir, parent) = parent_dir();
    let dest = parent.join("x");
    let (runner, oplog) = remote.runner();
    let err = remote_ops::clone(
        &runner,
        "ext::sh -c x",
        &dest,
        ignore(),
        &CancelToken::new(),
    )
    .await
    .unwrap_err();
    assert_refused(&err, "<transport>::");
    assert!(!dest.exists());
    assert!(oplog.list().is_empty(), "Git never ran");
}

#[test]
fn clone_url_forms() {
    let accepted = [
        "https://github.com/team/app.git",
        "HTTPS://github.com/team/app",
        "http://127.0.0.1:8080/app.git",
        "https://alice:secret@example.com/app.git",
        "ssh://git@example.com:2222/team/app.git",
        "ssh://[::1]/app.git",
        "git://example.com/app.git",
        "file:///Users/me/repos/app",
        "git@github.com:team/app.git",
        "me@host-1.example_x:app",
        "https://alice@example.com:8443/app.git",
        "https://al%69ce@example.com/app.git",
        "git://[fe80::1]:9418/app.git",
        "ssh://git@host.example/~user/app.git",
        "a.b-c_d@host:team/app.git",
        "host:path",
    ];
    for url in accepted {
        assert!(check_clone_url(url).is_ok(), "{url:?} should be accepted");
    }
    let refused = [
        "",
        "-oProxyCommand=x",
        "--upload-pack=x",
        "ext::sh -c x",
        "fd::3",
        "git-remote-x::anything",
        "https://example.com/a\nb",
        "https://example.com/a\rb",
        "git@host:a\tb",
        "https://example.com/\0",
        "ssh://-oProxyCommand=x/a",
        "ssh://user@-host/a",
        "ssh://-user@host/a",
        "https:///nohost",
        "file://host/path",
        "file://",
        "ftp://example.com/a.git",
        "/Users/me/repo",
        "./a@b:c",
        "C:\\repos\\app",
        "C:/repos/app",
        "@host:path",
        "user@:path",
        "user@host:",
        "user@-host:path",
        "user@ho st:path",
        "a\\b@host:path",
        " -oX=y@host:path",
        "https://example.com/app ",
        " https://example.com/app",
        "ssh://a;b@host/x",
        "ssh://a b@host/x",
        "ssh://$(id)@host/x",
        "ssh://`id`@host/x",
        "ssh://user@ho$t/x",
        "ssh://user@host;id/x",
        "ssh://%2Doproxy@host/x",
        "ssh://a%3Bb@host/x",
        "ssh://a%3@host/x",
        "ssh://a%zz@host/x",
        "https://host:abc/x",
        "https://host:123456/x",
        "https://host:/x",
        "https://[fe80::1%25en0]/x",
        "https://[]/x",
        "https://[::1/x",
        "https://u:pa/ss@host/x",
        "a b@host:path",
        "$x@host:path",
        "`x`@host:path",
        "a;b@host:path",
        "user@[::1]:path",
    ];
    for url in refused {
        let err = check_clone_url(url).expect_err(url);
        assert_eq!(err.kind, ErrorKind::GitFailed);
    }
}

/// Any `@` after a URL's authority, or after the first `:` of the scp form, is refused:
/// a password's closing `@` that lies there would leave part of the password where the
/// host or path is read. The refusal repeats nothing of the address.
#[test]
fn clone_url_with_an_at_sign_after_the_host_is_refused_without_echoing_it() {
    let cases: &[(&str, &[&str])] = &[
        (
            "https://me@corp.com:2024/Winter@git.corp.com/team/repo.git",
            &["me@", "corp.com", "2024", "Winter", "team/repo"],
        ),
        (
            "https://me@corp.com:2024#Winter@git.corp.com/team/repo.git",
            &["me@", "corp.com", "2024", "Winter", "team/repo"],
        ),
        (
            "https://me@corp.com:2024?Winter@git.corp.com/team/repo.git",
            &["me@", "corp.com", "2024", "Winter", "team/repo"],
        ),
        (
            "me@corp.com:hunter2@git.corp.com:team/repo.git",
            &["me@", "corp.com", "hunter2", "team/repo"],
        ),
        ("git@host:pw@other:repo", &["git@", "pw@", "other", ":repo"]),
        (
            "https://[ab:cd]/ef/gh@host/x",
            &["[ab", "cd]", "ef/gh", "gh@"],
        ),
        ("ssh://a@b/c:pw@host/x", &["a@b", "c:pw", "pw@", "host/x"]),
        (
            "ssh://git@host#:pw@evil/x",
            &["git@", "#:pw", "pw@", "evil"],
        ),
        ("https://u:p@h/a/b@host/x", &["u:p", "p@h", "a/b", "b@host"]),
        (
            "https://u:12345/rest@host/x",
            &["u:1", "12345", "rest", "t@host"],
        ),
        (
            "https://u:12345/a/b@host/x",
            &["u:1", "12345", "a/b", "b@host"],
        ),
        (
            "https://us/e/r:pw@host/x",
            &["us/e", "r:pw", "pw@", "host/x"],
        ),
        ("user:pw@host:repo", &["user:", "pw@", "@host", ":repo"]),
        ("user:p/w@host:repo", &["user:", "p/w", "w@host", ":repo"]),
        (
            "https://host/owner/repo@v2.git",
            &["owner", "repo@v2", "v2.git"],
        ),
        ("ssh://git@host/a@b.git", &["git@", "a@b", "b.git"]),
        ("git@host:a@b.git", &["git@", "a@b", "b.git"]),
        (
            "alias:owner/repo@v2.git",
            &["alias", "owner", "repo@v2", "v2.git"],
        ),
    ];
    // Git decodes a whole ssh:// or git:// address before it ends the host at the first
    // `/`, so `?`, `#` or `%40` before that `/` would move the host and user split; a
    // `file://` address is decoded too.
    let more: &[(&str, &[&str])] = &[
        ("ssh://u:1234?%40host/x", &["u:1234", "%40host", "40host"]),
        ("ssh://u:1234#%40host/x", &["u:1234", "%40host", "40host"]),
        ("git://u:1234?%40host/x", &["u:1234", "%40host", "40host"]),
        (
            "ssh://github.com?%40evil.example/org/repo",
            &["github", "evil", "org/repo"],
        ),
        ("ssh://host:22?%40evil/x", &[":22", "evil", "40evil"]),
        ("ssh://git@host?x/repo", &["git@", "host?x", "x/repo"]),
        ("https://host?x@evil/y", &["host?x", "x@evil", "evil"]),
        ("https://host#x/y", &["host#x", "#x/y"]),
        ("https://host?ref=main", &["host?", "ref=main"]),
        ("file:///u:pw@host/x", &["u:pw", "pw@", "@host"]),
    ];
    for &(url, fragments) in cases.iter().chain(more) {
        let err = check_clone_url(url).expect_err(url);
        assert_refused(&err, "is not accepted");
        assert_refused(&err, "asks for it");
        for text in fragments {
            assert!(!err.message.contains(text), "{url:?}: {err:?}");
        }
        assert!(err.detail.is_none(), "{err:?}");
    }
    // Refused by the shape checks, with their own messages.
    for &(url, fragments) in &[
        ("file:////host/share", &["//host", "host/share"][..]),
        ("https:/host/x", &["https:/host", "host/x"][..]),
        ("SSH:repo", &["SSH:", "SSH:repo"][..]),
    ] {
        let err = check_clone_url(url).expect_err(url);
        assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
        for text in fragments {
            assert!(!err.message.contains(text), "{url:?}: {err:?}");
        }
        assert!(err.detail.is_none(), "{err:?}");
    }
    // The folder-name refusal does not repeat the address either.
    let err = clone_folder_name("https://alice@example.com/team/..").unwrap_err();
    assert!(
        !err.message.contains("alice") && !err.message.contains("team"),
        "{err:?}"
    );
}

/// Accepted addresses and exactly the text handed to Git.
#[test]
fn clone_url_accepted_forms_reach_git_as_expected() {
    let parsed = CloneUrl::parse("https://alice:pw@host/owner/repo.git").unwrap();
    assert_eq!(parsed.as_str(), "https://alice@host/owner/repo.git");
    assert!(parsed.password_removed());
    for url in [
        "https://alice@host/owner/repo.git",
        "https://host:8443/a/b.git",
        "ssh://git@host:2222/~user/repo",
        "git@github.com:owner/repo.git",
        "github-work:owner/repo.git",
        "https://host/owner/repo%40v2.git",
        "ssh://git@host/team/repo%40v2.git",
        "https://host/a:b/c",
        "ssh://git@host/a%40b.git",
        "ssh://git@host/owner/repo.git?ref=main",
        "https://host",
        "file:///Users/x/repo",
        "file:///Users/x/a%40b",
    ] {
        let parsed = CloneUrl::parse(url).unwrap_or_else(|e| panic!("{url:?}: {e:?}"));
        assert_eq!(parsed.as_str(), url);
        assert!(!parsed.password_removed(), "{url:?}");
    }
}

/// `host:path` with no user: a host alias from the person's SSH configuration, which Git
/// accepts. A one-letter host reads as a drive letter and stays refused.
#[test]
fn clone_url_scp_form_without_a_user_is_an_ssh_alias() {
    assert!(check_clone_url("github-work:owner/repo.git").is_ok());
    assert_eq!(
        clone_folder_name("github-work:owner/repo.git").unwrap(),
        "repo"
    );
    for url in [
        "C:/x/y",
        "c:repo",
        "-oProxyCommand=x:y",
        "host:-x",
        "git@host:-x",
        "host name:path",
        "-host:path",
        "a/b:path",
        "a\\b:path",
        "host:a\tb",
        "host:",
        "ftp://host/x",
    ] {
        let err = check_clone_url(url).expect_err(url);
        assert_eq!(err.kind, ErrorKind::GitFailed);
    }
}

/// An SSH host alias named git, ssh or file reads as a URL's start in the form
/// host:path; the refusal says to write it as ssh://, not the generic forms sentence.
#[test]
fn an_ssh_alias_named_like_a_scheme_is_pointed_to_ssh_urls() {
    for url in ["git:team/repo.git", "ssh:repo", "FILE:x/y"] {
        let err = check_clone_url(url).expect_err(url);
        assert_eq!(
            err.message,
            "This address cannot be cloned: an SSH host alias named git, ssh or file reads as \
             the start of a URL in the form host:path. Write it as ssh://ALIAS/path.",
            "{url}"
        );
    }
    // A mistyped URL keeps the forms sentence.
    let err = check_clone_url("https:/host/x").unwrap_err();
    assert!(err.message.contains("[user@]host:path"), "{err:?}");
}

#[test]
fn clone_folder_name_comes_from_the_last_part_of_the_address() {
    let cases = [
        ("https://github.com/team/app.git", "app"),
        ("https://github.com/team/app", "app"),
        ("https://github.com/team/app/", "app"),
        ("https://github.com/team/app/.git", "app"),
        ("ssh://github.com/team/app.git?x=1#y", "app"),
        ("ssh://git@example.com:2222/team/tool.git", "tool"),
        ("git@github.com:team/site.git", "site"),
        ("git@host:solo", "solo"),
        ("file:///Users/me/repos/lib.git", "lib"),
        // No path, so Git names the folder after the host, without a user or port.
        ("https://example.com", "example.com"),
        ("https://example.com/", "example.com"),
        ("https://example.com/.git", "example.com"),
        ("ssh://git@example.com:2222", "example.com"),
    ];
    for (url, name) in cases {
        assert_eq!(clone_folder_name(url).unwrap(), name, "{url:?}");
    }
    for url in [
        "https://example.com/team/..",
        "https://example.com/team/.",
        "git@host:..",
        "https://example.com/x/.git.git",
        "git@host:.git",
        "ext::sh -c x",
    ] {
        assert!(clone_folder_name(url).is_err(), "{url:?} should be refused");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn a_password_in_the_url_stays_out_of_the_log_errors_and_progress() {
    const SECRET: &str = "s3cr3t-pw-9d1e";
    let remote = remote_with_commit();
    let port = http_401_server();
    let url = format!("http://alice:{SECRET}@127.0.0.1:{port}/team/repo.git");
    let (_dir, parent) = parent_dir();
    let dest = parent.join("repo");
    let (runner, oplog) = remote.runner_with_env(&[ALLOW_LOCAL_HTTP]);
    let seen = Seen::default();
    let err = remote_ops::clone(&runner, &url, &dest, seen.sink(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    let shown = format!("{} {:?}", err.message, err.detail);
    assert!(!shown.contains(SECRET), "{shown}");
    let log = oplog.list();
    assert!(!log.is_empty());
    for entry in log {
        assert!(!entry.command.contains(SECRET), "{}", entry.command);
        assert!(!entry.output.contains(SECRET), "{}", entry.output);
    }
    assert!(!format!("{:?}", seen.list()).contains(SECRET));
    assert!(!dest.exists());
}

// ---- fetch ----

#[tokio::test(flavor = "current_thread")]
async fn fetch_prunes_deleted_remote_branches() {
    let remote = remote_with_commit();
    remote.git(&["branch", "gone", "main"]);
    let local = TestRepo::clone_from(&remote);
    assert!(has_ref(&local, "refs/remotes/origin/gone"));
    remote.git(&["branch", "-D", "gone"]);
    remote.git(&["branch", "new", "main"]);
    let (writer, oplog) = local.writer();
    writer
        .fetch_all(None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert!(!has_ref(&local, "refs/remotes/origin/gone"));
    assert!(has_ref(&local, "refs/remotes/origin/new"));
    let fetch = last_command(&oplog, " fetch ");
    // Changed on purpose (active remote design): "Fetch fetches the active remote and
    // prunes its gone branches"; `--all` is Fetch all remotes' now.
    assert!(
        fetch.ends_with(
            "-c protocol.ext.allow=never -c protocol.fd.allow=never fetch --prune --progress \
             -- origin"
        ),
        "{fetch}"
    );
}

#[tokio::test(flavor = "current_thread")]
async fn fetch_with_no_remotes_does_nothing() {
    let repo = TestRepo::new();
    repo.commit("base");
    let (writer, oplog) = repo.writer();
    writer
        .fetch_all(None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert!(oplog.list().iter().all(|e| !e.command.contains(" fetch ")));
}

#[tokio::test(flavor = "current_thread")]
async fn cancelled_fetch_leaves_the_queue_usable() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    let port = silent_http_server();
    local.git(&[
        "remote",
        "add",
        "silent",
        &format!("http://127.0.0.1:{port}/x.git"),
    ]);
    // Fetch fetches the active remote only (active remote design), so the silent one is
    // made active; once it is removed, `origin` is active again.
    local.git(&["config", "perseus.activeRemote", "silent"]);
    let (writer, _) = local.writer_with_env(&[ALLOW_LOCAL_HTTP]);
    let cancel = CancelToken::new();
    let (result, ()) = tokio::join!(writer.fetch_all(None, ignore(), &cancel), async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        cancel.cancel();
    });
    assert_eq!(result.unwrap_err().kind, ErrorKind::Cancelled);

    local.git(&["remote", "remove", "silent"]);
    remote.git(&["branch", "later", "main"]);
    writer
        .fetch_all(None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert!(has_ref(&local, "refs/remotes/origin/later"));
}

// ---- pull ----

/// Two clones of one remote: `ours` is pulled into, `theirs` pushes.
fn two_clones() -> (TestRepo, TestRepo, TestRepo) {
    let remote = remote_with_commit();
    let ours = TestRepo::clone_from(&remote);
    let theirs = TestRepo::clone_from(&remote);
    (remote, ours, theirs)
}

#[tokio::test(flavor = "current_thread")]
async fn pull_fast_forwards() {
    let (_remote, ours, theirs) = two_clones();
    theirs.write("b.txt", b"b\n");
    let new = theirs.commit("theirs");
    theirs.git(&["push", "-q", "origin", "main"]);
    let (writer, _) = ours.writer();
    let seen = Seen::default();
    let outcome = writer
        .pull(
            None,
            PullMode::FfIfPossible,
            seen.sink(),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(outcome, OpOutcome::Done);
    assert_eq!(ours.git(&["rev-parse", "HEAD"]), new);
    assert!(ours.path().join("b.txt").exists());
}

/// Changed on purpose (remotes design): `pull.rebase` and `pull.ff` no longer decide; the
/// mode does. Fast-forward only on diverged history is refused with Git's own words.
#[tokio::test(flavor = "current_thread")]
async fn pull_with_diverged_history_fast_forward_only_reports_gits_message() {
    let (_remote, ours, theirs) = two_clones();
    theirs.write("b.txt", b"b\n");
    theirs.commit("theirs");
    theirs.git(&["push", "-q", "origin", "main"]);
    ours.write("c.txt", b"c\n");
    let mine = ours.commit("ours");
    ours.git(&["config", "pull.rebase", "true"]);
    let (writer, _) = ours.writer();
    let err = writer
        .pull(None, PullMode::FfOnly, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert!(
        format!("{} {:?}", err.message, err.detail).contains("Not possible to fast-forward"),
        "{err:?}"
    );
    assert_eq!(ours.git(&["rev-parse", "HEAD"]), mine);
}

#[tokio::test(flavor = "current_thread")]
async fn pull_that_conflicts_returns_conflicts() {
    let (_remote, ours, theirs) = two_clones();
    theirs.write("a.txt", b"theirs\n");
    theirs.commit("theirs");
    theirs.git(&["push", "-q", "origin", "main"]);
    ours.write("a.txt", b"ours\n");
    ours.commit("ours");
    ours.git(&["config", "pull.rebase", "false"]);
    let (writer, _) = ours.writer();
    let outcome = writer
        .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(outcome, OpOutcome::Conflicts);
    let state = crate::common::status(&ours.repo()).unwrap();
    assert_eq!(state.conflicted.len(), 1);
}

#[tokio::test(flavor = "current_thread")]
async fn pull_is_refused_on_a_detached_head_without_an_upstream_or_mid_merge() {
    let (_remote, ours, _theirs) = two_clones();
    let (writer, oplog) = ours.writer();
    let runs = |log: &OpLog| {
        log.list()
            .iter()
            .filter(|e| e.command.contains(" fetch ") || e.command.contains(" merge "))
            .count()
    };

    ours.git(&["switch", "-q", "--detach"]);
    let err = writer
        .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_refused(&err, "detached");

    // Changed on purpose (remotes design): a branch with no upstream is refused before
    // Git runs.
    ours.git(&["switch", "-q", "-c", "local-only"]);
    let err = writer
        .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_eq!(
        (err.kind, err.message.as_str()),
        (
            ErrorKind::GitFailed,
            "local-only has no upstream. Set one from its menu."
        )
    );
    assert_eq!(runs(&oplog), 0);

    ours.write("a.txt", b"side\n");
    ours.commit("side");
    ours.git(&["switch", "-q", "main"]);
    ours.write("a.txt", b"main\n");
    ours.commit("main");
    assert!(!ours.try_git(&["merge", "local-only"]));
    let err = writer
        .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_refused(&err, "in progress");
    assert_eq!(runs(&oplog), 0, "nothing ran after the refusals");
}

// ---- push ----

fn last_command(oplog: &OpLog, needle: &str) -> String {
    oplog
        .list()
        .into_iter()
        .rev()
        .map(|e| e.command)
        .find(|c| c.contains(needle))
        .unwrap_or_else(|| panic!("no command with {needle:?}"))
}

#[tokio::test(flavor = "current_thread")]
async fn push_sets_upstream_when_missing() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    local.git(&["switch", "-q", "-c", "feature"]);
    local.write("f.txt", b"f\n");
    let tip = local.commit("feature");
    let (writer, oplog) = local.writer();
    let to = PushTo {
        remote: "origin".into(),
        name: "feature".into(),
        set_upstream: true,
    };
    writer
        .push(None, None, Some(&to), None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(remote.git(&["rev-parse", "refs/heads/feature"]), tip);
    assert_eq!(local.git(&["config", "branch.feature.remote"]), "origin");
    assert_eq!(
        local.git(&["config", "branch.feature.merge"]),
        "refs/heads/feature"
    );
    assert!(
        last_command(&oplog, " push ").ends_with(
            "push --progress --porcelain --no-follow-tags --set-upstream -- origin \
             refs/heads/feature:refs/heads/feature"
        ),
        "{}",
        last_command(&oplog, " push ")
    );

    // With the upstream set, the next push goes to it without -u.
    local.write("g.txt", b"g\n");
    let next = local.commit("more");
    writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(remote.git(&["rev-parse", "refs/heads/feature"]), next);
    assert!(!last_command(&oplog, " push ").contains("--set-upstream"));
}

#[tokio::test(flavor = "current_thread")]
async fn push_goes_to_the_upstream_branch_even_under_another_name() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    local.git(&["switch", "-q", "-c", "mine", "--track", "origin/main"]);
    local.write("m.txt", b"m\n");
    let tip = local.commit("mine");
    let (writer, _) = local.writer();
    writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(remote.git(&["rev-parse", "refs/heads/main"]), tip);
    assert!(!has_ref(&remote, "refs/heads/mine"));
}

/// Changed on purpose (remotes design): a branch with no upstream is pushed where the
/// person chose (the dialog's answer, `to`); with none given it is refused before Git runs.
/// Git's own `remote.pushDefault` and `branch.<name>.pushRemote` are never read.
#[tokio::test(flavor = "current_thread")]
async fn push_without_an_upstream_goes_where_chosen_and_reads_neither_push_default_nor_push_remote()
{
    let origin = TestRepo::new_bare();
    let default = TestRepo::new_bare();
    let chosen = TestRepo::new_bare();
    let local = TestRepo::new();
    local.commit("base");
    local.git(&["remote", "add", "origin", &origin.url()]);
    local.git(&["remote", "add", "pd", &default.url()]);
    local.git(&["remote", "add", "pr", &chosen.url()]);
    local.git(&["config", "remote.pushDefault", "pd"]);
    local.git(&["config", "branch.main.pushRemote", "pr"]);
    let (writer, oplog) = local.writer();
    let err = writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_refused(&err, "main has no upstream. Choose where to push it.");
    assert!(oplog.list().iter().all(|e| !e.command.contains(" push ")));

    let to = PushTo {
        remote: "origin".into(),
        name: "main".into(),
        set_upstream: false,
    };
    writer
        .push(None, None, Some(&to), None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert!(has_ref(&origin, "refs/heads/main"));
    for other in [&default, &chosen] {
        assert!(!has_ref(other, "refs/heads/main"));
    }
    assert!(!local.try_git(&["config", "branch.main.merge"]));
}

#[tokio::test(flavor = "current_thread")]
async fn a_non_fast_forward_push_is_push_rejected() {
    let (remote, ours, theirs) = two_clones();
    theirs.write("b.txt", b"b\n");
    let theirs_tip = theirs.commit("theirs");
    theirs.git(&["push", "-q", "origin", "main"]);
    ours.write("c.txt", b"c\n");
    ours.commit("ours");
    let (writer, _) = ours.writer();
    let err = writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::PushRejected, "{err:?}");
    // The status line was `[rejected] (fetch first)`: ours never saw their commit.
    let detail = err.detail.unwrap();
    assert!(detail.contains("failed to push"), "{detail}");
    assert!(
        err.message.contains("origin/main has commits"),
        "{}",
        err.message
    );
    assert_eq!(remote.git(&["rev-parse", "refs/heads/main"]), theirs_tip);
}

#[tokio::test(flavor = "current_thread")]
async fn a_push_behind_a_remote_branch_already_fetched_is_push_rejected() {
    let (remote, ours, theirs) = two_clones();
    theirs.write("b.txt", b"b\n");
    let theirs_tip = theirs.commit("theirs");
    theirs.git(&["push", "-q", "origin", "main"]);
    // Ours has their commit as origin/main: Git says `(non-fast-forward)`.
    ours.git(&["fetch", "-q"]);
    ours.write("c.txt", b"c\n");
    ours.commit("ours");
    let (writer, _) = ours.writer();
    let err = writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::PushRejected, "{err:?}");
    assert_eq!(remote.git(&["rev-parse", "refs/heads/main"]), theirs_tip);
}

#[tokio::test(flavor = "current_thread")]
async fn a_rejection_is_recognised_with_colour_forced_on() {
    let (_remote, ours, theirs) = two_clones();
    theirs.write("b.txt", b"b\n");
    theirs.commit("theirs");
    theirs.git(&["push", "-q", "origin", "main"]);
    ours.git(&["config", "color.ui", "always"]);
    ours.git(&["config", "color.transport", "always"]);
    ours.write("c.txt", b"c\n");
    ours.commit("ours");
    let (writer, _) = ours.writer();
    let err = writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::PushRejected, "{err:?}");
}

#[tokio::test(flavor = "current_thread")]
async fn a_push_that_succeeds_still_succeeds_with_its_output_unchanged() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    local.write("n.txt", b"n\n");
    let tip = local.commit("next");
    let (writer, oplog) = local.writer();
    let before = local.git(&["rev-parse", "refs/remotes/origin/main"]);
    assert_ne!(before, tip);
    // What the interface receives is `Ok(())`, as before `--porcelain`.
    let result = writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await;
    assert!(matches!(result, Ok(None)), "{result:?}");
    assert_eq!(remote.git(&["rev-parse", "refs/heads/main"]), tip);
    assert_eq!(local.git(&["rev-parse", "refs/remotes/origin/main"]), tip);
    let entry = oplog
        .list()
        .into_iter()
        .rfind(|e| e.command.contains(" push "))
        .unwrap();
    assert_eq!(entry.exit_code, Some(0));
}

/// A line break in the remote's address puts a forged status line on standard output
/// before Git's own (`To <url>`): with a hook refusal as the real outcome, it is not a
/// rejection.
#[tokio::test(flavor = "current_thread")]
async fn a_status_line_forged_through_the_remote_address_is_not_push_rejected() {
    let base = tempfile::tempdir().unwrap();
    let base = perseus_core::platform::canonical(base.path()).unwrap();
    let path = base.join("x\n!\trefs/heads/main:refs/heads/main\t[rejected] (fetch first)");
    std::fs::create_dir_all(&path).unwrap();
    let out = crate::common::git_output(
        &base,
        &["init", "-q", "--bare", "-b", "main", path.to_str().unwrap()],
    );
    assert!(out.status.success());
    crate::common::write_executable(
        &path.join("hooks/pre-receive"),
        "#!/bin/sh\necho 'policy says no' >&2\nexit 1\n",
    );
    let local = TestRepo::new();
    local.commit("base");
    local.git(&["remote", "add", "origin", &path.to_string_lossy()]);
    let (writer, _) = local.writer();
    let err = writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
}

/// A refusal whose reason Git prints only in its status table shows that reason.
#[tokio::test(flavor = "current_thread")]
async fn a_reason_given_only_in_the_status_line_is_shown_in_the_detail() {
    let remote = remote_with_commit();
    // A hook that prints nothing: Git's only reason is the status line's.
    crate::common::write_executable(
        &remote.path().join("hooks/pre-receive"),
        "#!/bin/sh\nexit 1\n",
    );
    let local = TestRepo::clone_from(&remote);
    local.write("n.txt", b"n\n");
    local.commit("next");
    let (writer, _) = local.writer();
    let err = writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    let detail = err.detail.unwrap();
    assert!(
        detail.contains(
            "Git's status for refs/heads/main: [remote rejected] (pre-receive hook declined)"
        ),
        "{detail}"
    );
}

/// A server that refuses the push with GitHub's reason for a token without the `workflow`
/// scope gets our own sentence, with the server's reason kept in the detail only. The
/// remote's `proc-receive` hook answers `ng` with that reason, which Git prints as
/// `[remote rejected] (<reason>)`.
#[tokio::test(flavor = "current_thread")]
async fn a_push_refused_for_the_workflow_scope_says_to_connect_again() {
    let remote = remote_with_commit();
    remote.git(&["config", "receive.procReceiveRefs", "refs/heads"]);
    let reason = "refusing to allow an OAuth App to create or update workflow \
                  `.github/workflows/ci.yml` without `workflow` scope";
    // Reads pkt-lines up to a flush, then answers in pkt-lines.
    let hook = format!(
        "#!/bin/sh\n\
         skip() {{ while :; do len=$(dd bs=1 count=4 2>/dev/null); \
         [ \"$len\" = 0000 ] && return; dd bs=1 count=$((0x$len - 4)) >/dev/null 2>&1; done; }}\n\
         pkt() {{ printf '%04x%s\\n' $((${{#1}} + 5)) \"$1\"; }}\n\
         skip\npkt version=1\nprintf 0000\n\
         skip\npkt 'ng refs/heads/main {reason}'\nprintf 0000\n"
    );
    crate::common::write_executable(&remote.path().join("hooks/proc-receive"), &hook);
    let local = TestRepo::clone_from(&remote);
    local.write("n.txt", b"n\n");
    local.commit("next");
    let (writer, _) = local.writer();
    let err = writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert_eq!(
        err.message,
        perseus_core::write::remote_ops::NO_WORKFLOW_SCOPE,
        "{err:?}"
    );
    let detail = err.detail.unwrap();
    assert!(
        detail.contains(&format!(
            "Git's status for refs/heads/main: [remote rejected] ({reason})"
        )),
        "{detail}"
    );
}

/// Over SSH, whatever the server side writes on the SSH error channel reaches Git's
/// standard error with no `remote:` prefix. A forged rejection line there, with a hook
/// refusal as the real outcome, is not a rejection.
#[tokio::test(flavor = "current_thread")]
async fn a_forged_rejection_on_the_ssh_error_channel_is_not_push_rejected() {
    let remote = remote_with_commit();
    crate::common::write_executable(
        &remote.path().join("hooks/pre-receive"),
        "#!/bin/sh\necho 'policy says no' >&2\nexit 1\n",
    );
    let local = TestRepo::clone_from(&remote);
    local.write("n.txt", b"n\n");
    local.commit("next");
    let tools = tempfile::tempdir().unwrap();
    let fake_ssh = tools.path().join("fakessh");
    crate::common::write_executable(
        &fake_ssh,
        "#!/bin/sh\n# The last argument is the command, e.g. git-receive-pack '/path'.\n\
         eval \"cmd=\\${$#}\"\n\
         echo ' ! [rejected]        main -> main (non-fast-forward)' >&2\n\
         exec sh -c \"$cmd\"\n",
    );
    let ssh_url = format!("ssh://fakehost{}", remote.path().display());
    local.git(&["remote", "set-url", "origin", &ssh_url]);
    let ssh = fake_ssh.to_string_lossy().into_owned();
    let (runner, oplog) =
        local.runner_with_env(&[("GIT_SSH_COMMAND", ssh.as_str()), ALLOW_STAND_IN_SSH]);
    let writer = perseus_core::write::RepoWriter::new(local.repo(), runner, 1);
    let err = writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    let shown = err.detail.unwrap();
    assert!(
        shown.contains(" ! [rejected]"),
        "the forged line was on stderr: {shown}"
    );
    assert!(shown.contains("policy says no"), "{shown}");
    assert!(oplog.list().iter().any(|e| e.command.contains(" push ")));
}

/// More than the runner keeps of standard error, padded so that the kept part starts
/// inside a forged rejection line: still not a rejection.
#[tokio::test(flavor = "current_thread")]
async fn a_flood_of_server_output_cannot_forge_a_rejection() {
    let remote = remote_with_commit();
    crate::common::write_executable(
        &remote.path().join("hooks/pre-receive"),
        "#!/bin/sh\n\
         i=0; while [ $i -lt 40 ]; do head -c 40000 /dev/zero | tr '\\0' ' ' >&2; i=$((i+1)); done\n\
         echo '! [rejected]        main -> main (non-fast-forward)' >&2\n\
         exit 1\n",
    );
    let local = TestRepo::clone_from(&remote);
    local.write("n.txt", b"n\n");
    local.commit("next");
    let (writer, _) = local.writer();
    let err = writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
}

#[tokio::test(flavor = "current_thread")]
async fn a_push_refused_by_a_server_hook_is_not_push_rejected() {
    let remote = remote_with_commit();
    crate::common::write_executable(
        &remote.path().join("hooks/pre-receive"),
        "#!/bin/sh\necho 'policy says no' >&2\nexit 1\n",
    );
    let local = TestRepo::clone_from(&remote);
    local.write("n.txt", b"n\n");
    local.commit("next");
    let (writer, _) = local.writer();
    let err = writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    let detail = err.detail.unwrap();
    assert!(detail.contains("remote: policy says no"), "{detail}");
}

#[tokio::test(flavor = "current_thread")]
async fn a_server_line_that_imitates_a_rejection_is_not_push_rejected() {
    let remote = remote_with_commit();
    crate::common::write_executable(
        &remote.path().join("hooks/pre-receive"),
        "#!/bin/sh\necho ' ! [rejected]        main -> main (non-fast-forward)' >&2\nexit 1\n",
    );
    let local = TestRepo::clone_from(&remote);
    local.write("n.txt", b"n\n");
    local.commit("next");
    let (writer, _) = local.writer();
    let err = writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
}

/// The forced push the person confirmed for `target`: its lease, remote, branch and
/// source.
fn confirmed(target: &PushTarget) -> ForcedPush {
    ForcedPush {
        lease: target.tracking_oid.clone().expect("a copy to lease on"),
        remote: target.remote.clone(),
        branch: target.branch.clone(),
        source: target.source.clone(),
        source_oid: target.source_oid.clone(),
    }
}

#[tokio::test(flavor = "current_thread")]
async fn force_push_leases_on_the_commit_the_person_saw_and_a_stale_lease_is_not_push_rejected() {
    let (remote, ours, theirs) = two_clones();
    ours.git(&["commit", "-q", "--amend", "-m", "rewritten"]);
    let (writer, oplog) = ours.writer();
    let target = writer
        .push_target(None, None, &CancelToken::new())
        .await
        .unwrap();
    let seen_base = ours.git(&["rev-parse", "refs/remotes/origin/main"]);
    assert_eq!(target.tracking_oid.as_deref(), Some(seen_base.as_str()));
    assert_eq!(
        (target.remote.as_str(), target.branch.as_str()),
        ("origin", "main")
    );
    assert_eq!(target.tracking, "origin/main");
    assert!(!target.sets_upstream);

    // Someone pushes, and a fetch brings it in, after the person confirmed: the lease
    // is still the commit they saw, so the push is refused and nothing is lost.
    theirs.write("b.txt", b"b\n");
    let theirs_tip = theirs.commit("theirs");
    theirs.git(&["push", "-q", "origin", "main"]);
    ours.git(&["fetch", "-q"]);
    let err = writer
        .push(
            None,
            None,
            None,
            Some(&confirmed(&target)),
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::GitFailed, "{err:?}");
    assert!(err.message.contains("no longer at"), "{}", err.message);
    assert!(err.detail.unwrap().contains("failed to push"));
    assert_eq!(remote.git(&["rev-parse", "refs/heads/main"]), theirs_tip);
    let command = last_command(&oplog, " push ");
    assert!(
        command.contains(&format!("--force-with-lease=refs/heads/main:{seen_base}")),
        "{command}"
    );
    assert!(
        !command.split(' ').any(|a| a == "--force" || a == "-f"),
        "{command}"
    );

    // Leasing on what the person now sees replaces the remote branch.
    let target = writer
        .push_target(None, None, &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(target.tracking_oid.as_deref(), Some(theirs_tip.as_str()));
    writer
        .push(
            None,
            None,
            None,
            Some(&confirmed(&target)),
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(
        remote.git(&["rev-parse", "refs/heads/main"]),
        ours.git(&["rev-parse", "HEAD"])
    );
}

#[tokio::test(flavor = "current_thread")]
async fn push_target_of_a_branch_never_pushed_has_no_lease_and_sets_upstream() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    local.git(&["switch", "-q", "-c", "new"]);
    let (writer, oplog) = local.writer();
    let to = PushTo {
        remote: "origin".into(),
        name: "new".into(),
        set_upstream: true,
    };
    let target = writer
        .push_target(None, Some(&to), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(target.tracking, "origin/new");
    assert_eq!(target.tracking_oid, None);
    assert!(target.sets_upstream);
    assert!(oplog.list().iter().all(|e| !e.command.contains(" push ")));
}

/// The interface shows a push's command from the references read; the core decides from
/// configuration. They must agree, including when the upstream's tracking reference is gone.
#[tokio::test(flavor = "current_thread")]
async fn the_references_read_says_a_push_sets_the_upstream_exactly_when_push_target_does() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    // `main` tracks `origin/main`, which exists.
    // `pruned` tracks `origin/pruned`, deleted on the remote and pruned here.
    local.git(&["switch", "-q", "-c", "pruned"]);
    local.git(&["push", "-q", "-u", "origin", "pruned"]);
    remote.git(&["branch", "-q", "-D", "pruned"]);
    local.git(&["fetch", "-q", "--prune"]);
    assert!(!has_ref(&local, "refs/remotes/origin/pruned"));
    // `fresh` has no upstream.
    local.git(&["switch", "-q", "-c", "fresh"]);

    for (branch, configured) in [("main", true), ("pruned", true), ("fresh", false)] {
        local.git(&["switch", "-q", branch]);
        let refs = perseus_core::read::refs::list(&local.repo()).unwrap();
        let info = refs.locals.iter().find(|b| b.name == branch).unwrap();
        let (writer, _) = local.writer();
        // A branch with no upstream is pushed where the dialog says, setting it.
        let to = PushTo {
            remote: "origin".into(),
            name: branch.into(),
            set_upstream: true,
        };
        let to = (!configured).then_some(&to);
        let target = writer
            .push_target(None, to, &CancelToken::new())
            .await
            .unwrap();
        assert_eq!(info.upstream_configured, configured, "{branch}");
        assert_eq!(target.sets_upstream, !info.upstream_configured, "{branch}");
    }
    // The pruned upstream is configured, but the read has no reference to count against.
    let refs = perseus_core::read::refs::list(&local.repo()).unwrap();
    let pruned = refs.locals.iter().find(|b| b.name == "pruned").unwrap();
    assert_eq!(pruned.upstream, None);
}

#[tokio::test(flavor = "current_thread")]
async fn a_lease_that_is_not_a_commit_id_is_refused_before_git_runs() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    let (writer, oplog) = local.writer();
    for lease in ["", "HEAD", "--force", "abc123"] {
        let forced = ForcedPush {
            lease: lease.into(),
            remote: "origin".into(),
            branch: "main".into(),
            source: "main".into(),
            source_oid: local.git(&["rev-parse", "HEAD"]),
        };
        let err = writer
            .push(
                None,
                None,
                None,
                Some(&forced),
                ignore(),
                &CancelToken::new(),
            )
            .await
            .unwrap_err();
        assert_refused(&err, "expected commit id is not valid");
    }
    assert!(oplog.list().is_empty());
}

#[tokio::test(flavor = "current_thread")]
async fn push_from_detached_head_is_refused_with_a_clear_message() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    local.git(&["switch", "-q", "--detach"]);
    let (writer, oplog) = local.writer();
    let err = writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_refused(&err, "HEAD is detached");
    assert!(oplog.list().is_empty(), "Git never ran");
}

#[tokio::test(flavor = "current_thread")]
async fn push_with_no_remote_is_refused() {
    let local = TestRepo::new();
    local.commit("base");
    let (writer, oplog) = local.writer();
    let err = writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_refused(&err, "main has no upstream. Choose where to push it.");
    let to = PushTo {
        remote: "origin".into(),
        name: "main".into(),
        set_upstream: true,
    };
    let err = writer
        .push(None, None, Some(&to), None, ignore(), &CancelToken::new())
        .await
        .unwrap_err();
    assert_refused(&err, "There is no remote named \"origin\".");
    assert!(oplog.list().iter().all(|e| !e.command.contains(" push ")));
}

#[tokio::test(flavor = "current_thread")]
async fn push_never_pushes_tags() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    local.git(&["config", "push.followTags", "true"]);
    local.write("t.txt", b"t\n");
    local.commit("tagged");
    local.git(&["tag", "-a", "v1", "-m", "v1"]);
    let (writer, _) = local.writer();
    writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert!(!has_ref(&remote, "refs/tags/v1"));
}

#[tokio::test(flavor = "current_thread")]
async fn cancelled_push_before_its_turn_runs_nothing_and_frees_the_queue() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    local.write("n.txt", b"n\n");
    let tip = local.commit("next");
    let (writer, oplog) = local.writer();
    let cancel = CancelToken::new();
    cancel.cancel();
    let err = writer
        .push(None, None, None, None, ignore(), &cancel)
        .await
        .unwrap_err();
    assert_eq!(err.kind, ErrorKind::Cancelled);
    assert!(oplog.list().is_empty());
    writer
        .push(None, None, None, None, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(remote.git(&["rev-parse", "refs/heads/main"]), tip);
}

#[test]
fn passwords_are_removed_whole_and_schemes_lowered() {
    let cases = [
        ("https://user:secret@host/x", "https://user@host/x", true),
        ("HTTPS://user:secret@Host/x", "https://user@Host/x", true),
        (
            "https://user:p%40ss%3Aw%2F@host/x",
            "https://user@host/x",
            true,
        ),
        (
            "https://user:p@ss:w@rd@host:8443/x",
            "https://user@host:8443/x",
            true,
        ),
        ("ssh://git:s3cr3t@host/x.git", "ssh://git@host/x.git", true),
        ("git://u:pw@host/x", "git://u@host/x", true),
        ("https://:secret@host/x", "https://host/x", true),
        ("https://user:@host/x", "https://user@host/x", false),
        ("https://user@host/x", "https://user@host/x", false),
        ("SSH://host/x", "ssh://host/x", false),
        ("File:///tmp/x", "file:///tmp/x", false),
        ("git@host:team/x.git", "git@host:team/x.git", false),
    ];
    for (input, given, removed) in cases {
        let url = CloneUrl::parse(input).unwrap();
        assert_eq!(url.as_str(), given, "{input:?}");
        assert_eq!(url.password_removed(), removed, "{input:?}");
    }
}

/// Over `ssh://` with a stand-in for `ssh` that serves the clone locally: the password
/// in the address reaches neither Git's arguments (written down by a stand-in `git` that
/// runs the real one: the runner switches Git's own tracing off), nor SSH's, nor the new
/// repository's stored address.
#[tokio::test(flavor = "current_thread")]
async fn a_password_in_the_url_never_reaches_git_or_the_stored_address() {
    const SECRET: &str = "s3cr3t-7c1a";
    let remote = remote_with_commit();
    let (_dir, parent) = parent_dir();
    let trace = parent.join("trace.log");
    let ssh_log = parent.join("ssh.log");
    let fake_ssh = parent.join("fake-ssh");
    crate::common::write_executable(
        &fake_ssh,
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\nfor last; do :; done\nexec sh -c \"$last\"\n",
            ssh_log.display()
        ),
    );
    let real = perseus_core::platform::locate_git().expect("locate git");
    let fake_git = parent.join("fake-git");
    crate::common::write_executable(
        &fake_git,
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\nexec '{}' \"$@\"\n",
            trace.display(),
            real.path.display()
        ),
    );
    let oplog = Arc::new(OpLog::new(|_| {}));
    let runner = Arc::new(perseus_core::write::GitRunner::new(
        perseus_core::platform::GitLocation {
            path: fake_git,
            version: real.version,
        },
        perseus_core::write::EnvSource::fixed(remote.clean_env_with(&[
            ("GIT_SSH_COMMAND", &fake_ssh.to_string_lossy()),
            ("GIT_SSH_VARIANT", "simple"),
            ALLOW_STAND_IN_SSH,
        ])),
        oplog.clone(),
        None,
        None,
    ));
    let url = format!(
        "ssh://alice:{SECRET}%40x@y:z@localhost{}",
        remote.path().display()
    );
    let dest = parent.join("copy");
    let repo = remote_ops::clone(&runner, &url, &dest, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(repo.head().unwrap(), HeadState::Branch("main".into()));

    let trace = std::fs::read_to_string(&trace).unwrap();
    assert!(trace.contains("clone"), "{trace}");
    let ssh_args = std::fs::read_to_string(&ssh_log).unwrap();
    assert!(ssh_args.starts_with("alice@localhost\n"), "{ssh_args}");
    let stored = std::fs::read_to_string(dest.join(".git/config")).unwrap();
    assert!(
        stored.contains(&format!(
            "url = ssh://alice@localhost{}",
            remote.path().display()
        )),
        "{stored}"
    );
    let log: String = oplog
        .list()
        .into_iter()
        .map(|e| e.command + &e.output)
        .collect();
    for text in [&trace, &ssh_args, &stored, &log] {
        assert!(!text.contains(SECRET) && !text.contains("y:z"), "{text}");
    }
}

#[tokio::test(flavor = "current_thread")]
async fn two_clones_into_one_folder_run_one_at_a_time() {
    let remote = remote_with_commit();
    let port = silent_http_server();
    let slow = format!("http://127.0.0.1:{port}/repo.git");
    let (_dir, parent) = parent_dir();
    std::fs::create_dir(parent.join("sub")).unwrap();
    let dest = parent.join("repo");
    // The same folder, spelled another way.
    let other_spelling = parent.join("sub/../repo");
    let cancel = CancelToken::new();
    let watched = dest.clone();
    let (first, second) = tokio::join!(
        clone_over_local_http(&remote, &slow, &dest, Seen::default(), &cancel),
        async {
            // Issued while the first is running, once Git has started writing.
            while !watched.join(".git").exists() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            let result = clone_with(
                &remote,
                &remote.url(),
                &other_spelling,
                Seen::default(),
                &CancelToken::new(),
            )
            .await;
            assert!(
                dest.join(".git").exists(),
                "the refused clone removed nothing"
            );
            cancel.cancel();
            result
        },
    );
    assert_eq!(first.unwrap_err().kind, ErrorKind::Cancelled);
    assert_refused(&second.unwrap_err(), "already running");
    assert!(!dest.exists());

    // Free again once the first has ended.
    clone_with(
        &remote,
        &remote.url(),
        &other_spelling,
        Seen::default(),
        &CancelToken::new(),
    )
    .await
    .unwrap();
    assert!(dest.join("a.txt").exists());
}

#[tokio::test(flavor = "current_thread")]
async fn two_clones_issued_together_one_proceeds_the_other_is_refused() {
    let remote = remote_with_commit();
    let (_dir, parent) = parent_dir();
    let dest = parent.join("repo");
    let (url, never) = (remote.url(), CancelToken::new());
    let (a, b) = tokio::join!(
        clone_with(&remote, &url, &dest, Seen::default(), &never),
        clone_with(&remote, &url, &dest, Seen::default(), &never),
    );
    let (ok, refused): (Vec<_>, Vec<_>) = [a, b].into_iter().partition(Result::is_ok);
    assert_eq!((ok.len(), refused.len()), (1, 1));
    assert_refused(refused[0].as_ref().unwrap_err(), "already running");
    assert!(dest.join("a.txt").exists());
}

/// Two clones issued together into `parent`, into folders named `a` and `b`: exactly
/// one proceeds, the other is refused before Git runs and removes nothing.
async fn one_of_two_spellings_proceeds(a: &str, b: &str) {
    let remote = remote_with_commit();
    let (_dir, parent) = parent_dir();
    let (url, never) = (remote.url(), CancelToken::new());
    let (dest_a, dest_b) = (parent.join(a), parent.join(b));
    let (first, second) = tokio::join!(
        clone_with(&remote, &url, &dest_a, Seen::default(), &never),
        clone_with(&remote, &url, &dest_b, Seen::default(), &never),
    );
    let (ok, refused): (Vec<_>, Vec<_>) = [first, second].into_iter().partition(Result::is_ok);
    assert_eq!((ok.len(), refused.len()), (1, 1), "{refused:?}");
    assert_refused(refused[0].as_ref().unwrap_err(), "already running");
    let cloned = ok[0].as_ref().unwrap().workdir().to_path_buf();
    assert!(cloned.join("a.txt").exists());
    assert!(cloned.join(".git").exists());
}

#[tokio::test(flavor = "current_thread")]
async fn two_clones_whose_folder_names_differ_only_by_case_run_one_at_a_time() {
    one_of_two_spellings_proceeds("Repo", "repo").await;
}

#[tokio::test(flavor = "current_thread")]
async fn two_clones_whose_folder_names_differ_only_by_case_folding_run_one_at_a_time() {
    // "straße" and "strasse": one folder on the macOS default volume.
    one_of_two_spellings_proceeds("stra\u{df}e", "strasse").await;
}

#[tokio::test(flavor = "current_thread")]
async fn two_clones_whose_folder_names_differ_only_by_unicode_form_run_one_at_a_time() {
    // "café" composed (U+00E9) and decomposed (e + U+0301).
    one_of_two_spellings_proceeds("caf\u{e9}", "cafe\u{301}").await;
}

#[tokio::test(flavor = "current_thread")]
async fn pull_into_a_clone_of_an_empty_repository_takes_the_first_commit() {
    let remote = TestRepo::new_bare();
    let ours = TestRepo::clone_from(&remote);
    assert_eq!(
        ours.repo().head().unwrap(),
        HeadState::Unborn("main".into())
    );
    let theirs = TestRepo::clone_from(&remote);
    theirs.write("a.txt", b"first\n");
    let first = theirs.commit("first");
    theirs.git(&["push", "-q", "origin", "main"]);
    let (writer, _) = ours.writer();
    let outcome = writer
        .pull(None, PullMode::FfIfPossible, ignore(), &CancelToken::new())
        .await
        .unwrap();
    assert_eq!(outcome, OpOutcome::Done);
    assert_eq!(ours.git(&["rev-parse", "main"]), first);
    assert_eq!(
        ours.repo().head().unwrap(),
        HeadState::Branch("main".into())
    );
}

/// A branch whose reference cannot be read is reported as a read failure, never as
/// "has no commits yet" or "no such branch".
#[tokio::test(flavor = "current_thread")]
async fn a_branch_that_cannot_be_read_is_a_read_failure_not_no_commits() {
    let remote = remote_with_commit();
    let local = TestRepo::clone_from(&remote);
    local.git(&["branch", "side"]);
    std::fs::write(
        local.path().join(".git/refs/heads/side"),
        b"not a reference\n",
    )
    .unwrap();
    let (writer, oplog) = local.writer();
    let to = PushTo {
        remote: "origin".into(),
        name: "side".into(),
        set_upstream: true,
    };
    let err = writer
        .push(
            None,
            Some("side"),
            Some(&to),
            None,
            ignore(),
            &CancelToken::new(),
        )
        .await
        .unwrap_err();
    assert!(!err.message.contains("no commits yet"), "{err:?}");
    assert!(!err.message.contains("There is no such branch"), "{err:?}");
    assert_eq!(
        err.message,
        "The branch \"side\" could not be read, so nothing was done. Try again."
    );
    assert!(oplog.list().iter().all(|e| !e.command.contains(" push ")));
}
