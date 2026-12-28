//! The one error type every core operation returns.

/// An error the core reports to the interface.
///
/// Every error reaches the interface by being serialized (a command's `Err`, or a field of
/// an event or an answer), and serializing writes `message` through [`one_line`]: the
/// interface never receives a message with a line break, a control character or a raw
/// character of the hidden set the interface's `oneLine` marks (invisible and
/// direction-changing ones), whatever the sentence names; other characters, combining
/// marks included, cross as they are. Only `message` is cleaned, and only on its way out:
/// the value the core holds, its `Display` (what is printed or logged) and what code
/// compares stay as written; `detail`, `kind` and `log_entry` cross as they are.
#[derive(Debug, Clone, serde::Serialize, specta::Type, thiserror::Error)]
#[error("{message}")]
pub struct CoreError {
    /// What went wrong, for the interface to choose how to present it.
    pub kind: ErrorKind,
    /// The sentence shown to the person, in the app's own words; it may name a path, a
    /// branch or a commit. A `GitFailed` message from a Git run quotes Git's `fatal:` or
    /// `error:` line (or its last line of error output), redacted. Serialized through
    /// [`one_line`].
    #[serde(serialize_with = "serialize_one_line")]
    #[specta(type = String)]
    pub message: String,
    /// More about the failure, shown under the message when there is one: often Git's
    /// own output or a library's error text.
    pub detail: Option<String>,
    /// The operation log entry of the Git command that failed, when one ran; the
    /// interface links its notice to that entry. A plain TypeScript `number`: never
    /// near 2^53.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[specta(type = Option<u32>)]
    pub log_entry: Option<u64>,
    /// Set only on the failure of a network run against repositories on GitHub that the
    /// connected sign-in cannot reach, as the access check found it (see
    /// [`crate::github::access`]): one note per remote with a finding, in remote order. The
    /// interface words a notice from each and offers the page to open. The app sets it;
    /// the core's own failures never do.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access: Option<Vec<crate::github::access::AccessNote>>,
}

/// What went wrong, so the interface can choose how to present it.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, specta::Type)]
pub enum ErrorKind {
    /// No open repository at what was asked for: the path is not inside a Git repository,
    /// the tab's folder is missing, the tab is no longer open, or the recent entry is no
    /// longer listed.
    NotARepo,
    /// The repository opened has no working tree.
    BareRepo,
    /// No usable `git` program was found.
    GitMissing,
    /// The `git` program found is older than the version GitPerseus needs.
    GitTooOld,
    /// A path from the interface the core may not act on: not inside the working tree, or
    /// not the folder the folder picker last returned (a clone's or a new repository's).
    PathOutsideRepo,
    /// A Git command failed, or the core refused an operation before or instead of running
    /// Git (nothing staged, a path with no conflict, a merge commit to cherry-pick, lines
    /// that cannot be staged alone), for a reason no other kind names.
    GitFailed,
    /// A branch delete (not forced) that Git refused because the branch is not fully
    /// merged.
    NotMerged,
    /// The operation stopped before it finished, or before it began: cancelled by the
    /// person, a wait given up, or GitHub's sign-in code expired or was refused. The
    /// message says what was done.
    Cancelled,
    /// A Git command stopped because a credential prompt it raised was cancelled or not
    /// answered in time.
    PromptRefused,
    /// Refused because the same thing is already running or already there (an operation
    /// id in use, an SSH key being made or already present).
    Busy,
    /// Something outside the core failed or refused: a file, a folder or the repository
    /// could not be read or written, or is not what the operation needs; a program it
    /// starts (the login shell, `ssh-keygen`), the Keychain, the browser, the clipboard or
    /// GitHub failed or refused; or a terminal is no longer open. The message says which.
    Io,
    /// A request the core refuses (not valid, not possible now, or not ready yet); a read
    /// or command that stopped unexpectedly; or an answer or state the core does not expect
    /// (a reply from GitHub or output from `ssh-keygen` it cannot use, a system service
    /// that failed or could not start, a repository that seems damaged, a history too wide
    /// to draw). The message says which.
    Internal,
    /// A push (not forced) that the remote refused because the remote branch has
    /// commits this one does not: Git's `[rejected]` with `non-fast-forward`, `fetch
    /// first` or `stale info`. Not set for a hook's refusal (`[remote rejected]`),
    /// authentication, the network, or a missing upstream; those stay `GitFailed`.
    PushRejected,
    /// A file save refused because the file on disk is no longer what was read (the
    /// conflict editor's `expected` text): nothing was written.
    FileChanged,
    /// A continue or skip of a stopped rebase that would drop the commits squashed into the
    /// commit it stopped at, sent without the person's agreement: nothing was run. Asked,
    /// the interface sends it again with the agreement.
    ConfirmDrop,
    /// GitHub refused a pull request as already open from the branch into the target: the
    /// interface asks for the branch's open pull requests again.
    PullAlreadyOpen,
    /// GitHub refused a pull request for a reason GitPerseus does not tell apart ("any
    /// other 422"): the interface asks for the branch's open pull requests again.
    PullRefused,
    /// A run the GitHub sign-in was to answer failed after one of its questions was refused
    /// (not Git's one expected question, a second question, or the sign-in gone by the time
    /// Git asked). The message is the app's own sentence; nothing of Git's is carried. The
    /// interface offers `Connect…`. The sign-in itself is kept.
    SignInFailed,
    /// A pull request is no longer as the held list says (GitHub's `409` on a merge, or a
    /// number or head the list does not hold): the interface asks for the list again.
    PullChanged,
    /// GitHub refused creating a repository: the owner already has one of that name. The
    /// form stays open for another name.
    GithubNameTaken,
    /// GitHub refused creating a repository in an organisation that does not allow it.
    GithubOrgRefused,
    /// GitHub refused for want of a permission of the sign-in: connect again in Settings.
    GithubNoPermission,
    /// GitHub's rate limit refused a request about a repository.
    GithubRateLimited,
    /// A search of the whole history refused its text before reading anything: one holding
    /// NUL, or longer than `graph::MAX_HISTORY_QUERY` bytes. The interface says it at the
    /// search field, not as a notice.
    SearchTextRefused,
}

/// `text` made one line for a sentence shown to the person: each character of the hidden
/// set is written as its escape, as `{:?}` writes it (`\n`, `\t`, `\u{202e}`); every other
/// character, combining marks, quotes and backslashes included, is kept as it is. The hidden
/// set is the one the interface's `oneLine` (`src/features/oplog/text.ts`) shows as code
/// points, and the two are kept the same: U+0000–U+001F (tab, line feed and carriage
/// return included), U+007F–U+009F, U+061C, U+200B–U+200F, U+2028, U+2029, U+202A–U+202E,
/// U+2060–U+2064, U+2066–U+2069 and U+FEFF. Text with none of them is returned unchanged.
pub fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| {
            if is_hidden(c) {
                c.escape_debug().to_string()
            } else {
                c.to_string()
            }
        })
        .collect()
}

/// Whether `c` is in [`one_line`]'s hidden set.
fn is_hidden(c: char) -> bool {
    matches!(
        c,
        '\u{0}'..='\u{1F}'
            | '\u{7F}'..='\u{9F}'
            | '\u{61C}'
            | '\u{200B}'..='\u{200F}'
            | '\u{2028}'..='\u{202E}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{FEFF}'
    )
}

/// Serializes `message` as [`one_line`] makes it.
fn serialize_one_line<S: serde::Serializer>(
    message: &str,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    serializer.serialize_str(&one_line(message))
}

/// The result of every core operation: a value, or the `CoreError` that explains why not.
pub type Result<T> = std::result::Result<T, CoreError>;

impl CoreError {
    /// An error of `kind` with no detail.
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            detail: None,
            log_entry: None,
            access: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The error as the interface receives it: serialized to JSON.
    fn sent(err: &CoreError) -> serde_json::Value {
        serde_json::to_value(err).unwrap()
    }

    #[test]
    fn a_message_crosses_to_the_interface_as_one_line() {
        let err = CoreError {
            kind: ErrorKind::Io,
            message: "Could not read /r/a\nb\u{202E}c\u{200B}d\te.".into(),
            detail: Some("fatal: one\nfatal: two".into()),
            log_entry: Some(3),
            access: None,
        };
        let json = sent(&err);
        let message = json["message"].as_str().unwrap();
        assert_eq!(message, r"Could not read /r/a\nb\u{202e}c\u{200b}d\te.");
        assert!(
            !message
                .chars()
                .any(|c| matches!(c, '\n' | '\r' | '\t' | '\u{202E}' | '\u{200B}')),
            "{message:?}"
        );
        // Only the message: the detail, the kind and the log entry cross as they are.
        assert_eq!(json["detail"], "fatal: one\nfatal: two");
        assert_eq!(json["kind"], "Io");
        assert_eq!(json["log_entry"], 3);
        // Kept as it is in the core: what is logged or matched on does not change.
        assert_eq!(err.message, "Could not read /r/a\nb\u{202E}c\u{200B}d\te.");
        assert_eq!(err.to_string(), err.message);
    }

    #[test]
    fn a_message_that_already_quotes_a_path_crosses_unchanged() {
        let path = std::path::Path::new("/r/a\nb\u{202E}c");
        for message in [
            format!("{path:?} is not a Git repository."),
            "The branch \"main\" is not fully merged; C:\\x stays.".to_string(),
            "Plain words, with ‘quotes’ and é.".to_string(),
        ] {
            let err = CoreError::new(ErrorKind::NotARepo, message.clone());
            assert_eq!(sent(&err)["message"], message.as_str());
        }
    }

    /// Combining marks stay as they are: a decomposed accent, a Devanagari virama.
    #[test]
    fn one_line_keeps_combining_marks() {
        for text in [
            "\u{915}\u{94D}\u{937}",
            "e\u{301}",
            "\u{5E9}\u{5C1}",
            "\u{E01}\u{E35}",
        ] {
            assert_eq!(one_line(text), text, "{text:?}");
        }
    }

    /// `one_line` escapes exactly the set the interface's `oneLine`
    /// (`src/features/oplog/text.ts`) shows as code points, checked at each range's ends
    /// and just outside them.
    #[test]
    fn one_line_escapes_exactly_the_interfaces_hidden_set() {
        let escaped = [
            '\u{0}', '\t', '\n', '\r', '\u{1F}', '\u{7F}', '\u{9F}', '\u{61C}', '\u{200B}',
            '\u{200D}', '\u{200F}', '\u{2028}', '\u{2029}', '\u{202A}', '\u{202E}', '\u{2060}',
            '\u{2064}', '\u{2066}', '\u{2069}', '\u{FEFF}',
        ];
        for c in escaped {
            let out = one_line(&c.to_string());
            assert_eq!(out, c.escape_debug().to_string(), "{c:?}");
            assert_ne!(out, c.to_string(), "{c:?}");
        }
        let kept = [
            ' ', '~', '\u{A0}', '\u{61B}', '\u{61D}', '\u{200A}', '\u{2010}', '\u{2027}',
            '\u{202F}', '\u{205F}', '\u{2065}', '\u{206A}', '\u{FEFE}', '\u{FF00}', '\u{301}',
            '\u{94D}', '"', '\'', '\\',
        ];
        for c in kept {
            assert_eq!(one_line(&c.to_string()), c.to_string(), "{c:?}");
        }
    }

    #[test]
    fn new_sets_kind_and_message_without_detail() {
        let err = CoreError::new(ErrorKind::Busy, "queue busy");
        assert_eq!(err.kind, ErrorKind::Busy);
        assert_eq!(err.to_string(), "queue busy");
        assert_eq!(err.detail, None);
    }
}
