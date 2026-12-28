//! The gate a pasted clone address passes before Git sees it.
//!
//! Accepted: `https://`, `http://`, `ssh://`, `git://` and `file://` URLs (the scheme in
//! any case, handed to Git in lower case), `user@host:path`, and `host:path` (`host` may
//! be an alias from the person's SSH configuration). Everything else is
//! refused, and so is anything Git, SSH or a shell behind SSH could read as more than an
//! address:
//!
//! - an empty address, one that starts with `-`, one with leading or trailing
//!   whitespace, one with a control character (a line break, tab or NUL among them),
//!   written as it is or percent-encoded (`%00` to `%1F`, `%7F`) anywhere in it;
//! - an `https://` or `http://` address with a `?` or `#` anywhere: a query or fragment
//!   can hold a token, which would reach Git's arguments, the operation log and error
//!   messages;
//! - `<transport>::address` (`ext::…`, `fd::…`): letters, digits, `+`, `-` and `.` up to
//!   the first `::`, as Git reads it;
//! - a host that is not letters, digits, `.`, `-` and `_` (not starting with `-`), or a
//!   bracketed IPv6 address; in URLs, a port that is not a number from 1 to 65535;
//! - a user that is not letters, digits, `.`, `-` and `_` (not starting with `-`); in
//!   URLs, percent-escapes are allowed only when they decode to those characters;
//! - a `file://` URL with a host (`file://host/x`, `file:////host/share`), or with an
//!   `@` anywhere (Git decodes `file://` paths, so `%40` stands for an `@` in a folder
//!   name).
//!
//! `user@host:path` or `host:path` is read as an SSH address only when the text before
//! the first `:` contains no `/` or `\`, is not a URL scheme name (`https:/host/x`,
//! `SSH:repo`), the user (when there is an `@`), host (no brackets, no port) and path are
//! not empty, the path does not start with `-`, and a host with no user is at least two
//! characters and not followed by `://`. So a local path (`./a@b:c`, `/x/y`), a Windows
//! path (`C:\x`, `c:repo`: a one-letter host) or a URL of another scheme (`ftp://x`) is
//! never taken for one; it is refused.
//!
//! A password in a URL (`https://user:secret@host/x`) is never handed to Git: it is cut
//! out, whole, before Git runs (`https://user@host/x`), and Git asks for it through the
//! credential prompt like for any other address. Two rules make sure no part of one
//! reaches Git's arguments, the process list, or the new repository's
//! `remote.origin.url`:
//!
//! - (A) In a URL, the authority is the text between `://` and the first `/` (to the end
//!   when there is none); `?` and `#` do not end it, so one before the first `/` is
//!   refused. Any `@` after the authority (in the path, query or fragment) is refused.
//!   Inside the authority the user-info is the text before the last `@`; the password,
//!   everything after its first `:`, is removed; the user is percent-decoded and must be
//!   a name, and `%` is not a host character.
//! - (B) In `[user@]host:path`, which has no place for a password, any `@` after the
//!   first `:` is refused.
//!
//! Why (A) holds for every transport: Git decodes a whole `ssh://` or `git://` address
//! and then ends the host at the first `/`; curl ends it at the first `/`, `?` or `#`.
//! With no `?` or `#` before the first `/`, both cut where this gate does. Before that
//! `/` a `%` can only be in the user name, where it must decode to name characters;
//! after it there is no raw `@`, and a decoded `%40` there is past the host split. A
//! password always ends with the `@` that closes the user-info: that `@` is either inside
//! the authority, so the password is removed whole, or after it, or after the scp form's
//! first `:`, and the address is refused. No refusal repeats the address.
//!
//! Two known limits. An address whose path really holds an `@` is refused unless the
//! `@` is written `%40`; that is safe because the escape sits after the first `/` (Git
//! decodes it in `ssh://`, `git://` and `file://` addresses and sends it as is over HTTP,
//! where the server decodes it; the scp form has no escapes, so use `ssh://`). A token
//! pasted as the user name (`https://TOKEN@host/…`) is kept as the user name, as Git
//! does, so it reaches Git's arguments and `remote.origin.url`.

use crate::Result;
use crate::write::history_ops::refused;

/// The URL schemes a clone accepts, besides `user@host:path`.
const SCHEMES: [&str; 5] = ["https://", "http://", "ssh://", "git://", "file://"];

/// URL scheme names never taken for the host of `host:path`.
const SCP_NOT_HOSTS: [&str; 7] = ["http", "https", "ssh", "git", "file", "ftp", "ftps"];

/// A clone address that passed the gate, as it is handed to Git.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloneUrl {
    /// The address exactly as Git gets it: scheme in lower case, password removed. It may
    /// still hold a user name (a token pasted as one included). It is the address in the
    /// clone's arguments, so Git stores it as `remote.origin.url`, and it is in the clone's
    /// operation log line and in any of Git's words that quote it. The log and an error's
    /// text pass through the scrub, which takes the user part out of a word holding `://`
    /// only: the user of a `user@host:path` address is kept as typed. Two more readers,
    /// `net_plan`'s target (to choose the sign-in) and the command's `remote_addresses`
    /// (to choose the SSH key), only compare it and show it nowhere. Credential prompts
    /// get `CloneUrl::display`, which holds no user name.
    url: String,
    /// Where the path starts in `url` (for `user@host:path`, after the `:`).
    path_start: usize,
    /// The pasted address held a password, which is not in `url`: Git asks for it through
    /// the credential prompt.
    password_removed: bool,
}

impl CloneUrl {
    /// Checks `input` (see the module documentation) and makes the address handed to
    /// Git: scheme in lower case, any password removed.
    pub fn parse(input: &str) -> Result<CloneUrl> {
        let bad = |why: &str| refused(format!("This address cannot be cloned: {why}"));
        if input.is_empty() {
            return Err(bad("it is empty."));
        }
        if input.starts_with('-') {
            return Err(bad("it starts with \"-\"."));
        }
        if input.chars().any(char::is_control) || has_encoded_control(input) {
            return Err(bad(
                "it contains a line break or another control character.",
            ));
        }
        if input.trim() != input {
            return Err(bad("it starts or ends with a space."));
        }
        if is_transport_form(input) {
            return Err(bad(
                "addresses of the form \"<transport>::…\" run other programs and are not allowed.",
            ));
        }
        if let Some((scheme, rest)) = split_scheme(input) {
            return parse_url(scheme, rest).map_err(bad);
        }
        if let Some(found) = scp_path_start(input) {
            let path_start = found.map_err(bad)?;
            return Ok(CloneUrl {
                url: input.to_string(),
                path_start,
                password_removed: false,
            });
        }
        // `git:repo` is an SSH host alias to Git, but this gate reads `git`, `ssh` and
        // `file` before `:` as a mistyped URL: say how to write such an alias.
        if let Some((head, path)) = input.split_once(':')
            && ["git", "ssh", "file"]
                .iter()
                .any(|s| head.eq_ignore_ascii_case(s))
            && !path.starts_with('/')
        {
            return Err(bad(
                "an SSH host alias named git, ssh or file reads as the start of a URL in the \
                 form host:path. Write it as ssh://ALIAS/path.",
            ));
        }
        Err(bad(
            "use an https://, http://, ssh://, git:// or file:// address, or [user@]host:path.",
        ))
    }

    /// The address to hand to Git.
    pub fn as_str(&self) -> &str {
        &self.url
    }

    /// The address as a credential prompt shows it: no user name (and so no password),
    /// nothing from the first `?` or `#` on (a query can hold a token), and no Unicode
    /// format or control characters (bidirectional overrides and the like).
    /// `https://alice@host/app.git?t=x` → `https://host/app.git`, `git@host:app` →
    /// `host:app`. Only for showing: Git is given [`CloneUrl::as_str`].
    pub fn display(&self) -> String {
        let (head, rest) = self.url.split_at(self.path_start);
        let scheme_len = SCHEMES
            .iter()
            .find(|s| head.starts_with(**s))
            .map_or(0, |s| s.len());
        let (scheme, authority) = head.split_at(scheme_len);
        let authority = authority
            .rsplit_once('@')
            .map_or(authority, |(_, host)| host);
        let path = &rest[..rest.find(['?', '#']).unwrap_or(rest.len())];
        format!("{scheme}{authority}{path}")
            .chars()
            .filter(|c| !c.is_control() && !is_format_char(*c))
            .collect()
    }

    /// True when the pasted address held a password, which was removed.
    pub fn password_removed(&self) -> bool {
        self.password_removed
    }

    /// The name of the folder a clone goes into, as Git chooses it: the last part of
    /// the address's path, without a query or fragment, a trailing `/`, a trailing
    /// `/.git`, or a `.git` ending (`https://host/team/app.git` → `app`, `git@host:app`
    /// → `app`); with no path left, the host without a user name or port
    /// (`https://host` → `host`). Refused when that is empty, `.`, `..` or `.git`,
    /// or contains `/`, `\` or `:`.
    pub fn folder_name(&self) -> Result<String> {
        let path = &self.url[self.path_start..];
        let path = &path[..path.find(['?', '#']).unwrap_or(path.len())];
        let path = path.trim_end_matches('/');
        let path = path
            .strip_suffix("/.git")
            .unwrap_or(path)
            .trim_end_matches('/');
        let last = path.rsplit('/').next().unwrap_or("");
        let mut name = last.strip_suffix(".git").unwrap_or(last);
        let scheme_len = SCHEMES
            .iter()
            .find(|s| self.url.starts_with(**s))
            .map_or(0, |s| s.len());
        if path.is_empty() && scheme_len > 0 {
            let authority = &self.url[scheme_len..self.path_start];
            let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
            name = match host.rsplit_once(':') {
                Some((h, port)) if port.bytes().all(|b| b.is_ascii_digit()) => h,
                _ => host,
            };
        }
        if name.contains(':') {
            name = "";
        }
        // The system's own name rule too (Windows: no `CON`, no trailing dot or space).
        if matches!(name, "" | "." | ".." | ".git")
            || name.contains(['/', '\\'])
            || !crate::platform::system_name_allowed(name)
        {
            return Err(refused(
                "Could not choose a folder name from the address: its path must end in a \
                 folder name.",
            ));
        }
        Ok(name.to_string())
    }
}

/// Format characters (Unicode category Cf) that can reorder or hide text, from a fixed
/// list (not the whole category): the soft hyphen, some Arabic and Syriac marks,
/// zero-width and joiner characters, bidirectional marks, embeddings, overrides and
/// isolates, invisible operators, the byte order mark, interlinear annotation and tag
/// characters; and the line and paragraph separators (U+2028, U+2029: categories Zl and
/// Zp), which break a line as a line break does.
pub(crate) fn is_format_char(c: char) -> bool {
    matches!(c,
        '\u{ad}' | '\u{600}'..='\u{605}' | '\u{61c}' | '\u{6dd}' | '\u{70f}' | '\u{8e2}'
        | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}' | '\u{2029}'
        | '\u{202a}'..='\u{202e}'
        | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{206f}' | '\u{feff}'
        | '\u{fff9}'..='\u{fffb}' | '\u{e0001}' | '\u{e0020}'..='\u{e007f}')
}

/// Refuses, before Git runs, an address [`CloneUrl::parse`] refuses.
pub fn check_clone_url(url: &str) -> Result<()> {
    CloneUrl::parse(url).map(|_| ())
}

/// The folder name for a clone of `url`: see [`CloneUrl::folder_name`].
pub fn clone_folder_name(url: &str) -> Result<String> {
    CloneUrl::parse(url)?.folder_name()
}

/// True when `input` holds a percent-escape of a control character (`%00` to `%1F`,
/// `%7F`), which Git or a server would decode.
fn has_encoded_control(input: &str) -> bool {
    input.as_bytes().windows(3).any(|w| {
        w[0] == b'%'
            && std::str::from_utf8(&w[1..])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
                .is_some_and(|b| b < 0x20 || b == 0x7f)
    })
}

/// A URL after its scheme (`scheme` in lower case).
fn parse_url(scheme: &str, rest: &str) -> std::result::Result<CloneUrl, &'static str> {
    if matches!(scheme, "https://" | "http://") && rest.contains(['?', '#']) {
        return Err(
            "a \"?\" or \"#\" is not accepted in an https:// or http:// address: a query or \
             fragment is not needed to clone. A password or token never needs to be in the \
             address: GitPerseus asks for it when it is needed.",
        );
    }
    if scheme == "file://" {
        if !rest.starts_with('/') || rest.len() < 2 || rest.starts_with("//") {
            return Err("a file:// address must be file:///path/to/repository.");
        }
        if rest.contains('@') {
            return Err(
                "an \"@\" in a file:// address is not accepted. A password never needs to be \
                 in the address: GitPerseus asks for it when it is needed. If the \"@\" is part \
                 of the path, write it as %40.",
            );
        }
        return Ok(CloneUrl {
            url: format!("{scheme}{rest}"),
            path_start: scheme.len(),
            password_removed: false,
        });
    }
    // Rule (A′): only `/` ends the authority, as Git reads ssh:// and git:// addresses.
    let authority = &rest[..rest.find('/').unwrap_or(rest.len())];
    let path = &rest[authority.len()..];
    // Rule (A): a password's closing `@` after the authority means it was cut short.
    if path.contains('@') {
        return Err(
            "an \"@\" after the host is not accepted. A password never needs to be in the \
             address: GitPerseus asks for it when it is needed. If the \"@\" is part of the \
             path, write it as %40.",
        );
    }
    if authority.contains(['?', '#']) {
        return Err(
            "a \"?\" or \"#\" before the first \"/\" is not accepted: put a \"/\" after the \
             host. A password never needs to be in the address: GitPerseus asks for it when it \
             is needed.",
        );
    }
    // The last `@` ends the user part: a password may hold `@`.
    let (user_info, host_port) = match authority.rsplit_once('@') {
        Some((info, host)) => (Some(info), host),
        None => (None, authority),
    };
    if !is_host_port(host_port) {
        return Err(
            "its host must be letters, digits, \".\", \"-\" and \"_\" (not starting with \"-\"), \
             or an IPv6 address in brackets, with an optional numeric port.",
        );
    }
    // The password is everything after the first `:` of the user part; dropped here.
    let (user, password) = match user_info {
        Some(info) => match info.split_once(':') {
            Some((user, password)) => (user, password),
            None => (info, ""),
        },
        None => ("", ""),
    };
    if !user.is_empty() && !is_url_user(user) {
        return Err(
            "its user name must be letters, digits, \".\", \"-\" and \"_\", not starting with \"-\".",
        );
    }
    let mut url = scheme.to_string();
    if !user.is_empty() {
        url.push_str(user);
        url.push('@');
    }
    url.push_str(host_port);
    let path_start = url.len();
    url.push_str(path);
    Ok(CloneUrl {
        url,
        path_start,
        password_removed: !password.is_empty(),
    })
}

/// `ext::sh -c x`, `fd::3`, or any `<transport>::address` Git hands to a helper program:
/// letters, digits, `+`, `-` and `.` up to the first `::`.
fn is_transport_form(url: &str) -> bool {
    url.find("::").is_some_and(|i| {
        i > 0
            && url[..i]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

/// The allowed scheme (lower case) and the rest, when `url` starts with one.
fn split_scheme(url: &str) -> Option<(&'static str, &str)> {
    SCHEMES.iter().find_map(|scheme| {
        let head = url.get(..scheme.len())?;
        head.eq_ignore_ascii_case(scheme)
            .then(|| (*scheme, &url[scheme.len()..]))
    })
}

/// Where the path starts in `user@host:path` or `host:path`, when `url` is one (see the
/// module documentation); the refusal when its path holds an `@` (rule (B)).
fn scp_path_start(url: &str) -> Option<std::result::Result<usize, &'static str>> {
    let (head, path) = url.split_once(':')?;
    if head.contains(['/', '\\']) || path.is_empty() || path.starts_with('-') {
        return None;
    }
    // `https:/host/x` or `SSH:repo` is a mistyped URL, not a host named `https`.
    if SCP_NOT_HOSTS.iter().any(|s| head.eq_ignore_ascii_case(s)) {
        return None;
    }
    let is_scp = match head.rsplit_once('@') {
        Some((user, host)) => is_name(user) && is_host_name(host),
        // A one-letter host reads as a drive letter (`C:repo`); `x://` is a URL with
        // another scheme (`ftp://host/x`).
        None => head.len() >= 2 && is_host_name(head) && !path.starts_with("//"),
    };
    if !is_scp {
        return None;
    }
    // This form has no place for a password: an `@` here may be one's closing `@`.
    Some(if path.contains('@') {
        Err(
            "in the form [user@]host:path, an \"@\" after the first \":\" is not accepted. \
             A password never needs to be in the address: GitPerseus asks for it when it is \
             needed. If the \"@\" is part of the path, use an ssh:// address and write it \
             there as %40.",
        )
    } else {
        Ok(head.len() + 1)
    })
}

/// Letters, digits, `.`, `-` and `_`, not empty, not starting with `-`.
fn is_name(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'))
}

/// A host name: see [`is_name`].
fn is_host_name(s: &str) -> bool {
    is_name(s)
}

/// A URL's user: [`is_name`] once percent-escapes are decoded; an escape that is not two
/// hex digits is refused.
fn is_url_user(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = s
                .get(i + 1..i + 3)
                .filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()));
            let Some(value) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) else {
                return false;
            };
            decoded.push(value);
            i += 3;
        } else {
            decoded.push(bytes[i]);
            i += 1;
        }
    }
    std::str::from_utf8(&decoded).is_ok_and(is_name)
}

/// `host`, `host:port`, `[v6]` or `[v6]:port`.
fn is_host_port(s: &str) -> bool {
    let (host_ok, port) = if let Some(inner) = s.strip_prefix('[') {
        let Some((literal, after)) = inner.split_once(']') else {
            return false;
        };
        let literal_ok = literal.parse::<std::net::Ipv6Addr>().is_ok();
        match after {
            "" => (literal_ok, None),
            _ => (literal_ok, Some(after.strip_prefix(':').unwrap_or("x"))),
        }
    } else {
        match s.split_once(':') {
            Some((host, port)) => (is_host_name(host), Some(port)),
            None => (is_host_name(s), None),
        }
    };
    host_ok
        && port.is_none_or(|p| {
            p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u16>().is_ok_and(|n| n != 0)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(input: &str) -> String {
        CloneUrl::parse(input).unwrap().display()
    }

    #[test]
    fn the_display_form_has_no_user_query_fragment_or_format_characters() {
        let cases = [
            ("git@host.example:team/app.git", "host.example:team/app.git"),
            ("host.example:team/app.git", "host.example:team/app.git"),
            (
                "https://TOKEN@host.example/team/app.git",
                "https://host.example/team/app.git",
            ),
            (
                "https://alice:pw@host.example/team/app.git",
                "https://host.example/team/app.git",
            ),
            (
                "https://al%69ce@host.example/app.git",
                "https://host.example/app.git",
            ),
            (
                "ssh://git@host.example:2222/app.git",
                "ssh://host.example:2222/app.git",
            ),
            ("file:///srv/git/app.git", "file:///srv/git/app.git"),
            (
                "ssh://host.example/app.git?private_token=s3cret",
                "ssh://host.example/app.git",
            ),
            (
                "git://host.example/app.git#s3cret",
                "git://host.example/app.git",
            ),
            (
                "https://host.example/a\u{202e}pp.git",
                "https://host.example/app.git",
            ),
            (
                "https://host.example/a\u{2066}p\u{200b}p.git",
                "https://host.example/app.git",
            ),
        ];
        for (input, expected) in cases {
            assert_eq!(shown(input), expected, "{input:?}");
        }
        // Git still gets the address as checked.
        let url = CloneUrl::parse("ssh://alice@host.example/app.git?x=1").unwrap();
        assert_eq!(url.as_str(), "ssh://alice@host.example/app.git?x=1");
    }

    #[test]
    fn a_query_or_fragment_in_an_http_address_is_refused_without_echoing_it() {
        for url in [
            "https://host.example/app.git?private_token=s3cret",
            "https://host.example/app.git#s3cret",
            "HTTP://host.example/a?b#c",
            "https://host.example/?s3cret",
            "https://host.example/team/app.git?",
        ] {
            let err = CloneUrl::parse(url).expect_err(url);
            assert!(err.message.contains("\"?\" or \"#\""), "{err:?}");
            assert!(!err.message.contains("s3cret"), "{err:?}");
            assert!(!err.message.contains("host.example"), "{err:?}");
            assert!(err.detail.is_none());
        }
    }

    #[test]
    fn a_percent_encoded_control_character_is_refused_wherever_it_is() {
        for url in [
            "https://host.example/app%0a.git",
            "https://host.example/app%0D%0A.git",
            "ssh://git@host.example/a%00b",
            "git://host.example/x%1f",
            "file:///srv/a%7Fb",
            "https://al%09ce@host.example/app.git",
            "git@host.example:team/a%0ab.git",
        ] {
            let err = CloneUrl::parse(url).expect_err(url);
            assert!(err.message.contains("control character"), "{url}: {err:?}");
        }
        // Other escapes stay allowed where they were.
        CloneUrl::parse("https://host.example/repo%40v2.git").unwrap();
        CloneUrl::parse("ssh://git@host.example/a%20b.git").unwrap();
    }

    #[test]
    fn a_bracketed_host_must_be_an_ipv6_address_and_a_port_1_to_65535() {
        for ok in [
            "ssh://[::1]/a.git",
            "git://[fe80::1]:9418/a.git",
            "https://[2001:db8::7]:443/a.git",
            "https://[::ffff:192.0.2.1]/a.git",
            "https://host.example:1/a.git",
            "https://host.example:65535/a.git",
        ] {
            CloneUrl::parse(ok).unwrap_or_else(|e| panic!("{ok}: {e:?}"));
        }
        for bad in [
            "https://[:::]/a.git",
            "https://[1.2.3.4]/a.git",
            "https://[::1::2]/a.git",
            "https://[abc]/a.git",
            "https://host.example:0/a.git",
            "https://host.example:65536/a.git",
            "https://host.example:99999/a.git",
            "ssh://[::1]:0/a.git",
        ] {
            assert!(CloneUrl::parse(bad).is_err(), "{bad} should be refused");
        }
    }
}
