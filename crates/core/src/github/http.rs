//! The one way memegit makes an HTTPS request: to `github.com` or `api.github.com`, over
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
#[derive(Clone, Debug)]
pub struct Endpoints {
    /// `https://github.com`: the device flow.
    pub(crate) login: String,
    /// `https://api.github.com`: the REST API.
    pub(crate) api: String,
    /// False only for a test's local server, which speaks plain `http`.
    https_only: bool,
}

impl Endpoints {
    /// GitHub's own two hosts.
    pub fn github() -> Endpoints {
        Endpoints {
            login: "https://github.com".into(),
            api: "https://api.github.com".into(),
            https_only: true,
        }
    }

    /// Both hosts at `base`, a local test server. Only in tests (and the app crate's
    /// tests, through the `test-support` feature).
    #[cfg(any(test, feature = "test-support"))]
    pub fn local(base: &str) -> Endpoints {
        Endpoints {
            login: base.into(),
            api: base.into(),
            https_only: false,
        }
    }
}

/// The methods a request with a JSON body is sent with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Method {
    Post,
    Patch,
    // Sent by nothing yet: a pull request's merge (`PUT …/pulls/N/merge`) will.
    #[cfg_attr(not(test), allow(dead_code))]
    Put,
}

/// Why a request got no answer to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failure {
    /// No connection, or a TLS failure.
    Network,
    /// The request took longer than [`TIMEOUT`].
    Timeout,
    /// The answer was a redirect, which is never followed.
    Redirect,
    /// The answer was a redirect of the kinds a renamed or transferred repository answers
    /// (`301`, `302`, `307`, `308`); never followed, its address never read.
    Moved,
    /// The answer was longer than [`MAX_BODY`].
    TooLarge,
}

/// The answer's headers memegit reads (the listing of repositories, see `repos`), by
/// their lower-case names; every other header is dropped unread.
const KEPT_HEADERS: [&str; 5] = [
    "x-oauth-scopes",
    "x-ratelimit-remaining",
    "x-ratelimit-reset",
    "retry-after",
    "link",
];

/// An answer: its status, the headers of [`KEPT_HEADERS`] it had, and its body (at most
/// the request's size limit) or why the body could not be read. A caller that decides on
/// the status alone need not read it.
pub(crate) struct Answer {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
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
    fn agent(&self) -> ureq::Agent {
        let config = ureq::Agent::config_builder()
            .https_only(self.https_only)
            .http_status_as_error(false)
            .max_redirects(0)
            .timeout_global(Some(TIMEOUT))
            .user_agent("memegit");
        // A test's server is local: a proxy from the environment must not get its
        // requests. The app keeps the person's proxy settings.
        let config = if self.https_only {
            config
        } else {
            config.proxy(None)
        };
        config.build().new_agent()
    }

    /// `POST url` with `form` as `application/x-www-form-urlencoded`, asking for JSON.
    pub(crate) fn post_form(&self, url: &str, form: &[(&str, &str)]) -> Result<Answer, Failure> {
        let sent = self
            .agent()
            .post(url)
            .header("Accept", "application/json")
            .send_form(form.iter().copied());
        read(sent, MAX_BODY)
    }

    /// `GET url` with the token, asking for GitHub's JSON.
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
        let sent = self
            .agent()
            .get(url)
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
    /// the answer.
    pub(crate) fn send_json(
        &self,
        method: Method,
        url: &str,
        token: &Secret,
        body: &serde_json::Value,
        limit: u64,
    ) -> Result<Answer, Failure> {
        let agent = self.agent();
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
}
