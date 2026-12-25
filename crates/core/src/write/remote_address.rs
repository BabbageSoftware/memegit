//! A remote's address as memegit shows it and keeps it: never with a password or a token.
//!
//! The address is a value read from the configuration (untrusted). [`cut`] gives the text
//! a tip or a dialog shows: the user-info part taken out of a `scheme://` address unless
//! it is exactly the SSH user `git`, the user-info part taken out of a `user@host:path`
//! address unless it is exactly `git`, and the query and fragment taken off an address
//! with a scheme. [`holds_secret`] says whether a value may hold a password or a token, in
//! which case no step keeps it.

/// `address` with the parts that may hold a user name, a password or a token taken out:
/// see the module.
pub(crate) fn cut(address: &str) -> String {
    if let Some(at) = address.find("://") {
        let (scheme, rest) = (&address[..at], &address[at + 3..]);
        let authority_len = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (authority, tail) = rest.split_at(authority_len);
        // The host, after the user `git` of an SSH address when it has that one.
        let host = match authority.rfind('@') {
            Some(user_end) if !is_ssh_git_user(scheme, &authority[..user_end]) => {
                &authority[user_end + 1..]
            }
            _ => authority,
        };
        let path = &tail[..tail.find(['?', '#']).unwrap_or(tail.len())];
        return format!("{scheme}://{host}{path}");
    }
    // `[user@]host:path`: the user ends at the last `@` before the first `/`.
    let head_len = address.find('/').unwrap_or(address.len());
    match address[..head_len].rfind('@') {
        Some(user_end) if &address[..user_end] != "git" => address[user_end + 1..].to_string(),
        _ => address.to_string(),
    }
}

/// Whether [`cut`] takes a user-info part out of `address` (the user `git` it keeps
/// aside). Never says which user.
pub(crate) fn cut_drops_user(address: &str) -> bool {
    if let Some(at) = address.find("://") {
        let (scheme, rest) = (&address[..at], &address[at + 3..]);
        let authority_len = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..authority_len];
        return authority
            .rfind('@')
            .is_some_and(|user_end| !is_ssh_git_user(scheme, &authority[..user_end]));
    }
    let head_len = address.find('/').unwrap_or(address.len());
    address[..head_len]
        .rfind('@')
        .is_some_and(|user_end| &address[..user_end] != "git")
}

/// Whether configuration value `value` may hold a password or a token: a `scheme://`
/// address with a password, with any user-info part over HTTP(S) or FTP(S) (a token can
/// stand alone as the user name), or with a query or fragment over HTTP(S); a
/// `user:password@host:path` address. A value [`cut`] leaves whole and the SSH users of
/// `ssh://user@host/…` and `user@host:path` are not taken as secrets.
pub(crate) fn holds_secret(value: &str) -> bool {
    if let Some(at) = value.find("://") {
        let (scheme, rest) = (value[..at].to_ascii_lowercase(), &value[at + 3..]);
        let authority_len = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (authority, tail) = rest.split_at(authority_len);
        let web = matches!(scheme.as_str(), "http" | "https" | "ftp" | "ftps");
        return match authority.rfind('@') {
            Some(user_end) => web || authority[..user_end].contains(':'),
            None => false,
        } || (web && tail.contains(['?', '#']));
    }
    let head_len = value.find('/').unwrap_or(value.len());
    value[..head_len]
        .rfind('@')
        .is_some_and(|user_end| value[..user_end].contains(':'))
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
mod tests {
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
