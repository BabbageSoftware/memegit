//! The one way GitPerseus makes an HTTPS request: to `github.com` or `api.github.com`, over
//! `https` only, with a whole-request timeout and a cap on the answer's size, never
//! following a redirect. The answer's status and body are returned as they are; no text
//! of the request (which may hold a secret) goes into a failure.

use std::time::Duration;

use super::Secret;

/// How long one request may take, connecting and reading included.
const TIMEOUT: Duration = Duration::from_secs(20);

/// The largest answer read; a longer one fails as [`Failure::TooLarge`].
pub(crate) const MAX_BODY: u64 = 64 * 1024;

/// The base addresses of the two hosts. In the app always [`Endpoints::github`]; only
/// tests can make another.
///
/// Holds the one agent every request goes through, so its connections are kept and
/// reused (one TLS handshake, not one per request). The agent holds no token: the
/// token is a header of each request that carries it, and only a request to the API
/// host carries it. Clones share the agent.
#[derive(Clone)]
pub struct Endpoints {
    /// `https://github.com`: the device flow.
    pub(crate) login: String,
    /// `https://api.github.com`: the REST API.
    pub(crate) api: String,
    /// The shared agent: no redirect followed, a whole-request timeout, no token; `https`
    /// only except for a test's local server.
    agent: ureq::Agent,
}

impl std::fmt::Debug for Endpoints {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Endpoints")
            .field("login", &self.login)
            .field("api", &self.api)
            .finish_non_exhaustive()
    }
}

impl Endpoints {
    /// GitHub's own two hosts.
    pub fn github() -> Endpoints {
        Endpoints {
            login: "https://github.com".into(),
            api: "https://api.github.com".into(),
            agent: agent(true),
        }
    }

    /// Both hosts at `base`, a local test server. Only in tests (and the app crate's
    /// tests, through the `test-support` feature).
    #[cfg(any(test, feature = "test-support"))]
    pub fn local(base: &str) -> Endpoints {
        Endpoints {
            login: base.into(),
            api: base.into(),
            agent: agent(false),
        }
    }

    /// Whether `url` is on the API host: the only one a request with the token goes to.
    fn on_api(&self, url: &str) -> bool {
        url.strip_prefix(self.api.as_str())
            .is_some_and(|rest| rest.starts_with('/'))
    }
}

/// The agent of an [`Endpoints`]: `https` only unless `https_only` is false (a test's
/// local server, which speaks plain `http`); no redirect followed; a whole-request
/// timeout; no token.
fn agent(https_only: bool) -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .https_only(https_only)
        .http_status_as_error(false)
        .max_redirects(0)
        .timeout_global(Some(TIMEOUT))
        .user_agent("GitPerseus");
    // A test's server is local: a proxy from the environment must not get its
    // requests. The app keeps the person's proxy settings.
    let config = if https_only {
        config
    } else {
        config.proxy(None)
    };
    config.build().new_agent()
}

/// The methods a request with a JSON body is sent with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Method {
    /// Creating something: the app's public key, a repository, a fork, a pull request, its
    /// reviewers, or a GraphQL query.
    Post,
    /// Changing a pull request just made (its assignees and labels).
    Patch,
    /// A pull request's merge (`PUT …/pulls/N/merge`).
    Put,
}

/// Why a request got no answer to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failure {
    /// No connection, or a TLS failure.
    Network,
    /// The request took longer than [`TIMEOUT`], or than the shorter limit it was given.
    Timeout,
    /// The answer was a redirect, which is never followed.
    Redirect,
    /// The answer was a redirect of the kinds a renamed or transferred repository answers
    /// (`301`, `302`, `307`, `308`); never followed, its address never read.
    Moved,
    /// The answer was longer than [`MAX_BODY`].
    TooLarge,
}

/// The answer's headers GitPerseus reads (the listing of repositories, see `repos`; the
/// access check, see `access`, reads `x-github-sso`), by their lower-case names; every
/// other header is dropped unread.
const KEPT_HEADERS: [&str; 6] = [
    "x-oauth-scopes",
    "x-ratelimit-remaining",
    "x-ratelimit-reset",
    "retry-after",
    "link",
    "x-github-sso",
];

/// An answer: its status, the headers of [`KEPT_HEADERS`] it had, and its body (at most
/// the request's size limit) or why the body could not be read. A caller that decides on
/// the status alone need not read it.
pub(crate) struct Answer {
    /// The HTTP status; never a `3xx`, which fails as `Failure::Redirect` or
    /// `Failure::Moved` before an `Answer` is made.
    pub status: u16,
    /// The headers of `KEPT_HEADERS` the answer had as text, each name as listed there.
    /// Their values are GitHub's, untrusted: the caller parses them.
    pub headers: Vec<(&'static str, String)>,
    /// The body, at most the request's limit; GitHub's text, untrusted, never shown or
    /// logged as it is.
    pub body: Result<Vec<u8>, Failure>,
}

impl Answer {
    /// The value of kept header `name` (lower case), when the answer had it as text.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.as_str())
    }
}

impl Endpoints {
    /// `POST url` with `form` as `application/x-www-form-urlencoded`, asking for JSON.
    /// The device flow's two requests to the login host; the form holds the client id and,
    /// when polling, the device code, never the token. It checks no host of its own: its
    /// callers build `url` from `login`.
    pub(crate) fn post_form(&self, url: &str, form: &[(&str, &str)]) -> Result<Answer, Failure> {
        let sent = self
            .agent
            .post(url)
            .header("Accept", "application/json")
            .send_form(form.iter().copied());
        read(sent, MAX_BODY)
    }

    /// `GET url` with the token, asking for GitHub's JSON. A `url` not on the API host
    /// fails as `Failure::Network` before anything is sent, so no request carries the token
    /// to another host.
    pub(crate) fn get(&self, url: &str, token: &Secret) -> Result<Answer, Failure> {
        self.get_limited(url, token, MAX_BODY)
    }

    /// `GET url` as [`Endpoints::get`], reading at most `limit` bytes of the answer.
    pub(crate) fn get_limited(
        &self,
        url: &str,
        token: &Secret,
        limit: u64,
    ) -> Result<Answer, Failure> {
        self.get_bounded(url, token, limit, TIMEOUT)
    }

    /// `GET url` as [`Endpoints::get`], the whole request given at most `within` (never
    /// more than the agent's own timeout): past it, it fails as `Failure::Timeout`. For a
    /// request a person is waiting on with a shorter limit (the access check).
    pub(crate) fn get_within(
        &self,
        url: &str,
        token: &Secret,
        within: Duration,
    ) -> Result<Answer, Failure> {
        self.get_bounded(url, token, MAX_BODY, within.min(TIMEOUT))
    }

    /// The body of [`Endpoints::get_limited`] and [`Endpoints::get_within`].
    fn get_bounded(
        &self,
        url: &str,
        token: &Secret,
        limit: u64,
        within: Duration,
    ) -> Result<Answer, Failure> {
        if !self.on_api(url) {
            return Err(Failure::Network);
        }
        if within.is_zero() {
            return Err(Failure::Timeout);
        }
        let sent = self
            .agent
            .get(url)
            .config()
            .timeout_global(Some(within))
            .build()
            .header("Accept", "application/vnd.github+json")
            .header("Authorization", &format!("Bearer {}", token.expose()))
            .call();
        read(sent, limit)
    }

    /// `POST url` with the token and `body` as JSON.
    pub(crate) fn post_json(
        &self,
        url: &str,
        token: &Secret,
        body: &serde_json::Value,
    ) -> Result<Answer, Failure> {
        self.send_json(Method::Post, url, token, body, MAX_BODY)
    }

    /// `method` `url` with the token and `body` as JSON, reading at most `limit` bytes of
    /// the answer. As `get_limited`, a `url` not on the API host fails as
    /// `Failure::Network` before anything is sent.
    pub(crate) fn send_json(
        &self,
        method: Method,
        url: &str,
        token: &Secret,
        body: &serde_json::Value,
        limit: u64,
    ) -> Result<Answer, Failure> {
        if !self.on_api(url) {
            return Err(Failure::Network);
        }
        let agent = &self.agent;
        let request = match method {
            Method::Post => agent.post(url),
            Method::Patch => agent.patch(url),
            Method::Put => agent.put(url),
        };
        let sent = request
            .header("Accept", "application/vnd.github+json")
            .header("Authorization", &format!("Bearer {}", token.expose()))
            .header("Content-Type", "application/json")
            .send(body.to_string());
        read(sent, limit)
    }
}

/// Turns what `ureq` returned into an `Answer` or a `Failure`: any `3xx` is a failure and
/// its `Location` is never read; only the `KEPT_HEADERS` are kept; the body is read up to
/// `limit` bytes. No text of `ureq`'s error, which may name the address, is kept.
fn read(
    sent: Result<ureq::http::Response<ureq::Body>, ureq::Error>,
    limit: u64,
) -> Result<Answer, Failure> {
    let mut response = match sent {
        Ok(response) => response,
        Err(ureq::Error::TooManyRedirects) => return Err(Failure::Redirect),
        Err(ureq::Error::Timeout(_)) => return Err(Failure::Timeout),
        Err(_) => return Err(Failure::Network),
    };
    let status = response.status().as_u16();
    if matches!(status, 301 | 302 | 307 | 308) {
        return Err(Failure::Moved);
    }
    if (300..400).contains(&status) {
        return Err(Failure::Redirect);
    }
    let headers = KEPT_HEADERS
        .iter()
        .filter_map(|name| {
            let value = response.headers().get(*name)?.to_str().ok()?;
            Some((*name, value.to_string()))
        })
        .collect();
    let body = match response.body_mut().with_config().limit(limit).read_to_vec() {
        Ok(body) => Ok(body),
        Err(ureq::Error::BodyExceedsLimit(_)) => Err(Failure::TooLarge),
        Err(ureq::Error::Timeout(_)) => Err(Failure::Timeout),
        Err(_) => Err(Failure::Network),
    };
    Ok(Answer {
        status,
        headers,
        body,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::github::test_server::{Reply, TestServer};

    #[test]
    fn a_put_sends_its_json_body_with_the_token_and_reads_the_answer() {
        let server = TestServer::start(vec![Reply::json(200, r#"{"merged":true}"#)]);
        let endpoints = Endpoints::local(&server.base);
        let token = Secret::new("gho_KNOWNtokenFORtests0123456789abcdef".into());
        let url = format!("{}/repos/o/r/pulls/7/merge", endpoints.api);
        let body = serde_json::json!({ "merge_method": "squash" });
        let answer = endpoints
            .send_json(Method::Put, &url, &token, &body, MAX_BODY)
            .unwrap();
        assert_eq!(answer.status, 200);
        assert_eq!(answer.body.unwrap(), br#"{"merged":true}"#);
        let seen = server.seen();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].method, "PUT");
        assert_eq!(seen[0].path, "/repos/o/r/pulls/7/merge");
        assert_eq!(seen[0].body, r#"{"merge_method":"squash"}"#);
        assert_eq!(seen[0].header("Content-Type"), Some("application/json"));
        assert_eq!(
            seen[0].header("Authorization"),
            Some("Bearer gho_KNOWNtokenFORtests0123456789abcdef")
        );
    }

    /// The requests of one `Endpoints` share one agent, so one connection, not a
    /// new one (a new TLS handshake with GitHub) per request.
    #[test]
    fn requests_through_one_endpoints_share_one_connection() {
        let server = TestServer::start_keep_alive(vec![
            Reply::json(200, "[]"),
            Reply::json(200, "[]"),
            Reply::json(200, r#"{"ok":true}"#),
        ]);
        let endpoints = Endpoints::local(&server.base);
        let token = Secret::new("gho_KNOWNtokenFORtests0123456789abcdef".into());
        for page in 1..=2 {
            let url = format!("{}/user/repos?page={page}", endpoints.api);
            assert_eq!(endpoints.get(&url, &token).unwrap().status, 200);
        }
        let url = format!("{}/user/keys", endpoints.api);
        let body = serde_json::json!({});
        assert_eq!(
            endpoints.post_json(&url, &token, &body).unwrap().status,
            200
        );
        assert_eq!(server.seen().len(), 3);
        assert_eq!(server.connections(), 1);
    }

    /// A request with the token goes only to the API host: any other address is refused
    /// before anything is sent.
    #[test]
    fn a_request_with_the_token_to_another_host_is_never_sent() {
        let server = TestServer::start(vec![Reply::json(200, "{}")]);
        let endpoints = Endpoints::local(&format!("{}/api", server.base));
        let token = Secret::new("gho_KNOWNtokenFORtests0123456789abcdef".into());
        let body = serde_json::json!({});
        for url in [
            format!("{}/user", server.base),
            format!("{}/apix/user", server.base),
            format!("{}/api", server.base),
        ] {
            assert_eq!(endpoints.get(&url, &token).err(), Some(Failure::Network));
            assert_eq!(
                endpoints.post_json(&url, &token, &body).err(),
                Some(Failure::Network)
            );
        }
        assert!(server.seen().is_empty());
    }
}
