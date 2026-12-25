//! The worktree list that comes with the references read, from the main worktree's tab and
//! from a linked one's, made with `git worktree` in temporary folders.

use std::path::{Path, PathBuf};

use crate::common::TestRepo;
use memegit_core::Repo;
use memegit_core::read::refs;
use memegit_core::read::worktrees::WorktreeInfo;

/// A repository with one commit on `main`.
fn repo() -> TestRepo {
    let t = TestRepo::new();
    t.write("a.txt", b"a\n");
    t.commit("first");
    t
}

/// A folder beside the repository's.
fn beside(t: &TestRepo, name: &str) -> PathBuf {
    t.path().parent().unwrap().join(name)
}

fn add(t: &TestRepo, args: &[&str]) {
    let mut all = vec!["worktree", "add", "-q"];
    all.extend_from_slice(args);
    t.git(&all);
}

fn text(path: &Path) -> String {
    path.to_str().unwrap().to_string()
}

fn find<'a>(list: &'a [WorktreeInfo], path: &Path) -> &'a WorktreeInfo {
    list.iter()
        .find(|w| w.path == text(path))
        .unwrap_or_else(|| panic!("{} not in {list:?}", path.display()))
}

#[test]
fn a_repository_without_linked_worktrees_lists_only_the_main_one() {
    let t = repo();
    let refs = refs::list(&t.repo()).unwrap();
    let head = t.git(&["rev-parse", "HEAD"]);
    assert_eq!(
        refs.worktrees,
        vec![WorktreeInfo {
            path: text(t.path()),
            name: "repo".into(),
            branch: Some("main".into()),
            head: Some(head),
            is_main: true,
            is_current: true,
            locked: false,
            missing: false,
        }]
    );
    assert_eq!(refs.locals[0].worktree, None);
}

#[test]
fn from_the_main_tab_every_worktree_is_listed_main_first_then_by_folder_name() {
    let t = repo();
    let head = t.git(&["rev-parse", "HEAD"]);
    let login = beside(&t, "repo-login");
    let detached = beside(&t, "b detached");
    let locked = beside(&t, "c-locked");
    let gone = beside(&t, "a-gone");
    add(&t, &["-b", "feature/login", text(&login).as_str()]);
    add(&t, &["--detach", text(&detached).as_str(), "HEAD"]);
    add(&t, &["-b", "locked-one", text(&locked).as_str()]);
    t.git(&["worktree", "lock", text(&locked).as_str()]);
    add(&t, &["-b", "old-idea", text(&gone).as_str()]);
    std::fs::remove_dir_all(&gone).unwrap();

    let refs = refs::list(&t.repo()).unwrap();
    let names: Vec<&str> = refs.worktrees.iter().map(|w| w.name.as_str()).collect();
    assert_eq!(
        names,
        ["repo", "a-gone", "b detached", "c-locked", "repo-login"]
    );

    let main = &refs.worktrees[0];
    assert!(main.is_main && main.is_current);
    let w = find(&refs.worktrees, &login);
    assert_eq!(w.branch.as_deref(), Some("feature/login"));
    assert_eq!(w.head.as_deref(), Some(head.as_str()));
    assert!(!w.is_main && !w.is_current && !w.locked && !w.missing);
    let w = find(&refs.worktrees, &detached);
    assert_eq!(w.branch, None);
    assert_eq!(w.head.as_deref(), Some(head.as_str()));
    assert!(find(&refs.worktrees, &locked).locked);
    let w = find(&refs.worktrees, &gone);
    assert!(w.missing && !w.locked);
    assert_eq!(w.branch.as_deref(), Some("old-idea"));

    // Each branch knows the other worktree it is checked out in; this tab's does not.
    let branch = |name: &str| refs.locals.iter().find(|b| b.name == name).unwrap();
    assert_eq!(branch("main").worktree, None);
    assert_eq!(branch("feature/login").worktree, Some(text(&login)));
    assert_eq!(branch("locked-one").worktree, Some(text(&locked)));
    assert_eq!(branch("old-idea").worktree, Some(text(&gone)));
}

#[test]
fn from_a_linked_tab_the_main_worktree_is_listed_and_this_one_is_current() {
    let t = repo();
    let linked = beside(&t, "linked");
    add(&t, &["-b", "feature", text(&linked).as_str()]);

    let refs = refs::list(&Repo::open_isolated(&linked).unwrap()).unwrap();
    assert_eq!(refs.worktrees.len(), 2);
    let main = &refs.worktrees[0];
    assert_eq!(main.path, text(t.path()));
    assert!(main.is_main && !main.is_current);
    assert_eq!(main.branch.as_deref(), Some("main"));
    let this = find(&refs.worktrees, &linked);
    assert!(this.is_current && !this.is_main);

    let branch = |name: &str| refs.locals.iter().find(|b| b.name == name).unwrap();
    assert_eq!(branch("main").worktree, Some(text(t.path())));
    assert_eq!(branch("feature").worktree, None);
    assert!(branch("feature").is_head);
}

#[test]
fn a_worktree_on_a_branch_without_commits_has_no_head() {
    let t = repo();
    let orphan = beside(&t, "orphan");
    add(&t, &["--orphan", "-b", "fresh", text(&orphan).as_str()]);
    let refs = refs::list(&t.repo()).unwrap();
    let w = find(&refs.worktrees, &orphan);
    assert_eq!(w.branch.as_deref(), Some("fresh"));
    assert_eq!(w.head, None);
}

#[test]
fn two_worktrees_with_the_same_folder_name_are_both_listed() {
    let t = repo();
    let one = beside(&t, "one").join("same");
    let two = beside(&t, "two").join("same");
    std::fs::create_dir_all(one.parent().unwrap()).unwrap();
    std::fs::create_dir_all(two.parent().unwrap()).unwrap();
    add(&t, &["-b", "x", text(&one).as_str()]);
    add(&t, &["-b", "y", text(&two).as_str()]);
    let refs = refs::list(&t.repo()).unwrap();
    assert_eq!(find(&refs.worktrees, &one).name, "same");
    assert_eq!(find(&refs.worktrees, &two).name, "same");
    // Same folder name: by path.
    assert_eq!(refs.worktrees[1].path, text(&one));
}

/// A branch being rebased in another worktree (its HEAD detached meanwhile) is checked out
/// there, as Git counts it: the branch list says so, as for a branch on that HEAD.
#[test]
fn a_branch_being_rebased_in_another_worktree_is_checked_out_there() {
    let t = repo();
    t.git(&["branch", "feat"]);
    let w = beside(&t, "rebasing");
    add(&t, &[w.to_str().unwrap(), "feat"]);
    let dir = w.to_str().unwrap();
    std::fs::write(w.join("a.txt"), b"feat\n").unwrap();
    t.git(&["-C", dir, "commit", "-qam", "on feat"]);
    t.write("a.txt", b"main\n");
    t.commit("on main");
    // Stops on the conflict: `feat` is being rebased, its worktree's HEAD detached.
    assert!(!t.try_git(&["-C", dir, "rebase", "main"]));
    let refs = refs::list(&t.repo()).unwrap();
    assert_eq!(find(&refs.worktrees, &w).branch, None);
    let feat = refs.locals.iter().find(|b| b.name == "feat").unwrap();
    assert_eq!(feat.worktree.as_deref(), Some(text(&w).as_str()));
}
