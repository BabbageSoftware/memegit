//! The addresses memegit opens on GitHub for a repository, a branch and a commit (design,
//! constraint 4), and the addresses a remote is added with. Each is built here from parts
//! already checked: the owner and the repository from a remote's address through the
//! address check (or GitHub's answer, re-checked), a branch name that passes
//! [`is_branch_name`], an object id of 40 or 64 hexadecimal digits. Anything else gives
//! `None`, and nothing is opened. Every path part is percent-encoded, a branch name part by
//! part between its `/`.

use super::pulls::GithubRepo;
use super::{is_login, is_repo_name};
use crate::is_branch_name;

/// Where every page opened lives.
const SITE: &str = "https://github.com";

/// `text` for an address: every byte but the unreserved characters (`A`–`Z`, `a`–`z`,
/// `0`–`9`, `-`, `.`, `_`, `~`) as `%XX`.
pub(crate) fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Whether `repo`'s two names have the shapes kept.
fn checked(repo: &GithubRepo) -> bool {
    is_login(&repo.owner) && is_repo_name(&repo.name)
}

/// `https://github.com/OWNER/REPO`.
pub fn repo_page(repo: &GithubRepo) -> Option<String> {
    checked(repo).then(|| format!("{SITE}/{}/{}", encode(&repo.owner), encode(&repo.name)))
}

/// `https://github.com/OWNER/REPO/tree/BRANCH`, each part of `branch` between `/`
/// percent-encoded; `None` unless `branch` is a valid branch name.
pub fn branch_page(repo: &GithubRepo, branch: &str) -> Option<String> {
    if !is_branch_name(branch) {
        return None;
    }
    let parts: Vec<String> = branch.split('/').map(encode).collect();
    Some(format!("{}/tree/{}", repo_page(repo)?, parts.join("/")))
}

/// `https://github.com/OWNER/REPO/commit/OID`; `None` unless `oid` is 40 or 64
/// hexadecimal digits. Written in lower case, as Git writes it.
pub fn commit_page(repo: &GithubRepo, oid: &str) -> Option<String> {
    let shaped = matches!(oid.len(), 40 | 64) && oid.bytes().all(|b| b.is_ascii_hexdigit());
    if !shaped {
        return None;
    }
    Some(format!(
        "{}/commit/{}",
        repo_page(repo)?,
        oid.to_ascii_lowercase()
    ))
}

/// The address a remote for `repo` is added with: SSH (`git@github.com:OWNER/REPO.git`)
/// when the app holds its own SSH key, else HTTPS (`https://github.com/OWNER/REPO.git`).
/// `None` unless both names have the shapes kept; both forms pass the address check.
pub fn remote_address(repo: &GithubRepo, ssh: bool) -> Option<String> {
    if !checked(repo) {
        return None;
    }
    Some(if ssh {
        format!("git@github.com:{}/{}.git", repo.owner, repo.name)
    } else {
        format!("{SITE}/{}/{}.git", repo.owner, repo.name)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::write::github_remote::GithubRemote;

    fn repo(owner: &str, name: &str) -> GithubRepo {
        GithubRepo {
            owner: owner.into(),
            name: name.into(),
        }
    }

    #[test]
    fn a_repository_page_is_built_from_checked_names_only() {
        assert_eq!(
            repo_page(&repo("octo-cat", "my.app_2")).as_deref(),
            Some("https://github.com/octo-cat/my.app_2")
        );
        for (owner, name) in [
            ("-o", "r"),
            ("o/x", "r"),
            ("o", ".."),
            ("o", "a/b"),
            ("o", "r?x"),
            ("o", ""),
            ("", "r"),
        ] {
            assert_eq!(repo_page(&repo(owner, name)), None, "{owner}/{name}");
        }
    }

    #[test]
    fn a_branch_is_percent_encoded_part_by_part() {
        let r = repo("o", "r");
        assert_eq!(
            branch_page(&r, "feature/x").as_deref(),
            Some("https://github.com/o/r/tree/feature/x")
        );
        assert_eq!(
            branch_page(&r, "fix/äö#1%&=+@x").as_deref(),
            Some("https://github.com/o/r/tree/fix/%C3%A4%C3%B6%231%25%26%3D%2B%40x")
        );
        assert_eq!(
            branch_page(&r, "a/b/c-d.e_f").as_deref(),
            Some("https://github.com/o/r/tree/a/b/c-d.e_f")
        );
        for bad in [
            "", "HEAD", "-x", "a..b", "a b", "a\n", "a//b", "/a", "a/", "a.lock", "a~b", "a^b",
            "refs/x", "a:b", "a\\b", "a?b", "a*b", "a[b", "@{x", "a/.b",
        ] {
            assert_eq!(branch_page(&r, bad), None, "{bad:?}");
        }
        assert_eq!(branch_page(&repo("-o", "r"), "main"), None);
    }

    #[test]
    fn a_commit_is_40_or_64_hex_digits() {
        let r = repo("o", "r");
        let sha1 = "0123456789abcdefABCDEF0123456789abcdef01";
        assert_eq!(
            commit_page(&r, sha1).as_deref(),
            Some("https://github.com/o/r/commit/0123456789abcdefabcdef0123456789abcdef01")
        );
        let sha256 = "a".repeat(64);
        assert_eq!(
            commit_page(&r, &sha256),
            Some(format!("https://github.com/o/r/commit/{sha256}"))
        );
        for bad in [
            "",
            "abc",
            &"a".repeat(39),
            &"a".repeat(41),
            &"a".repeat(63),
            &"a".repeat(65),
            &format!("{}g", "a".repeat(39)),
            &format!("{}/", "a".repeat(39)),
            &format!("{} ", "a".repeat(39)),
        ] {
            assert_eq!(commit_page(&r, bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_remote_address_is_ssh_with_the_apps_key_and_passes_the_address_check() {
        let r = repo("octo-me", "app.rs");
        let ssh = remote_address(&r, true).unwrap();
        let https = remote_address(&r, false).unwrap();
        assert_eq!(ssh, "git@github.com:octo-me/app.rs.git");
        assert_eq!(https, "https://github.com/octo-me/app.rs.git");
        for address in [ssh, https] {
            let parsed = GithubRemote::parse(&address).unwrap();
            assert_eq!(
                (parsed.owner.as_str(), parsed.repo.as_str()),
                ("octo-me", "app.rs")
            );
        }
        assert_eq!(remote_address(&repo("o", ".git"), false), None);
        assert_eq!(remote_address(&repo("o--x", "r"), true), None);
    }
}
