//! The gate an address passes before it is added as a remote: GitHub only, for now.
//!
//! Accepted, exactly: `https://github.com/OWNER/REPO`, `git@github.com:OWNER/REPO` and
//! `ssh://git@github.com/OWNER/REPO`, each with an optional `.git` and an optional
//! trailing `/`; the host in any letter case; `OWNER` and `REPO` of letters, digits, `.`,
//! `_` and `-`: `OWNER` not starting with `.` or `-`, `REPO` by the rule GitHub's
//! repository picker uses too ([`is_repo_name`]): not starting with `-`, not `.`, `..`
//! or `.git`, at most 100 characters.
//!
//! The address first passes [`CloneUrl::parse`], so everything the clone gate refuses
//! (a leading `-`, control characters, `<transport>::`, a password closed after the host)
//! is refused here too. Then: another host, an SSH host alias, `http://`, `git://` and
//! `file://`, a user name or password in an `https://` address, a user other than `git`
//! in an SSH address, a password anywhere, a port, a query or fragment, and any path
//! that is not exactly owner and repository. No refusal repeats the address, so a token
//! pasted into it reaches no message.

use crate::Result;
use crate::github::is_repo_name;
use crate::github::pulls::GithubRepo;
use crate::write::clone_url::CloneUrl;
use crate::write::history_ops::refused;

/// What every refusal starts with.
const REFUSAL: &str = "This address cannot be added: ";

/// What the clone gate's refusals start with; replaced by [`REFUSAL`].
const CLONE_REFUSAL: &str = "This address cannot be cloned: ";

/// The one host accepted, in any letter case.
const HOST: &str = "github.com";

/// The path's rule.
const PATH: &str = "its path must be exactly OWNER/REPO: letters, digits, \".\", \"_\" and \
                    \"-\", the owner not starting with \".\" or \"-\", the repository not \
                    starting with \"-\" and not \".\", \"..\" or \".git\", with an optional .git.";

/// Another host, a host alias's look-alike, or a local path.
const OTHER_HOST: &str = "only addresses on github.com can be added for now.";

/// An `@` where only `git@` belongs.
const AT: &str = "an \"@\" is accepted only in git@github.com:OWNER/REPO or \
                  ssh://git@github.com/OWNER/REPO. A password or token never needs to be in \
                  the address: Git asks for it when it is needed.";

/// A user name that is not one.
const USER: &str = "the only user name accepted is git, in git@github.com:OWNER/REPO or \
                    ssh://git@github.com/OWNER/REPO.";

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
        // `git@github.com:-o/r`: the clone gate does not take it for an SSH address, and
        // its sentence would list the forms, this one among them. Another `x:-y` is of no
        // GitHub form: the forms sentence, from below (B180).
        if !input.contains("://")
            && let Some((head, path)) = input.split_once(':')
            && path.starts_with('-')
            && head
                .strip_prefix("git@")
                .is_some_and(|host| host.eq_ignore_ascii_case(HOST))
        {
            return Err(bad(PATH));
        }
        let checked = CloneUrl::parse(input).map_err(|e| {
            let why = e.message.strip_prefix(CLONE_REFUSAL).unwrap_or(&e.message);
            bad(clone_reason(why))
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
            return Err(bad(OTHER_HOST));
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
        let (owner, repo) = owner_and_repo(path).ok_or_else(|| bad(PATH))?;
        Ok(GithubRemote {
            owner: owner.to_string(),
            repo: repo.to_string(),
            url: url.to_string(),
        })
    }
}

/// The owner and repository of `address` (a remote's stored address) when it passes
/// [`GithubRemote::parse`], the check a remote is added with; `None` otherwise. Nothing
/// else of the address is kept: an address the check refuses (one holding a password or a
/// token included) gives nothing.
pub(crate) fn github_repo_of(address: &str) -> Option<GithubRepo> {
    let remote = GithubRemote::parse(address).ok()?;
    Some(GithubRepo {
        owner: remote.owner,
        name: remote.repo,
    })
}

/// The reason for a refusal of the clone gate, as this gate gives it: the gate's own
/// reason when it fits adding a GitHub remote, else a sentence of this gate. None speaks
/// of cloning, and none suggests writing an escape or a port, which are refused here.
fn clone_reason(why: &str) -> &str {
    const KEPT: [&str; 5] = [
        "it is empty.",
        "it starts with ",
        "it contains a line break",
        "it starts or ends with a space.",
        "addresses of the form ",
    ];
    if KEPT.iter().any(|kept| why.starts_with(kept)) {
        why
    } else if why.contains("\"@\"") {
        AT
    } else if why.starts_with("a file:// address") || why.starts_with("its host must") {
        OTHER_HOST
    } else if why.starts_with("its user name must") {
        USER
    } else {
        FORMS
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
    Err(OTHER_HOST)
}

/// `OWNER/REPO`, with an optional `/` and then an optional `.git` taken off the end.
fn owner_and_repo(path: &str) -> Option<(&str, &str)> {
    let path = path.strip_suffix('/').unwrap_or(path);
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, repo) = path.split_once('/')?;
    (is_part(owner) && is_repo_name(repo)).then_some((owner, repo))
}

/// An owner: letters, digits, `.`, `_` and `-`; not empty, not starting with `.` or `-`
/// (so never `.`, `..` or `.git`).
fn is_part(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(['.', '-'])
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
    fn github_repo_of_reads_what_the_check_accepts_and_nothing_else() {
        for input in ACCEPTED {
            let repo = github_repo_of(input).unwrap_or_else(|| panic!("{input}"));
            assert_eq!((repo.owner.as_str(), repo.name.as_str()), ("o", "r"));
        }
        for input in REFUSED {
            assert_eq!(github_repo_of(input), None, "{input}");
        }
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

    /// Refuses `input`, with a sentence that repeats none of `secrets`; the sentence.
    fn refusal(input: &str, secrets: &[&str]) -> String {
        let err = GithubRemote::parse(input).expect_err(input);
        assert!(err.message.starts_with(REFUSAL), "{input:?}: {err:?}");
        assert!(err.message.ends_with('.'), "{input:?}: {err:?}");
        assert_eq!(err.detail, None, "{input:?}");
        for secret in secrets {
            assert!(
                !err.message.contains(secret),
                "{input:?}: {secret} in {err:?}"
            );
        }
        err.message
    }

    #[test]
    fn host_confusion_is_refused_without_repeating_a_secret() {
        let cases: [(&str, &[&str]); 32] = [
            ("https://github.com@evil.example/o/r", &["evil"]),
            ("https://github.com:443@evil.example/o/r", &["evil", "443@"]),
            ("https://github.com.evil.example/o/r", &["evil"]),
            ("https://evil.example/github.com/o/r", &["evil"]),
            ("https://github.com%2f@evil.example/o/r", &["evil", "%2f"]),
            ("https://GITHUB.COM./o/r", &[]),
            ("https://github.com./o/r", &[]),
            ("git@github.com.:o/r", &[]),
            ("ssh://git@github.com./o/r", &[]),
            ("https://g\u{456}thub.com/o/r", &[]),
            ("https://xn--gthub-n4a.com/o/r", &["xn--"]),
            ("git@github.com.evil.example:o/r", &["evil"]),
            ("ssh://git@github.com@evil.example/o/r", &["evil"]),
            ("git@github.com:/o/r", &[]),
            ("git@github.com:o/r/../../x", &[]),
            ("https://github.com/o/%2e%2e", &[]),
            ("https://github.com/o%2fr/x", &[]),
            ("https://github.com/o/r%2f..", &[]),
            ("https://github.com/o\\r", &[]),
            ("https://github.com/o/\"r", &[]),
            ("https://github.com/o/r]", &[]),
            ("ssh://git@[::1]/o/r", &[]),
            ("https://:zq9@github.com/o/r", &["zq9"]),
            ("https://ghp_zq9:@github.com/o/r", &["ghp_zq9"]),
            ("ssh://:zq9@github.com/o/r", &["zq9"]),
            ("git:zq9@github.com:o/r", &["zq9"]),
            ("https://u:p@ss@github.com/o/r", &["u:p", "p@ss", "ss@"]),
            ("https://u:p/x@github.com/o/r", &["u:p", "p/x"]),
            ("https://github.com/o/r@zq9", &["zq9"]),
            ("git@github.com:o/r@zq9", &["zq9"]),
            ("ssh://git:zq9@github.com/o/r", &["zq9"]),
            ("https://ghp_abc@github.com/o/r", &["ghp_abc"]),
        ];
        for (input, secrets) in cases {
            refusal(input, secrets);
        }
    }

    const PATH: &str = "This address cannot be added: its path must be exactly OWNER/REPO: \
                        letters, digits, \".\", \"_\" and \"-\", the owner not starting with \
                        \".\" or \"-\", the repository not starting with \"-\" and not \".\", \
                        \"..\" or \".git\", with an optional .git.";

    #[test]
    fn a_repository_starting_with_a_dot_is_accepted_in_every_form() {
        for input in [
            "https://github.com/o/.github",
            "https://github.com/o/.github.git",
            "https://github.com/o/.github/",
            "git@github.com:o/.github",
            "git@github.com:o/.github.git",
            "ssh://git@github.com/o/.github.git",
            "ssh://git@github.com/o/.github",
        ] {
            let remote = GithubRemote::parse(input).unwrap_or_else(|e| panic!("{input}: {e:?}"));
            assert_eq!(
                (remote.owner.as_str(), remote.repo.as_str()),
                ("o", ".github")
            );
        }
        // `.git` is the suffix, the name before it is kept whole.
        let remote = GithubRemote::parse("git@github.com:o/.r.git").unwrap();
        assert_eq!(remote.repo, ".r");
    }

    #[test]
    fn an_owner_starting_with_a_dot_or_dash_or_a_repository_starting_with_a_dash_is_refused() {
        for input in [
            "https://github.com/-o/r",
            "https://github.com/o/-r",
            "https://github.com/.o/r",
            "ssh://git@github.com/-o/r",
            "ssh://git@github.com/o/-r.git",
            "git@github.com:-o/r",
            "git@github.com:o/-r",
            "git@github.com:.o/r",
            "https://github.com/o/.git",
            "https://github.com/o/.git.git",
            "git@github.com:o/.git.git",
            "https://github.com/o/r/.git",
            "https://github.com/o/...git",
        ] {
            assert_eq!(refusal(input, &[]), PATH, "{input:?}");
        }
        let long = format!("https://github.com/o/{}", "r".repeat(101));
        assert_eq!(refusal(&long, &[]), PATH);
    }

    #[test]
    fn a_trailing_dot_on_the_host_is_refused() {
        for input in [
            "https://github.com./o/r",
            "git@github.com.:o/r",
            "ssh://git@github.com./o/r",
        ] {
            assert_eq!(
                refusal(input, &[]),
                "This address cannot be added: only addresses on github.com can be added for now."
            );
        }
    }

    /// B180: the "@" and user-name refusals name both SSH forms accepted; `x:-y`, an
    /// address of no GitHub form, gets the forms sentence, not the path's.
    #[test]
    fn the_at_and_user_refusals_name_both_ssh_forms_and_a_dash_path_elsewhere_gets_the_forms() {
        let both = "git@github.com:OWNER/REPO or ssh://git@github.com/OWNER/REPO";
        for input in [
            "https://github.com/o/r@x",
            "git@github.com:o/r@x",
            "ssh://-u@github.com/o/r",
        ] {
            let said = refusal(input, &[]);
            assert!(said.contains(both), "{input:?}: {said}");
        }
        assert_eq!(
            refusal("x:-y", &[]),
            format!("{REFUSAL}{FORMS}"),
            "an address of no GitHub form"
        );
        assert_eq!(refusal("git@github.com:-o/r", &[]), PATH);
        assert_eq!(refusal("git@GitHub.com:-o/r", &[]), PATH);
    }

    #[test]
    fn no_reason_speaks_of_cloning_or_of_writing_an_escape() {
        for input in [
            "https://github.com/o/r@x",
            "https://u:p/x@github.com/o/r",
            "git@github.com:o/r@x",
            "file:///x@y",
            "file://host/x",
            "file:x",
            "https://bad_host!/o/r",
            "https://-host/o/r",
            "https://b%ad@github.com/o/r",
            "ftp://github.com/o/r",
            "git@github.com:-o/r",
            "a",
            "",
            "-x",
            " https://github.com/o/r",
            "https://github.com/o/r\t",
            "ext::sh",
            "https://[::1/o/r",
        ] {
            let message = refusal(input, &[]);
            let lower = message.to_lowercase();
            assert!(!lower.contains("clon"), "{input:?}: {message}");
            assert!(!message.contains("%40"), "{input:?}: {message}");
            assert!(!message.contains(" port"), "{input:?}: {message}");
            assert!(!message.contains("file://"), "{input:?}: {message}");
        }
    }
}
