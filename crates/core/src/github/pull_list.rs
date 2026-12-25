//! The open pull requests of a repository on GitHub, with their review and check state,
//! the merge methods the repository allows and the repository it was forked from: one
//! GraphQL request.
//!
//! The query is a constant; the owner and repository travel only as GraphQL variables in
//! the JSON body, and come only from a remote's address through the existing check. The
//! request goes to `endpoints.api` + `/graphql`, never a host from an answer, and its
//! answer is read up to [`MAX_PAGE_BODY`]. A GraphQL failure is a `200` answer with an
//! `errors` list: a failure here.
//!
//! What GitHub answers is untrusted. Of each pull request only these are kept: its number
//! (1 to 999,999,999), its title (trimmed, cut to [`MAX_TITLE_CHARS`] characters, control
//! and direction characters kept for the interface to mark), its author's login
//! ([`is_login`]), its draft flag, its head and base branch names ([`is_branch_name`];
//! the base only when the caller lists it), whether its head is in another repository,
//! its head commit id (40 or 64 lower-case hex digits), and its review decision and check
//! rollup as known values. An entry with any of these of another shape is left out whole.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::http::{Endpoints, Method};
use super::pulls::{GithubRepo, PullProblem, failure, number, refusal};
use super::repos::MAX_PAGE_BODY;
use super::{Secret, is_login, is_repo_name};
use crate::is_branch_name;
use crate::write::remote_ops::is_object_id;

/// The most characters of a title kept, after trimming.
pub const MAX_TITLE_CHARS: usize = 256;

/// The one query the list is read with. Values reach it only as variables.
pub const LIST_QUERY: &str = "query($owner: String!, $name: String!) {
  repository(owner: $owner, name: $name) {
    mergeCommitAllowed squashMergeAllowed rebaseMergeAllowed
    isFork
    parent { name owner { login } defaultBranchRef { name } }
    pullRequests(first: 100, states: OPEN, orderBy: {field: CREATED_AT, direction: DESC}) {
      pageInfo { hasNextPage }
      nodes {
        number title isDraft
        author { login }
        headRefName headRefOid
        isCrossRepository
        baseRefName
        reviewDecision
        commits(last: 1) { nodes { commit { statusCheckRollup { state } } } }
      }
    }
  }
}";

/// How a pull request stands, as its line's mark shows it.
#[derive(Serialize, specta::Type, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PullState {
    /// Checks passed (or there are none) and approved, or no review asked.
    Ready,
    /// Checks running, a review pending, or anything not known.
    Waiting,
    /// A check failed, or changes were requested.
    Blocked,
}

/// Why a pull request is blocked; when both hold, the checks.
#[derive(Serialize, specta::Type, Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockedBy {
    /// A check failed (the rollup is a failure or an error): `Checks have failed`.
    Checks,
    /// Changes were requested: `Changes were requested`.
    Review,
}

/// A way to merge a pull request on GitHub.
#[derive(Serialize, Deserialize, specta::Type, Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeMethod {
    /// `Create a merge commit`.
    Merge,
    /// `Squash and merge`.
    Squash,
    /// `Rebase and merge`.
    Rebase,
}

impl MergeMethod {
    /// The value GitHub's merge request takes.
    pub fn api_name(self) -> &'static str {
        match self {
            MergeMethod::Merge => "merge",
            MergeMethod::Squash => "squash",
            MergeMethod::Rebase => "rebase",
        }
    }
}

/// One open pull request, as kept.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct PullItem {
    /// The pull request's number, 1 to 999,999,999. The interface sends it back to open
    /// the page, and the core builds that page's address (`pulls::page_address`).
    pub number: u32,
    /// Trimmed, at most [`MAX_TITLE_CHARS`] characters; may hold control and direction
    /// characters, which the interface marks. Never logged.
    pub title: String,
    /// The author's login; `None` when GitHub names none (a deleted account).
    pub author: Option<String>,
    /// Whether GitHub marks it a draft; anything but `true` reads as not one.
    pub draft: bool,
    /// How it stands, from its review decision and its checks.
    pub state: PullState,
    /// Why it is blocked; `None` whenever `state` is not [`PullState::Blocked`].
    pub blocked_by: Option<BlockedBy>,
    /// The head branch's name, in the repository the head is in.
    pub head: String,
    /// The head is in another repository (a fork).
    pub head_in_fork: bool,
    /// The head commit's id: 40 or 64 lower-case hex digits.
    pub head_oid: String,
    /// The base branch, only when it is byte for byte one of the remote's branches the
    /// caller lists.
    pub base: Option<String>,
}

/// The repository a fork was made from.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct PullParent {
    /// The parent's owner, accepted by `is_login`.
    pub owner: String,
    /// The parent's name, accepted by `is_repo_name`.
    pub name: String,
    /// Its default branch, when its name has a branch name's shape.
    pub base: Option<String>,
}

/// What one list request kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PullAnswer {
    /// Newest first, as the query asked.
    pub items: Vec<PullItem>,
    /// GitHub says there are more than these.
    pub more: bool,
    /// The methods the repository allows, in this order: merge, squash, rebase.
    pub methods: Vec<MergeMethod>,
    /// The repository this one was forked from, when GitHub says it is a fork and the
    /// parent's names have their shapes.
    pub parent: Option<PullParent>,
}

/// The first 100 open pull requests of `repo`, newest first, with what else the query
/// asks. `listed` says whether a base branch name is one of the remote's branches.
pub fn read(
    e: &Endpoints,
    t: &Secret,
    repo: &GithubRepo,
    listed: &dyn Fn(&str) -> bool,
) -> Result<PullAnswer, PullProblem> {
    let body = json!({
        "query": LIST_QUERY,
        "variables": { "owner": repo.owner, "name": repo.name },
    });
    let url = format!("{}/graphql", e.api);
    let answer = e
        .send_json(Method::Post, &url, t, &body, MAX_PAGE_BODY)
        .map_err(failure)?;
    if answer.status != 200 {
        return Err(refusal(&answer));
    }
    let body = answer.body.as_deref().map_err(|f| failure(*f))?;
    let value: Value = serde_json::from_slice(body).map_err(|_| PullProblem::Unreachable)?;
    if let Some(errors) = value.get("errors") {
        return Err(graphql_refusal(errors));
    }
    let repository = value
        .get("data")
        .filter(|d| d.is_object())
        .ok_or(PullProblem::Unreachable)?
        .get("repository")
        .filter(|r| !r.is_null())
        // GitHub answers `null` for a repository it does not show this account.
        .ok_or(PullProblem::NotAllowed)?;
    let pulls = repository
        .get("pullRequests")
        .ok_or(PullProblem::Unreachable)?;
    let nodes = pulls
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or(PullProblem::Unreachable)?;
    let mut items: Vec<PullItem> = Vec::new();
    for node in nodes {
        if let Some(item) = item(node, listed)
            && !items.iter().any(|i| i.number == item.number)
        {
            items.push(item);
        }
    }
    let more = pulls
        .get("pageInfo")
        .and_then(|p| p.get("hasNextPage"))
        .and_then(Value::as_bool)
        == Some(true);
    // A method is allowed unless GitHub says it is not: absent, all three.
    let allowed = |key: &str| repository.get(key).and_then(Value::as_bool) != Some(false);
    let methods = [
        ("mergeCommitAllowed", MergeMethod::Merge),
        ("squashMergeAllowed", MergeMethod::Squash),
        ("rebaseMergeAllowed", MergeMethod::Rebase),
    ]
    .into_iter()
    .filter(|(key, _)| allowed(key))
    .map(|(_, method)| method)
    .collect();
    Ok(PullAnswer {
        items,
        more,
        methods,
        parent: parent(repository),
    })
}

/// The entries of `items` whose author is `login` (letter case ignored); none without a
/// login.
pub fn mine(items: &[PullItem], login: Option<&str>) -> Vec<PullItem> {
    let Some(login) = login else {
        return Vec::new();
    };
    items
        .iter()
        .filter(|i| {
            i.author
                .as_deref()
                .is_some_and(|a| a.eq_ignore_ascii_case(login))
        })
        .cloned()
        .collect()
}

/// Which failure an `errors` list is, by its entries' types only; never their text.
fn graphql_refusal(errors: &Value) -> PullProblem {
    let types: Vec<&str> = errors
        .as_array()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(|e| e.get("type").and_then(Value::as_str))
        .collect();
    if types.contains(&"RATE_LIMITED") {
        PullProblem::RateLimited
    } else if types
        .iter()
        .any(|t| matches!(*t, "FORBIDDEN" | "NOT_FOUND" | "INSUFFICIENT_SCOPES"))
    {
        PullProblem::NotAllowed
    } else {
        PullProblem::Unreachable
    }
}

/// One node as kept; `None` when a value it must have has another shape.
fn item(node: &Value, listed: &dyn Fn(&str) -> bool) -> Option<PullItem> {
    let number = number(node.get("number"))?;
    let title = node.get("title")?.as_str()?;
    let author = match node.get("author") {
        None | Some(Value::Null) => None,
        Some(author) => Some(author.get("login")?.as_str().filter(|l| is_login(l))?),
    };
    let branch = |key: &str| node.get(key)?.as_str().filter(|n| is_branch_name(n));
    let head = branch("headRefName")?;
    let base = branch("baseRefName")?;
    let head_oid = node
        .get("headRefOid")?
        .as_str()
        .filter(|o| is_object_id(o))?;
    let head_in_fork = node.get("isCrossRepository")?.as_bool()?;
    let (state, blocked_by) = state(node.get("reviewDecision"), rollup(node));
    Some(PullItem {
        number,
        title: title.trim().chars().take(MAX_TITLE_CHARS).collect(),
        author: author.map(str::to_string),
        draft: node.get("isDraft").and_then(Value::as_bool) == Some(true),
        state,
        blocked_by,
        head: head.to_string(),
        head_in_fork,
        head_oid: head_oid.to_string(),
        base: listed(base).then(|| base.to_string()),
    })
}

/// What the checks of the head commit say: `Some(None)` when there are none (the rollup
/// is `null`), `None` when the answer does not have the shape asked for.
fn rollup(node: &Value) -> Option<Option<&Value>> {
    let last = node.get("commits")?.get("nodes")?.as_array()?.last()?;
    match last.get("commit")?.get("statusCheckRollup")? {
        Value::Null => Some(None),
        rollup => Some(Some(rollup.get("state")?)),
    }
}

/// The state from the review decision and the checks' rollup state, and why when blocked.
fn state(review: Option<&Value>, checks: Option<Option<&Value>>) -> (PullState, Option<BlockedBy>) {
    /// What the checks say, reduced to the three the state needs.
    #[derive(PartialEq)]
    enum Checks {
        /// The rollup is `SUCCESS`, or there are no checks.
        Passed,
        /// The rollup is `FAILURE` or `ERROR`.
        Failed,
        /// Any other rollup, or an answer without the shape asked for.
        Running,
    }
    /// What the review decision says.
    #[derive(PartialEq)]
    enum Review {
        /// No decision (`null` or absent): no review was asked for.
        NoneAsked,
        /// `APPROVED`.
        Approved,
        /// `CHANGES_REQUESTED`.
        ChangesRequested,
        /// Any other value, `REVIEW_REQUIRED` among them.
        Pending,
    }
    let checks = match checks {
        Some(None) => Checks::Passed,
        Some(Some(state)) => match state.as_str() {
            Some("SUCCESS") => Checks::Passed,
            Some("FAILURE" | "ERROR") => Checks::Failed,
            _ => Checks::Running,
        },
        None => Checks::Running,
    };
    let review = match review {
        None | Some(Value::Null) => Review::NoneAsked,
        Some(value) => match value.as_str() {
            Some("APPROVED") => Review::Approved,
            Some("CHANGES_REQUESTED") => Review::ChangesRequested,
            _ => Review::Pending,
        },
    };
    if checks == Checks::Failed {
        (PullState::Blocked, Some(BlockedBy::Checks))
    } else if review == Review::ChangesRequested {
        (PullState::Blocked, Some(BlockedBy::Review))
    } else if checks == Checks::Passed && matches!(review, Review::Approved | Review::NoneAsked) {
        (PullState::Ready, None)
    } else {
        (PullState::Waiting, None)
    }
}

/// The repository a fork was made from, when the answer says it is a fork and the
/// parent's owner and name have their shapes.
fn parent(repository: &Value) -> Option<PullParent> {
    if repository.get("isFork").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let parent = repository.get("parent")?;
    let owner = parent
        .get("owner")?
        .get("login")?
        .as_str()
        .filter(|l| is_login(l))?;
    let name = parent.get("name")?.as_str().filter(|n| is_repo_name(n))?;
    let base = parent
        .get("defaultBranchRef")
        .and_then(|b| b.get("name"))
        .and_then(Value::as_str)
        .filter(|n| is_branch_name(n))
        .map(str::to_string);
    Some(PullParent {
        owner: owner.to_string(),
        name: name.to_string(),
        base,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::test_server::{Reply, TestServer, closed_base};

    const TOKEN: &str = "gho_KNOWNtokenFORtests0123456789abcdef";
    const OID: &str = "0123456789abcdef0123456789abcdef01234567";

    fn token() -> Secret {
        Secret::new(TOKEN.into())
    }

    fn repo() -> GithubRepo {
        GithubRepo {
            owner: "o".into(),
            name: "r".into(),
        }
    }

    /// One pull request node as GitHub answers it.
    fn node(number: u32, review: Value, rollup: Value) -> Value {
        json!({
            "number": number,
            "title": format!("Title {number}"),
            "isDraft": false,
            "author": { "login": "dino" },
            "headRefName": format!("feature/{number}"),
            "headRefOid": OID,
            "isCrossRepository": false,
            "baseRefName": "main",
            "reviewDecision": review,
            "commits": { "nodes": [ { "commit": { "statusCheckRollup": rollup } } ] },
        })
    }

    fn ok_node(number: u32) -> Value {
        node(number, Value::Null, Value::Null)
    }

    /// An answer holding `nodes`, with `more` and the repository's other fields.
    fn answer(nodes: Vec<Value>, more: bool, repository: Value) -> Reply {
        let mut repository = repository;
        repository["pullRequests"] = json!({
            "pageInfo": { "hasNextPage": more },
            "nodes": nodes,
        });
        Reply::json(
            200,
            &json!({ "data": { "repository": repository } }).to_string(),
        )
    }

    fn plain(nodes: Vec<Value>) -> Reply {
        answer(
            nodes,
            false,
            json!({
                "mergeCommitAllowed": true, "squashMergeAllowed": true, "rebaseMergeAllowed": true,
                "isFork": false, "parent": null,
            }),
        )
    }

    fn read_with(reply: Reply) -> (Result<PullAnswer, PullProblem>, TestServer) {
        let server = TestServer::start(vec![reply]);
        let got = read(&Endpoints::local(&server.base), &token(), &repo(), &|b| {
            b == "main"
        });
        (got, server)
    }

    #[test]
    fn the_request_is_one_post_to_graphql_with_the_query_and_the_two_variables() {
        let (got, server) = read_with(plain(vec![ok_node(1)]));
        assert_eq!(got.unwrap().items.len(), 1);
        let seen = server.seen();
        assert_eq!(seen.len(), 1);
        assert_eq!(
            (seen[0].method.as_str(), seen[0].path.as_str()),
            ("POST", "/graphql")
        );
        assert_eq!(
            seen[0].header("authorization"),
            Some(format!("Bearer {TOKEN}").as_str())
        );
        let body: Value = serde_json::from_str(&seen[0].body).unwrap();
        assert_eq!(
            body,
            json!({ "query": LIST_QUERY, "variables": { "owner": "o", "name": "r" } })
        );
        // The query asks newest first, open only, the first 100.
        assert!(LIST_QUERY.contains(
            "pullRequests(first: 100, states: OPEN, orderBy: {field: CREATED_AT, direction: DESC})"
        ));
        assert!(!seen[0].body.contains(TOKEN));
    }

    #[test]
    fn each_state_is_read_from_the_review_and_the_checks() {
        let cases = [
            (Value::Null, Value::Null, PullState::Ready),
            (
                json!("APPROVED"),
                json!({ "state": "SUCCESS" }),
                PullState::Ready,
            ),
            (Value::Null, json!({ "state": "SUCCESS" }), PullState::Ready),
            (json!("APPROVED"), Value::Null, PullState::Ready),
            (json!("REVIEW_REQUIRED"), Value::Null, PullState::Waiting),
            (
                json!("APPROVED"),
                json!({ "state": "PENDING" }),
                PullState::Waiting,
            ),
            (
                json!("APPROVED"),
                json!({ "state": "EXPECTED" }),
                PullState::Waiting,
            ),
            (
                json!("APPROVED"),
                json!({ "state": "FAILURE" }),
                PullState::Blocked,
            ),
            (
                json!("APPROVED"),
                json!({ "state": "ERROR" }),
                PullState::Blocked,
            ),
            (
                json!("CHANGES_REQUESTED"),
                json!({ "state": "SUCCESS" }),
                PullState::Blocked,
            ),
            (
                json!("CHANGES_REQUESTED"),
                json!({ "state": "PENDING" }),
                PullState::Blocked,
            ),
            (
                json!("REVIEW_REQUIRED"),
                json!({ "state": "FAILURE" }),
                PullState::Blocked,
            ),
            // Values not known count as waiting.
            (json!("SOMETHING_NEW"), Value::Null, PullState::Waiting),
            (json!(7), Value::Null, PullState::Waiting),
            (
                Value::Null,
                json!({ "state": "NEW_STATE" }),
                PullState::Waiting,
            ),
            (Value::Null, json!({ "state": 3 }), PullState::Waiting),
            (Value::Null, json!("SUCCESS"), PullState::Waiting),
        ];
        for (review, rollup, expected) in cases {
            let (got, _) = read_with(plain(vec![node(5, review.clone(), rollup.clone())]));
            assert_eq!(got.unwrap().items[0].state, expected, "{review} {rollup}");
        }
        // No commits node at all: not known.
        let mut odd = ok_node(5);
        odd["commits"] = json!({ "nodes": [] });
        let (got, _) = read_with(plain(vec![odd]));
        assert_eq!(got.unwrap().items[0].state, PullState::Waiting);
    }

    #[test]
    fn a_blocked_state_says_why_and_no_other_state_does() {
        use BlockedBy::{Checks, Review};
        let failed = json!({ "state": "FAILURE" });
        let error = json!({ "state": "ERROR" });
        let cases = [
            (json!("APPROVED"), failed.clone(), Some(Checks)),
            (Value::Null, error.clone(), Some(Checks)),
            (json!("REVIEW_REQUIRED"), failed.clone(), Some(Checks)),
            (
                json!("CHANGES_REQUESTED"),
                json!({ "state": "SUCCESS" }),
                Some(Review),
            ),
            (
                json!("CHANGES_REQUESTED"),
                json!({ "state": "PENDING" }),
                Some(Review),
            ),
            (json!("CHANGES_REQUESTED"), Value::Null, Some(Review)),
            // Both hold: the checks.
            (json!("CHANGES_REQUESTED"), failed.clone(), Some(Checks)),
            (json!("CHANGES_REQUESTED"), error, Some(Checks)),
            // Not blocked: no reason.
            (Value::Null, Value::Null, None),
            (json!("APPROVED"), json!({ "state": "SUCCESS" }), None),
            (
                json!("REVIEW_REQUIRED"),
                json!({ "state": "PENDING" }),
                None,
            ),
            (
                json!("SOMETHING_NEW"),
                json!({ "state": "NEW_STATE" }),
                None,
            ),
        ];
        for (review, rollup, expected) in cases {
            let (got, _) = read_with(plain(vec![node(5, review.clone(), rollup.clone())]));
            let item = &got.unwrap().items[0];
            assert_eq!(item.blocked_by, expected, "{review} {rollup}");
            assert_eq!(
                item.state == PullState::Blocked,
                expected.is_some(),
                "{review} {rollup}"
            );
        }
    }

    #[test]
    fn an_item_keeps_only_its_listed_values() {
        let mut fork = node(12, json!("APPROVED"), Value::Null);
        fork["isDraft"] = json!(true);
        fork["isCrossRepository"] = json!(true);
        fork["baseRefName"] = json!("develop");
        fork["body"] = json!("GITHUBS_OWN_TEXT");
        fork["url"] = json!("https://evil.example/");
        let (got, _) = read_with(plain(vec![ok_node(3), fork]));
        let items = got.unwrap().items;
        assert_eq!(
            items,
            [
                PullItem {
                    number: 3,
                    title: "Title 3".into(),
                    author: Some("dino".into()),
                    draft: false,
                    state: PullState::Ready,
                    blocked_by: None,
                    head: "feature/3".into(),
                    head_in_fork: false,
                    head_oid: OID.into(),
                    base: Some("main".into()),
                },
                // A base the remote does not list is not kept; newest first as answered.
                PullItem {
                    number: 12,
                    title: "Title 12".into(),
                    author: Some("dino".into()),
                    draft: true,
                    state: PullState::Ready,
                    blocked_by: None,
                    head: "feature/12".into(),
                    head_in_fork: true,
                    head_oid: OID.into(),
                    base: None,
                },
            ]
        );
        let shown = format!("{items:?}");
        assert!(!shown.contains("GITHUBS") && !shown.contains("evil"));
    }

    #[test]
    fn a_title_is_trimmed_and_cut_with_its_marks_kept() {
        let long = "é".repeat(10_000);
        let marked = "  Fix\u{202E}txt.exe\u{7}\u{1b}[31m\nnext\u{2066}  ";
        let mut a = ok_node(1);
        a["title"] = json!(long);
        let mut b = ok_node(2);
        b["title"] = json!(marked);
        let mut c = ok_node(3);
        c["title"] = json!(format!(" {}\u{202E}", "x".repeat(300)));
        let (got, _) = read_with(plain(vec![a, b, c]));
        let items = got.unwrap().items;
        assert_eq!(items[0].title, "é".repeat(256));
        assert_eq!(
            items[1].title,
            "Fix\u{202E}txt.exe\u{7}\u{1b}[31m\nnext\u{2066}"
        );
        assert_eq!(items[2].title.chars().count(), 256);
        assert!(!items[2].title.contains('\u{202E}'));
    }

    #[test]
    fn an_entry_with_a_value_of_another_shape_is_left_out() {
        let with = |key: &str, value: Value| {
            let mut n = ok_node(9);
            n[key] = value;
            n
        };
        let without = |key: &str| {
            let mut n = ok_node(9);
            n.as_object_mut().unwrap().remove(key);
            n
        };
        let left_out = [
            with("number", json!(0)),
            with("number", json!(1_000_000_000)),
            with("number", json!("9")),
            without("number"),
            with("title", json!(5)),
            without("title"),
            with("author", json!({ "login": "bad login" })),
            with("author", json!({ "login": "-x" })),
            with("author", json!({ "login": 5 })),
            with("author", json!({})),
            with("headRefName", json!("bad..name")),
            with("headRefName", json!("-x")),
            with("headRefName", json!("a b")),
            with("headRefName", json!("HEAD")),
            with("headRefName", json!("refs/heads/x")),
            with("headRefName", json!("x.lock")),
            without("headRefName"),
            with("baseRefName", json!("bad..name")),
            with("baseRefName", json!("")),
            without("baseRefName"),
            with("headRefOid", json!("0123")),
            with("headRefOid", json!(OID.to_uppercase())),
            with("headRefOid", json!(format!("{OID}0"))),
            with("headRefOid", json!(format!("{}g", &OID[..39]))),
            without("headRefOid"),
            with("isCrossRepository", json!("yes")),
            without("isCrossRepository"),
            json!("not an object"),
        ];
        let mut nodes: Vec<Value> = left_out.to_vec();
        // Kept: no author (a deleted account), a 64-digit id, a draft missing (not one).
        let mut ghost = ok_node(1);
        ghost["author"] = Value::Null;
        let mut sha256 = ok_node(2);
        sha256["headRefOid"] = json!("a".repeat(64));
        let mut undrafted = ok_node(3);
        undrafted.as_object_mut().unwrap().remove("isDraft");
        nodes.extend([ghost, sha256, undrafted, ok_node(1)]);
        let (got, _) = read_with(plain(nodes));
        let items = got.unwrap().items;
        // A number answered twice is kept once, the first time.
        assert_eq!(
            items.iter().map(|i| i.number).collect::<Vec<_>>(),
            [1, 2, 3]
        );
        assert_eq!(items[0].author, None);
        assert_eq!(items[1].head_oid, "a".repeat(64));
        assert!(!items[2].draft);
    }

    #[test]
    fn more_is_what_github_says() {
        let hundred: Vec<Value> = (1..=100).map(ok_node).collect();
        let fields = json!({ "isFork": false });
        let (got, _) = read_with(answer(hundred.clone(), true, fields.clone()));
        let got = got.unwrap();
        assert_eq!((got.items.len(), got.more), (100, true));
        let (got, _) = read_with(answer(hundred, false, fields.clone()));
        assert!(!got.unwrap().more);
        let mut missing = answer(vec![], false, fields);
        missing.body = br#"{"data":{"repository":{"pullRequests":{"nodes":[]}}}}"#.to_vec();
        let (got, _) = read_with(missing);
        assert!(!got.unwrap().more);
    }

    #[test]
    fn allowed_methods_absent_are_all_three() {
        use MergeMethod::*;
        let methods = |fields: Value| {
            let (got, _) = read_with(answer(vec![], false, fields));
            got.unwrap().methods
        };
        assert_eq!(methods(json!({})), [Merge, Squash, Rebase]);
        assert_eq!(
            methods(
                json!({ "mergeCommitAllowed": null, "squashMergeAllowed": null, "rebaseMergeAllowed": null })
            ),
            [Merge, Squash, Rebase]
        );
        assert_eq!(
            methods(
                json!({ "mergeCommitAllowed": false, "squashMergeAllowed": true, "rebaseMergeAllowed": false })
            ),
            [Squash]
        );
        assert_eq!(
            methods(
                json!({ "mergeCommitAllowed": true, "squashMergeAllowed": false, "rebaseMergeAllowed": true })
            ),
            [Merge, Rebase]
        );
        assert_eq!(
            methods(
                json!({ "mergeCommitAllowed": false, "squashMergeAllowed": false, "rebaseMergeAllowed": false })
            ),
            []
        );
    }

    #[test]
    fn the_parent_is_kept_only_for_a_fork_and_only_when_its_names_pass() {
        let parent = |fields: Value| {
            let (got, _) = read_with(answer(vec![], false, fields));
            got.unwrap().parent
        };
        let up = json!({ "name": "app", "owner": { "login": "team" }, "defaultBranchRef": { "name": "trunk" } });
        assert_eq!(
            parent(json!({ "isFork": true, "parent": up })),
            Some(PullParent {
                owner: "team".into(),
                name: "app".into(),
                base: Some("trunk".into())
            })
        );
        assert_eq!(parent(json!({ "isFork": false, "parent": up })), None);
        assert_eq!(parent(json!({ "isFork": true, "parent": null })), None);
        let mut bad_owner = up.clone();
        bad_owner["owner"]["login"] = json!("a b");
        assert_eq!(parent(json!({ "isFork": true, "parent": bad_owner })), None);
        let mut bad_name = up.clone();
        bad_name["name"] = json!("../x");
        assert_eq!(parent(json!({ "isFork": true, "parent": bad_name })), None);
        let mut bad_base = up.clone();
        bad_base["defaultBranchRef"] = json!({ "name": "a..b" });
        assert_eq!(
            parent(json!({ "isFork": true, "parent": bad_base }))
                .unwrap()
                .base,
            None
        );
        let mut no_base = up;
        no_base["defaultBranchRef"] = Value::Null;
        assert_eq!(
            parent(json!({ "isFork": true, "parent": no_base }))
                .unwrap()
                .base,
            None
        );
    }

    #[test]
    fn an_errors_list_is_a_failure() {
        let with_errors = |errors: Value, data: Value| {
            Reply::json(200, &json!({ "data": data, "errors": errors }).to_string())
        };
        let full = json!({ "repository": { "pullRequests": { "nodes": [ok_node(1)] } } });
        for (reply, problem) in [
            (
                with_errors(
                    json!([{ "type": "FORBIDDEN", "message": "GITHUBS_OWN_TEXT" }]),
                    Value::Null,
                ),
                PullProblem::NotAllowed,
            ),
            (
                with_errors(json!([{ "type": "NOT_FOUND" }]), Value::Null),
                PullProblem::NotAllowed,
            ),
            (
                with_errors(json!([{ "type": "RATE_LIMITED" }]), Value::Null),
                PullProblem::RateLimited,
            ),
            // Even with data beside it.
            (
                with_errors(json!([{ "message": "partial" }]), full.clone()),
                PullProblem::Unreachable,
            ),
            (with_errors(json!([]), full), PullProblem::Unreachable),
            (
                Reply::json(200, r#"{"data":{"repository":null}}"#),
                PullProblem::NotAllowed,
            ),
            (
                Reply::json(200, r#"{"data":null}"#),
                PullProblem::Unreachable,
            ),
            (Reply::json(200, "not json"), PullProblem::Unreachable),
            (
                Reply::json(
                    200,
                    r#"{"data":{"repository":{"pullRequests":{"nodes":5}}}}"#,
                ),
                PullProblem::Unreachable,
            ),
            (Reply::json(401, "{}"), PullProblem::SignedOut),
            (Reply::json(403, "{}"), PullProblem::NotAllowed),
            (Reply::json(502, "{}"), PullProblem::Unreachable),
            (Reply::cut(), PullProblem::Unreachable),
            (
                Reply {
                    status: 301,
                    body: vec![],
                    headers: vec![("Location".into(), "http://127.0.0.1:1/x".into())],
                },
                PullProblem::Moved,
            ),
        ] {
            let (got, server) = read_with(reply);
            assert_eq!(got, Err(problem));
            assert_eq!(server.seen().len(), 1);
        }
        let closed = Endpoints::local(&closed_base());
        assert_eq!(
            read(&closed, &token(), &repo(), &|_| true),
            Err(PullProblem::Unreachable)
        );
    }

    #[test]
    fn an_answer_up_to_4_mib_is_read() {
        let mut nodes: Vec<Value> = (1..=100).map(ok_node).collect();
        for n in &mut nodes {
            n["title"] = json!("t".repeat(20_000));
        }
        let reply = answer(nodes, false, json!({}));
        assert!(reply.body.len() > 1024 * 1024);
        let (got, _) = read_with(reply);
        assert_eq!(got.unwrap().items.len(), 100);
    }

    #[test]
    fn mine_is_the_signed_in_logins_own() {
        let item = |number: u32, author: Option<&str>| PullItem {
            number,
            title: String::new(),
            author: author.map(str::to_string),
            draft: false,
            state: PullState::Ready,
            blocked_by: None,
            head: "h".into(),
            head_in_fork: false,
            head_oid: OID.into(),
            base: None,
        };
        let items = [
            item(1, Some("dino")),
            item(2, Some("ana")),
            item(3, Some("Dino")),
            item(4, None),
        ];
        let numbers = |kept: Vec<PullItem>| kept.iter().map(|i| i.number).collect::<Vec<_>>();
        assert_eq!(numbers(mine(&items, Some("dino"))), [1, 3]);
        assert_eq!(numbers(mine(&items, Some("nobody"))), Vec::<u32>::new());
        assert_eq!(numbers(mine(&items, None)), Vec::<u32>::new());
    }

    #[test]
    fn method_names_are_githubs() {
        assert_eq!(MergeMethod::Merge.api_name(), "merge");
        assert_eq!(MergeMethod::Squash.api_name(), "squash");
        assert_eq!(MergeMethod::Rebase.api_name(), "rebase");
    }
}
