//! `Repo` and the platform's Git lookup. Among them: opening a repository (a plain, missing
//! or bare folder refused), paths resolved inside the working tree (symbolic links
//! included), HEAD, the user's e-mail as Git resolves it, read handles, branch names checked
//! without Git, and Git's version and location.

use std::process::Command;

use crate::common::TestRepo;
use perseus_core::platform::{MIN_GIT, locate_git, parse_git_version};
use perseus_core::{ErrorKind, HeadState, Repo, is_branch_name};

#[test]
fn open_rejects_a_plain_folder() {
    let tmp = tempfile::tempdir().unwrap();
    assert_eq!(
        Repo::open(tmp.path()).unwrap_err().kind,
        ErrorKind::NotARepo
    );
}

#[test]
fn open_rejects_a_missing_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let gone = tmp.path().join("gone");
    assert_eq!(Repo::open(&gone).unwrap_err().kind, ErrorKind::NotARepo);
}

#[test]
fn open_rejects_a_bare_repository() {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("bare.git");
    let status =
        crate::common::git_output(tmp.path(), &["init", "-q", "--bare", "bare.git"]).status;
    assert!(status.success());
    assert_eq!(Repo::open(&bare).unwrap_err().kind, ErrorKind::BareRepo);
}

/// The message `e` crosses to the interface with: its serialized `message`.
fn crossed(e: &perseus_core::CoreError) -> String {
    serde_json::to_value(e).unwrap()["message"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// A folder whose name holds a line feed and hidden characters is named in `open`'s
/// refusals as it is, and crosses to the interface as one line with those characters
/// escaped.
#[test]
fn open_names_a_folder_with_hidden_characters_in_one_line() {
    let tmp = tempfile::tempdir().unwrap();
    let plain = tmp.path().join("a\nb\u{202E}c\u{200B}");
    std::fs::create_dir(&plain).unwrap();
    let e = Repo::open(&plain).unwrap_err();
    assert_eq!(e.kind, ErrorKind::NotARepo);
    let name = plain.to_str().unwrap();
    assert_eq!(e.message, format!("{name} is not a Git repository."));
    assert_eq!(
        crossed(&e),
        format!("{} is not a Git repository.", perseus_core::one_line(name))
    );
    assert!(crossed(&e).ends_with(r"/a\nb\u{202e}c\u{200b} is not a Git repository."));

    let bare = tmp.path().join("b\nare\u{202E}.git");
    let status = crate::common::git_output(
        tmp.path(),
        &["init", "-q", "--bare", bare.to_str().unwrap()],
    )
    .status;
    assert!(status.success());
    let e = Repo::open(&bare).unwrap_err();
    assert_eq!(e.kind, ErrorKind::BareRepo);
    assert!(crossed(&e).ends_with(
        r"/b\nare\u{202e}.git is a bare repository, which has no working files to show."
    ));
}

#[test]
fn open_from_a_subfolder_finds_the_root() {
    let t = TestRepo::new();
    t.write("a/b/file.txt", b"x");
    let r = Repo::open(&t.path().join("a/b")).unwrap();
    assert_eq!(r.workdir(), t.path());
    assert_eq!(r.git_dir(), t.path().join(".git"));
    assert_eq!(r.name(), "repo");
}

#[test]
fn repo_is_send_sync_and_hands_out_thread_local_handles() {
    fn assert_send_sync<T: Send + Sync + Clone>() {}
    assert_send_sync::<Repo>();
    let t = TestRepo::new();
    let r = t.repo();
    let clone = r.clone();
    let workdir = std::thread::spawn(move || {
        clone
            .gix_for_read()
            .unwrap()
            .workdir()
            .map(|p| p.to_path_buf())
    })
    .join()
    .unwrap();
    assert!(workdir.is_some());
}

#[test]
fn resolve_inside_rejects_escapes() {
    let t = TestRepo::new();
    let r = t.repo();
    t.write("sub/.git/x", b"x");
    for p in [
        "../x",
        "/etc/passwd",
        "a/../../x",
        "a/\0b",
        "",
        ".",
        "./",
        ".git/config",
        ".GIT/hooks/x",
        "sub/.git/x",
    ] {
        assert_eq!(
            r.resolve_inside(p).unwrap_err().kind,
            ErrorKind::PathOutsideRepo,
            "{p:?}"
        );
    }
    assert_eq!(
        r.resolve_inside("dir/file name.txt").unwrap(),
        t.path().join("dir/file name.txt")
    );
}

#[cfg(unix)]
#[test]
fn resolve_inside_rejects_a_symlink_that_leaves_the_repo() {
    let t = TestRepo::new();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), t.path().join("link")).unwrap();
    let r = t.repo();
    assert_eq!(
        r.resolve_inside("link").unwrap_err().kind,
        ErrorKind::PathOutsideRepo
    );
    assert_eq!(
        r.resolve_inside("link/new.txt").unwrap_err().kind,
        ErrorKind::PathOutsideRepo
    );
}

#[cfg(unix)]
#[test]
fn resolve_inside_rejects_a_symlink_into_dot_git() {
    let t = TestRepo::new();
    std::os::unix::fs::symlink(t.path().join(".git"), t.path().join("alias")).unwrap();
    let r = t.repo();
    for p in ["alias/hooks/x", "alias/config", "alias"] {
        assert_eq!(
            r.resolve_inside(p).unwrap_err().kind,
            ErrorKind::PathOutsideRepo,
            "{p:?}"
        );
    }
}

#[cfg(unix)]
#[test]
fn resolve_inside_allows_a_symlink_that_stays_inside() {
    let t = TestRepo::new();
    t.write("real/file.txt", b"x");
    std::os::unix::fs::symlink(t.path().join("real"), t.path().join("alias")).unwrap();
    assert!(t.repo().resolve_inside("alias/file.txt").is_ok());
}

#[test]
fn head_reports_branch_detached_and_unborn() {
    let unborn = TestRepo::new();
    assert_eq!(
        unborn.repo().head().unwrap(),
        HeadState::Unborn("main".into())
    );

    let branch = TestRepo::new();
    branch.commit("first");
    assert_eq!(
        branch.repo().head().unwrap(),
        HeadState::Branch("main".into())
    );

    let detached = TestRepo::new();
    let oid = detached.commit("first");
    detached.git(&["checkout", "-q", "--detach"]);
    assert_eq!(detached.repo().head().unwrap(), HeadState::Detached(oid));
}

/// Names the folder [`init_in_a_clean_child`] initialises.
const INIT_DIR: &str = "PERSEUS_TEST_INIT_DIR";

/// `Repo::init` runs `git init` with this process's environment, as the app does, and
/// opens the result in-process: so it runs in a child of this program whose environment
/// is [`crate::common::git_env`] only, where no `GIT_DIR`, template folder or setting of
/// the developer's can reach it. Also run by the hostile child in `helpers.rs`.
#[test]
pub(crate) fn init_creates_a_repository_that_opens() {
    let tmp = tempfile::tempdir().unwrap();
    let base = perseus_core::platform::canonical(tmp.path()).unwrap();
    let dir = base.join("new project");
    std::fs::create_dir(&dir).unwrap();
    let out = Command::new(std::env::current_exe().unwrap())
        .args([
            crate::common::test_name(module_path!(), "init_in_a_clean_child").as_str(),
            "--exact",
            "--ignored",
        ])
        .env_clear()
        .envs(crate::common::git_env(
            &base.join("home"),
            std::path::Path::new("/dev/null"),
        ))
        .env(INIT_DIR, &dir)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    // A name that matches no test also exits 0: the child must have run the check.
    assert!(stdout.contains("1 passed"), "{stdout}");
    assert!(
        dir.join(".git").is_dir(),
        "the repository is where it was asked for"
    );
}

#[test]
#[ignore = "run by init_creates_a_repository_that_opens in a clean child"]
fn init_in_a_clean_child() {
    let Some(dir) = std::env::var_os(INIT_DIR).map(std::path::PathBuf::from) else {
        return init_creates_a_repository_that_opens();
    };
    let git = locate_git().unwrap();
    let r = Repo::init(&dir, &git).unwrap();
    assert_eq!(r.workdir(), dir);
    assert!(matches!(r.head().unwrap(), HeadState::Unborn(_)));
}

#[test]
fn parses_git_versions() {
    assert_eq!(
        parse_git_version("git version 2.54.0 (Apple Git-157)"),
        Some((2, 54, 0))
    );
    assert_eq!(
        parse_git_version("git version 2.35.1.windows.2"),
        Some((2, 35, 1))
    );
    assert_eq!(parse_git_version("git version 2.40\n"), Some((2, 40, 0)));
    assert_eq!(parse_git_version("nonsense"), None);
    assert_eq!(parse_git_version("git version x.y.z"), None);
}

#[test]
fn locate_git_finds_a_new_enough_git() {
    let git = locate_git().unwrap();
    assert!(git.path.is_absolute(), "{:?}", git.path);
    assert!(git.version >= MIN_GIT, "{:?}", git.version);
}

#[test]
fn each_read_handle_has_an_object_store_of_its_own() {
    let t = TestRepo::new();
    let r = t.repo();
    let (a, b) = (r.gix_for_read().unwrap(), r.gix_for_read().unwrap());
    assert!(!std::ptr::eq(a.objects.store_ref(), b.objects.store_ref()));
    assert_eq!(a.git_dir(), b.git_dir());
    assert_eq!(a.workdir(), b.workdir());
}

#[test]
fn user_email_is_what_git_resolves() {
    let t = TestRepo::new();
    t.git(&["config", "user.email", " Ada@Example.com "]);
    let email = t.repo().user_email();
    assert_eq!(email.as_deref(), Some("Ada@Example.com"));
    assert_eq!(
        email.as_deref(),
        Some(t.git(&["config", "user.email"]).trim())
    );
}

/// Names the repository [`user_email_in_isolation`] reads, and what it must find.
const EMAIL_REPO: &str = "PERSEUS_TEST_EMAIL_REPO";

/// Runs [`user_email_in_isolation`] in a child of this test binary whose environment
/// is [`TestRepo::clean_env`] only, which keeps Git's system and global configuration out:
/// the core reads configuration in this process, so setting the variables here would
/// change every other test running beside this one. Panics if the child's check fails.
fn assert_no_user_email(t: &TestRepo) {
    let out = Command::new(std::env::current_exe().unwrap())
        .args([
            crate::common::test_name(module_path!(), "user_email_in_isolation").as_str(),
            "--exact",
            "--ignored",
        ])
        .env_clear()
        .envs(t.clean_env())
        .env(EMAIL_REPO, t.path())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{stdout}");
    // A name that matches no test also exits 0: the child must have run the check.
    assert!(stdout.contains("1 passed"), "{stdout}");
}

#[test]
#[ignore = "run by user_email_is_none_when_unset_or_empty in an isolated child"]
fn user_email_in_isolation() {
    let Some(path) = std::env::var_os(EMAIL_REPO) else {
        return;
    };
    let repo = Repo::open(std::path::Path::new(&path)).unwrap();
    assert_eq!(repo.user_email(), None);
}

#[test]
fn user_email_is_none_when_unset_or_empty() {
    let t = TestRepo::new();
    t.git(&["config", "--unset", "user.email"]);
    assert_no_user_email(&t);
    t.git(&["config", "user.email", ""]);
    assert_no_user_email(&t);
}

#[test]
fn a_linked_worktree_has_its_repositorys_common_dir() {
    let t = TestRepo::new();
    t.write("a.txt", b"a");
    t.commit("base");
    let outside = tempfile::tempdir().unwrap();
    let linked = outside.path().join("linked");
    t.git(&[
        "worktree",
        "add",
        "-q",
        "-b",
        "other",
        linked.to_str().unwrap(),
    ]);

    let main = t.repo();
    let other = Repo::open(&linked).unwrap();
    assert_eq!(main.common_dir(), t.path().join(".git"));
    assert_eq!(other.common_dir(), main.common_dir());
    assert_ne!(other.git_dir(), main.git_dir());
    // Opened from a subfolder, the same.
    t.write("sub/b.txt", b"b");
    assert_eq!(
        Repo::open(&t.path().join("sub")).unwrap().common_dir(),
        main.common_dir()
    );
}

#[test]
fn branch_names_are_checked_without_git() {
    for name in ["main", "feature/login", "v1.0"] {
        assert!(is_branch_name(name), "{name:?}");
    }
    for name in [
        "",
        "HEAD",
        "-x",
        "refs/heads/x",
        "a..b",
        "a b",
        "x.lock",
        "a~1",
    ] {
        assert!(!is_branch_name(name), "{name:?}");
    }
}

#[test]
fn head_oid_is_heads_commit_or_none_before_the_first_commit() {
    use perseus_core::read::commits::head_oid;
    let repo = TestRepo::new();
    // Unborn: `main` has no commits yet.
    assert_eq!(head_oid(&repo.repo()).unwrap(), None);
    repo.git(&["commit", "-q", "--allow-empty", "-m", "first"]);
    let first = repo.git(&["rev-parse", "HEAD"]);
    assert_eq!(
        head_oid(&repo.repo()).unwrap().as_deref(),
        Some(first.as_str())
    );
    // Detached.
    repo.git(&["commit", "-q", "--allow-empty", "-m", "second"]);
    repo.git(&["switch", "-q", "--detach", "HEAD~1"]);
    assert_eq!(
        head_oid(&repo.repo()).unwrap().as_deref(),
        Some(first.as_str())
    );
    // A symbolic HEAD naming a branch that does not exist.
    repo.git(&["symbolic-ref", "HEAD", "refs/heads/missing"]);
    assert_eq!(head_oid(&repo.repo()).unwrap(), None);
}
