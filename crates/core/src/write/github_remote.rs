//! The gate an address passes before it is added as a remote: GitHub only, for now.
//!
//! Accepted, exactly: `https://github.com/OWNER/REPO`, `git@github.com:OWNER/REPO` and
//! `ssh://git@github.com/OWNER/REPO`, each with an optional `.git` and an optional
//! trailing `/`; the host in any letter case; `OWNER` and `REPO` of letters, digits, `.`,
//! `_` and `-`, not empty and not `.` or `..`.
//!
//! The address first passes [`CloneUrl::parse`], so everything the clone gate refuses
//! (a leading `-`, control characters, `<transport>::`, a password closed after the host)
//! is refused here too. Then: another host, an SSH host alias, `http://`, `git://` and
//! `file://`, a user name or password in an `https://` address, a user other than `git`
//! in an SSH address, a password anywhere, a port, a query or fragment, and any path
//! that is not exactly owner and repository. No refusal repeats the address, so a token
//! pasted into it reaches no message.

use crate::Result;
use crate::write::clone_url::CloneUrl;
use crate::write::history_ops::refused;

/// What every refusal starts with.
const REFUSAL: &str = "This address cannot be added: ";

/// What the clone gate's refusals start with; replaced by [`REFUSAL`].
const CLONE_REFUSAL: &str = "This address cannot be cloned: ";

/// The one host accepted, in any letter case.
const HOST: &str = "github.com";

/// The forms accepted, for the sentences that name them.
const FORMS: &str = "use https://github.com/OWNER/REPO or git@github.com:OWNER/REPO.";

/// A GitHub repository address that passed the gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GithubRemote {
    /// The owner (a user or an organisation), as written.
    pub owner: String,
    /// The repository's name, as written, without `.git`.
    pub repo: String,
    /// The address as it is stored in the remote: the input, its scheme in lower case.
    /// Never holds a user name other than `git`, nor a password.
    pub url: String,
}

impl GithubRemote {
    /// Checks `input` (see the module documentation). Each refusal is a whole sentence
    /// that starts `This address cannot be added: ` and does not repeat the address.
    pub fn parse(input: &str) -> Result<GithubRemote> {
        let bad = |why: &str| refused(format!("{REFUSAL}{why}"));
        // Before the clone gate: its sentence for these speaks of cloning.
        if input.contains(['?', '#']) {
            return Err(bad(
                "a \"?\" or \"#\" is not part of a GitHub repository's address.",
            ));
        }
        let checked = CloneUrl::parse(input).map_err(|e| {
            let why = e.message.strip_prefix(CLONE_REFUSAL).unwrap_or(&e.message);
            // The clone gate's last refusal lists the forms a clone takes.
            if why.starts_with("use an ") {
                bad(FORMS)
            } else {
                bad(why)
            }
        })?;
        if checked.password_removed() {
            return Err(bad(
                "a password is not accepted in the address. Git asks for it when it is \
                 needed.",
            ));
        }
        let url = checked.as_str();
        let path = if let Some(rest) = url.strip_prefix("https://") {
            let (authority, path) = split_authority(rest);
            if authority.contains('@') {
                return Err(bad(
                    "a user name or token is not accepted in an https:// address. Git asks \
                     for it when it is needed.",
                ));
            }
            check_host(authority).map_err(bad)?;
            path.strip_prefix('/').unwrap_or(path)
        } else if let Some(rest) = url.strip_prefix("ssh://") {
            let (authority, path) = split_authority(rest);
            let host = match authority.rsplit_once('@') {
                Some(("git", host)) => host,
                _ => {
                    return Err(bad(
                        "an SSH address must use the user git, as in ssh://git@github.com/OWNER/REPO.",
                    ));
                }
            };
            check_host(host).map_err(bad)?;
            path.strip_prefix('/').unwrap_or(path)
        } else if url.starts_with("http://") {
            return Err(bad("GitHub addresses use https://, not http://."));
        } else if url.starts_with("git://") {
            return Err(bad(
                "git:// addresses are not accepted: use https://github.com/OWNER/REPO or \
                 git@github.com:OWNER/REPO.",
            ));
        } else if url.starts_with("file://") {
            return Err(bad("only addresses on github.com can be added for now."));
        } else {
            // `[user@]host:path`: the clone gate accepted nothing else.
            let Some((head, path)) = url.split_once(':') else {
                return Err(bad(FORMS));
            };
            match head.rsplit_once('@') {
                Some(("git", host)) => check_host(host).map_err(bad)?,
                Some(_) => {
                    return Err(bad(
                        "an SSH address must use the user git, as in git@github.com:OWNER/REPO.",
                    ));
                }
                None if head.eq_ignore_ascii_case(HOST) => {
                    return Err(bad(
                        "an SSH address must use the user git, as in git@github.com:OWNER/REPO.",
                    ));
                }
                None => {
                    return Err(bad("an SSH host alias cannot be shown to be GitHub: use \
                         git@github.com:OWNER/REPO."));
                }
            }
            path
        };
        let (owner, repo) = owner_and_repo(path).ok_or_else(|| {
            bad(
                "its path must be exactly OWNER/REPO (letters, digits, \".\", \"_\" and \"-\"), \
                 with an optional .git.",
            )
        })?;
        Ok(GithubRemote {
            owner: owner.to_string(),
            repo: repo.to_string(),
            url: url.to_string(),
        })
    }
}

/// A URL's text after its scheme, cut at the first `/`: the authority and the path.
fn split_authority(rest: &str) -> (&str, &str) {
    rest.split_at(rest.find('/').unwrap_or(rest.len()))
}

/// `host` is GitHub's, in any letter case, with no port.
fn check_host(host: &str) -> std::result::Result<(), &'static str> {
    if host.eq_ignore_ascii_case(HOST) {
        return Ok(());
    }
    let (name, port) = host.rsplit_once(':').unwrap_or((host, ""));
    if !port.is_empty() && name.eq_ignore_ascii_case(HOST) {
        return Err("a port is not accepted in a GitHub address.");
    }
    Err("only addresses on github.com can be added for now.")
}

/// `OWNER/REPO`, with an optional `/` and then an optional `.git` taken off the end.
fn owner_and_repo(path: &str) -> Option<(&str, &str)> {
    let path = path.strip_suffix('/').unwrap_or(path);
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, repo) = path.split_once('/')?;
    (is_part(owner) && is_part(repo)).then_some((owner, repo))
}

/// Letters, digits, `.`, `_` and `-`; not empty, `.` or `..`.
fn is_part(s: &str) -> bool {
    !matches!(s, "" | "." | "..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACCEPTED: [&str; 6] = [
        "https://github.com/o/r",
        "https://github.com/o/r.git",
        "https://GitHub.com/o/r/",
        "git@github.com:o/r.git",
        "git@github.com:o/r",
        "ssh://git@github.com/o/r.git",
    ];

    const REFUSED: [&str; 18] = [
        "",
        "https://gitlab.com/o/r",
        "github-work:o/r.git",
        "http://github.com/o/r",
        "git://github.com/o/r",
        "https://u@github.com/o/r",
        "https://u:p@github.com/o/r",
        "https://ghp_abc@github.com/o/r",
        "root@github.com:o/r",
        "ssh://git@github.com:2222/o/r",
        "https://github.com/o",
        "https://github.com/o/r/tree/main",
        "https://github.com//r",
        "https://github.com/o/.git",
        "https://github.com/o/r?x=1",
        "-ohttps://github.com/o/r",
        "https://github.com.evil.example/o/r",
        "https://evilgithub.com/o/r",
    ];

    #[test]
    fn accepts_the_three_github_forms() {
        for input in ACCEPTED {
            let remote = GithubRemote::parse(input).unwrap_or_else(|e| panic!("{input}: {e:?}"));
            assert_eq!((remote.owner.as_str(), remote.repo.as_str()), ("o", "r"));
        }
        let remote = GithubRemote::parse("https://github.com/my.org/my_repo-2").unwrap();
        assert_eq!(remote.owner, "my.org");
        assert_eq!(remote.repo, "my_repo-2");
    }

    #[test]
    fn stores_the_address_as_given_with_the_scheme_in_lower_case() {
        let url = |input: &str| GithubRemote::parse(input).unwrap().url;
        assert_eq!(
            url("https://github.com/o/r.git"),
            "https://github.com/o/r.git"
        );
        assert_eq!(url("HTTPS://GitHub.com/o/r/"), "https://GitHub.com/o/r/");
        assert_eq!(url("git@github.com:o/r"), "git@github.com:o/r");
        assert_eq!(
            url("SSH://git@github.com/o/r.git"),
            "ssh://git@github.com/o/r.git"
        );
    }

    #[test]
    fn refuses_everything_else_with_a_sentence() {
        for input in REFUSED {
            let err = GithubRemote::parse(input).expect_err(input);
            assert!(
                err.message.starts_with("This address cannot be added: "),
                "{input}: {err:?}"
            );
            assert!(err.message.ends_with('.'), "{input}: {err:?}");
            assert_eq!(err.kind, crate::ErrorKind::GitFailed);
        }
    }

    #[test]
    fn neighbouring_addresses_are_refused_too() {
        for input in [
            " https://github.com/o/r",
            "https://github.com/o/r ",
            "https://github.com/o/r\n",
            "https://github.com/o/r%0a",
            "https://github.com/o/r#readme",
            "https://github.com:443/o/r",
            "https://github.com/o/r//",
            "https://github.com/o/%72",
            "https://github.com/o/r\u{202e}",
            "https://github.com/../r",
            "https://github.com/o/..",
            "https://github.com/o/.",
            "git@github.com:/o/r",
            "git@github.com:o/r/x",
            "git@github.com:o/r@x",
            "ssh://github.com/o/r",
            "ssh://u:p@github.com/o/r",
            "git@github.com.:o/r",
            "ext::sh -c touch% /tmp/x",
            "file:///github.com/o/r",
            "github.com:o/r",
            "https://github.com",
            "https://github.com/",
        ] {
            let err = GithubRemote::parse(input).expect_err(input);
            assert!(
                err.message.starts_with("This address cannot be added: "),
                "{input:?}: {err:?}"
            );
        }
    }

    #[test]
    fn a_user_name_or_password_is_never_repeated() {
        for input in [
            "https://u@github.com/o/r",
            "https://u:p@github.com/o/r",
            "https://ghp_abc@github.com/o/r",
            "ssh://u:p@github.com/o/r",
        ] {
            let err = GithubRemote::parse(input).expect_err(input);
            let shown = format!("{} {}", err.message, err.detail.as_deref().unwrap_or(""));
            for secret in ["ghp_abc", "u:p", "p@"] {
                assert!(!shown.contains(secret), "{input}: {shown}");
            }
        }
    }
}
