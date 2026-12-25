# The security model

This page lists the rules the app keeps, each with its reason, the place that keeps it, and a
test that holds it. It is built from the code, its comments and its tests. When you change code
named here, keep the rule; when you add a feature, find the rule it falls under and follow the
same place.

Each rule has four parts:

- **Rule**: the rule in one sentence.
- **Why**: the reason, as the code or its comments give it.
- **Where**: the file and function that keep it.
- **Test**: a test that fails when the rule is broken.

The pages behind these rules: [writes.md](writes.md), [undo.md](undo.md),
[github.md](github.md), [interface.md](interface.md), [reads.md](reads.md).

## What is untrusted

Four sources are untrusted, and each is handled the same way wherever it enters.

- **Everything the interface sends.** A path, a name, an index or an id from the interface is
  compared with a list the core has just read, or checked by shape, before anything acts on it.
  It is never taken as proof of what exists.
- **Values from Git's configuration.** Addresses, upstream settings, remote names and tool names
  can be written by hand or by another program. They are read in-process, checked, and passed to
  Git as values after `--`, never as options.
- **What GitHub answers.** Names are validated, only listed fields are kept, addresses are built
  by the app, and no redirect is followed. See [github.md](github.md#how-answers-are-treated).
- **Names and paths from a repository.** Branch names, paths, commit messages and Git's own
  output reach the screen only through the interface's text rules, and Git only after `--`.

## Input from the interface

### A path or name is acted on only when it is one the core has just listed

- **Rule:** a worktree path, a conflicted path, a remote name or a stash entry from the interface
  is acted on only when it is, byte for byte, one the core lists inside the same write turn.
- **Why:** the interface's list may be stale, and a value from outside must never name something
  the person did not choose (`worktree_ops.rs` module comment; `stash_ops.rs`: "an entry saved
  meanwhile can never make the person's choice act on another entry").
- **Where:** `worktree_ops::linked_at` (in `worktree_remove` and `remove_in_turn`);
  `merge_tool_ops` (the path must be one the index lists as conflicted now);
  `remote_ops::listed_remote` and `remote_manage` (the name must be one `git remote` lists);
  `stash_ops` (`stash@{index}` must still be the listed commit).
- **Test:** `only_a_linked_worktree_just_listed_is_removed` (`crates/core/tests/worktree_ops.rs`),
  `only_a_path_listed_as_conflicted_byte_for_byte_is_read` (`conflict_sides.rs`),
  `a_remote_outside_this_repositorys_settings_or_starting_with_a_dash_is_refused`
  (`remote_manage.rs`).

### A path inside the repository is checked by its text, then on disk before content is written

- **Rule:** a repository-relative path from the interface is refused when it is empty, absolute,
  holds a NUL, or has a component that is empty, `.`, `..` or `.git` in any letter case; file
  content is written only after the path is resolved inside the working tree.
- **Why:** `Repo::check_relative` touches no file system and follows no link, so a tracked link
  pointing outside still passes it; `Repo::resolve_inside` is for writing content.
- **Where:** `crates/core/src/repo.rs`, `Repo::check_relative` and `Repo::resolve_inside`; used by
  `conflict_ops` and `index_ops::discard`.
- **Test:** `resolve_inside_rejects_a_symlink_that_leaves_the_repo` (`crates/core/tests/repo.rs`),
  `file_write_outside_the_repo_is_refused` (`conflict_ops.rs`).

### A folder the core writes into is one a picker returned

- **Rule:** a clone's destination and a new repository's folder must be the folder the picker
  returned last in this run.
- **Why:** a folder named by the interface alone could be anywhere on disk.
- **Where:** `AppState::check_clone_dest` and `AppState::check_create_folder`
  (`src-tauri/src/state.rs`). The refusal reads `Choose the folder to clone into with the folder
  picker, then clone again.`
- **Test:** `clone_into_a_file_or_a_link_to_a_folder_is_refused` (`remote_ops.rs`) covers the
  destination's shape.

### What a confirmation named is compared again inside the turn

- **Rule:** a removal, a forced push and an undo drop are refused when what is there now differs
  from what the confirmation showed.
- **Why:** the person agreed to what they saw; anything else changed since is not agreed to.
- **Where:** `remote_manage::remote_remove` and `worktree_ops::remove_in_turn` (`STALE`),
  `remote_ops::push` (`The push changed since you confirmed it. Push again to see what it does
  now.`), `RepoWriter::undo_drop` (`This step changed while you were asked. Look again.`).
- **Test:** `a_forced_push_is_refused_once_the_destination_changed`
  (`crates/core/tests/active_remote.rs`), `a_stuck_step_can_be_dropped_and_cmd_z_moves_past_it`
  (`steps/engine.rs`).

### Every write goes through the write gate and the queue

- **Rule:** a write is one public `RepoWriter` method, which takes the repository's write turn
  and is one step.
- **Why:** checks, the command and the reading of its result happen with no other write in
  between (`write/queue.rs`); every write is recorded for undo (`steps/wrap.rs`).
- **Where:** `RepoWriter::step` in `steps/wrap.rs`; the lists in `steps/spec.rs`.
- **Test:** `every_public_write_method_is_listed` (`crates/core/tests/preview.rs`),
  `writes_on_one_repo_never_overlap` (`crates/core/tests/runner.rs`).

## Running Git

### Git runs with an argument vector, never through a shell

- **Rule:** every Git command is an explicit argument vector and working directory.
- **Why:** nothing in a name or path can be read by a shell (`runner.rs` module comment).
- **Where:** `GitRunner::run`, `tokio::process::Command::new(&self.git.path).args(&args)`.
- **Test:** `arguments_are_never_interpreted_by_a_shell` (`crates/core/tests/runner.rs`).

### A name from the interface or a repository reaches Git after `--` or `--end-of-options`

- **Rule:** branch names, revisions, remote names, addresses, tag names and paths go after `--`,
  after `--end-of-options`, or inside a full reference name; a name starting with `-` is refused
  first.
- **Why:** no name can be read as an option (`branch_ops.rs`, `history_ops.rs`, `remote_ops.rs`
  module comments).
- **Where:** `history_ops::revision_arg`, `branch_ops`, `remote_ops`, `tag_ops`, `flow_ops`.
- **Test:** `branch_named_like_an_option_is_never_parsed_as_one` (`branch_ops.rs`).

### Paths are literal

- **Rule:** every pathspec Git reads is a literal path (`GIT_LITERAL_PATHSPECS=1`), and paths go
  on standard input where the command can read them.
- **Why:** a file named `*.txt`, `:(top)x` or `--force` is that one file (`index_ops.rs` module
  comment).
- **Where:** `index_ops::literal`, `index_ops::from_stdin`; `conflict_ops` (`git rm` under
  `--literal-pathspecs`); undo actions with `literal` (`engine::run_action`).
- **Test:** `staging_a_file_named_dash_dash_force_and_one_with_quotes` (`index_ops.rs`),
  `take_and_mark_resolved_treat_paths_literally` (`conflict_ops.rs`).

### No prompt or editor opens, and the environment cannot redirect Git

- **Rule:** each child starts from an empty environment plus the login shell's, less the
  variables that redirect Git or that Git sets for its own children, with prompts and editors
  turned off.
- **Why:** `REDIRECT_VARS` would point Git at another repository, index or object store;
  `GIT_CHILD_VARS` inherited from a hook would change what Git does; a prompt or editor would hang
  the command (`runner.rs`).
- **Where:** `runner::child_env`.
- **Test:** `redirecting_variables_and_lc_all_are_replaced` and
  `removed_variables_never_reach_the_child_and_nothing_else_changes` (`runner.rs` unit tests),
  `sets_every_required_environment_variable` (`crates/core/tests/runner.rs`).

### Git's program-running transports are never reached

- **Rule:** every clone, fetch, pull and push runs with `-c protocol.ext.allow=never -c
  protocol.fd.allow=never`, and the clone gate refuses `<transport>::address`.
- **Why:** neither a pasted address nor one stored in a configuration (or a submodule's) can make
  Git run a program (`remote_ops.rs` module comment).
- **Where:** `remote_ops::NO_PROGRAM_TRANSPORTS`; `clone_url::check_clone_url`.
- **Test:** `clone_url_with_ext_transport_is_refused` (`crates/core/tests/remote_ops.rs`).

### A cancelled command ends with everything it started

- **Rule:** a cancel ends the child's whole process group, `SIGTERM` then `SIGKILL`.
- **Why:** a hook or tool started by Git must not keep running after the write is cancelled
  (`runner.rs`, `ChildGuard`).
- **Where:** `ChildGuard::end_and_reap`, `Drop for ChildGuard`, `platform::lead_own_group`.
- **Test:** `cancel_kills_the_child_and_its_children_within_one_second` (`runner.rs`).

## Remote names and addresses

### Which addresses are accepted

- **Rule:** a clone address passes `check_clone_url`; a remote's address (add or change) passes
  `GithubRemote::parse`, which accepts exactly `https://github.com/OWNER/REPO`,
  `git@github.com:OWNER/REPO` and `ssh://git@github.com/OWNER/REPO`.
- **Why:** anything Git, SSH or a shell behind SSH could read as more than an address is refused;
  an `http(s)` address with `?` or `#` is refused because a query or fragment can hold a token
  (`clone_url.rs` module comment). No refusal repeats the address, so a token pasted into it
  reaches no message (`github_remote.rs`).
- **Where:** `crates/core/src/write/clone_url.rs`, `crates/core/src/write/github_remote.rs`.
- **Test:** `a_query_or_fragment_in_an_http_address_is_refused_without_echoing_it`
  (`clone_url.rs`), `a_user_name_or_password_is_never_repeated` (`github_remote.rs`).

### A password in a clone address never reaches Git

- **Rule:** a password in a URL is cut out whole before Git runs, and Git asks for it through the
  credential prompt.
- **Why:** no part of it may reach Git's arguments, the process list or the new repository's
  `remote.origin.url` (`clone_url.rs`).
- **Where:** `CloneUrl::parse` in `clone_url.rs`.
- **Test:** `a_password_in_the_url_never_reaches_git_or_the_stored_address`
  (`crates/core/tests/remote_ops.rs`), `a_password_in_the_url_is_asked_for_instead_of_used`
  (`crates/askpass/tests/remote_prompt.rs`).

### Remote names follow one rule

- **Rule:** a remote memegit adds has 1 to 255 bytes of letters, digits, `.`, `_` and `-`, does
  not start with `.` or `-`, does not end with `.` or `.lock`, has no `..`, and is not `HEAD`.
  A name outside the rule is not kept in a step, not logged (`<name>`), and, when it could hold a
  secret, not quoted in a refusal.
- **Why:** `git remote remove` cannot remove a name with `]`, and other characters read like
  revisions or hide what they are; a name outside the rule may be an address with a token pasted
  into the wrong field (`remote_ops.rs`).
- **Where:** `remote_ops::is_remote_name`, `check_remote_name`, `kept_remote`,
  `may_hold_a_secret`.
- **Test:** `a_token_shaped_name_reaches_no_log_no_step_and_no_error` (`active_remote.rs`),
  `a_name_outside_the_rule_is_refused_before_git_runs` (`remote_add.rs`).

### One reading of the secret part of an address

- **Rule:** the screen, the undo records and the log read the user part of an address by one
  rule: a local path (`/`, `./`, `../`, `~/` first, or exactly `~`) or an address with no `@` has
  none; otherwise it runs from after a scheme at the very start (or from the start) to the last
  `@`; it is a sign-in name only when it is a plain name (`[A-Za-z0-9._-]+`) and the scheme is not
  HTTP(S) or FTP(S); any other user part is dropped whole and counts as a secret.
- **Why:** the address is untrusted configuration. A token is often written as the user name over
  HTTP(S). Reading by the last `@`, without parsing the authority, means nothing from before it
  survives. One rule for all three readers means the screen, a record and a log line can never
  disagree about what is secret (`remote_address.rs` module comment; the table's `about`).
- **Where:** `crates/core/src/write/remote_address.rs`: `user_part`, `user_part_of_text` (the
  same rule without the local-path test, for a word of running text), `cut` (what a tip or dialog
  shows: the user `git` of an SSH address is kept, the query and fragment go), `holds_secret_in`
  and `setting_holds_secret` (what a record may keep). The interface's twin is `splitUserInfo`,
  with `withoutPassword` and `userInfoShape`, in `src/features/remotes/CloneDialog.tsx`. The log
  uses the same reading in `oplog::strip_url_credentials`.
- **Test:** both suites read one table, `crates/core/tests/fixtures/remote_addresses.json`
  (143 cases, each with `shown`, `shape`, `cut`, `secret`, `log` and an optional `pw` that no
  reader may show): `the_table_shared_with_the_interface` (`remote_address.rs`),
  `the_address_table_shared_with_the_interface` (`oplog.rs`), and
  `src/features/remotes/addressTable.test.ts`. Seeded generated cases check that no three
  characters of a dropped part are shown (`a_generated_user_part_never_reaches_the_log`).

A rule for a change: a new place that shows, keeps or logs an address uses these functions; it
does not parse the address itself. A change to the reading changes the table, and both suites
must pass it.

### The references read gives each remote its address cut

- **Rule:** the address the interface receives for a remote is `cut`'s, with a flag when a user
  part was taken out.
- **Why:** the interface never holds a password or token from the configuration.
- **Where:** `crates/core/src/read/refs.rs` (`remote_address::cut`, `cut_drops_user`).
- **Test:** `the_references_read_gives_each_remote_its_address_cut_of_secrets`
  (`crates/core/tests/remote_manage.rs`).

## Secrets: what never reaches a command line, the log, a record or an error

### The GitHub token and the device code

- **Rule:** the token and the device code are `Secret`s, registered with the log's redactions the
  moment they exist, never sent to the interface, and the token goes only to the API host and to a
  sign-in run's one question.
- **Why:** see [github.md](github.md#where-the-token-lives-and-where-it-may-go).
- **Where:** `github::Secret`; `GithubAccount::connect_steps` and `GithubAccount::loaded` (calls to
  `redact`); `Endpoints::on_api`.
- **Test:** `connecting_keeps_the_token_in_the_store_only` (`account.rs`),
  `a_request_with_the_token_to_another_host_is_never_sent` (`http.rs`),
  `no_failure_repeats_the_token` (`api.rs`).

### Prompt answers

- **Rule:** a secret answer to a credential prompt is registered with the log's redactions before
  it is sent to the helper, and the helper never prints its token.
- **Why:** Git or a hook may echo what it was given.
- **Where:** `PromptHub::attach_log` (`prompt/hub.rs`); `crates/askpass/src/main.rs`.
- **Test:** `secret_answers_are_registered_for_redaction_before_delivery`
  (`crates/core/tests/prompt.rs`), `answers_are_never_written_to_the_operation_log`
  (`crates/askpass/tests/roundtrip.rs`).

### Stored setting values an undo puts back

- **Rule:** an undo that puts a stored value back logs, shows and reports the command with the
  value as `<value>`, the key only; a remote's settings are not kept at all when any may hold a
  secret.
- **Why:** the value is untrusted configuration and may be anything (`steps/remotes.rs`,
  `kept_settings`).
- **Where:** `ActionRun::Git::logged_as` (`steps/engine.rs`); `remotes::kept_settings`;
  `upstreams` (`upstream_value_passes`).
- **Test:** `a_secret_in_any_setting_of_the_remote_makes_each_step_final_and_keeps_no_value`
  (`remote_manage.rs`), `a_secret_in_any_setting_of_the_remote_is_said_in_neutral_words`
  (`steps/engine.rs`).

### Sign-in runs carry no trace

- **Rule:** a run the sign-in answers loses every `GIT_TRACE*`, `GIT_CURL_VERBOSE`,
  `GIT_SSL_NO_VERIFY`, `SSLKEYLOGFILE` and the `GIT_CONFIG_COUNT` family from its environment.
- **Why:** a trace writes the `Authorization` header to standard error and the log; a key log file
  would let a capture be read, token and all; injected configuration could set `http.*` or `url.*`
  past the repository-settings condition (`net.rs`, `SIGN_IN_ENV_REMOVE`).
- **Where:** `net::SIGN_IN_ENV_REMOVE`, applied through `GitCmd::env_remove`.
- **Test:** `traces_injected_settings_and_key_logs_are_removed_and_the_token_is_in_no_environment`
  (`crates/askpass/tests/sign_in.rs`).

### Lines that may hold a commit message

- **Rule:** a command whose new messages must reach no log line or error runs with
  `hide_subjects`: only whole lines of Git's message-free forms pass.
- **Why:** a message the person typed (a rebase's reword) is theirs, not the log's.
- **Where:** `runner::without_subjects`.
- **Test:** `no_run_of_a_subject_or_message_passes_whatever_it_holds` (`runner.rs` unit tests),
  `a_message_reaches_git_byte_for_byte_and_never_a_log_line` (`rebase_interactive.rs`).

### Sentences are the app's own

- **Rule:** an error the person sees is the app's sentence. Git's text appears only where the place
  shows it by design (the `detail`, a `fatal:` line in `failure_message`), redacted; GitHub's text
  appears only in two places, through `shown_text`.
- **Why:** Git's and a server's text is untrusted and may hold anything; a sign-in failure says
  `SIGN_IN_FAILED` "with nothing of Git's" (`runner.rs`).
- **Where:** `GitRunner::failure`, `runner::sign_in_failure`, `runner::push_denied_failure`,
  `github::shown_text`.
- **Test:** `a_failure_shows_no_secret_in_message_or_detail` (`crates/core/tests/runner.rs`),
  `each_failure_is_one_sentence_without_githubs_text_or_the_token` (`repos.rs`).

## Redaction

`crates/core/src/oplog.rs`, `scrub`, is the one redaction. `OpLog::redact` applies it to anything
shown outside the log too (error details, standard error lines before they become events).
`oplog::redact_anywhere` applies it, with every secret any log of this process registered, for a
read that runs Git with no log at hand (the status read, `Repo` opening).

### What `scrub` does, in order

1. Every registered secret becomes `[redacted]`, in the order the secrets were registered.
2. `strip_url_credentials`: in every word holding `://`, the user part is dropped whole (by
   `user_part_of_text`) and marked `[…]@` unless it is a plain name, then the query and fragment
   go, decided on the original word (`remote_address::without_user`). A word ends at a space, a
   line break, a quote, `<` or `>`; a tab does not end it. A word without `://` (an email address,
   `user@host:path` in prose) is left as it is.

### Why the order matters

- **Rule:** registered secrets are replaced first, then addresses are stripped.
- **Why:** stripping changes the text. A registered secret that holds a whole address (with its
  user part) would no longer match once its user part became `[…]@`, and a token inside it would be
  masked piecemeal. The test registers a secret holding a whole address before the token inside it
  and requires the whole address to become `[redacted]`.
- **Where:** `oplog::scrub`; `OpLog::add_redaction` (which also scrubs entries already kept).
- **Test:** `a_registered_token_inside_an_address_of_each_shape_is_masked` (`oplog.rs`). A second
  pass gives the same text: `a_second_pass_gives_the_same_text`.

### Redaction is applied before text is cut

- **Rule:** standard error is cut only at line ends, and a line longer than 64 KiB is not delivered
  to the line callback.
- **Why:** a piece of a line could end inside a secret that redaction would then miss (`runner.rs`,
  `MAX_LINE_BYTES`, `CappedBytes`).
- **Where:** `runner::LineSplitter`, `runner::CappedBytes`.
- **Test:** `kept_stderr_is_cut_only_at_line_ends_so_a_secret_across_a_cut_is_redacted` and
  `a_line_longer_than_64_kib_is_not_delivered` (`runner.rs` unit tests).

### Text from Git or a repository on screen

- **Rule:** text from Git, a remote or a hook is shown through `visibleText`; a name put in a
  sentence goes through `oneLine`; prompt text through `prompt::clean_text`; progress only as the
  app's own phase names.
- **Why:** control characters, bidirectional marks and invisible format characters could reorder,
  hide or imitate what is around them; a name could add lines to a sentence
  (`src/features/oplog/text.ts`; `progress.rs`).
- **Where:** `visibleText` and `oneLine` in `src/features/oplog/text.ts`; `prompt::clean_text`;
  `progress::parse_line`.
- **Test:** `prompt_text_is_capped_and_stripped_of_control_characters`
  (`crates/core/tests/prompt.rs`); the interface's tests in `src/features/oplog/oplog.test.tsx`.

## The Keychain

- **Rule:** the GitHub sign-in is one generic password item in the login Keychain, service
  `com.memegit.app.github`, account `github.com`; nothing else of the app is kept there, and the
  Keychain's own messages are not shown.
- **Why:** the token lives in the Keychain and in memory, "and nowhere else" (`account.rs`); the
  Keychain's message "says nothing the person can act on" (`platform/github.rs`).
- **Where:** `KeychainStore` in `crates/core/src/platform/github.rs`; read once, on first use, by
  `GithubAccount::loaded`, never at launch.
- **Test:** `connecting_keeps_the_token_in_the_store_only` (`account.rs`, with `MemoryStore`).

## The clipboard

- **Rule:** the app copies only the device flow's user code, commit ids (`Copy N commit ids`) and a
  pull request's number (`Copy number`); never the device code or the token.
- **Why:** `GithubAccount::connect_show`: "Only the user code is given to `copy`: never the device
  code." The user code goes to `/usr/bin/pbcopy` on standard input, never on a command line.
- **Where:** `platform::github::copy_text`; `GithubAccount::connect_show`; the interface's
  `copyText` (`src/features/clipboard/copy.ts`) and the connect dialog's copy button
  (`src/features/github/ConnectDialog.tsx`).
- **Test:** `a_connect_opens_and_copies_once_when_it_first_has_its_code` (`account.rs`).

## The browser

- **Rule:** the app opens only GitHub's device page and pages it builds itself (a repository, a
  branch, a commit, a pull request, a repository's pull requests), each read back and rebuilt byte
  for byte before `/usr/bin/open` runs.
- **Why:** an address from an answer or the interface could lead anywhere (`web.rs`).
- **Where:** `platform::github::open_device_page`, `open_github_page`, `is_github_page`;
  `web::GithubPage::parse`.
- **Test:** the cases in `platform/github.rs`'s tests (`https://github.com/settings/tokens`,
  `https://github.com.evil.example/o/r/pull/1` and others are refused).

## Worktree paths

- **Rule:** a new worktree's folder is a full path, outside every worktree's working folder and the
  Git folder, missing or empty, decided on its normalised path with links resolved; an existing
  worktree is acted on only by its listed path, never the main one, never the one this tab shows.
- **Why:** a worktree inside another would mix their files; removing the shown one would pull the
  tab out from under itself (`worktree_ops.rs`).
- **Where:** `worktree_ops::check_folder`, `resolved`, `linked_at`, `remove_in_turn`.
- **Test:** `a_folder_with_dot_dot_is_decided_on_its_normalised_path`,
  `removing_from_a_linked_tab_never_offers_the_main_worktree` (`worktree_ops.rs`).

## The person's own SSH setup and Git configuration

### The person's SSH command wins

- **Rule:** the app sets `GIT_SSH_COMMAND` only when the person has no SSH command of their own
  (`GIT_SSH_COMMAND`, `GIT_SSH`, `core.sshCommand`); any doubt leaves their setup as it is.
- **Why:** the person's setup is theirs; `core.sshCommand` is asked of Git itself because the
  child's environment can name other configuration files (`runner.rs`, `ssh_command`).
- **Where:** `GitRunner::ssh_command`, `runner::own_ssh_command`.
- **Test:** `the_persons_git_ssh_command_wins`, `the_persons_core_ssh_command_wins`,
  `a_background_fetch_leaves_the_persons_ssh_command_untouched` (`ssh_identity.rs`).

### The app's key is offered only to GitHub over SSH

- **Rule:** the app's own key is offered only for a `github.com` SSH address, only while the key is
  a regular file, and only through `-o IdentityFile` for that command.
- **Why:** the key was added to the person's GitHub account and is for nothing else.
- **Where:** `GitRunner::ssh_command`, `runner::is_github_ssh`, `runner::identity_option`.
- **Test:** `every_github_ssh_form_counts_and_other_addresses_do_not` (`ssh_identity.rs`).

### The person's Git configuration is never changed outside the repository

- **Rule:** the app writes configuration only with `git config --local` (upstreams, remotes,
  `memegit.activeRemote`, `gitflow.*`); settings for one command go through the environment or
  `-c`, never into a file.
- **Why:** the global and system settings are the person's; the sign-in "honours" them (`net.rs`).
  No `--global` or `--system` write exists in the core.
- **Where:** the `git config` calls in `branch_ops`, `remote_ops`, `flow_ops` and the undo actions;
  `GitCmd::config` and `NetPlan::apply`.
- **Test:** `the_persons_global_rewrites_decide_the_address_as_git_does` (`sign_in_plan.rs`) shows
  global settings are read, not replaced.

### Prompts never bypass the person's helpers outside a sign-in run

- **Rule:** a run the sign-in does not answer starts exactly as before, with the person's own
  credential helpers and prompts.
- **Why:** `net.rs` module comment: "its plan is plain and it starts exactly as before".
- **Where:** `net::net_plan` (every refusal returns `NetPlan::default()`); `NetPlan::apply`.
- **Test:** `a_plain_plan_leaves_the_command_unchanged` (`net.rs`),
  `a_plain_run_still_asks_the_person` (`crates/askpass/tests/sign_in.rs`).

## What a removal may take

- **Worktree removal** is forced only for what the dialog named (uncommitted files, checked-out
  submodules), and deletes only the branch the dialog named, only after the worktree is gone
  (`worktree_ops::remove_in_turn`). Test:
  `a_dirty_worktree_is_removed_by_force_once_confirmed_and_undo_says_the_files_are_gone`.
- **Discard** checks every path first; a path outside the repository, reached through a link or a
  file, or a separate repository stops it before anything is deleted. A symbolic link is removed,
  never followed (`index_ops::discard`). Test:
  `discard_removes_an_untracked_symlink_to_a_folder_not_its_target` (`index_ops.rs`).
- **Branch delete** without force is refused for unmerged commits; the checked-out branch is always
  refused (`branch_ops::branch_delete`). Test: `delete_unmerged_without_force_is_not_merged`.
- **Remote removal** removes the `memegit.activeRemote` key only when it names the remote, and is
  refused when the remote changed since the dialog (`remote_manage::remote_remove`).
- **Deleting a remote branch** uses `--force-with-lease` at the commit last fetched; one that moved
  is not deleted (`remote_ops::delete_remote_branch`).
- **Undo folders**: `UndoStore::sweep` removes only folders named for processes that ended, never a
  live process's, never one not named `<pid>-…`, and removes a file or link entry without following
  it (`steps/record.rs`).
- **A cancelled clone's files** are removed without following links out of the folder. Test:
  `cleanup_after_a_cancelled_clone_never_follows_links_out_of_the_folder` (`remote_ops.rs`).
- **The SSH key**: `key::remove` deletes only the two files of the key pair; a pending pair of
  another run is never touched (`key.rs`).

## Undo never overwrites what moved

- **Rule:** an undo's checks compare the repository with what the step recorded, never with the
  state as it is now, and every check runs before the first action.
- **Why:** an undo must not overwrite work done after the step; see
  [undo.md](undo.md#the-checks-what-an-undo-compares-with).
- **Where:** `steps/engine.rs` (`prepare`, `retake`), `steps/refs.rs` (`ref_at`), `steps/files.rs`
  (`paths_late`).
- **Test:** `undo_run_checks_again_and_refuses_what_moved_after_the_plan` (`undo_refs.rs`),
  `a_stuck_finish_refuses_a_tracked_file_edited_after_the_stop` (`steps/files.rs`).

## How tests keep away from the real machine

- **Home and Git configuration.** `TestRepo` (`crates/core/tests/common/mod.rs`) runs Git with
  `GIT_CONFIG_NOSYSTEM=1` and a global configuration of its own. `TestRepo::clean_env` builds an
  environment from nothing: `PATH`, `HOME` set to an empty folder of the test's own, and the
  isolation variables.
- **Network.** Git may reach local folders only (`ONLY_FILES`, `GIT_ALLOW_PROTOCOL=file`). A test
  that needs a local HTTP listener on 127.0.0.1 adds `http` (`ALLOW_LOCAL_HTTP`), never `https`; a
  test with a stand-in `ssh` on `PATH` adds `ssh` (`ALLOW_STAND_IN_SSH`). Test:
  `the_test_environment_refuses_https_before_connecting` (`net_runs.rs`). GitHub requests go to a
  local server (`Endpoints::local`, `github/test_server.rs`); the agent then ignores a proxy from
  the environment.
- **Keychain.** Tests use `MemoryStore` (`github/mod.rs`) through `GithubAccount::new_at` or
  `AppState::use_github_store`. `KeychainStore` itself is compiled into test builds; nothing but
  these seams keeps a test from reaching it.
- **Clipboard and browser.** `copy_text` and the browser opener are not compiled into tests: their
  twins run nothing and fail (`No clipboard in tests.`, `No browser in tests.`). Tests:
  `tests_open_no_browser_and_copy_nothing` (`platform/github.rs`),
  `tests_start_with_no_browser_and_no_clipboard` (`src-tauri/src/commands/github.rs`).
- **The sign-in's address check** has a test seam, `GitRunner::force_sign_in_for_tests`, and the
  hub's question one, `PromptHub::expect_sign_in_question_for_tests`; both exist only with the
  `test-support` feature, never in a build of the app.
