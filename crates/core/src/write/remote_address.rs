//! A remote's address as GitPerseus shows it and keeps it: never with a password or a token.
//!
//! The address is a value read from the configuration (untrusted). [`cut`] gives the text
//! a tip or a dialog shows, [`holds_secret_in`] says whether a setting may hold a password or a
//! token (then no step keeps it), and the operation log strips URL credentials with the
//! same reading ([`user_part`]). The interface's `splitUserInfo` reads the same way; the
//! table in `crates/core/tests/fixtures/remote_addresses.json` is pinned by both suites.
//!
//! The reading does not parse the authority:
//! - an address that begins with `/`, `./`, `../` or `~/` (or is exactly `~`) is a local
//!   path, and one with no
//!   `@` has no user part: shown whole, no secret;
//! - otherwise the user part runs from just after a scheme at the very start
//!   (`[A-Za-z][A-Za-z0-9+.-]*://`), or from the start, up to the LAST `@`. It is a
//!   sign-in name (no secret; [`cut`] keeps only the SSH user `git`) only when it is a
//!   plain name (`[A-Za-z0-9._-]+`) and the scheme is not HTTP(S) or FTP(S), where a
//!   token is often written as the user name. Any other user part is dropped whole and is
//!   a secret.
//!
//! What is shown is the scheme part, then everything after the last `@`: nothing from
//! before it survives. [`cut`] also takes the query and fragment off an address that holds
//! `://` ([`without_user`]), and [`holds_secret`] counts a query or fragment over HTTP(S)
//! or FTP(S).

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
    let local = ["/", "./", "../", "~/"]
        .iter()
        .any(|p| address.starts_with(p))
        || address == "~";
    if local {
        return None;
    }
    user_part_of_text(address)
}

/// [`user_part`] without the local-path test: for a word of running text (the log), which
/// is not one address.
pub(crate) fn user_part_of_text(address: &str) -> Option<(usize, usize, bool)> {
    let at = address.rfind('@')?;
    let scheme = scheme_len(address);
    let plain = is_plain_name(&address[scheme..at]);
    Some((scheme, at, plain && !is_web(&address[..scheme])))
}

/// `user` is a plain name: `[A-Za-z0-9._-]+`, not empty.
pub(crate) fn is_plain_name(user: &str) -> bool {
    !user.is_empty()
        && user
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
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
    let dropped = user_part(address)
        .filter(|&(scheme, at, name)| !(name && is_git_user(address, scheme, at)))
        .map(|(scheme, at, _)| (scheme, at));
    without_user(address, dropped, "")
}

/// `text` with the user part `text[scheme..at]` of `dropped` replaced by `marker`, and
/// the query and fragment taken off. The query is decided on the ORIGINAL text: when it
/// holds `://`, everything from the first `?` or `#` after that `://` goes; when that
/// `://` stood inside the dropped part (or is the scheme's), from the first `?` or `#`
/// after the last `@`. Without `://` the query is kept, as it always was.
pub(crate) fn without_user(text: &str, dropped: Option<(usize, usize)>, marker: &str) -> String {
    let first = text.find("://");
    let kept = match dropped {
        Some((scheme, at)) => {
            let rest = &text[at + 1..];
            if first.is_some_and(|p| p < at) {
                let query = rest.find(['?', '#']).unwrap_or(rest.len());
                return format!("{}{marker}{}", &text[..scheme], &rest[..query]);
            }
            format!("{}{marker}{rest}", &text[..scheme])
        }
        None => text.to_string(),
    };
    match kept.find("://") {
        Some(i) => {
            let rest = &kept[i + 3..];
            let query = rest.find(['?', '#']).unwrap_or(rest.len());
            format!("{}{}", &kept[..i + 3], &rest[..query])
        }
        None => kept,
    }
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
    /// `branch.<b>.merge` (a ref name), `remote.<n>.fetch` / `remote.<n>.push`
    /// (refspecs) and `remote.<n>.followRemoteHEAD` (`warn-if-not-<branch>`). A ref name holds no `:` and a refspec one at most, as its separator, so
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
            || (is(section, "remote")
                && (is(var, "fetch") || is(var, "push") || is(var, "followRemoteHEAD")));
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
    fn a_user_part_of_10000_characters_is_dropped_whole() {
        for sep in ["", "?", "#", "/", ":", "@", "["] {
            let user: String = format!("{sep}{}", "a:?#/@[".repeat(1_429))
                .chars()
                .take(10_000)
                .collect();
            let address = format!("https://{user}@host/x");
            // It returns, with the whole user part gone (no time bound: the reading is a
            // fixed number of `find`/`rfind` passes and one byte pass over the user part).
            assert!(holds_secret(&address));
            assert_eq!(cut(&address), "https://host/x");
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
        /// The index of the last `@`.
        pub(crate) at: usize,
        /// A query token appended to SUFFIX: its secret and SUFFIX without it.
        pub(crate) token: Option<(String, String)>,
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
                let token = g.chance(30).then(|| {
                    let secret = format!("Z9{}", g.pick(b"ABCDEFGHJKMNPQRSTUVWXYZ", 6, 6));
                    let form = ["?k=", "?a=1&k=", "#"][(g.next() % 3) as usize];
                    (secret, form)
                });
                let address = match &token {
                    Some((secret, form)) => format!("{scheme}{prefix}@{suffix}{form}{secret}"),
                    None => format!("{scheme}{prefix}@{suffix}"),
                };
                let mut read = read_by_hand(address);
                read.token = token.map(|(secret, _)| (secret, suffix));
                read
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
        let local = ["/", "./", "../", "~/"]
            .iter()
            .any(|p| address.starts_with(p))
            || address == "~";
        let plain = !user.is_empty()
            && user
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c));
        let web = ["http://", "https://", "ftp://", "ftps://"]
            .iter()
            .any(|w| scheme.eq_ignore_ascii_case(w));
        Generated {
            kept: local || (plain && !web),
            at,
            token: None,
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
            let without_user = cut_by_hand(&g, true);
            if g.kept {
                // A sign-in name or a local path: no secret; the name kept or dropped.
                assert!(!secret, "{:?}", g.address);
                assert!(
                    shown == cut_by_hand(&g, false) || shown == without_user,
                    "{:?}",
                    g.address
                );
                assert_token_hidden(&g, &shown);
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
            assert_token_hidden(&g, &shown);
            dropped += 1;
        }
        assert!(dropped > 10_000);
    }

    /// The query or fragment of `text` taken off: everything from its first `?` or `#`.
    pub(crate) fn unqueried(text: &str) -> &str {
        &text[..text.find(['?', '#']).unwrap_or(text.len())]
    }

    /// What `cut` gives for `g` by the rule written out here, with the user part dropped
    /// (`drop`, the marker `marker` in its place) or kept: the query and fragment are cut on
    /// the original text, after its first `://`; when that `://` stands before the last `@`,
    /// on what follows the last `@`.
    pub(crate) fn query_cut_by_hand(g: &Generated, drop: bool, marker: &str) -> String {
        let first = g.address.find("://");
        if drop && first.is_some_and(|p| p < g.at) {
            return format!("{}{marker}{}", g.scheme, unqueried(&g.after));
        }
        let kept = if drop {
            format!("{}{marker}{}", g.scheme, g.after)
        } else {
            g.address.clone()
        };
        match kept.find("://") {
            Some(i) => format!("{}{}", &kept[..i + 3], unqueried(&kept[i + 3..])),
            None => kept,
        }
    }

    fn cut_by_hand(g: &Generated, drop: bool) -> String {
        query_cut_by_hand(g, drop, "")
    }

    /// A query token appended to an address holding `://` never shows: no 3 characters of
    /// its secret, unless they are in the scheme part or in SUFFIX before the token.
    pub(crate) fn assert_token_hidden(g: &Generated, shown: &str) {
        if let Some((secret, before)) = &g.token
            && g.address.contains("://")
        {
            assert!(
                !shows_dropped(shown, secret, &g.scheme, before),
                "{:?} gave {shown:?}",
                g.address
            );
        }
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
            (
                "remote.origin.followRemoteHEAD",
                "warn-if-not-branch-a@b",
                false,
            ),
            (
                "remote.origin.followremotehead",
                "warn-if-not-dependabot/@types/node-20",
                false,
            ),
            ("remote.origin.followRemoteHEAD", "https://u:p@host/x", true),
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
