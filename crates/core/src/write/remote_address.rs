//! A remote's address as memegit shows it and keeps it: never with a password or a token.
//!
//! The address is a value read from the configuration (untrusted). [`cut`] gives the text
//! a tip or a dialog shows: the user-info part taken out of a `scheme://` address unless
//! it is exactly the SSH user `git`, the user-info part taken out of a `user@host:path`
//! address unless it is exactly `git`, and the query and fragment taken off an address
//! with a scheme. [`holds_secret`] says whether a value may hold a password or a token, in
//! which case no step keeps it. The operation log strips URL credentials with the same
//! reading ([`user_part`]), so the screen, a step's record and the log never disagree.
//!
//! The one reading (the interface's `splitUserInfo` reads the same way; the table in
//! `crates/core/tests/fixtures/remote_addresses.json` is pinned by both test suites):
//! where two readings of an address disagree, the one that hides more wins.
//! - `scheme://`: if the authority (up to the first `/`, `?` or `#`) holds an `@`, the user
//!   part ends at the last `@` before the first `/` (or the end): the authority's last, or
//!   one past a `?` or `#` in a password, which hides more. Otherwise, if a `:` stands before the first `/` (or the end)
//!   and before the address's last `@`, and it is neither a port (the authority's last `:`,
//!   followed by 1 to 5 digits that end the authority) nor inside a leading IPv6 literal
//!   (`[` hex digits, `:` and `.` `]`, then nothing or a port), everything up to the
//!   address's last `@` is a user part whose password holds `/`, `?` or `#`: it is
//!   dropped whole and the address holds a secret.
//! - `user@host:path`: the user part ends at the last `@` before the first `/`. Otherwise,
//!   if a `:` stands before the first `/` and the address's last `@` is followed by
//!   `host:` (a `:` before any `/`), everything up to that `@` is a user part whose
//!   password holds `/`, dropped whole.

/// Where the user part of `rest` (an address after its `scheme://`) ends: the index of
/// its closing `@`, and whether it is read only by the reading that hides more (then it
/// is dropped whole and is a secret). `None`: no user part. See the module.
pub(crate) fn user_part(rest: &str) -> Option<(usize, bool)> {
    let authority_len = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let slash = rest.find('/').unwrap_or(rest.len());
    if let Some(at) = rest[..authority_len].rfind('@') {
        // An `@` past a `?` or `#` but before the first `/` hides more: it ends the part.
        return Some((rest[..slash].rfind('@').unwrap_or(at), false));
    }
    let last_at = rest.rfind('@')?;
    let region = slash.min(last_at);
    let authority = &rest[..authority_len];
    // The port's `:`: the authority's last, followed by 1 to 5 digits that end it.
    let port = authority
        .rfind(':')
        .filter(|&c| is_port(&authority[c + 1..]));
    // A leading IPv6 literal's `]`, when the authority is one (with or without a port).
    let ipv6_end = authority.strip_prefix('[').and_then(|inner| {
        let close = inner.find(']')?;
        let literal = inner[..close]
            .bytes()
            .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.');
        let after = &inner[close + 1..];
        let after_ok = after.is_empty() || after.strip_prefix(':').is_some_and(is_port);
        (literal && after_ok).then_some(close + 1)
    });
    let secret_colon = rest[..region]
        .match_indices(':')
        .any(|(c, _)| Some(c) != port && ipv6_end.is_none_or(|end| c > end));
    secret_colon.then_some((last_at, true))
}

/// Where the user part of `user@host:path` address `address` ends, as [`user_part`] does
/// for an address with a scheme. See the module.
fn scp_user_part(address: &str) -> Option<(usize, bool)> {
    let head_len = address.find('/').unwrap_or(address.len());
    if let Some(at) = address[..head_len].rfind('@') {
        return Some((at, false));
    }
    let last_at = address.rfind('@')?;
    let host = &address[last_at + 1..];
    let host_colon = host
        .find(':')
        .is_some_and(|c| host.find('/').is_none_or(|s| c < s));
    (address[..head_len].contains(':') && host_colon).then_some((last_at, true))
}

/// 1 to 5 ASCII digits and nothing else.
fn is_port(text: &str) -> bool {
    (1..=5).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())
}

/// `address` with the parts that may hold a user name, a password or a token taken out:
/// see the module.
pub(crate) fn cut(address: &str) -> String {
    if let Some(at) = address.find("://") {
        let (scheme, rest) = (&address[..at], &address[at + 3..]);
        // After the user part, unless it is the user `git` of an SSH address.
        let rest = match user_part(rest) {
            Some((user_end, whole)) if whole || !is_ssh_git_user(scheme, &rest[..user_end]) => {
                &rest[user_end + 1..]
            }
            _ => rest,
        };
        let kept = &rest[..rest.find(['?', '#']).unwrap_or(rest.len())];
        return format!("{scheme}://{kept}");
    }
    match scp_user_part(address) {
        Some((user_end, whole)) if whole || &address[..user_end] != "git" => {
            address[user_end + 1..].to_string()
        }
        _ => address.to_string(),
    }
}

/// Whether [`cut`] takes a user-info part out of `address` (the user `git` it keeps
/// aside). Never says which user.
pub(crate) fn cut_drops_user(address: &str) -> bool {
    if let Some(at) = address.find("://") {
        let (scheme, rest) = (&address[..at], &address[at + 3..]);
        return user_part(rest)
            .is_some_and(|(user_end, whole)| whole || !is_ssh_git_user(scheme, &rest[..user_end]));
    }
    scp_user_part(address).is_some_and(|(user_end, whole)| whole || &address[..user_end] != "git")
}

/// Whether configuration value `value` may hold a password or a token: a `scheme://`
/// address with a password (a user part read only by the reading that hides more counts
/// as one), with any user-info part over HTTP(S) or FTP(S) (a token can stand alone as
/// the user name), or with a query or fragment over HTTP(S); a `user:password@host:path`
/// address. A value [`cut`] leaves whole and the SSH users of `ssh://user@host/…` and
/// `user@host:path` are not taken as secrets.
pub(crate) fn holds_secret(value: &str) -> bool {
    if let Some(at) = value.find("://") {
        let (scheme, rest) = (value[..at].to_ascii_lowercase(), &value[at + 3..]);
        let tail = &rest[rest.find(['/', '?', '#']).unwrap_or(rest.len())..];
        let web = matches!(scheme.as_str(), "http" | "https" | "ftp" | "ftps");
        return match user_part(rest) {
            Some((user_end, whole)) => whole || web || rest[..user_end].contains(':'),
            None => false,
        } || (web && tail.contains(['?', '#']));
    }
    scp_user_part(value).is_some_and(|(user_end, whole)| whole || value[..user_end].contains(':'))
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
    fn a_password_of_10000_characters_is_read_in_linear_time() {
        for sep in ["", "?", "#", "/", ":", "@"] {
            let pw: String = format!("{sep}{}", "a:?#/@".repeat(1_667))
                .chars()
                .take(10_000)
                .collect();
            let address = format!("https://u:{pw}@host/x");
            let start = std::time::Instant::now();
            let shown = cut(&address);
            assert!(holds_secret(&address));
            // Generous: a quadratic scan of 10,000 characters takes far longer.
            assert!(start.elapsed() < std::time::Duration::from_millis(200));
            assert!(!shown.contains(&pw));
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
        pub(crate) fn pick(&mut self, chars: &[u8], min: usize, max: usize) -> String {
            let n = min + (self.next() as usize) % (max - min + 1);
            (0..n)
                .map(|_| chars[(self.next() as usize) % chars.len()] as char)
                .collect()
        }
    }

    /// `scheme://USER:PASS@HOST/PATH` with PASS of at least 3 characters drawn from
    /// `printable`, skipping the accepted limit (an all-digit password of at most five
    /// digits that ends the authority) and a PASS found in the rest: each address, with its
    /// PASS.
    pub(crate) fn generated(printable: &[u8], count: usize) -> Vec<(String, String)> {
        const ALNUM: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
        let mut g = Gen::new(0x2026_1225);
        let mut out = Vec::new();
        for _ in 0..count {
            let scheme = ["https", "http", "ssh", "ftp", "git+ssh"][(g.next() % 5) as usize];
            let user = g.pick(ALNUM, 1, 6);
            let host = g.pick(ALNUM, 1, 8);
            let path = g.pick(b"abcdefghijklmnopqrstuvwxyz0123456789/.", 0, 8);
            let pass = g.pick(printable, 3, 12);
            let digits = pass.bytes().take_while(u8::is_ascii_digit).count();
            if (1..=5).contains(&digits)
                && matches!(pass.as_bytes().get(digits), None | Some(b'/' | b'?' | b'#'))
            {
                continue;
            }
            let rest = format!("{scheme}://{user}@{host}/{path} {scheme}://{host}/{path}");
            if rest.contains(&pass) {
                continue;
            }
            out.push((format!("{scheme}://{user}:{pass}@{host}/{path}"), pass));
        }
        out
    }

    #[test]
    fn a_generated_password_is_never_shown() {
        // Printable ASCII, the space included; `/?#@:` weighted up.
        let mut printable = b"/?#@:/?#@:/?#@:".to_vec();
        printable.extend(0x20u8..0x7f);
        let cases = generated(&printable, 20_000);
        assert!(cases.len() > 15_000);
        for (address, pass) in cases {
            assert!(!cut(&address).contains(&pass), "{address}");
            assert!(holds_secret(&address), "{address}");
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
