//! Merging a pull request on GitHub: `PUT /repos/OWNER/REPO/pulls/N/merge` with the method
//! and the head commit id the list showed, so a pull request that moved since is refused.
//! Nothing local changes. The answer's status alone decides; its body is never read.

use serde_json::json;

use super::Secret;
use super::http::{Endpoints, MAX_BODY, Method};
use super::pull_list::MergeMethod;
use super::pulls::{self, GithubRepo, PullProblem, failure, refusal, repo_url};

/// Why a merge failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MergeProblem {
    /// `405`: GitHub did not allow it (branch protection, a method the repository does not
    /// take, a pull request that cannot be merged).
    NotAllowed,
    /// `409`: the head is no longer the commit sent.
    Changed,
    /// Any other failure, as the pull request requests tell them apart.
    Other(PullProblem),
}

/// The design's sentence for `problem`, merging `#number`.
pub fn sentence(problem: MergeProblem, number: u32) -> String {
    match problem {
        MergeProblem::NotAllowed => "GitHub did not allow this merge.".into(),
        MergeProblem::Changed => format!("#{number} changed on GitHub. Refresh and look again."),
        MergeProblem::Other(problem) => pulls::sentence(problem, "", ""),
    }
}

/// Merges pull request `number` of `repo` with `method`, only while its head is `sha`.
pub fn merge(
    e: &Endpoints,
    t: &Secret,
    repo: &GithubRepo,
    number: u32,
    method: MergeMethod,
    sha: &str,
) -> Result<(), MergeProblem> {
    let url = format!("{}/pulls/{number}/merge", repo_url(e, repo));
    let body = json!({ "merge_method": method.api_name(), "sha": sha });
    let answer = e
        .send_json(Method::Put, &url, t, &body, MAX_BODY)
        .map_err(|f| MergeProblem::Other(failure(f)))?;
    match answer.status {
        200..=299 => Ok(()),
        405 => Err(MergeProblem::NotAllowed),
        409 => Err(MergeProblem::Changed),
        422 => Err(MergeProblem::Other(PullProblem::Refused)),
        _ => Err(MergeProblem::Other(refusal(&answer))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::test_server::{Reply, TestServer, closed_base};
    use serde_json::Value;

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

    #[test]
    fn a_merge_sends_the_method_and_the_head_commit_id() {
        for (method, name) in [
            (MergeMethod::Merge, "merge"),
            (MergeMethod::Squash, "squash"),
            (MergeMethod::Rebase, "rebase"),
        ] {
            let server = TestServer::start(vec![Reply::json(200, r#"{"merged":true}"#)]);
            let got = merge(
                &Endpoints::local(&server.base),
                &token(),
                &repo(),
                128,
                method,
                OID,
            );
            assert_eq!(got, Ok(()));
            let seen = server.seen();
            assert_eq!(seen.len(), 1);
            assert_eq!(
                (seen[0].method.as_str(), seen[0].path.as_str()),
                ("PUT", "/repos/o/r/pulls/128/merge")
            );
            let body: Value = serde_json::from_str(&seen[0].body).unwrap();
            assert_eq!(body, json!({ "merge_method": name, "sha": OID }));
            assert_eq!(
                seen[0].header("authorization"),
                Some(format!("Bearer {TOKEN}").as_str())
            );
        }
    }

    #[test]
    fn each_refusal_has_its_kind_and_sentence() {
        let huge = Reply {
            status: 200,
            body: vec![b'x'; 200 * 1024],
            headers: vec![],
        };
        for (reply, expected) in [
            (huge, Ok(())),
            (
                Reply::json(405, r#"{"message":"GITHUBS"}"#),
                Err(MergeProblem::NotAllowed),
            ),
            (
                Reply::json(409, r#"{"message":"GITHUBS"}"#),
                Err(MergeProblem::Changed),
            ),
            (
                Reply::json(422, "{}"),
                Err(MergeProblem::Other(PullProblem::Refused)),
            ),
            (
                Reply::json(401, "{}"),
                Err(MergeProblem::Other(PullProblem::SignedOut)),
            ),
            (
                Reply::json(403, "{}"),
                Err(MergeProblem::Other(PullProblem::NotAllowed)),
            ),
            (
                Reply::json(404, "{}"),
                Err(MergeProblem::Other(PullProblem::NotAllowed)),
            ),
            (
                Reply::json(429, "{}"),
                Err(MergeProblem::Other(PullProblem::RateLimited)),
            ),
            (
                Reply::json(500, "{}"),
                Err(MergeProblem::Other(PullProblem::Unreachable)),
            ),
            (
                Reply::cut(),
                Err(MergeProblem::Other(PullProblem::Unreachable)),
            ),
        ] {
            let server = TestServer::start(vec![reply]);
            let got = merge(
                &Endpoints::local(&server.base),
                &token(),
                &repo(),
                7,
                MergeMethod::Squash,
                OID,
            );
            assert_eq!(got, expected);
            assert_eq!(server.seen().len(), 1);
        }
        let closed = Endpoints::local(&closed_base());
        assert_eq!(
            merge(&closed, &token(), &repo(), 7, MergeMethod::Merge, OID),
            Err(MergeProblem::Other(PullProblem::Unreachable))
        );
        assert_eq!(
            sentence(MergeProblem::NotAllowed, 7),
            "GitHub did not allow this merge."
        );
        assert_eq!(
            sentence(MergeProblem::Changed, 128),
            "#128 changed on GitHub. Refresh and look again."
        );
        assert_eq!(
            sentence(MergeProblem::Other(PullProblem::SignedOut), 7),
            "Sign in to GitHub again."
        );
        assert_eq!(
            sentence(MergeProblem::Other(PullProblem::Refused), 7),
            "GitHub refused the pull request."
        );
    }
}
