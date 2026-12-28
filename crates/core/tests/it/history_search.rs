//! The search of the whole history: commits past the graph's limit found by message,
//! author and id, literally and ignoring case, in the graph's scope, a page at a time,
//! and stopped by its token.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::common::TestRepo;
use perseus_core::graph::{
    GraphOptions, GraphScope, GraphStore, HISTORY_PAGE, HistoryPage, HistoryPosition, HistoryQuery,
    history_position, search_history,
};
use perseus_core::write::CancelToken;
use perseus_core::{ErrorKind, Repo};

/// The time of the first commit these tests make.
const T: i64 = 1_600_000_000;

/// `text` searched in scope `All`, the first page.
fn search(repo: &Repo, text: &str) -> HistoryPage {
    search_in(repo, text, GraphScope::All, None, 0)
}

/// `text` searched in `scope` (as `email` in `Mine`), from match `skip`.
fn search_in(
    repo: &Repo,
    text: &str,
    scope: GraphScope,
    email: Option<&str>,
    skip: usize,
) -> HistoryPage {
    let query = HistoryQuery { text, scope, email };
    search_history(repo, query, skip, HISTORY_PAGE, &CancelToken::new()).expect("search")
}

/// The summaries of a page's matches, newest first.
fn summaries(page: &HistoryPage) -> Vec<&str> {
    page.matches.iter().map(|m| m.summary.as_str()).collect()
}

/// Commits nothing new with `msg` at `seconds`, authored by `name <email>`.
fn commit_by(t: &TestRepo, name: &str, email: &str, msg: &str, seconds: i64) -> String {
    t.git(&["config", "user.name", name]);
    t.git(&["config", "user.email", email]);
    t.commit_at(msg, seconds)
}

/// A graph of `repo` holding at most `limit` commits, complete.
fn graph(repo: &Repo, limit: u32) -> GraphStore {
    let store = GraphStore::start(repo, GraphOptions::all(limit), |_| {});
    let deadline = Instant::now() + Duration::from_secs(60);
    while !store.len().complete {
        assert!(Instant::now() < deadline, "graph walk did not complete");
        std::thread::sleep(Duration::from_millis(1));
    }
    store
}

/// `n` commits on `main`, one second apart, each `"<word> <i>"`, written with one
/// `git fast-import`; returns their ids, oldest first.
fn many(t: &TestRepo, n: usize, word: &str) -> Vec<String> {
    let mut stream = String::new();
    for i in 0..n {
        let msg = format!("{word} {i}");
        stream += &format!(
            "commit refs/heads/main\nmark :{}\nauthor Test <test@example.com> {} +0000\n\
             committer Test <test@example.com> {} +0000\ndata {}\n{msg}\n",
            i + 1,
            T + i as i64,
            T + i as i64,
            msg.len()
        );
        if i > 0 {
            stream += &format!("from :{i}\n");
        }
        stream += "\n";
    }
    t.git_with_stdin(&["fast-import", "--quiet"], stream.as_bytes());
    let mut ids: Vec<String> = t
        .git(&["rev-list", "main"])
        .lines()
        .map(String::from)
        .collect();
    ids.reverse();
    ids
}

#[test]
fn a_commit_past_the_graphs_limit_is_found_by_message_author_and_id() {
    let t = TestRepo::new();
    let old = commit_by(&t, "Zoë Quill", "zoe@quill.example", "Fix the parser", T);
    for i in 1..20 {
        commit_by(&t, "Test", "test@example.com", &format!("later {i}"), T + i);
    }
    let repo = t.repo();
    let store = graph(&repo, 10);
    assert!(store.len().truncated);
    assert_eq!(store.index_of(&old), None, "past the graph's limit");
    assert!(store.search("parser").is_empty(), "not in the loaded rows");

    for text in ["parser", "zoë q", "QUILL.EXAMPLE", &old[..7], &old[..40]] {
        let page = search(&repo, text);
        assert_eq!(page.matches.len(), 1, "{text}");
        let hit = &page.matches[0];
        assert_eq!(hit.oid, old, "{text}");
        assert_eq!(hit.summary, "Fix the parser");
        assert_eq!(hit.author, "Zoë Quill");
        assert_eq!(hit.time, T);
        assert_eq!(hit.position, 19, "the oldest of 20");
        assert!(!page.more);
    }
    assert_eq!(search(&repo, &old[..10].to_uppercase()).matches.len(), 1);
}

#[test]
fn the_text_is_taken_literally_and_case_is_ignored() {
    let t = TestRepo::new();
    t.commit_at("fix a.*[b", T);
    t.commit_at("fix aXXb", T + 1);
    t.commit_at("--all the things", T + 2);
    t.commit_at("Grüße aus Zürich", T + 3);
    t.commit_at("HELLO world", T + 4);
    t.commit_at("line one\n\nsecond paragraph holds the word", T + 5);
    let repo = t.repo();
    assert_eq!(summaries(&search(&repo, ".*[")), ["fix a.*[b"]);
    assert_eq!(summaries(&search(&repo, "a.*[b")), ["fix a.*[b"]);
    assert!(search(&repo, "a.*b").matches.is_empty(), "no pattern");
    assert_eq!(summaries(&search(&repo, "--all")), ["--all the things"]);
    assert_eq!(summaries(&search(&repo, "-")), ["--all the things"]);
    assert_eq!(summaries(&search(&repo, "grÜße AUS")), ["Grüße aus Zürich"]);
    assert_eq!(summaries(&search(&repo, "hello")), ["HELLO world"]);
    assert_eq!(summaries(&search(&repo, "Hello World")), ["HELLO world"]);
    assert_eq!(
        summaries(&search(&repo, "THE WORD")),
        ["line one"],
        "the whole message, the summary shown"
    );
    assert!(
        search(&repo, "").matches.is_empty(),
        "an empty text finds nothing"
    );
    assert!(search(&repo, "no such text").matches.is_empty());
}

#[test]
fn a_text_holding_nul_or_too_long_is_refused() {
    let t = TestRepo::new();
    t.commit_at("a", T);
    let repo = t.repo();
    let cancel = CancelToken::new();
    for text in ["a\0b".to_string(), "x".repeat(1025)] {
        let query = HistoryQuery {
            text: &text,
            scope: GraphScope::All,
            email: None,
        };
        let e = search_history(&repo, query, 0, HISTORY_PAGE, &cancel).unwrap_err();
        assert_eq!(e.kind, ErrorKind::SearchTextRefused, "{}", e.message);
        if text.len() > 3 {
            assert_eq!(
                e.message, "Search all history takes at most 1,024 bytes of text.",
                "a plain sentence naming the limit"
            );
        }
    }
    let long = "x".repeat(1024);
    assert!(
        search(&repo, &long).matches.is_empty(),
        "1,024 bytes are taken"
    );
}

#[test]
fn the_scope_decides_which_commits_are_searched() {
    let t = TestRepo::new();
    commit_by(&t, "Ada", "ada@example.com", "needle base", T);
    t.git(&["checkout", "-q", "-b", "side"]);
    commit_by(&t, "Ada", "ada@example.com", "needle on side only", T + 1);
    t.git(&["checkout", "-q", "main"]);
    commit_by(&t, "Bob", "bob@example.com", "needle by bob", T + 2);
    let repo = t.repo();
    let all = search_in(&repo, "needle", GraphScope::All, None, 0);
    assert_eq!(
        summaries(&all),
        ["needle by bob", "needle on side only", "needle base"]
    );
    let current = search_in(&repo, "needle", GraphScope::CurrentBranch, None, 0);
    assert_eq!(summaries(&current), ["needle by bob", "needle base"]);
    let mine = search_in(
        &repo,
        "needle",
        GraphScope::Mine,
        Some(" ADA@example.com "),
        0,
    );
    assert_eq!(summaries(&mine), ["needle on side only", "needle base"]);
    let nobody = search_in(&repo, "needle", GraphScope::Mine, None, 0);
    assert!(
        nobody.matches.is_empty(),
        "Mine with no e-mail finds nothing"
    );
}

#[test]
fn matches_come_500_at_a_time_and_the_next_page_continues_after_the_last() {
    let t = TestRepo::new();
    let ids = many(&t, 1_100, "match");
    let repo = t.repo();
    let first = search(&repo, "match");
    assert_eq!(first.matches.len(), 500);
    assert!(first.more);
    let second = search_in(&repo, "match", GraphScope::All, None, 500);
    assert_eq!(second.matches.len(), 500);
    assert!(second.more);
    let third = search_in(&repo, "match", GraphScope::All, None, 1_000);
    assert_eq!(third.matches.len(), 100);
    assert!(!third.more);
    let found: Vec<&str> = [&first, &second, &third]
        .iter()
        .flat_map(|p| p.matches.iter().map(|m| m.oid.as_str()))
        .collect();
    let newest_first: Vec<&str> = ids.iter().rev().map(String::as_str).collect();
    assert_eq!(
        found, newest_first,
        "every match once, newest first, no gap"
    );
    let positions: Vec<u32> = second.matches.iter().map(|m| m.position).collect();
    assert_eq!(positions, (500..1_000).collect::<Vec<u32>>());

    // Exactly a page: no more.
    let t = TestRepo::new();
    many(&t, 500, "match");
    let page = search(&t.repo(), "match");
    assert_eq!((page.matches.len(), page.more), (500, false));
}

#[test]
fn an_id_prefix_matches_every_commit_it_starts_and_no_other() {
    let t = TestRepo::new();
    let ids = many(&t, 1_100, "c");
    let repo = t.repo();
    let mut by_prefix: HashMap<&str, Vec<&str>> = HashMap::new();
    for id in &ids {
        by_prefix.entry(&id[..4]).or_default().push(id);
    }
    // 1,100 ids over 65,536 four-digit prefixes: some prefix is shared.
    let (prefix, shared) = by_prefix
        .iter()
        .find(|(_, ids)| ids.len() > 1)
        .expect("two ids share four digits");
    let page = search(&repo, prefix);
    let mut found: Vec<&str> = page.matches.iter().map(|m| m.oid.as_str()).collect();
    let mut expected = shared.clone();
    found.sort_unstable();
    expected.sort_unstable();
    assert_eq!(found, expected, "an ambiguous prefix finds each commit");
    let missing = (0..=0xffffu32)
        .map(|n| format!("{n:04x}"))
        .find(|p| !by_prefix.contains_key(p.as_str()) && !p.chars().all(|c| c.is_ascii_digit()))
        .expect("an unused prefix");
    assert!(search(&repo, &missing).matches.is_empty(), "{missing}");
    assert!(
        search(&repo, &"f".repeat(64)).matches.is_empty(),
        "64 digits"
    );
    assert!(
        search(&repo, &"0".repeat(65)).matches.is_empty(),
        "65: text only"
    );
    // Three digits with a letter no message (`c <n>`) holds: text only, never an id.
    let three = ids
        .iter()
        .map(|id| &id[..3])
        .find(|p| p.chars().any(|c| ('a'..='f').contains(&c) && c != 'c'))
        .expect("an id with such digits");
    assert!(
        search(&repo, three).matches.is_empty(),
        "3 digits: text only"
    );
}

#[test]
fn a_cancelled_search_ends_as_cancelled() {
    let t = TestRepo::new();
    many(&t, 50, "c");
    let repo = t.repo();
    let cancel = CancelToken::new();
    cancel.cancel();
    let query = HistoryQuery {
        text: "c",
        scope: GraphScope::All,
        email: None,
    };
    let e = search_history(&repo, query, 0, HISTORY_PAGE, &cancel).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Cancelled);

    // Cancelled while it walks, from another thread: it stops at the next commit.
    let t = TestRepo::new();
    many(&t, 20_000, "c");
    let repo = t.repo();
    let cancel = CancelToken::new();
    let stop = cancel.clone();
    let walker = std::thread::spawn(move || {
        let query = HistoryQuery {
            text: "no such text",
            scope: GraphScope::All,
            email: None,
        };
        search_history(&repo, query, 0, HISTORY_PAGE, &stop)
    });
    stop_soon(&cancel);
    let outcome = walker.join().unwrap();
    // A fast machine may finish 20,000 commits before the cancel: then nothing was found.
    match outcome {
        Err(e) => assert_eq!(e.kind, ErrorKind::Cancelled),
        Ok(page) => assert!(page.matches.is_empty()),
    }
}

/// Cancels `cancel` a moment from now.
fn stop_soon(cancel: &CancelToken) {
    std::thread::sleep(Duration::from_millis(2));
    cancel.cancel();
}

#[test]
fn a_commits_position_is_the_limit_a_graph_needs_to_load_it() {
    let t = TestRepo::new();
    let ids = many(&t, 30, "c");
    t.git(&["checkout", "-q", "-b", "side", &ids[10]]);
    let side = t.commit_at("side", T + 15);
    t.git(&["checkout", "-q", "main"]);
    let repo = t.repo();
    let cancel = CancelToken::new();
    for target in [&ids[5], &side, &ids[29]] {
        let HistoryPosition::At(position) =
            history_position(&repo, GraphScope::All, target, 100_000, &cancel).unwrap()
        else {
            panic!("taken");
        };
        assert!(
            graph(&repo, position + 1).index_of(target).is_some(),
            "{position}"
        );
        if position > 0 {
            assert!(
                graph(&repo, position).index_of(target).is_none(),
                "{position}"
            );
        }
        let hit = search(&repo, &target[..12]);
        assert_eq!(hit.matches[0].position, position);
    }
    assert_eq!(
        history_position(&repo, GraphScope::All, &ids[0], 10, &cancel).unwrap(),
        HistoryPosition::PastMax,
        "not among the first 10"
    );
    assert_eq!(
        history_position(&repo, GraphScope::CurrentBranch, &side, 100_000, &cancel).unwrap(),
        HistoryPosition::NotInHistory,
        "not in the current branch"
    );
    // Its branch deleted: no longer in the history at all.
    t.git(&["branch", "-D", "side"]);
    assert_eq!(
        history_position(&t.repo(), GraphScope::All, &side, 100_000, &cancel).unwrap(),
        HistoryPosition::NotInHistory
    );
    let given = format!("{}\n\u{202e}", &ids[0][..10]);
    let e = history_position(&repo, GraphScope::All, &given, 10, &cancel).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Internal, "a full id only");
    assert!(
        !e.message.contains(&ids[0][..10]),
        "the text given is not echoed: {}",
        e.message
    );
}

#[test]
fn a_commit_past_a_missing_parent_cannot_be_placed() {
    let t = TestRepo::new();
    let ids: Vec<String> = (0..10)
        .map(|i| t.commit_at(&format!("c{i}"), T + i))
        .collect();
    // A loose object removed: the history breaks between c6 and c4, as the graph's walk does.
    let object = t
        .path()
        .join(".git/objects")
        .join(&ids[5][..2])
        .join(&ids[5][2..]);
    std::fs::remove_file(object).expect("remove a commit's object");
    let repo = t.repo();
    let cancel = CancelToken::new();
    assert_eq!(
        history_position(&repo, GraphScope::All, &ids[7], 100_000, &cancel).unwrap(),
        HistoryPosition::At(2),
        "before the break"
    );
    let e = history_position(&repo, GraphScope::All, &ids[3], 100_000, &cancel).unwrap_err();
    assert_eq!(e.kind, ErrorKind::Io, "{}", e.message);
    assert!(
        e.message.contains(&ids[5]),
        "names the missing commit: {}",
        e.message
    );
    // The search finds what can be read: past the missing commit nothing is reached.
    assert_eq!(summaries(&search(&repo, "c")), ["c9", "c8", "c7", "c6"]);
}
