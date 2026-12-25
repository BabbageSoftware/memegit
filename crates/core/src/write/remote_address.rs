//! A remote's address as memegit shows it and keeps it: never with a password or a token.
//!
//! The address is a value read from the configuration (untrusted). [`cut`] gives the text
//! a tip or a dialog shows, [`holds_secret_in`] says whether a setting may hold a password or a
//! token (then no step keeps it), and the operation log strips URL credentials with the
//! same reading ([`user_part`]). The interface's `splitUserInfo` reads the same way; the
//! table in `crates/core/tests/fixtures/remote_addresses.json` is pinned by both suites.
//!
//! The reading does not parse the authority:
//! - an address that begins with `/`, `./`, `../` or `~` is a local path, and one with no
//!   `@` has no user part: shown whole, no secret;
//! - otherwise the user part runs from just after a scheme at the very start
//!   (`[A-Za-z][A-Za-z0-9+.-]*://`), or from the start, up to the LAST `@`. It is a
//!   sign-in name (no secret; [`cut`] keeps only the SSH user `git`) only when it is a
//!   plain name (`[A-Za-z0-9._-]+`) and the scheme is not HTTP(S) or FTP(S), where a
//!   token is often written as the user name. Any other user part is dropped whole and is
//!   a secret.
//!
//! What is shown is the scheme part, then everything after the last `@`: nothing from
//! before it survives. [`cut`] also takes the query and fragment off an address with a
//! scheme, and [`holds_secret`] counts a query or fragment over HTTP(S) or FTP(S).

/// The length of the scheme part (`scheme://`) at the very start of `text`, or 0.
pub(crate) fn scheme_len(text: &str) -> usize {
    let b = text.as_bytes();
    if !b.first().is_some_and(u8::is_ascii_alphabetic) {
        return 0;
    }
    let name = b
        .iter()
        .take_while(|c| c.is_ascii_alphanumeric() || b"+.-".contains(c))
        .count();
    if text[name..].starts_with("://") {
        name + 3
    } else {
        0
    }
}

/// The user part of `address`: the length of its scheme part, the index of the last `@`
/// (the user part is `address[scheme..at]`), and whether it is a sign-in name, which
/// holds no secret. `None`: a local path, or no `@`. See the module.
pub(crate) fn user_part(address: &str) -> Option<(usize, usize, bool)> {
    if ["/", "./", "../", "~"]
        .iter()
        .any(|p| address.starts_with(p))
    {
        return None;
    }
    let at = address.rfind('@')?;
    let scheme = scheme_len(address);
    let user = &address[scheme..at];
    let plain = !user.is_empty()
        && user
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c));
    Some((scheme, at, plain && !is_web(&address[..scheme])))
}

/// `scheme_part` (`scheme://`) is HTTP(S) or FTP(S), in any case.
fn is_web(scheme_part: &str) -> bool {
    ["http://", "https://", "ftp://", "ftps://"]
        .iter()
        .any(|w| scheme_part.eq_ignore_ascii_case(w))
}

/// `address` with the parts that may hold a user name, a password or a token taken out:
/// see the module.
pub(crate) fn cut(address: &str) -> String {
    let scheme = scheme_len(address);
    let kept = match user_part(address) {
        Some((_, at, name)) if !(name && is_git_user(address, scheme, at)) => {
            format!("{}{}", &address[..scheme], &address[at + 1..])
        }
        _ => address.to_string(),
    };
    if scheme == 0 {
        return kept;
    }
    let rest = &kept[scheme..];
    format!(
        "{}{}",
        &kept[..scheme],
        &rest[..rest.find(['?', '#']).unwrap_or(rest.len())]
    )
}

/// Whether [`cut`] takes a user-info part out of `address` (the user `git` it keeps
/// aside). Never says which user.
pub(crate) fn cut_drops_user(address: &str) -> bool {
    user_part(address).is_some_and(|(scheme, at, name)| !(name && is_git_user(address, scheme, at)))
}

/// What a configuration setting holds, for [`holds_secret_in`]: an address (and every
/// setting not named below), or a ref name or refspec.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingKind {
    /// `remote.<n>.url`, `remote.<n>.pushurl`, `branch.<b>.remote`, `branch.<b>.pushRemote`,
    /// `remote.pushDefault`, `remote.<n>.proxy` and every other setting: read as an
    /// address ([`holds_secret`]).
    Address,
    /// `branch.<b>.merge` (a ref name) and `remote.<n>.fetch` / `remote.<n>.push`
    /// (refspecs). A ref name holds no `:` and a refspec one at most, as its separator, so
    /// nothing Git accepts there is an address with credentials: such a value holds a
    /// secret only when it holds `://` with an `@` after it (junk that looks like one).
    Ref,
}

impl SettingKind {
    /// The kind of the setting named `key` (`section.subsection.var`, the section and the
    /// variable in any case, the subsection possibly holding dots). A key that cannot be
    /// classified is an address: the safe side.
    pub(crate) fn of(key: &str) -> Self {
        let Some((section, rest)) = key.split_once('.') else {
            return SettingKind::Address;
        };
        let Some((sub, var)) = rest.rsplit_once('.') else {
            return SettingKind::Address;
        };
        let is = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
        let refs = (is(section, "branch") && is(var, "merge"))
            || (is(section, "remote") && (is(var, "fetch") || is(var, "push")));
        if refs && !sub.is_empty() {
            SettingKind::Ref
        } else {
            SettingKind::Address
        }
    }
}

/// Whether `value`, a setting of kind `kind`, may hold a password or a token: see
/// [`SettingKind`]. The one question every caller asks.
pub(crate) fn holds_secret_in(kind: SettingKind, value: &str) -> bool {
    match kind {
        SettingKind::Address => holds_secret(value),
        SettingKind::Ref => value
            .find("://")
            .is_some_and(|i| value[i + 3..].contains('@')),
    }
}

/// [`holds_secret_in`] for the setting named `key` ([`SettingKind::of`]).
pub(crate) fn setting_holds_secret(key: &str, value: &str) -> bool {
    holds_secret_in(SettingKind::of(key), value)
}

/// Whether configuration value `value` may hold a password or a token: a user part that
/// is not a sign-in name (see the module), or a query or fragment over HTTP(S) or FTP(S).
fn holds_secret(value: &str) -> bool {
    let scheme = scheme_len(value);
    let web = is_web(&value[..scheme]);
    user_part(value).is_some_and(|(_, _, name)| !name)
        || (web && value[scheme..].contains(['?', '#']))
}

/// The user part `address[scheme..at]` is the plain SSH user `git`: of an `ssh://`
/// address, or of `git@host:path`.
fn is_git_user(address: &str, scheme: usize, at: usize) -> bool {
    &address[scheme..at] == "git" && (scheme == 0 || is_ssh_git_user(&address[..scheme - 3], "git"))
}

/// `user` is the plain SSH user `git` of an `ssh://` address (no password).
fn is_ssh_git_user(scheme: &str, user: &str) -> bool {
    user == "git"
        && matches!(
            scheme.to_ascii_lowercase().as_str(),
            "ssh" | "git+ssh" | "ssh+git"
        )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    fn cut_drops_user_says_when_cut_takes_out_a_user() {
        for (address, drops) in [
            ("deploy@example.com:r.git", true),
            ("ssh://deploy@example.com/r.git", true),
            ("https://ghp_x@github.com/o/r.git", true),
            ("git@github.com:o/r.git", false),
            ("ssh://git@github.com/o/r.git", false),
            ("https://github.com/o/r.git?x=1", false),
            ("/a/path/with@sign/r.git", false),
            ("https://github.com/o/r.git", false),
        ] {
            assert_eq!(cut_drops_user(address), drops, "{address}");
            // As `cut` does it.
            assert_eq!(
                cut(address) != address && address.contains('@'),
                drops,
                "{address}"
            );
        }
    }

    #[test]
    fn cut_takes_out_every_user_but_git_and_every_query() {
        for (address, shown) in [
            ("https://github.com/o/r.git", "https://github.com/o/r.git"),
            (
                "https://ghp_x@github.com/o/r.git",
                "https://github.com/o/r.git",
            ),
            (
                "https://u:p@github.com/o/r.git",
                "https://github.com/o/r.git",
            ),
            ("https://u:p@ss@github.com/o/r", "https://github.com/o/r"),
            ("https://github.com/o/r?t=x#f", "https://github.com/o/r"),
            ("https://u:p@github.com", "https://github.com"),
            (
                "ssh://git@github.com/o/r.git",
                "ssh://git@github.com/o/r.git",
            ),
            ("ssh://git:p@github.com/o/r.git", "ssh://github.com/o/r.git"),
            ("ssh://deploy@host/r.git", "ssh://host/r.git"),
            ("git@github.com:o/r.git", "git@github.com:o/r.git"),
            ("git:p@github.com:o/r.git", "github.com:o/r.git"),
            ("deploy@host:r.git", "host:r.git"),
            ("/srv/r.git", "/srv/r.git"),
        ] {
            assert_eq!(cut(address), shown, "{address}");
        }
    }

    /// One row of the table the interface's tests read too.
    #[derive(serde::Deserialize)]
    struct Case {
        address: String,
        cut: String,
        secret: bool,
        pw: Option<String>,
    }

    #[derive(serde::Deserialize)]
    struct Table {
        cases: Vec<Case>,
    }

    pub(crate) fn table_text() -> &'static str {
        include_str!("../../tests/fixtures/remote_addresses.json")
    }

    #[test]
    fn the_table_shared_with_the_interface() {
        let table: Table = serde_json::from_str(table_text()).unwrap();
        let mut wrong = Vec::new();
        for case in &table.cases {
            let (cut, secret) = (cut(&case.address), holds_secret(&case.address));
            if cut != case.cut || secret != case.secret {
                wrong.push(format!(
                    "{:?}: cut {cut:?} (want {:?}), holds_secret {secret} (want {})",
                    case.address, case.cut, case.secret
                ));
            }
            if let Some(pw) = &case.pw {
                assert!(!cut.contains(pw.as_str()), "{:?}", case.address);
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn a_user_part_of_10000_characters_is_read_in_linear_time() {
        for sep in ["", "?", "#", "/", ":", "@", "["] {
            let user: String = format!("{sep}{}", "a:?#/@[".repeat(1_429))
                .chars()
                .take(10_000)
                .collect();
            let address = format!("https://{user}@host/x");
            let start = std::time::Instant::now();
            let shown = cut(&address);
            assert!(holds_secret(&address));
            // Generous: a quadratic scan of 10,000 characters takes far longer.
            assert!(start.elapsed() < std::time::Duration::from_millis(200));
            assert_eq!(shown, "https://host/x");
        }
    }

    /// A small seeded generator (xorshift), so a failure names its case and repeats.
    pub(crate) struct Gen(u64);

    impl Gen {
        pub(crate) fn new(seed: u64) -> Self {
            Gen(seed)
        }
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn chance(&mut self, percent: u64) -> bool {
            self.next() % 100 < percent
        }
        pub(crate) fn pick(&mut self, chars: &[u8], min: usize, max: usize) -> String {
            let n = min + (self.next() as usize) % (max - min + 1);
            (0..n)
                .map(|_| chars[(self.next() as usize) % chars.len()] as char)
                .collect()
        }
    }

    /// One generated `PREFIX@SUFFIX`, read by the rule written out here, apart from the
    /// code: the address, its scheme part (`""` or `scheme://`), the user part (from after
    /// the scheme part to the last `@`), what follows the last `@`, and whether the address
    /// keeps its user part (a local path, or a plain name over a scheme that is not
    /// HTTP(S) or FTP(S)).
    pub(crate) struct Generated {
        pub(crate) address: String,
        pub(crate) scheme: String,
        pub(crate) user: String,
        pub(crate) after: String,
        pub(crate) kept: bool,
    }

    /// `count` addresses `[scheme://]PREFIX@SUFFIX`: PREFIX drawn from `chars` (or a plain
    /// name), SUFFIX from `chars` without `@`.
    pub(crate) fn generated(chars: &[u8], count: usize) -> Vec<Generated> {
        const PLAIN: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789._-";
        let suffix_chars: Vec<u8> = chars.iter().copied().filter(|&c| c != b'@').collect();
        let mut g = Gen::new(0x2026_1225);
        (0..count)
            .map(|_| {
                let scheme = if g.chance(30) {
                    String::new()
                } else {
                    let names = ["https", "http", "ssh", "ftp", "git+ssh", "file", "HTTPS"];
                    format!("{}://", names[(g.next() % 7) as usize])
                };
                let prefix = if g.chance(20) {
                    g.pick(PLAIN, 1, 8)
                } else {
                    g.pick(chars, 0, 14)
                };
                let suffix = g.pick(&suffix_chars, 0, 12);
                let address = format!("{scheme}{prefix}@{suffix}");
                read_by_hand(address)
            })
            .collect()
    }

    fn read_by_hand(address: String) -> Generated {
        let b = address.as_bytes();
        let mut end = 0;
        if b.first().is_some_and(u8::is_ascii_alphabetic) {
            end = b
                .iter()
                .take_while(|c| c.is_ascii_alphanumeric() || b"+.-".contains(c))
                .count();
        }
        let scheme_len = if end > 0 && address[end..].starts_with("://") {
            end + 3
        } else {
            0
        };
        let at = address.rfind('@').unwrap();
        let scheme = address[..scheme_len].to_string();
        let user = address[scheme_len..at].to_string();
        let after = address[at + 1..].to_string();
        let local = ["/", "./", "../", "~"]
            .iter()
            .any(|p| address.starts_with(p));
        let plain = !user.is_empty()
            && user
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c));
        let web = ["http://", "https://", "ftp://", "ftps://"]
            .iter()
            .any(|w| scheme.eq_ignore_ascii_case(w));
        Generated {
            kept: local || (plain && !web),
            address,
            scheme,
            user,
            after,
        }
    }

    /// Whether some 3-character window of `dropped` shows in `shown` and is in neither
    /// `scheme` nor `after`, nor made where they meet (the last two characters of the one
    /// and the first two of the other): then something of the dropped part is shown.
    pub(crate) fn shows_dropped(shown: &str, dropped: &str, scheme: &str, after: &str) -> bool {
        let tail: String = scheme
            .chars()
            .rev()
            .take(2)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        let joint = format!("{tail}{}", after.chars().take(2).collect::<String>());
        let chars: Vec<char> = dropped.chars().collect();
        chars.windows(3).any(|w| {
            let w: String = w.iter().collect();
            shown.contains(&w) && !scheme.contains(&w) && !after.contains(&w) && !joint.contains(&w)
        })
    }

    /// Every printable ASCII character, the space included; `@/?#:[]` weighted up.
    pub(crate) fn printable() -> Vec<u8> {
        let mut chars = b"@/?#:[]@/?#:[]".to_vec();
        chars.extend(0x20u8..0x7f);
        chars
    }

    #[test]
    fn a_generated_user_part_is_dropped_whole() {
        let mut dropped = 0;
        for g in generated(&printable(), 20_000) {
            let (shown, secret) = (cut(&g.address), holds_secret(&g.address));
            // The query and fragment come off when there is a scheme.
            let unqueried = |text: &str| {
                if g.scheme.is_empty() {
                    return text.to_string();
                }
                let rest = &text[g.scheme.len()..];
                format!(
                    "{}{}",
                    g.scheme,
                    &rest[..rest.find(['?', '#']).unwrap_or(rest.len())]
                )
            };
            let without_user = unqueried(&format!("{}{}", g.scheme, g.after));
            if g.kept {
                // A sign-in name or a local path: no secret; the name kept or dropped.
                assert!(!secret, "{:?}", g.address);
                assert!(
                    shown == unqueried(&g.address) || shown == without_user,
                    "{:?}",
                    g.address
                );
                continue;
            }
            // (a) exactly the scheme part and what follows the last `@`.
            assert_eq!(shown, without_user, "{:?}", g.address);
            assert!(secret, "{:?}", g.address);
            // (b) no 3 characters of the dropped part.
            assert!(
                !shows_dropped(&shown, &g.user, &g.scheme, &g.after),
                "{:?}",
                g.address
            );
            dropped += 1;
        }
        assert!(dropped > 10_000);
    }

    #[test]
    fn a_ref_valued_setting_holds_a_secret_only_when_it_looks_like_an_address_with_a_user() {
        for (key, value, secret) in [
            ("branch.main.merge", "refs/heads/a@b", false),
            (
                "branch.dependabot/npm_and_yarn/@types/node-20.merge",
                "refs/heads/dependabot/npm_and_yarn/@types/node-20",
                false,
            ),
            ("branch.v1.2.MERGE", "refs/heads/x@y", false),
            (
                "remote.origin.fetch",
                "+refs/heads/a@b:refs/remotes/origin/a@b",
                false,
            ),
            (
                "remote.my.fork.push",
                "refs/heads/a@b:refs/heads/a@b",
                false,
            ),
            ("branch.main.merge", "https://u:p@host/x", true),
            (
                "remote.origin.fetch",
                "+refs/heads/*:https://u:p@host/x",
                true,
            ),
            ("remote.origin.push", "ssh://git@host/x", true),
            // Address-valued and every other setting: read as an address.
            ("remote.origin.proxy", "user:pass@proxy:8080", true),
            ("remote.origin.url", "https://u:p@host/x", true),
            ("remote.origin.url", "https://host/a@b", true),
            ("branch.main.remote", "https://u@host/x", true),
            ("branch.main.pushRemote", "u:p@host:x", true),
            ("remote.pushDefault", "u:p@host:x", true),
            ("remote.origin.url", "git@github.com:o/r.git", false),
            // A key that cannot be classified is read as an address (the safe side).
            ("merge", "refs/heads/a@b", true),
            ("branch.merge", "refs/heads/a@b", true),
            ("remote.fetch", "refs/heads/a@b", true),
            ("core.fetch", "refs/heads/a@b", true),
        ] {
            assert_eq!(setting_holds_secret(key, value), secret, "{key} = {value}");
        }
    }

    #[test]
    fn secrets_are_told_from_ssh_users() {
        for value in [
            "https://ghp_x@github.com/o/r.git",
            "https://u:p@github.com/o/r.git",
            "HTTPS://u@github.com/o/r",
            "https://github.com/o/r?private_token=x",
            "http://proxy.example/x#t",
            "ssh://git:p@github.com/o/r.git",
            "git:p@github.com:o/r.git",
            "socks5://u:p@proxy:1080",
        ] {
            assert!(holds_secret(value), "{value}");
        }
        for value in [
            "https://github.com/o/r.git",
            "ssh://git@github.com/o/r.git",
            "ssh://deploy@host/r.git",
            "git@github.com:o/r.git",
            "deploy@host:r.git",
            "+refs/heads/*:refs/remotes/origin/*",
            "--no-tags",
            "/srv/r.git",
        ] {
            assert!(!holds_secret(value), "{value}");
        }
    }
}
