//! Pull requests on GitHub: the open ones from a branch, creating one, setting its
//! assignees, labels and reviewers, and the two lists the dialog picks from (the people
//! who can be assigned, the repository's labels).
//!
//! Every request goes to `endpoints.api`; the owner and repository come from the active
//! remote's address, already checked, and every part of an address that comes from a name
//! is percent-encoded. The next page is asked for by its number, never by an address
//! from the answer.
//!
//! What GitHub answers is untrusted. Of it only these are kept: a pull request's number
//! (1 to 999,999,999), its `draft` flag, and its base when it is byte for byte one of the
//! branches the caller listed; a login [`is_login`] accepts; a label's name (at most 50
//! characters, none a control character or line break) and its colour (six hexadecimal
//! digits); which of a closed list of refusals an answer is. No title, body, message or
//! address is kept. A failure is a [`PullProblem`], which holds no text at all.

use std::collections::HashSet;
use std::time::SystemTime;

use serde::Serialize;
use serde_json::{Value, json};

use super::http::{Answer, Endpoints, Failure, MAX_BODY, Method};
use super::repos::{MAX_PAGE_BODY, rate_limit};
use super::web::{GithubPage, encode};
use super::{Secret, is_login};

/// The most entries kept of a list (people, labels).
pub const MOST: usize = 1000;

/// Entries asked for per page: GitHub's largest page.
pub const PER_PAGE: u32 = 100;

/// The most pages asked for of a list: [`MOST`] / [`PER_PAGE`].
const PAGES: u32 = MOST as u32 / PER_PAGE;

/// The largest number kept: nine digits.
pub(crate) const MAX_NUMBER: u64 = 999_999_999;

/// The most characters of a label's name kept.
const MAX_LABEL_CHARS: usize = 50;

/// Owner and repository on GitHub, both already checked by the address check.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct GithubRepo {
    /// The owner's login, of a login's shape; percent-encoded in every address.
    pub owner: String,
    /// The repository's name, of a repository name's shape; percent-encoded in every
    /// address.
    pub name: String,
}

/// An open pull request from the branch asked about.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct OpenPull {
    /// The pull request's number, 1 to `MAX_NUMBER`.
    pub number: u32,
    /// Whether GitHub marks it a draft; anything but `true` reads as not one.
    pub draft: bool,
    /// The branch it goes into, only when it is one of the branches the caller listed.
    pub base: Option<String>,
}

/// One of the repository's labels.
#[derive(Serialize, specta::Type, Clone, Debug, PartialEq, Eq)]
pub struct Label {
    /// The label's name, accepted by `is_label_name`; sent back to GitHub as it is.
    pub name: String,
    /// Six hexadecimal digits, as GitHub gave them.
    pub colour: Option<String>,
}

/// Why a request failed; `sentence` gives the app's sentence for each.
#[derive(Serialize, specta::Type, Clone, Copy, Debug, PartialEq, Eq)]
pub enum PullProblem {
    /// A pull request from the branch into the target is already open.
    AlreadyOpen,
    /// The branch has no commits the target lacks.
    NoCommits,
    /// The repository does not take draft pull requests.
    NoDrafts,
    /// GitHub does not know the target branch.
    UnknownBase,
    /// GitHub does not know the branch.
    UnknownHead,
    /// Any other `422`.
    Refused,
    /// `401`: the sign-in is no longer accepted.
    SignedOut,
    /// `403` or `404` without the rate limit's signs.
    NotAllowed,
    /// The rate limit.
    RateLimited,
    /// No network, a timeout, a redirect, `5xx`, an answer not as expected, anything else.
    Unreachable,
    /// A redirect (`301`, `302`, `307`, `308`): the repository was renamed or transferred.
    /// Never followed, its address never read.
    Moved,
}

/// What a create sends: the person's title and description, and the two branch names
/// the core has listed.
pub struct NewPull<'a> {
    /// The person's title, sent in the JSON body as the caller gives it.
    pub title: &'a str,
    /// The person's description, sent in the JSON body as the caller gives it; may be
    /// empty.
    pub body: &'a str,
    /// The branch the pull request comes from: its name, or `OWNER:BRANCH` for a branch in
    /// a fork.
    pub head: &'a str,
    /// The branch it goes into.
    pub base: &'a str,
    /// Whether it is made as a draft.
    pub draft: bool,
}

/// What a create sent back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Created {
    /// Created, with this number.
    Number(u32),
    /// The request went and its answer could not be read: it may have been created.
    Unreadable,
}

/// The design's sentence for `problem`, with the branch's and the target's names.
pub fn sentence(problem: PullProblem, branch: &str, target: &str) -> String {
    match problem {
        PullProblem::AlreadyOpen => {
            format!("A pull request from {branch} into {target} is already open.")
        }
        PullProblem::NoCommits => format!("{branch} has no commits that {target} lacks."),
        PullProblem::NoDrafts => {
            "This repository does not take draft pull requests. Untick Draft and try again."
                .into()
        }
        PullProblem::UnknownBase => {
            format!("{target} is not a branch on GitHub. Fetch, then choose again.")
        }
        PullProblem::UnknownHead => format!("{branch} is not on GitHub. Push it, then try again."),
        PullProblem::Refused => "GitHub refused the pull request.".into(),
        PullProblem::SignedOut => "Sign in to GitHub again.".into(),
        PullProblem::NotAllowed => "GitHub did not allow this. The repository's organization may need to approve GitPerseus, or your account may not have access.".into(),
        PullProblem::RateLimited => "GitHub's request limit is reached. Try again later.".into(),
        PullProblem::Unreachable => "Could not reach GitHub. Try again.".into(),
        PullProblem::Moved => {
            "This repository has moved on GitHub. Change the remote's address, then try again."
                .into()
        }
    }
}

/// The pull request's page on GitHub: `https://github.com/OWNER/REPO/pull/N`, built by
/// the one builder of pages ([`GithubPage`]).
pub fn page_address(repo: &GithubRepo, number: u32) -> String {
    GithubPage::Pull(repo.clone(), number).address()
}

/// The repository's pull request page on GitHub: `https://github.com/OWNER/REPO/pulls`,
/// built by the one builder of pages ([`GithubPage`]).
pub fn list_address(repo: &GithubRepo) -> String {
    GithubPage::Pulls(repo.clone()).address()
}

/// `{api}/repos/OWNER/REPO`.
pub(super) fn repo_url(e: &Endpoints, repo: &GithubRepo) -> String {
    format!(
        "{}/repos/{}/{}",
        e.api,
        encode(&repo.owner),
        encode(&repo.name)
    )
}

/// The problem a failed request is.
pub(super) fn failure(failure: Failure) -> PullProblem {
    match failure {
        Failure::Moved => PullProblem::Moved,
        _ => PullProblem::Unreachable,
    }
}

/// The problem an answer of a status other than success is, without reading its body.
pub(super) fn refusal(answer: &Answer) -> PullProblem {
    match answer.status {
        401 => PullProblem::SignedOut,
        // A 429 is the limit itself; a 403 is one only with the limit's headers.
        429 => PullProblem::RateLimited,
        403 if rate_limit(answer, SystemTime::now()).is_some() => PullProblem::RateLimited,
        403 | 404 => PullProblem::NotAllowed,
        _ => PullProblem::Unreachable,
    }
}

/// A number of the shape kept: 1 to [`MAX_NUMBER`], a JSON integer.
pub(super) fn number(value: Option<&Value>) -> Option<u32> {
    value
        .and_then(Value::as_u64)
        .filter(|n| (1..=MAX_NUMBER).contains(n))
        .and_then(|n| u32::try_from(n).ok())
}

/// The open pull requests whose head is `head` in `repo` (into `base` when one is given),
/// lowest number first: the first page of 100. GitHub's filter is not trusted: an entry is
/// kept only when its head's name is `head` byte for byte (and its base's `base`, when one
/// is given); nothing else of the head is kept. A base is kept only when `listed` says it
/// is one of the active remote's branches.
pub fn list_open(
    e: &Endpoints,
    t: &Secret,
    repo: &GithubRepo,
    head: &str,
    base: Option<&str>,
    listed: &dyn Fn(&str) -> bool,
) -> Result<Vec<OpenPull>, PullProblem> {
    list_open_from(e, t, repo, &repo.owner, head, base, listed)
}

/// [`list_open`] of a head in another repository: the branch `head` of `head_owner`'s
/// fork (a pull request from a fork into its parent, `repo`).
pub fn list_open_from(
    e: &Endpoints,
    t: &Secret,
    repo: &GithubRepo,
    head_owner: &str,
    head: &str,
    base: Option<&str>,
    listed: &dyn Fn(&str) -> bool,
) -> Result<Vec<OpenPull>, PullProblem> {
    let mut url = format!(
        "{}/pulls?state=open&head={}&per_page={PER_PAGE}",
        repo_url(e, repo),
        encode(&format!("{head_owner}:{head}"))
    );
    if let Some(base) = base {
        url.push_str(&format!("&base={}", encode(base)));
    }
    let answer = e.get_limited(&url, t, MAX_PAGE_BODY).map_err(failure)?;
    if answer.status != 200 {
        return Err(refusal(&answer));
    }
    let entries = read_array(&answer)?;
    let mut pulls: Vec<OpenPull> = entries
        .iter()
        .filter_map(|entry| {
            let name_of = |side: &str| {
                entry
                    .get(side)
                    .and_then(|b| b.get("ref"))
                    .and_then(Value::as_str)
            };
            if name_of("head") != Some(head) || base.is_some_and(|b| name_of("base") != Some(b)) {
                return None;
            }
            let number = number(entry.get("number"))?;
            let base = name_of("base")
                .filter(|name| listed(name))
                .map(str::to_string);
            Some(OpenPull {
                number,
                draft: entry.get("draft").and_then(Value::as_bool).unwrap_or(false),
                base,
            })
        })
        .collect();
    pulls.sort_by_key(|p| p.number);
    pulls.dedup_by_key(|p| p.number);
    Ok(pulls)
}

/// The answer's body as a JSON array; anything else is [`PullProblem::Unreachable`].
fn read_array(answer: &Answer) -> Result<Vec<Value>, PullProblem> {
    let body = answer.body.as_deref().map_err(|f| failure(*f))?;
    match serde_json::from_slice(body) {
        Ok(Value::Array(entries)) => Ok(entries),
        _ => Err(PullProblem::Unreachable),
    }
}

/// Creates the pull request `new` in `repo`. When the request may have gone and its
/// answer cannot be read, the pull request may exist: [`Created::Unreadable`].
pub fn create(
    e: &Endpoints,
    t: &Secret,
    repo: &GithubRepo,
    new: &NewPull<'_>,
) -> Result<Created, PullProblem> {
    let body = json!({
        "title": new.title,
        "head": new.head,
        "base": new.base,
        "body": new.body,
        "draft": new.draft,
    });
    let url = format!("{}/pulls", repo_url(e, repo));
    let answer = match e.send_json(Method::Post, &url, t, &body, MAX_PAGE_BODY) {
        Ok(answer) => answer,
        // The HTTP layer cannot tell a failure before sending from one after.
        Err(Failure::Network | Failure::Timeout | Failure::TooLarge) => {
            return Ok(Created::Unreadable);
        }
        Err(f @ (Failure::Redirect | Failure::Moved)) => return Err(failure(f)),
    };
    match answer.status {
        201 => Ok(answer
            .body
            .ok()
            .and_then(|body| serde_json::from_slice::<Value>(&body).ok())
            .and_then(|value| number(value.get("number")))
            .map_or(Created::Unreadable, Created::Number)),
        422 => Err(answer
            .body
            .ok()
            .and_then(|body| serde_json::from_slice::<Value>(&body).ok())
            .map_or(PullProblem::Refused, |value| known_refusal(&value))),
        _ => Err(refusal(&answer)),
    }
}

/// Which known refusal a `422`'s answer is, by its error entries: `base` or `head` with
/// the code `invalid`, or a message starting with one of GitHub's known words. Anything
/// else is [`PullProblem::Refused`], never a guess.
fn known_refusal(answer: &Value) -> PullProblem {
    const STARTS: [(&str, PullProblem); 3] = [
        ("A pull request already exists", PullProblem::AlreadyOpen),
        ("No commits between", PullProblem::NoCommits),
        (
            "Draft pull requests are not supported",
            PullProblem::NoDrafts,
        ),
    ];
    let entries = answer
        .get("errors")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    entries
        .iter()
        .find_map(|entry| {
            let text = |key: &str| entry.get(key).and_then(Value::as_str);
            if text("code") == Some("invalid") {
                match text("field") {
                    Some("base") => return Some(PullProblem::UnknownBase),
                    Some("head") => return Some(PullProblem::UnknownHead),
                    _ => {}
                }
            }
            let message = text("message")?;
            STARTS
                .iter()
                .find(|(start, _)| message.starts_with(start))
                .map(|(_, problem)| *problem)
        })
        .unwrap_or(PullProblem::Refused)
}

/// Sets the assignees and labels of pull request `number` (an issue to GitHub). A list
/// left empty is not sent, so nothing already there is cleared. Success is any `2xx`,
/// whatever the answer's body.
pub fn set_assignees_labels(
    e: &Endpoints,
    t: &Secret,
    repo: &GithubRepo,
    number: u32,
    assignees: &[String],
    labels: &[String],
) -> Result<(), PullProblem> {
    let mut body = serde_json::Map::new();
    if !assignees.is_empty() {
        body.insert("assignees".into(), json!(assignees));
    }
    if !labels.is_empty() {
        body.insert("labels".into(), json!(labels));
    }
    let url = format!("{}/issues/{number}", repo_url(e, repo));
    follow_up(Method::Patch, e, t, &url, &Value::Object(body))
}

/// Asks `reviewers` to review pull request `number`. Success is any `2xx`, whatever the
/// answer's body.
pub fn request_reviewers(
    e: &Endpoints,
    t: &Secret,
    repo: &GithubRepo,
    number: u32,
    reviewers: &[String],
) -> Result<(), PullProblem> {
    let url = format!("{}/pulls/{number}/requested_reviewers", repo_url(e, repo));
    follow_up(Method::Post, e, t, &url, &json!({ "reviewers": reviewers }))
}

/// A follow-up request: the status alone decides, so the answer is read with the small
/// limit, and one longer than that is still a success when its status is.
fn follow_up(
    method: Method,
    e: &Endpoints,
    t: &Secret,
    url: &str,
    body: &Value,
) -> Result<(), PullProblem> {
    let answer = e
        .send_json(method, url, t, body, MAX_BODY)
        .map_err(failure)?;
    match answer.status {
        200..=299 => Ok(()),
        422 => Err(PullProblem::Refused),
        _ => Err(refusal(&answer)),
    }
}

/// The people who can be assigned in `repo`, by login, each once (logins compared
/// ignoring case), in GitHub's order; `true` when there are more than [`MOST`].
pub fn assignable(
    e: &Endpoints,
    t: &Secret,
    repo: &GithubRepo,
) -> Result<(Vec<String>, bool), PullProblem> {
    let mut seen = HashSet::new();
    read_list(e, t, &format!("{}/assignees", repo_url(e, repo)), |entry| {
        let login = entry.get("login").and_then(Value::as_str)?;
        (is_login(login) && seen.insert(login.to_ascii_lowercase())).then(|| login.to_string())
    })
}

/// The labels of `repo`, each once (names compared exactly), in GitHub's order; `true`
/// when there are more than [`MOST`].
pub fn labels(
    e: &Endpoints,
    t: &Secret,
    repo: &GithubRepo,
) -> Result<(Vec<Label>, bool), PullProblem> {
    let mut seen = HashSet::new();
    read_list(e, t, &format!("{}/labels", repo_url(e, repo)), |entry| {
        let name = entry.get("name").and_then(Value::as_str)?;
        if !is_label_name(name) || !seen.insert(name.to_string()) {
            return None;
        }
        let colour = entry
            .get("color")
            .and_then(Value::as_str)
            .filter(|c| c.len() == 6 && c.bytes().all(|b| b.is_ascii_hexdigit()))
            .map(str::to_string);
        Some(Label {
            name: name.to_string(),
            colour,
        })
    })
}

/// Whether `name` is a label name GitPerseus keeps and sends: 1 to 50 characters, none a
/// control character, a line or paragraph separator, or a bidirectional override or
/// isolate (which could make the name read as another). Other format characters stay:
/// emoji sequences join with U+200D.
pub fn is_label_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().count() <= MAX_LABEL_CHARS
        && !name.chars().any(is_refused_in_label)
}

/// A control character, a line or paragraph separator, or a bidirectional override or
/// isolate (U+202A to U+202E, U+2066 to U+2069).
fn is_refused_in_label(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{2028}' | '\u{2029}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
        )
}

/// Pages 1 to [`PAGES`] of the list at `url`, each entry made by `keep` (or dropped),
/// until a page is not full or GitHub says it is the last. At most [`MOST`] kept; the
/// flag says whether there were more.
fn read_list<T>(
    e: &Endpoints,
    t: &Secret,
    url: &str,
    mut keep: impl FnMut(&Value) -> Option<T>,
) -> Result<(Vec<T>, bool), PullProblem> {
    let mut kept = Vec::new();
    for page in 1..=PAGES {
        let answer = e
            .get_limited(
                &format!("{url}?per_page={PER_PAGE}&page={page}"),
                t,
                MAX_PAGE_BODY,
            )
            .map_err(failure)?;
        if answer.status != 200 {
            return Err(refusal(&answer));
        }
        let entries = read_array(&answer)?;
        kept.extend(entries.iter().filter_map(&mut keep));
        if kept.len() > MOST {
            kept.truncate(MOST);
            return Ok((kept, true));
        }
        // GitHub's `Link` header names the next page when there is one; only that fact
        // is read, never its address. Without the header, a full page may have more.
        let more = entries.len() >= PER_PAGE as usize
            && answer
                .header("link")
                .is_none_or(|link| link.contains("rel=\"next\""));
        if !more {
            return Ok((kept, false));
        }
    }
    Ok((kept, true))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::test_server::{Reply, Seen, TestServer, closed_base};
    use serde_json::json;

    const TOKEN: &str = "gho_KNOWNtokenFORtests0123456789abcdef";
    /// Text of GitHub's that must never be kept: in titles, bodies, messages, addresses.
    const GITHUBS: &str = "GITHUBS_OWN_TEXT";

    fn token() -> Secret {
        Secret::new(TOKEN.into())
    }

    fn repo() -> GithubRepo {
        GithubRepo {
            owner: "o".into(),
            name: "r".into(),
        }
    }

    fn json_reply(status: u16, value: serde_json::Value) -> Reply {
        Reply::json(status, &value.to_string())
    }

    fn with_headers(mut reply: Reply, headers: &[(&str, &str)]) -> Reply {
        for (k, v) in headers {
            reply.headers.push((k.to_string(), v.to_string()));
        }
        reply
    }

    /// One pull request as GitHub lists it, with some of the other fields it sends.
    fn pull(number: serde_json::Value, draft: bool, base: &str) -> serde_json::Value {
        json!({
            "number": number,
            "draft": draft,
            "state": "open",
            "title": format!("title {GITHUBS}"),
            "body": format!("body {GITHUBS}"),
            "html_url": format!("https://evil.example/{GITHUBS}"),
            "head": { "ref": "feature", "label": "o:feature" },
            "base": { "ref": base, "label": format!("o:{base}") },
            "user": { "login": "octocat" },
        })
    }

    fn new_pull<'a>(title: &'a str, body: &'a str) -> NewPull<'a> {
        NewPull {
            title,
            body,
            head: "feature",
            base: "main",
            draft: false,
        }
    }

    fn create_with(reply: Reply) -> (Result<Created, PullProblem>, TestServer) {
        let server = TestServer::start(vec![reply]);
        let result = create(
            &Endpoints::local(&server.base),
            &token(),
            &repo(),
            &new_pull("t", "b"),
        );
        (result, server)
    }

    /// Each of the six calls once against `reply`, its result reduced to `Ok(())` or its
    /// problem, with the debug print of the whole result and what the server saw.
    fn each_call(reply: &Reply) -> Vec<(Result<(), PullProblem>, String, Vec<Seen>)> {
        (0..6)
            .map(|call| {
                let server = TestServer::start(vec![reply.clone()]);
                let e = Endpoints::local(&server.base);
                let (t, r) = (token(), repo());
                let branches = ["main"];
                let (result, debug) = match call {
                    0 => {
                        let x = list_open(&e, &t, &r, "feature", None, &|b| branches.contains(&b));
                        (x.as_ref().map(|_| ()).map_err(|p| *p), format!("{x:?}"))
                    }
                    1 => {
                        let x = create(&e, &t, &r, &new_pull("t", "b"));
                        (x.as_ref().map(|_| ()).map_err(|p| *p), format!("{x:?}"))
                    }
                    2 => {
                        let x = set_assignees_labels(&e, &t, &r, 12, &["a".into()], &[]);
                        (x, format!("{x:?}"))
                    }
                    3 => {
                        let x = request_reviewers(&e, &t, &r, 12, &["a".into()]);
                        (x, format!("{x:?}"))
                    }
                    4 => {
                        let x = assignable(&e, &t, &r);
                        (x.as_ref().map(|_| ()).map_err(|p| *p), format!("{x:?}"))
                    }
                    _ => {
                        let x = labels(&e, &t, &r);
                        (x.as_ref().map(|_| ()).map_err(|p| *p), format!("{x:?}"))
                    }
                };
                (result, debug, server.seen())
            })
            .collect()
    }

    #[test]
    fn the_open_list_keeps_number_draft_and_a_listed_base_only() {
        let reply = json_reply(200, json!([pull(json!(12), true, "develop")]));
        let server = TestServer::start(vec![reply.clone(), reply.clone(), reply]);
        let e = Endpoints::local(&server.base);
        let listed = list_open(&e, &token(), &repo(), "feature", None, &|b| b == "develop");
        assert_eq!(
            listed,
            Ok(vec![OpenPull {
                number: 12,
                draft: true,
                base: Some("develop".into())
            }])
        );
        let unlisted = list_open(&e, &token(), &repo(), "feature", None, &|_| false);
        assert_eq!(
            unlisted,
            Ok(vec![OpenPull {
                number: 12,
                draft: true,
                base: None
            }])
        );
        let both = format!("{listed:?}{unlisted:?}");
        assert!(!both.contains(GITHUBS) && !both.contains("evil"), "{both}");
        // With a target, the base is asked for too.
        list_open(&e, &token(), &repo(), "feature", Some("develop"), &|_| {
            false
        })
        .unwrap();
        let seen = server.seen();
        assert_eq!(seen[0].method, "GET");
        assert_eq!(
            seen[0].path,
            "/repos/o/r/pulls?state=open&head=o%3Afeature&per_page=100"
        );
        assert_eq!(
            seen[2].path,
            "/repos/o/r/pulls?state=open&head=o%3Afeature&per_page=100&base=develop"
        );
        assert_eq!(
            seen[0].header("authorization"),
            Some(format!("Bearer {TOKEN}").as_str())
        );
        assert_eq!(
            seen[0].header("accept"),
            Some("application/vnd.github+json")
        );
    }

    #[test]
    fn the_open_list_keeps_only_the_head_and_the_base_asked_for() {
        let mut other_head = pull(json!(3), false, "main");
        other_head["head"] = json!({ "ref": "feature-2", "label": "o:feature-2" });
        let mut no_head = pull(json!(4), false, "main");
        no_head.as_object_mut().unwrap().remove("head");
        let mut head_of_case = pull(json!(5), false, "main");
        head_of_case["head"] = json!({ "ref": "Feature" });
        let reply = json_reply(
            200,
            json!([
                pull(json!(1), false, "main"),
                pull(json!(2), false, "develop"),
                other_head,
                no_head,
                head_of_case,
            ]),
        );
        let server = TestServer::start(vec![reply.clone(), reply]);
        let e = Endpoints::local(&server.base);
        let all = list_open(&e, &token(), &repo(), "feature", None, &|_| true).unwrap();
        assert_eq!(all.iter().map(|p| p.number).collect::<Vec<_>>(), [1, 2]);
        // With a base, an entry into another branch is dropped too.
        let into = list_open(&e, &token(), &repo(), "feature", Some("main"), &|_| true).unwrap();
        assert_eq!(into.iter().map(|p| p.number).collect::<Vec<_>>(), [1]);
    }

    #[test]
    fn a_number_of_another_shape_is_dropped() {
        let mut missing = pull(json!(1), false, "main");
        missing.as_object_mut().unwrap().remove("number");
        let reply = json_reply(
            200,
            json!([
                pull(json!(0), false, "main"),
                pull(json!(-1), false, "main"),
                pull(json!(1234567890), false, "main"),
                pull(json!("12"), false, "main"),
                pull(json!(12.5), false, "main"),
                missing,
                "not an object",
                pull(json!(999999999), false, "main"),
                pull(json!(7), false, "main"),
            ]),
        );
        let server = TestServer::start(vec![reply]);
        let listed = list_open(
            &Endpoints::local(&server.base),
            &token(),
            &repo(),
            "feature",
            None,
            &|b| b == "main",
        )
        .unwrap();
        let numbers: Vec<u32> = listed.iter().map(|p| p.number).collect();
        // Lowest first.
        assert_eq!(numbers, [7, 999_999_999]);
    }

    #[test]
    fn the_head_is_percent_encoded() {
        for (head, expected) in [
            ("feature/a#b", "head=o%3Afeature%2Fa%23b"),
            ("fix+1", "head=o%3Afix%2B1"),
            ("ünï", "head=o%3A%C3%BCn%C3%AF"),
            ("a&state=closed", "head=o%3Aa%26state%3Dclosed"),
        ] {
            let mut found = pull(json!(5), false, "release/1#x y");
            found["head"] = json!({ "ref": head });
            let reply = json_reply(200, json!([found]));
            let server = TestServer::start(vec![reply]);
            let listed = list_open(
                &Endpoints::local(&server.base),
                &token(),
                &repo(),
                head,
                Some("release/1#x y"),
                &|_| false,
            )
            .unwrap();
            // The branch's pull request is found.
            assert_eq!(listed.len(), 1);
            let path = &server.seen()[0].path;
            assert!(path.contains(&format!("&{expected}&")), "{path}");
            assert!(path.ends_with("&base=release%2F1%23x%20y"), "{path}");
        }
    }

    #[test]
    fn create_sends_the_five_fields_as_json_and_reads_the_number() {
        let (result, server) = create_with(json_reply(
            201,
            json!({ "number": 42, "title": GITHUBS, "html_url": "https://evil.example/" }),
        ));
        assert_eq!(result, Ok(Created::Number(42)));
        let server_seen = server.seen();
        let seen = &server_seen[0];
        assert_eq!(
            (seen.method.as_str(), seen.path.as_str()),
            ("POST", "/repos/o/r/pulls")
        );
        assert_eq!(seen.header("content-type"), Some("application/json"));
        assert_eq!(
            seen.header("authorization"),
            Some(format!("Bearer {TOKEN}").as_str())
        );
        let body: serde_json::Value = serde_json::from_str(&seen.body).unwrap();
        assert_eq!(
            body,
            json!({ "title": "t", "body": "b", "head": "feature", "base": "main", "draft": false })
        );

        // Text with quotes, line breaks and other characters travels as JSON, intact.
        let title = "Fix \"the\" radius\n<b>& ünï";
        let description = "line 1\r\nline 2\t\\ \u{202e}";
        let server = TestServer::start(vec![json_reply(201, json!({ "number": 1 }))]);
        let new = NewPull {
            title,
            body: description,
            head: "feature/a#b",
            base: "release/1",
            draft: true,
        };
        create(&Endpoints::local(&server.base), &token(), &repo(), &new).unwrap();
        let body: serde_json::Value = serde_json::from_str(&server.seen()[0].body).unwrap();
        assert_eq!(
            body,
            json!({ "title": title, "body": description, "head": "feature/a#b", "base": "release/1", "draft": true })
        );
        assert_eq!(server.seen()[0].path, "/repos/o/r/pulls");
    }

    #[test]
    fn a_create_whose_answer_repeats_a_65536_character_description_is_read() {
        let description = "é".repeat(65_536);
        let answer = json!({ "number": 7, "body": description, "title": "t" }).to_string();
        assert!(answer.len() > 64 * 1024);
        let server = TestServer::start(vec![Reply::json(201, &answer)]);
        let new = NewPull {
            body: &description,
            ..new_pull("t", "")
        };
        let result = create(&Endpoints::local(&server.base), &token(), &repo(), &new);
        assert_eq!(result, Ok(Created::Number(7)));
    }

    #[test]
    fn an_unreadable_answer_to_a_create_is_unreadable_not_a_failure() {
        let mut huge = json!({ "number": 5, "body": "" });
        huge["body"] = json!("x".repeat(5 * 1024 * 1024));
        for reply in [
            json_reply(201, json!({})),
            json_reply(201, json!({ "number": "5" })),
            json_reply(201, json!({ "number": 0 })),
            json_reply(201, json!([{ "number": 5 }])),
            Reply::json(201, "not json"),
            Reply::json(201, &huge.to_string()),
            Reply::cut(),
        ] {
            let (result, server) = create_with(reply);
            assert_eq!(result, Ok(Created::Unreadable));
            assert_eq!(server.seen().len(), 1);
        }
    }

    #[test]
    fn each_known_refusal_is_told_apart() {
        let refusal = |errors: serde_json::Value| {
            json_reply(
                422,
                json!({ "message": "Validation Failed", "errors": errors, "documentation_url": "https://docs.github.com/rest" }),
            )
        };
        let entry = |message: &str| json!({ "resource": "PullRequest", "code": "custom", "message": message });
        let cases = [
            (
                refusal(json!([entry(
                    "A pull request already exists for o:feature."
                )])),
                PullProblem::AlreadyOpen,
            ),
            (
                refusal(json!([entry("No commits between main and feature")])),
                PullProblem::NoCommits,
            ),
            (
                refusal(json!([entry(
                    "Draft pull requests are not supported in this repository."
                )])),
                PullProblem::NoDrafts,
            ),
            (
                refusal(json!([{ "resource": "PullRequest", "field": "base", "code": "invalid" }])),
                PullProblem::UnknownBase,
            ),
            (
                refusal(json!([{ "resource": "PullRequest", "field": "head", "code": "invalid" }])),
                PullProblem::UnknownHead,
            ),
            // A known entry after an unknown one is still found.
            (
                refusal(json!([
                    "a string",
                    entry("Something else"),
                    entry("No commits between a and b")
                ])),
                PullProblem::NoCommits,
            ),
            // Matching none: the generic row, never a guess.
            (
                refusal(json!([entry("Something else")])),
                PullProblem::Refused,
            ),
            (
                refusal(json!([entry("a pull request already exists")])),
                PullProblem::Refused,
            ),
            (
                refusal(
                    json!([{ "resource": "PullRequest", "field": "base", "code": "missing_field" }]),
                ),
                PullProblem::Refused,
            ),
            (
                refusal(
                    json!([{ "resource": "PullRequest", "field": "title", "code": "invalid" }]),
                ),
                PullProblem::Refused,
            ),
            (
                json_reply(422, json!({ "message": "A pull request already exists" })),
                PullProblem::Refused,
            ),
            (Reply::json(422, "not json"), PullProblem::Refused),
            (
                json_reply(401, json!({ "message": "Bad credentials" })),
                PullProblem::SignedOut,
            ),
            (
                with_headers(
                    json_reply(403, json!({ "message": "API rate limit exceeded" })),
                    &[("X-RateLimit-Remaining", "0"), ("X-RateLimit-Reset", "1")],
                ),
                PullProblem::RateLimited,
            ),
            (
                with_headers(json_reply(403, json!({})), &[("Retry-After", "60")]),
                PullProblem::RateLimited,
            ),
            (
                with_headers(json_reply(429, json!({})), &[("Retry-After", "60")]),
                PullProblem::RateLimited,
            ),
            (json_reply(429, json!({})), PullProblem::RateLimited),
            (
                with_headers(
                    json_reply(403, json!({ "message": "Resource not accessible" })),
                    &[("X-RateLimit-Remaining", "4999")],
                ),
                PullProblem::NotAllowed,
            ),
            (
                json_reply(404, json!({ "message": "Not Found" })),
                PullProblem::NotAllowed,
            ),
            (Reply::json(500, "oops"), PullProblem::Unreachable),
            (Reply::json(502, ""), PullProblem::Unreachable),
            (
                json_reply(200, json!({ "number": 3 })),
                PullProblem::Unreachable,
            ),
        ];
        for (reply, problem) in cases {
            let (result, _) = create_with(reply.clone());
            assert_eq!(result, Err(problem));
            // The five other calls tell the statuses apart the same way; a 422 there is a
            // refusal of its own kind.
            if reply.status == 200 {
                continue;
            }
            let expected = match (reply.status, problem) {
                (422, _) => [
                    PullProblem::Unreachable,
                    PullProblem::Refused,
                    PullProblem::Refused,
                    PullProblem::Unreachable,
                    PullProblem::Unreachable,
                ],
                _ => [problem; 5],
            };
            let others: Vec<_> = each_call(&reply)
                .into_iter()
                .enumerate()
                .filter(|(i, _)| *i != 1)
                .map(|(_, (result, _, _))| result.unwrap_err())
                .collect();
            assert_eq!(others, expected, "status {}", reply.status);
        }
        // No connection at all: nothing was created, nothing can be listed.
        let closed = Endpoints::local(&closed_base());
        assert_eq!(
            list_open(&closed, &token(), &repo(), "feature", None, &|_| true),
            Err(PullProblem::Unreachable)
        );
        assert_eq!(
            assignable(&closed, &token(), &repo()),
            Err(PullProblem::Unreachable)
        );
        assert_eq!(
            request_reviewers(&closed, &token(), &repo(), 1, &["a".into()]),
            Err(PullProblem::Unreachable)
        );
    }

    #[test]
    fn no_failure_and_no_debug_print_holds_the_token_or_githubs_text() {
        let text = format!("{GITHUBS} {TOKEN}");
        let mut big = format!("{{\"message\":\"{text}").into_bytes();
        big.extend(vec![b'a'; 5 * 1024 * 1024]);
        let replies = [
            json_reply(
                422,
                json!({ "message": text, "errors": [{ "message": text, "field": "base", "code": "invalid" }] }),
            ),
            json_reply(
                422,
                json!({ "message": text, "errors": [{ "message": text }] }),
            ),
            json_reply(401, json!({ "message": text })),
            json_reply(403, json!({ "message": text })),
            json_reply(404, json!({ "message": text })),
            json_reply(500, json!({ "message": text })),
            Reply::json(200, &format!("{{not json {text}")),
            json_reply(200, json!([pull(json!(3), true, "main")])),
            json_reply(
                200,
                json!([{ "login": "octocat", "name": text, "color": "ffffff", "description": text, "url": text }]),
            ),
            json_reply(201, json!({ "number": 3, "title": text, "body": text })),
            Reply {
                status: 422,
                body: big,
                headers: vec![],
            },
            Reply::cut(),
        ];
        let mut problems = 0;
        for reply in replies {
            for (result, debug, seen) in each_call(&reply) {
                assert!(!debug.contains(TOKEN), "{debug}");
                assert!(!debug.contains(GITHUBS), "{debug}");
                // The token travels in the header only.
                for s in seen {
                    assert!(!s.path.contains(TOKEN) && !s.body.contains(TOKEN));
                }
                // What a failure becomes for the interface: the value as it crosses, and
                // its sentence.
                if let Err(problem) = result {
                    problems += 1;
                    let crossed = serde_json::to_string(&problem).unwrap();
                    let shown = sentence(problem, "feature", "main");
                    for text in [&crossed, &shown] {
                        assert!(!text.contains(TOKEN) && !text.contains(GITHUBS), "{text}");
                    }
                }
            }
        }
        assert!(problems > 0);
    }

    #[test]
    fn a_redirect_is_not_followed_and_a_move_is_told_apart() {
        let server = TestServer::start(vec![]);
        // A moved repository (renamed or transferred) answers 301; the others are the
        // redirects GitHub's API documents. Any other 3xx is "anything else".
        for (status, problem) in [
            (301, PullProblem::Moved),
            (302, PullProblem::Moved),
            (307, PullProblem::Moved),
            (308, PullProblem::Moved),
            (300, PullProblem::Unreachable),
            (303, PullProblem::Unreachable),
        ] {
            let redirect = with_headers(
                Reply {
                    status,
                    body: Vec::new(),
                    headers: vec![],
                },
                &[("Location", &format!("{}/elsewhere", server.base))],
            );
            let results = each_call(&redirect);
            assert_eq!(results.len(), 6);
            for (result, _, seen) in results {
                assert_eq!(result, Err(problem), "{status}");
                assert_eq!(seen.len(), 1);
            }
        }
        assert!(server.seen().is_empty());
        assert_eq!(
            sentence(PullProblem::Moved, "feature", "main"),
            "This repository has moved on GitHub. Change the remote's address, then try again."
        );
    }

    #[test]
    fn follow_ups_succeed_on_status_alone() {
        let huge = Reply {
            status: 200,
            body: vec![b'x'; 5 * 1024 * 1024],
            headers: vec![],
        };
        for reply in [huge, Reply::json(201, "not json"), Reply::json(204, "")] {
            let server = TestServer::start(vec![reply.clone(), reply]);
            let e = Endpoints::local(&server.base);
            set_assignees_labels(
                &e,
                &token(),
                &repo(),
                12,
                &["octocat".into()],
                &["bug".into(), "needs review".into()],
            )
            .unwrap();
            request_reviewers(&e, &token(), &repo(), 12, &["hubot".into(), "a-b".into()]).unwrap();
            let seen = server.seen();
            assert_eq!(
                (seen[0].method.as_str(), seen[0].path.as_str()),
                ("PATCH", "/repos/o/r/issues/12")
            );
            let body: serde_json::Value = serde_json::from_str(&seen[0].body).unwrap();
            assert_eq!(
                body,
                json!({ "assignees": ["octocat"], "labels": ["bug", "needs review"] })
            );
            assert_eq!(
                (seen[1].method.as_str(), seen[1].path.as_str()),
                ("POST", "/repos/o/r/pulls/12/requested_reviewers")
            );
            let body: serde_json::Value = serde_json::from_str(&seen[1].body).unwrap();
            assert_eq!(body, json!({ "reviewers": ["hubot", "a-b"] }));
            assert_eq!(seen[1].header("content-type"), Some("application/json"));
        }
        // A list left empty is not sent: it would clear what is already there.
        let server = TestServer::start(vec![Reply::json(200, "{}"), Reply::json(200, "{}")]);
        let e = Endpoints::local(&server.base);
        set_assignees_labels(&e, &token(), &repo(), 3, &[], &["bug".into()]).unwrap();
        set_assignees_labels(&e, &token(), &repo(), 3, &["octocat".into()], &[]).unwrap();
        let seen = server.seen();
        let first: serde_json::Value = serde_json::from_str(&seen[0].body).unwrap();
        let second: serde_json::Value = serde_json::from_str(&seen[1].body).unwrap();
        assert_eq!(first, json!({ "labels": ["bug"] }));
        assert_eq!(second, json!({ "assignees": ["octocat"] }));
    }

    #[test]
    fn people_keep_logins_of_the_right_shape_once() {
        let person =
            |login: &str| json!({ "login": login, "id": 1, "html_url": "https://evil.example/" });
        let mut first = vec![
            person("octocat"),
            person("Octocat"),
            person("bad login"),
            person("-x"),
            json!({ "id": 2 }),
            json!({ "login": 5 }),
        ];
        while first.len() < 100 {
            first.push(person("a.b"));
        }
        let pages = vec![
            json_reply(200, serde_json::Value::Array(first)),
            json_reply(200, json!([person("OCTOCAT"), person("hubot")])),
        ];
        let server = TestServer::start(pages);
        let (people, capped) =
            assignable(&Endpoints::local(&server.base), &token(), &repo()).unwrap();
        assert_eq!(people, ["octocat", "hubot"]);
        assert!(!capped);
        let paths: Vec<String> = server.seen().into_iter().map(|s| s.path).collect();
        assert_eq!(
            paths,
            [
                "/repos/o/r/assignees?per_page=100&page=1",
                "/repos/o/r/assignees?per_page=100&page=2"
            ]
        );
    }

    #[test]
    fn labels_keep_name_and_six_hex_digits() {
        let label = |name: serde_json::Value, color: &str| json!({ "id": 1, "name": name, "color": color, "description": GITHUBS, "url": "https://evil.example/" });
        let fifty = "é".repeat(50);
        let reply = json_reply(
            200,
            json!([
                label(json!("a\nb"), "ffffff"),
                label(json!("a\u{2028}b"), "ffffff"),
                label(json!("a\u{1b}[31m"), "ffffff"),
                label(json!("x".repeat(51)), "ffffff"),
                label(json!(""), "ffffff"),
                label(json!(5), "ffffff"),
                label(json!(fifty), "0e8A16"),
                label(json!("odd colour"), "zzzzzz"),
                label(json!("short colour"), "fff"),
                label(json!("BUG"), "d73a4a"),
                label(json!("bug"), "D73A4A"),
                label(json!("BUG"), "000000"),
                json!({ "name": "no colour" }),
                label(json!("txt.exe\u{202E}fdp"), "ffffff"),
                label(json!("a\u{202A}b"), "ffffff"),
                label(json!("\u{2066}isolated\u{2069}"), "ffffff"),
                label(json!("a\u{2068}b"), "ffffff"),
                label(json!("dev \u{1F469}\u{200D}\u{1F4BB}"), "ffffff"),
            ]),
        );
        let server = TestServer::start(vec![reply]);
        let (kept, capped) = labels(&Endpoints::local(&server.base), &token(), &repo()).unwrap();
        assert!(!capped);
        let colour = |c: &str| Some(c.to_string());
        assert_eq!(
            kept,
            [
                Label {
                    name: fifty.clone(),
                    colour: colour("0e8A16")
                },
                Label {
                    name: "odd colour".into(),
                    colour: None
                },
                Label {
                    name: "short colour".into(),
                    colour: None
                },
                Label {
                    name: "BUG".into(),
                    colour: colour("d73a4a")
                },
                Label {
                    name: "bug".into(),
                    colour: colour("D73A4A")
                },
                Label {
                    name: "no colour".into(),
                    colour: None
                },
                // An emoji sequence's joiner is a format character that stays.
                Label {
                    name: "dev \u{1F469}\u{200D}\u{1F4BB}".into(),
                    colour: colour("ffffff")
                },
            ]
        );
        assert_eq!(
            server.seen()[0].path,
            "/repos/o/r/labels?per_page=100&page=1"
        );
    }

    #[test]
    fn a_label_name_with_a_bidirectional_override_or_isolate_is_refused() {
        for c in ('\u{202A}'..='\u{202E}').chain('\u{2066}'..='\u{2069}') {
            assert!(!is_label_name(&format!("a{c}b")), "U+{:04X}", c as u32);
        }
        for kept in [
            "bug",
            "good first issue",
            "a\u{200D}b",
            "\u{1F41B} bug",
            "ünï",
        ] {
            assert!(is_label_name(kept), "{kept}");
        }
        for refused in ["", "a\tb", "a\u{7f}b", "a\u{2029}b", &"x".repeat(51)] {
            assert!(!is_label_name(refused), "{refused:?}");
        }
    }

    #[test]
    fn a_list_stops_at_1000_and_says_so() {
        let full_pages = |make: &dyn Fn(u32, u32) -> serde_json::Value| {
            (1..=11)
                .map(|p| {
                    json_reply(
                        200,
                        serde_json::Value::Array((0..100).map(|i| make(p, i)).collect()),
                    )
                })
                .collect::<Vec<_>>()
        };
        let server = TestServer::start(full_pages(&|p, i| json!({ "login": format!("u{p}-{i}") })));
        let (people, capped) =
            assignable(&Endpoints::local(&server.base), &token(), &repo()).unwrap();
        assert_eq!((people.len(), capped), (MOST, true));
        assert_eq!(server.seen().len(), 10);
        assert_eq!(
            server.seen()[9].path,
            "/repos/o/r/assignees?per_page=100&page=10"
        );

        let server = TestServer::start(full_pages(
            &|p, i| json!({ "name": format!("l{p}-{i}"), "color": "ffffff" }),
        ));
        let (kept, capped) = labels(&Endpoints::local(&server.base), &token(), &repo()).unwrap();
        assert_eq!((kept.len(), capped), (MOST, true));
        assert_eq!(server.seen().len(), 10);

        // Ten full pages and GitHub says the tenth is the last: all of them, not capped.
        let mut pages = full_pages(&|p, i| json!({ "login": format!("u{p}-{i}") }));
        pages.truncate(10);
        pages[9] = with_headers(
            pages[9].clone(),
            &[("Link", r#"<https://api.github.com/x?page=1>; rel="first""#)],
        );
        let server = TestServer::start(pages);
        let (people, capped) =
            assignable(&Endpoints::local(&server.base), &token(), &repo()).unwrap();
        assert_eq!((people.len(), capped), (MOST, false));

        // A failed page fails the list.
        let server = TestServer::start(vec![
            json_reply(
                200,
                serde_json::Value::Array(
                    (0..100)
                        .map(|i| json!({ "login": format!("u{i}") }))
                        .collect(),
                ),
            ),
            json_reply(500, json!({})),
        ]);
        assert_eq!(
            assignable(&Endpoints::local(&server.base), &token(), &repo()),
            Err(PullProblem::Unreachable)
        );
    }

    #[test]
    fn the_page_address_is_built_from_the_three_parts() {
        let repo = GithubRepo {
            owner: "octo-cat".into(),
            name: "my.app_2".into(),
        };
        assert_eq!(
            page_address(&repo, 123),
            "https://github.com/octo-cat/my.app_2/pull/123"
        );
        assert_eq!(
            page_address(&repo, 999_999_999),
            "https://github.com/octo-cat/my.app_2/pull/999999999"
        );
        assert_eq!(
            list_address(&repo),
            "https://github.com/octo-cat/my.app_2/pulls"
        );
        // Both are pages the one opener accepts.
        for address in [page_address(&repo, 123), list_address(&repo)] {
            assert!(
                crate::platform::github::is_github_page(&address),
                "{address}"
            );
        }
    }

    #[test]
    fn every_sentence_is_the_specs() {
        let (b, t) = ("feature/x", "develop");
        let expected = [
            (
                PullProblem::AlreadyOpen,
                "A pull request from feature/x into develop is already open.",
            ),
            (
                PullProblem::NoCommits,
                "feature/x has no commits that develop lacks.",
            ),
            (
                PullProblem::NoDrafts,
                "This repository does not take draft pull requests. Untick Draft and try again.",
            ),
            (
                PullProblem::UnknownBase,
                "develop is not a branch on GitHub. Fetch, then choose again.",
            ),
            (
                PullProblem::UnknownHead,
                "feature/x is not on GitHub. Push it, then try again.",
            ),
            (PullProblem::Refused, "GitHub refused the pull request."),
            (PullProblem::SignedOut, "Sign in to GitHub again."),
            (
                PullProblem::NotAllowed,
                "GitHub did not allow this. The repository's organization may need to approve GitPerseus, or your account may not have access.",
            ),
            (
                PullProblem::RateLimited,
                "GitHub's request limit is reached. Try again later.",
            ),
            (
                PullProblem::Unreachable,
                "Could not reach GitHub. Try again.",
            ),
        ];
        assert_eq!(expected.len(), ALL.len());
        for (problem, text) in expected {
            assert_eq!(sentence(problem, b, t), text);
        }
    }

    /// Every problem, so a test notices one added without a sentence.
    const ALL: [PullProblem; 10] = [
        PullProblem::AlreadyOpen,
        PullProblem::NoCommits,
        PullProblem::NoDrafts,
        PullProblem::UnknownBase,
        PullProblem::UnknownHead,
        PullProblem::Refused,
        PullProblem::SignedOut,
        PullProblem::NotAllowed,
        PullProblem::RateLimited,
        PullProblem::Unreachable,
    ];
}
