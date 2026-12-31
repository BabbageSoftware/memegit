//! GitHub sign-in by the device flow, and an SSH key of the app's own added to the
//! account, so push, pull, fetch and clone to `github.com` over SSH can use it.
//!
//! - [`device_flow`]: asks GitHub for a code, then waits for the person to approve it.
//! - [`api`]: the two calls the token is used for, `GET /user` and `POST /user/keys`.
//! - [`key`]: the key pair in the app's folder, made by `/usr/bin/ssh-keygen`.
//! - [`repos`]: one page of the person's repositories, `GET /user/repos`.
//! - [`repos_write`]: creating a repository, forking one, and the ones related to it.
//! - [`web`]: the addresses opened on GitHub, and those a remote is added with.
//! - [`pulls`]: a repository's pull requests: the open ones from a branch, creating one,
//!   its assignees, labels and reviewers, and the people and labels to pick from.
//! - [`pull_list`]: a repository's open pull requests with their state, in one request.
//! - [`pull_merge`]: merging one on GitHub.
//! - [`access`]: after a network run failed, whether the sign-in can reach the
//!   repository, `GET /repos/OWNER/REPO`, its answers kept in memory for five minutes.
//! - [`account`]: the sign-in's state, what the interface is told, and the order of
//!   the steps; the token lives in a [`SecretStore`] (the Keychain) and nowhere else.
//!
//! Every request goes to one of two fixed hosts, `github.com` and `api.github.com`, over
//! `https` only, with a timeout and a size cap, never following a redirect (see
//! [`http`]). Tests replace the two base addresses with a local server; nothing else can.
//!
//! The token and the device code are [`Secret`]s: never formatted, never logged, never
//! sent to the interface, and registered with the operation log's redactions the moment
//! they exist.

pub mod access;
pub mod account;
pub mod api;
pub mod device_flow;
mod http;
pub mod key;
pub mod pull_list;
pub mod pull_merge;
pub mod pulls;
pub mod repos;
pub mod repos_write;
#[cfg(any(test, feature = "test-support"))]
pub mod test_server;
pub mod web;

pub use account::{ConnectShown, ConnectStatus, GithubAccount, GithubStatus};
pub use http::Endpoints;
pub use repos::{ListProblem, ListState, ListedRepo, RepoPage};

/// The public client id of the OAuth App GitPerseus signs in with ("Enable Device Flow"
/// ticked), registered by the owner on 2026-12-23. It is public, not a secret. When it is
/// empty the feature says it is not set up in this build and offers nothing.
pub const GITHUB_CLIENT_ID: &str = "Ov23li8MhcuWBqNvqCry";

/// The permissions asked for, in one request (GitHub takes them space-separated): adding
/// a public key to the account; `repo`, used to list the person's repositories and for
/// pull requests: listing a branch's open ones, creating one, and setting its assignees,
/// labels and reviewers; and `workflow`, without which GitHub refuses a push over HTTPS
/// answered by the sign-in that creates or changes a file under `.github/workflows`.
pub const SCOPE: &str = "write:public_key repo workflow";

/// The scope that lets a sign-in list the person's repositories, private ones included.
pub const LIST_SCOPE: &str = "repo";

/// Where the person enters the code. The one address the browser is sent to without a
/// check of its own: the other pages GitPerseus opens on GitHub (a repository, a branch, a
/// commit, pull requests) are built by the core and each one checked by
/// `platform::github::is_github_page`, which refuses this one.
pub const DEVICE_PAGE: &str = "https://github.com/login/device";

/// A token or a device code. Its text is reached only through [`Secret::expose`]; it has
/// no `Display`, its `Debug` prints nothing of it, and its bytes are overwritten when it
/// is dropped.
pub struct Secret(String);

impl Secret {
    /// Wraps `text`. Public so a test outside the crate can hand the prompt hub a made-up
    /// token; reading it back stays inside the crate.
    pub fn new(text: String) -> Secret {
        Secret(text)
    }

    /// The secret's text, for the one request body or header that needs it.
    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret([hidden])")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        // SAFETY: zeroes are valid UTF-8, so the string stays valid.
        for b in unsafe { self.0.as_bytes_mut() } {
            // A volatile write, so the zeroing is not optimised away.
            unsafe { std::ptr::write_volatile(b, 0) };
        }
    }
}

/// Where the sign-in is kept: the Keychain in the app, an in-memory store in tests. The
/// value is one text holding the login name and the token (see `account`).
pub trait SecretStore: Send + Sync {
    /// The kept value; `None` when there is none.
    fn load(&self) -> crate::Result<Option<String>>;
    /// Keeps `value`, replacing any kept before.
    fn save(&self, value: &str) -> crate::Result<()>;
    /// Forgets the kept value; nothing kept is not an error.
    fn delete(&self) -> crate::Result<()>;
}

/// A [`SecretStore`] in memory, for tests.
#[cfg(any(test, feature = "test-support"))]
#[derive(Default)]
pub struct MemoryStore {
    /// The kept value, as the Keychain item would hold it.
    value: std::sync::Mutex<Option<String>>,
    /// How many times [`SecretStore::load`] ran, so a test can tell when it was read.
    pub loads: std::sync::atomic::AtomicU32,
}

#[cfg(any(test, feature = "test-support"))]
impl SecretStore for MemoryStore {
    fn load(&self) -> crate::Result<Option<String>> {
        self.loads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(self.value.lock().unwrap_or_else(|e| e.into_inner()).clone())
    }

    fn save(&self, value: &str) -> crate::Result<()> {
        *self.value.lock().unwrap_or_else(|e| e.into_inner()) = Some(value.to_string());
        Ok(())
    }

    fn delete(&self) -> crate::Result<()> {
        *self.value.lock().unwrap_or_else(|e| e.into_inner()) = None;
        Ok(())
    }
}

/// Whether `name` has the shape of a GitHub login: 1 to 39 ASCII letters, digits, `-` and
/// `_`; not starting or ending with `-`; no `--`. Source: GitHub's sign-up rule ("Username
/// may only contain alphanumeric characters or single hyphens, and cannot begin or end
/// with a hyphen", at most 39 characters), which organisation names follow too; taken from
/// GitHub's documentation as remembered, not re-read. `_` is added for the accounts of
/// enterprises with managed users, named `name_shortcode` (as safe to show and send as
/// `-`). Some accounts older than the rule do not fit it; their names are not accepted.
pub fn is_login(name: &str) -> bool {
    (1..=39).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
}

/// The longest a repository name may be on GitHub.
const MAX_REPO_NAME: usize = 100;

/// Whether `name` has the shape of a GitHub repository name, as both the repository
/// picker and the app's address check accept it: 1 to 100 ASCII letters, digits, `.`,
/// `_` and `-`; not `.`, `..` or `.git`; not starting with `-`.
///
/// Source: GitHub's own rule when a repository is made ("The repository name can only
/// contain ASCII letters, digits, and the characters `.`, `-`, and `_`", any other
/// character being replaced by `-`, at most 100 characters; `.` and `..` are refused),
/// taken from GitHub's documentation and create page as remembered, not re-read. `.git`
/// and a leading `-` are refused by GitPerseus: the first is no name in an address, and the
/// second could be read as an option.
pub fn is_repo_name(name: &str) -> bool {
    (1..=MAX_REPO_NAME).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        && !matches!(name, "." | ".." | ".git")
        && !name.starts_with('-')
}

/// The most characters of GitHub's own text (an error description) GitPerseus shows.
const SHOWN_CHARS: usize = 200;

/// Text from GitHub's answer as GitPerseus shows it: control and format characters dropped,
/// cut at [`SHOWN_CHARS`] characters. Shown as plain text by the interface.
pub(crate) fn shown_text(text: &str) -> String {
    let clean: String = text
        .chars()
        .filter(|c| !c.is_control() && !crate::write::clone_url::is_format_char(*c))
        .collect();
    let clean = clean.trim();
    match clean.char_indices().nth(SHOWN_CHARS) {
        Some((cut, _)) => format!("{}…", &clean[..cut]),
        None => clean.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logins_are_recognised_by_shape() {
        for ok in [
            "octocat",
            "a",
            "a-b",
            "A1-b2-c3",
            &"x".repeat(39),
            // Accounts of enterprises with managed users: `name_shortcode`.
            "a_b",
            "mona-cat_octo",
            "_a",
            "a_",
            "a__b",
        ] {
            assert!(is_login(ok), "{ok}");
        }
        for bad in [
            "",
            "-a",
            "a-",
            "a--b",
            "a.b",
            "<b>x</b>",
            "a b",
            "é",
            &"x".repeat(40),
        ] {
            assert!(!is_login(bad), "{bad}");
        }
    }

    #[test]
    fn a_secret_never_formats_its_text() {
        let s = Secret::new("gho_shouldnotshow".into());
        assert!(!format!("{s:?}").contains("shouldnotshow"));
        assert_eq!(s.expose(), "gho_shouldnotshow");
    }

    #[test]
    fn shown_text_drops_controls_and_cuts() {
        assert_eq!(shown_text("a\u{1b}[31mb\u{202e}c\n"), "a[31mbc");
        let long = "y".repeat(500);
        assert_eq!(shown_text(&long).chars().count(), SHOWN_CHARS + 1);
    }
}
