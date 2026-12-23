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

    /// Both hosts at `base`, a local test server.
    #[cfg(test)]
    pub(crate) fn local(base: &str) -> Endpoints {
        Endpoints {
            login: base.into(),
            api: base.into(),
            https_only: false,
        }
    }
}

/// Why a request got no answer to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Failure {
    /// No connection, a TLS failure, or the timeout.
    Network,
    /// The answer was a redirect, which is never followed.
    Redirect,
    /// The answer was longer than [`MAX_BODY`].
    TooLarge,
}

/// An answer: its status, and its body (at most [`MAX_BODY`] bytes) or why the body
/// could not be read. A caller that decides on the status alone need not read it.
pub(crate) struct Answer {
    pub status: u16,
    pub body: Result<Vec<u8>, Failure>,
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
        read(sent)
    }

    /// `GET url` with the token, asking for GitHub's JSON.
    pub(crate) fn get(&self, url: &str, token: &Secret) -> Result<Answer, Failure> {
        let sent = self
            .agent()
            .get(url)
            .header("Accept", "application/vnd.github+json")
            .header("Authorization", &format!("Bearer {}", token.expose()))
            .call();
        read(sent)
    }

    /// `POST url` with the token and `body` as JSON.
    pub(crate) fn post_json(
        &self,
        url: &str,
        token: &Secret,
        body: &serde_json::Value,
    ) -> Result<Answer, Failure> {
        let sent = self
            .agent()
            .post(url)
            .header("Accept", "application/vnd.github+json")
            .header("Authorization", &format!("Bearer {}", token.expose()))
            .header("Content-Type", "application/json")
            .send(body.to_string());
        read(sent)
    }
}

fn read(sent: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Answer, Failure> {
    let mut response = match sent {
        Ok(response) => response,
        Err(ureq::Error::TooManyRedirects) => return Err(Failure::Redirect),
        Err(_) => return Err(Failure::Network),
    };
    let status = response.status().as_u16();
    if (300..400).contains(&status) {
        return Err(Failure::Redirect);
    }
    let body = match response
        .body_mut()
        .with_config()
        .limit(MAX_BODY)
        .read_to_vec()
    {
        Ok(body) => Ok(body),
        Err(ureq::Error::BodyExceedsLimit(_)) => Err(Failure::TooLarge),
        Err(_) => Err(Failure::Network),
    };
    Ok(Answer { status, body })
}
