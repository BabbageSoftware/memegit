//! A run of automatic resolution empties the library's parse cache when it ends (the
//! cache holds the entities, source text included, of every file merged). In a test
//! program of its own: the cache is one per process, and no other test may fill it
//! meanwhile.

mod common;

use common::TestRepo;
use memegit_core::resolve::pure::hooks;
use memegit_core::write::{FastForward, OpOutcome};

#[tokio::test(flavor = "current_thread")]
async fn a_run_empties_the_parse_cache_when_it_ends() {
    let repo = TestRepo::new();
    repo.write("a.rs", b"fn a() {}\n");
    repo.commit("base");
    repo.git(&["switch", "-q", "-c", "other"]);
    repo.write("a.rs", b"fn a() {}\n\nfn c() {}\n");
    repo.commit("theirs");
    repo.git(&["switch", "-q", "main"]);
    repo.write("a.rs", b"fn a() {}\n\nfn b() {}\n");
    repo.commit("ours");
    let (writer, _) = repo.clean_writer();
    assert_eq!(
        writer.merge("other", FastForward::Never).await.unwrap(),
        OpOutcome::Conflicts
    );
    // The same merge outside a run fills the cache.
    let side = |rev: &str| repo.git_bytes(&["show", &format!("{rev}:a.rs")]);
    let [base, ours, theirs] = ["HEAD~1", "HEAD", "other"].map(side);
    memegit_core::resolve::resolve(&base, &ours, &theirs, "a.rs");
    assert!(hooks::cache_entries() > 0);
    let run = writer.auto_resolve(None).await.unwrap();
    assert_eq!(run.resolved, 1);
    assert_eq!(hooks::cache_entries(), 0);
}
