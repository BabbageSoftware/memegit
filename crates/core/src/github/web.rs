//! The addresses GitPerseus opens on GitHub, and the addresses a
//! remote is added with. A page is a [`GithubPage`]: a repository, a branch, a commit, a
//! pull request, or a repository's pull request list; or one of two pages about GitPerseus's
//! access: the OAuth App's page under the person's settings (where each organisation is
//! granted or asked for access) and an organisation's single sign-on page. [`GithubPage::address`] is the one
//! builder of their addresses, and [`encode`] the one encoder (the pull request requests
//! use it too). A page's parts are checked before it is built: the owner has a login's
//! shape and is not one of GitHub's own routes ([`RESERVED`]), the repository a repository
//! name's, a branch passes [`is_branch_name`], an object id is 40 or 64 hexadecimal digits,
//! a number is at least 1. Every path part is percent-encoded, a branch name part by part
//! between its `/`.
//!
//! [`GithubPage::parse`] is the opener's check: it reads an address back into a page,
//! checks every part, builds the page's address again and accepts only an address equal to
//! it byte for byte. The one page with a query is the sign-on page with GitHub's
//! authorization request ([`GithubPage::OrgSignOn`]); every other address with a `?` is
//! refused.

use super::pulls::GithubRepo;
use super::{GITHUB_CLIENT_ID, is_login, is_repo_name};
use crate::is_branch_name;

/// Where every page opened lives.
const SITE: &str = "https://github.com";

/// First path parts that are GitHub's own pages, not an owner's: never taken as an owner,
/// whatever their letter case.
pub const RESERVED: [&str; 28] = [
    "login",
    "logout",
    "settings",
    "orgs",
    "organizations",
    "sponsors",
    "apps",
    "marketplace",
    "account",
    "sessions",
    "session",
    "join",
    "new",
    "notifications",
    "codespaces",
    "enterprises",
    "users",
    "site",
    "about",
    "features",
    "pricing",
    "search",
    "explore",
    "topics",
    "collections",
    "dashboard",
    "pulls",
    "issues",
];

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

/// `text` with every `%XX` read back as its byte; `None` for a `%` not followed by two
/// hexadecimal digits, or bytes that are not UTF-8.
fn decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Whether `repo`'s two names have the shapes kept, and the owner is no route of GitHub's.
fn checked(repo: &GithubRepo) -> bool {
    is_login(&repo.owner)
        && !RESERVED.iter().any(|r| r.eq_ignore_ascii_case(&repo.owner))
        && is_repo_name(&repo.name)
}

/// The longest authorization request of GitHub's sign-on header that is kept (see
/// [`is_sign_on_request`]).
const MAX_SIGN_ON_REQUEST: usize = 512;

/// Where the OAuth App's page lives under the person's settings, before its client id.
const APP_ACCESS: &str = "settings/connections/applications";

/// Whether `id` may be put in the address of the OAuth App's page: not empty, ASCII letters
/// and digits only (GitHub's client ids are of that shape; anything else is no id of the
/// app's).
fn is_client_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Whether `value` may be kept as the sign-on page's `authorization_request`: 1 to
/// [`MAX_SIGN_ON_REQUEST`] bytes of `A`–`Z`, `a`–`z`, `0`–`9`, `-`, `_`, `.`, `~` and `%`,
/// each `%` followed by two hexadecimal digits. The value is GitHub's, untrusted: it is
/// only ever put back into the one address it came in, never shown or logged.
fn is_sign_on_request(value: &str) -> bool {
    let bytes = value.as_bytes();
    if !(1..=MAX_SIGN_ON_REQUEST).contains(&bytes.len()) {
        return false;
    }
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'%' {
            let hex = bytes.get(i + 1..i + 3);
            if !hex.is_some_and(|h| h.iter().all(u8::is_ascii_hexdigit)) {
                return false;
            }
            i += 3;
        } else if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            i += 1;
        } else {
            return false;
        }
    }
    true
}

/// A page on GitHub GitPerseus opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GithubPage {
    /// `https://github.com/OWNER/REPO`.
    Repo(GithubRepo),
    /// `…/tree/BRANCH`.
    Branch(GithubRepo, String),
    /// `…/commit/OID`.
    Commit(GithubRepo, String),
    /// `…/pull/N`.
    Pull(GithubRepo, u32),
    /// `…/pulls`: the repository's pull requests.
    Pulls(GithubRepo),
    /// `https://github.com/settings/connections/applications/CLIENT_ID`: GitPerseus's OAuth
    /// App under the person's settings, where each organisation has a Grant or Request
    /// button. The client id is the app's own ([`GITHUB_CLIENT_ID`]), never another.
    AppAccess,
    /// `https://github.com/orgs/ORG/sso`: organisation `org`'s single sign-on page, with
    /// `?authorization_request=VALUE` when GitHub handed over a request that passes
    /// [`is_sign_on_request`] (see [`sign_on_page`]).
    OrgSignOn {
        /// The organisation's login, of a login's shape.
        org: String,
        /// GitHub's authorization request, when one was handed over and kept.
        request: Option<String>,
    },
}

impl GithubPage {
    /// The repository a page of a repository belongs to; `None` for the two pages about
    /// GitPerseus's access.
    fn repo(&self) -> Option<&GithubRepo> {
        match self {
            GithubPage::Repo(r)
            | GithubPage::Branch(r, _)
            | GithubPage::Commit(r, _)
            | GithubPage::Pull(r, _)
            | GithubPage::Pulls(r) => Some(r),
            GithubPage::AppAccess | GithubPage::OrgSignOn { .. } => None,
        }
    }

    /// Whether every part has the shape kept.
    pub fn is_checked(&self) -> bool {
        match self {
            GithubPage::AppAccess => is_client_id(GITHUB_CLIENT_ID),
            GithubPage::OrgSignOn { org, request } => {
                is_login(org) && request.as_deref().is_none_or(is_sign_on_request)
            }
            GithubPage::Repo(_) | GithubPage::Pulls(_) => self.repo().is_some_and(checked),
            GithubPage::Branch(repo, branch) => checked(repo) && is_branch_name(branch),
            GithubPage::Commit(repo, oid) => {
                checked(repo)
                    && matches!(oid.len(), 40 | 64)
                    && oid.bytes().all(|b| b.is_ascii_hexdigit())
            }
            GithubPage::Pull(repo, number) => checked(repo) && *number >= 1,
        }
    }

    /// The page's address, built from its parts as they are (see [`GithubPage::is_checked`]
    /// for whether they are kept). An object id is written in lower case, as Git writes it.
    pub fn address(&self) -> String {
        let repo = match self {
            GithubPage::AppAccess => {
                return format!("{SITE}/{APP_ACCESS}/{}", encode(GITHUB_CLIENT_ID));
            }
            GithubPage::OrgSignOn { org, request } => {
                let page = format!("{SITE}/orgs/{}/sso", encode(org));
                return match request {
                    // Written as it is: only a value of bytes an address carries as they
                    // are is kept (`is_sign_on_request`, checked by `is_checked`).
                    Some(request) => format!("{page}?authorization_request={request}"),
                    None => page,
                };
            }
            GithubPage::Repo(r)
            | GithubPage::Branch(r, _)
            | GithubPage::Commit(r, _)
            | GithubPage::Pull(r, _)
            | GithubPage::Pulls(r) => r,
        };
        let base = format!("{SITE}/{}/{}", encode(&repo.owner), encode(&repo.name));
        match self {
            GithubPage::Repo(_) => base,
            GithubPage::Branch(_, branch) => {
                let parts: Vec<String> = branch.split('/').map(encode).collect();
                format!("{base}/tree/{}", parts.join("/"))
            }
            GithubPage::Commit(_, oid) => format!("{base}/commit/{}", oid.to_ascii_lowercase()),
            GithubPage::Pull(_, number) => format!("{base}/pull/{number}"),
            GithubPage::Pulls(_) => format!("{base}/pulls"),
            // Returned above.
            GithubPage::AppAccess | GithubPage::OrgSignOn { .. } => base,
        }
    }

    /// The page's address when every part is kept; `None` otherwise.
    pub fn checked_address(&self) -> Option<String> {
        self.is_checked().then(|| self.address())
    }

    /// The page `address` is, when it is exactly the address of a page whose parts are all
    /// kept: read back part by part (a branch's parts percent-decoded), checked, built
    /// again, and compared byte for byte. Anything else is `None`.
    pub fn parse(address: &str) -> Option<GithubPage> {
        let rest = address.strip_prefix(SITE)?.strip_prefix('/')?;
        // Only the sign-on page has a query; any other page's address rebuilt has none, so
        // one with a `?` is refused by the comparison at the end.
        let (path, query) = match rest.split_once('?') {
            Some((path, query)) => (path, Some(query)),
            None => (rest, None),
        };
        let parts: Vec<&str> = path.split('/').collect();
        let access = match (parts.as_slice(), query) {
            (["settings", "connections", "applications", _], None) => Some(GithubPage::AppAccess),
            (["orgs", org, "sso"], query) => Some(GithubPage::OrgSignOn {
                org: org.to_string(),
                request: match query {
                    None => None,
                    Some(q) => Some(q.strip_prefix("authorization_request=")?.to_string()),
                },
            }),
            _ => None,
        };
        if let Some(page) = access {
            return (page.checked_address()? == address).then_some(page);
        }
        let [owner, name, rest @ ..] = parts.as_slice() else {
            return None;
        };
        let repo = GithubRepo {
            owner: owner.to_string(),
            name: name.to_string(),
        };
        let page = match rest {
            [] => GithubPage::Repo(repo),
            ["pulls"] => GithubPage::Pulls(repo),
            ["pull", number] => GithubPage::Pull(repo, number.parse().ok()?),
            ["commit", oid] => GithubPage::Commit(repo, oid.to_string()),
            ["tree", branch @ ..] if !branch.is_empty() => {
                let decoded: Option<Vec<String>> = branch.iter().map(|p| decode(p)).collect();
                GithubPage::Branch(repo, decoded?.join("/"))
            }
            _ => return None,
        };
        (page.checked_address()? == address).then_some(page)
    }
}

/// The sign-on page to open for a `403` about a repository of owner `owner` that carried
/// GitHub's `X-GitHub-SSO` header `header`: the address the header names (`required;
/// url=ADDRESS`) only when it parses as exactly
/// `https://github.com/orgs/ORG/sso?authorization_request=VALUE` ([`GithubPage::parse`])
/// with `ORG` equal to `owner`, ASCII letter case aside; else the plain
/// `https://github.com/orgs/OWNER/sso`. `None` when not even that is a page GitPerseus builds
/// (an owner not of a login's shape). Nothing of the header is kept but what passed, and
/// none of it is shown or logged.
pub fn sign_on_page(header: Option<&str>, owner: &str) -> Option<GithubPage> {
    let from_header = header
        .and_then(|h| h.trim().strip_prefix("required;"))
        .and_then(|h| h.trim_start().strip_prefix("url="))
        .and_then(GithubPage::parse)
        .filter(|page| {
            matches!(page, GithubPage::OrgSignOn { org, request: Some(_) }
                if org.eq_ignore_ascii_case(owner))
        });
    from_header.or_else(|| {
        let plain = GithubPage::OrgSignOn {
            org: owner.to_string(),
            request: None,
        };
        plain.is_checked().then_some(plain)
    })
}

/// `https://github.com/OWNER/REPO`.
pub fn repo_page(repo: &GithubRepo) -> Option<String> {
    GithubPage::Repo(repo.clone()).checked_address()
}

/// `https://github.com/OWNER/REPO/tree/BRANCH`, each part of `branch` between `/`
/// percent-encoded; `None` unless `branch` is a valid branch name.
pub fn branch_page(repo: &GithubRepo, branch: &str) -> Option<String> {
    GithubPage::Branch(repo.clone(), branch.to_string()).checked_address()
}

/// `https://github.com/OWNER/REPO/commit/OID`; `None` unless `oid` is 40 or 64
/// hexadecimal digits.
pub fn commit_page(repo: &GithubRepo, oid: &str) -> Option<String> {
    GithubPage::Commit(repo.clone(), oid.to_string()).checked_address()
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

    #[test]
    fn each_page_the_core_builds_parses_back_to_itself() {
        let r = repo("octo-cat", "my.app_2");
        let oid = "0123456789abcdef0123456789abcdef01234567";
        for page in [
            GithubPage::Repo(r.clone()),
            GithubPage::Pulls(r.clone()),
            GithubPage::Pull(r.clone(), 1),
            GithubPage::Pull(r.clone(), 999_999_999),
            GithubPage::Pull(r.clone(), u32::MAX),
            GithubPage::Commit(r.clone(), oid.into()),
            GithubPage::Commit(r.clone(), "b".repeat(64)),
            GithubPage::Branch(r.clone(), "main".into()),
            GithubPage::Branch(r.clone(), "fix/äö#1%&=+@x".into()),
            GithubPage::Branch(r.clone(), "a/b.c/d-e_f".into()),
        ] {
            let address = page.checked_address().unwrap();
            assert_eq!(GithubPage::parse(&address), Some(page), "{address}");
        }
        assert_eq!(
            crate::github::pulls::page_address(&r, 7),
            "https://github.com/octo-cat/my.app_2/pull/7"
        );
    }

    #[test]
    fn an_address_that_is_not_exactly_a_built_page_does_not_parse() {
        for address in [
            // The review's examples: dot segments, encoded or not; GitHub's own routes.
            "https://github.com/o/r/tree/../../../settings/tokens",
            "https://github.com/o/r/tree/%2e%2e/%2e%2e/%2e%2e/login/device",
            "https://github.com/o/r/tree/%2E%2E/x",
            "https://github.com/o/r/tree/./x",
            "https://github.com/o/r/tree/a/%2e/b",
            "https://github.com/settings/tokens",
            "https://github.com/orgs/x",
            "https://github.com/sponsors/x",
            "https://github.com/apps/x",
            "https://github.com/marketplace/x",
            "https://github.com/login/device",
            "https://github.com/Login/device",
            "https://github.com/SETTINGS/tokens",
            "https://github.com/Pulls/x",
            // Not built that way.
            "",
            "https://github.com",
            "https://github.com/",
            "https://github.com/o",
            "https://github.com/o/",
            "https://github.com//r",
            "https://github.com/o//r",
            "https://github.com/o/r/",
            "https://github.com/o/r/tree",
            "https://github.com/o/r/tree/",
            "https://github.com/o/r/tree/a//b",
            "https://github.com/o/r/tree/a b",
            "https://github.com/o/r/tree/%41",
            "https://github.com/o/r/tree/%zz",
            "https://github.com/o/r/tree/%C3",
            "https://github.com/o/r/tree/a%2Fb",
            "https://github.com/o/r/tree/-x",
            "https://github.com/o/r:x",
            "https://github.com/%6F/r",
            "https://github.com/-o/r",
            "https://github.com/o/..",
            "https://github.com/o/r/pull/0",
            "https://github.com/o/r/pull/01",
            "https://github.com/o/r/pull/+1",
            "https://github.com/o/r/pull/4294967296",
            "https://github.com/o/r/pull/x",
            "https://github.com/o/r/pull/1/files",
            "https://github.com/o/r/pulls/1",
            "https://github.com/o/r/commit/abc",
            "https://github.com/o/r/commit/0123456789ABCDEF0123456789abcdef01234567",
            "https://github.com/o/r/settings",
            "https://github.com/o/r/blob/main/x",
            "http://github.com/o/r/pull/1",
            "https://github.com.evil.example/o/r/pull/1",
            "https://evil.example/o/r/pull/1",
            "-a https://github.com/o/r/pull/1",
            "https://github.com/o/r/pull/1 --args",
            "https://github.com/o/r/pull/1?x=1",
            "https://github.com/o/r/pull/1#x",
            "https://user@github.com/o/r/pull/1",
            "https://github.com/o/r/pull/1\n",
        ] {
            assert_eq!(GithubPage::parse(address), None, "{address:?}");
        }
    }

    #[test]
    fn the_app_access_page_is_the_apps_own_and_parses_back() {
        let address = GithubPage::AppAccess.checked_address().unwrap();
        assert_eq!(
            address,
            format!("https://github.com/settings/connections/applications/{GITHUB_CLIENT_ID}")
        );
        assert_eq!(GithubPage::parse(&address), Some(GithubPage::AppAccess));
        for other in [
            "https://github.com/settings/connections/applications/Ov23liOTHERid000000",
            "https://github.com/settings/connections/applications/",
            "https://github.com/settings/connections/applications",
            "http://github.com/settings/connections/applications/Ov23li8MhcuWBqNvqCry",
            "https://github.com/settings/connections/applications/Ov23li8MhcuWBqNvqCry/x",
            "https://github.com/settings/connections/applications/Ov23li8MhcuWBqNvqCry?x=1",
            "https://github.com/settings/connections/applications/Ov23li8MhcuWBqNvqCry#x",
            "https://github.com/settings/tokens",
        ] {
            assert_eq!(GithubPage::parse(other), None, "{other}");
        }
        assert!(is_client_id("Ov23li8MhcuWBqNvqCry"));
        for bad in ["", "a-b", "a/b", "a b", "a%41", "é"] {
            assert!(!is_client_id(bad), "{bad:?}");
        }
    }

    #[test]
    fn the_sign_on_page_is_built_checked_and_parses_back() {
        let plain = GithubPage::OrgSignOn {
            org: "acme-corp".into(),
            request: None,
        };
        assert_eq!(
            plain.checked_address().as_deref(),
            Some("https://github.com/orgs/acme-corp/sso")
        );
        let asked = GithubPage::OrgSignOn {
            org: "acme-corp".into(),
            request: Some("a1B2-c_d.e~f%2F".into()),
        };
        let address = asked.checked_address().unwrap();
        assert_eq!(
            address,
            "https://github.com/orgs/acme-corp/sso?authorization_request=a1B2-c_d.e~f%2F"
        );
        for page in [plain, asked] {
            let address = page.checked_address().unwrap();
            assert_eq!(GithubPage::parse(&address), Some(page), "{address}");
        }
        for (org, request) in [
            ("-acme", None),
            ("ac/me", None),
            ("", None),
            ("acme", Some("")),
            ("acme", Some("a b")),
            ("acme", Some("a&b=c")),
            ("acme", Some("a%zz")),
            ("acme", Some("a%2")),
        ] {
            let page = GithubPage::OrgSignOn {
                org: org.into(),
                request: request.map(String::from),
            };
            assert_eq!(page.checked_address(), None, "{org} {request:?}");
        }
        assert!(is_sign_on_request(&"a".repeat(512)));
        assert!(!is_sign_on_request(&"a".repeat(513)));
    }

    #[test]
    fn the_sign_on_header_is_used_only_when_it_is_exactly_the_owners_page() {
        let owner = "Acme";
        let good = "https://github.com/orgs/acme/sso?authorization_request=AbC123";
        assert_eq!(
            sign_on_page(Some(&format!("required; url={good}")), owner),
            Some(GithubPage::OrgSignOn {
                org: "acme".into(),
                request: Some("AbC123".into()),
            })
        );
        let plain = Some(GithubPage::OrgSignOn {
            org: owner.into(),
            request: None,
        });
        let long = format!(
            "required; url=https://github.com/orgs/acme/sso?authorization_request={}",
            "a".repeat(513)
        );
        for header in [
            None,
            Some(""),
            Some("partial-results; organizations=1,2"),
            Some("required"),
            Some("url=https://github.com/orgs/acme/sso?authorization_request=AbC123"),
            // Another host, another organisation, another scheme.
            Some("required; url=https://evil.example/orgs/acme/sso?authorization_request=A"),
            Some(
                "required; url=https://github.com.evil.example/orgs/acme/sso?authorization_request=A",
            ),
            Some("required; url=https://github.com/orgs/other/sso?authorization_request=A"),
            Some("required; url=http://github.com/orgs/acme/sso?authorization_request=A"),
            // An extra path, another query, a fragment, a byte not allowed.
            Some("required; url=https://github.com/orgs/acme/sso/x?authorization_request=A"),
            Some("required; url=https://github.com/orgs/acme/settings?authorization_request=A"),
            Some("required; url=https://github.com/orgs/acme/sso?return_to=/settings"),
            Some("required; url=https://github.com/orgs/acme/sso?authorization_request=A&x=1"),
            Some("required; url=https://github.com/orgs/acme/sso?authorization_request=A#x"),
            Some("required; url=https://github.com/orgs/acme/sso?authorization_request=A\\"),
            Some("required; url=https://github.com/orgs/acme/sso?authorization_request="),
            Some("required; url=https://github.com/orgs/acme/sso"),
            Some("required; url=https://user@github.com/orgs/acme/sso?authorization_request=A"),
            Some(long.as_str()),
        ] {
            assert_eq!(sign_on_page(header, owner), plain, "{header:?}");
        }
        assert_eq!(
            sign_on_page(Some(&format!("required; url={good}")), "-x"),
            None
        );
    }

    #[test]
    fn no_page_is_built_for_a_reserved_owner() {
        for owner in ["settings", "Login", "PULLS", "orgs"] {
            assert_eq!(repo_page(&repo(owner, "r")), None, "{owner}");
            assert_eq!(remote_address(&repo(owner, "r"), false), None, "{owner}");
        }
    }
}
