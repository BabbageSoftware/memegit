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

- **Everything the interface sends.** The write and command modules state the rule: a path, a
  name, an index or an id from the interface is compared with a list the core has just read, or
  checked by shape, before anything acts on it, and is not taken as proof of what exists. The
  rules below name the places that keep it.
- **Values from Git's configuration.** Addresses, upstream settings, remote names and tool names
  can be written by hand or by another program. They are read in-process and checked. A name
  reaches Git after `--` or `--end-of-options`, or as a value an undo writes back after `--` (the
  settings of a deleted branch included: see
  [Stored setting values an undo puts back](#stored-setting-values-an-undo-puts-back)). There is
  one exception: the merge tool's name goes as `--tool=NAME` once it passed its strict shape check
  (`merge_tool_ops.rs` module comment).
- **What GitHub answers.** Names are validated, only listed fields are kept, addresses are built
  by the app, and no redirect is followed. See [github.md](github.md#how-answers-are-treated).
- **Names and paths from a repository.** Branch names, paths, commit messages and Git's own output
  can hold control or format characters. Where the interface shows such text it uses its text rules
  (see [Text from Git or a repository on screen](#text-from-git-or-a-repository-on-screen)); names
  given back to Git follow the rules under [Running Git](#running-git).

## Input from the interface

### A path or name is acted on only when it is one the core has just listed

- **Rule:** a worktree path, a conflicted path, a remote name or a stash entry from the interface
  is acted on only when it is, byte for byte, one the core lists inside the same write turn.
- **Why:** the interface's list may be stale, and a value from outside must never name something
  the person did not choose (`worktree_ops.rs` module comment; `stash_ops.rs`: "an entry saved
  meanwhile can never make the person's choice act on another entry").
- **Where:** `worktree_ops::linked_at` (in `worktree_remove` and `remove_in_turn`);
  `merge_tool_ops` (the path must be one the index lists as conflicted now);
  `remote_ops::listed_remote` and `remote_manage` (the name must be one `git remote` lists, set
  up in the repository's own settings); `stash_ops` (`stash@{index}` must still be the listed
  commit).
- **Test:** worktrees: `only_a_linked_worktree_just_listed_is_removed`
  (`crates/core/tests/it/worktree_ops.rs`); the merge tool:
  `nothing_runs_for_a_path_or_setting_the_core_does_not_accept` (`merge_tool.rs`, with `c.txt`
  not conflicted and `*.txt`); remotes: `a_token_shaped_name_reaches_no_log_no_step_and_no_error`
  (`active_remote.rs`, a name not listed) and
  `a_remote_outside_this_repositorys_settings_or_starting_with_a_dash_is_refused`
  (`remote_manage.rs`). No test is named here for the stash part.
- **Windows form (written, not yet built or run there):** a worktree path is compared after a
  fixed rewrite of both sides: a leading `\\?\` is dropped, a leading `\\?\UNC\` becomes `\\`,
  `/` becomes `\` and the drive letter is upper-cased (`platform::listed_path_matches`). Nothing
  else changes, so the rest of the path is compared byte for byte, case and all. That is
  stricter than port-spec 4: past the drive letter, case counts, and a lower-case `\\?\unc\` is
  not rewritten, so such a path matches nothing and is refused. The path given back to Git after
  `--` is the one Git listed. A conflicted path, or the conflicted file a merge tool is opened on, that
  cannot be a path on Windows (`platform::listed_path_allowed`) is refused before anything
  runs.

### A path inside the repository is checked by its text, then on disk before content is written

- **Rule:** a repository-relative path from the interface is refused when it is empty, absolute,
  holds a NUL, or has a component that is empty, `.`, `..` or `.git` in any letter case; the
  conflict editor's save writes content only after the path is also resolved inside the working
  tree.
- **Why:** `Repo::check_relative` touches no file system and follows no link, so a tracked link
  pointing outside still passes it; `Repo::resolve_inside` is for reading or writing content.
- **Where:** `crates/core/src/repo.rs`, `Repo::check_relative` (called by `index_ops`,
  `conflict_ops`, the reads and `steps/files.rs`) and `Repo::resolve_inside` (called by
  `conflict_ops::file_write`, line staging's file mode and `read/file.rs`). Discard makes its own
  checks on disk (see [What a removal may take](#what-a-removal-may-take)).
- **Test:** `resolve_inside_rejects_a_symlink_that_leaves_the_repo`
  (`crates/core/tests/it/repo.rs`), `file_write_outside_the_repo_is_refused` (`conflict_ops.rs`).
- **Windows form (written, not yet built or run there):** `check_relative` also splits on `\`
  and refuses a component Windows cannot hold or reads as something else (Git's
  `is_valid_win32_path` and NTFS `.git` rules, through `platform::path_allowed`).
  `resolve_inside` compares two canonical paths with `platform::canonical_starts_with`: the drive
  or share without letter case, every later component byte for byte. So in a case-sensitive
  folder a sibling `C:\code\R` is not inside the repository `C:\code\r`, and `C:\code\repo2` is
  never inside `C:\code\repo`. The `.git` check after it folds case, which only refuses more.
  Tested by `windows_canonical_paths_are_inside_only_by_exact_components` (`platform` unit tests,
  run on every system).

### A folder the core writes into is one a picker returned

- **Rule:** a clone goes into a folder inside the folder the clone picker returned last in this
  run (the parent is checked; the clone's own folder is named from the address); a new
  repository's folder must be the folder the `On GitHub` picker returned last.
- **Why:** a folder named by the interface alone could be anywhere on disk.
- **Where:** `AppState::check_clone_dest` (called by `commands/remote.rs` `clone_into` with the
  parent, before `clone_target` adds the name) and `AppState::check_create_folder`
  (`src-tauri/src/state.rs`). The refusals read `Choose the folder to clone into with the folder
  picker, then clone again.` and `Choose the folder with the folder picker, then create the
  repository again.`
- **Test:** `a_clone_into_a_folder_not_picked_in_this_run_is_refused`
  (`src-tauri/src/commands/remote.rs`), `only_the_folder_the_picker_returned_is_accepted`
  (`src-tauri/src/commands/github_repos.rs`).

### What a confirmation named is compared again inside the turn

- **Rule:** a removal, a forced push and an undo drop are refused when what is there now differs
  from what the confirmation showed.
- **Why:** the person agreed to what they saw; anything else changed since is not agreed to.
- **Where:** `remote_manage::remote_remove` and `worktree_ops::remove_in_turn` (`STALE`),
  `remote_ops::push` (`The push changed since you confirmed it. Push again to see what it does
  now.`), `RepoWriter::undo_drop` (`This step changed while you were asked. Look again.`).
- **Test:** `a_forced_push_is_refused_once_the_destination_changed`
  (`crates/core/tests/it/active_remote.rs`), `a_stale_confirmation_deletes_nothing`
  (`worktree_ops.rs`), `a_drop_that_would_give_up_more_than_was_named_is_refused`
  (`steps/files.rs`).

### Every write to an open repository goes through the queue

- **Rule:** every write to an open repository is one public `RepoWriter` method that takes the
  repository's write turn; each is a step, except the methods `NOT_A_STEP` lists
  (`push_target`, a read in-process that takes no turn and runs no Git; `file_write`, the
  conflict editor's save, which has its own undo; `background_fetch`, which never reaches the
  timeline). A clone and the checkout
  after a clone the sign-in answered are free functions with no repository turn
  (`FREE_FUNCTIONS`).
- **Why:** checks, the command and the reading of its result happen with no other write in
  between (`write/queue.rs`); a step is recorded for undo (`steps/wrap.rs`).
- **Where:** `RepoWriter::step` in `steps/wrap.rs`; `STEPS`, `NOT_A_STEP` and `FREE_FUNCTIONS` in
  `steps/spec.rs`.
- **Test:** `every_public_write_method_is_a_step_or_listed` (`crates/core/tests/it/steps.rs`),
  `writes_on_one_repo_never_overlap` (`crates/core/tests/it/runner.rs`).

## Running Git

### Git runs with an argument vector, never through a shell

- **Rule:** every Git command is an explicit argument vector and working directory.
- **Why:** nothing in a name or path can be read by a shell (`runner.rs` module comment).
- **Where:** `GitRunner::run`, `tokio::process::Command::new(&self.git.path).args(&args)`.
- **The one shell line:** the `GIT_SSH_COMMAND` the app composes, which Git runs through `sh`.
  It holds only fixed words and the app's key path, single-quoted for the shell and
  double-quoted for ssh. A key path holding `'`, `"`, `\`, `%`, `$` or a control character, or
  one that is not absolute or not UTF-8, gets no identity option (`runner::identity_option`).
  A change to that line keeps this: nothing but the key path is put in it.
  On Windows (written, not yet built or run there) Git runs the line through the `sh` it ships,
  and the key path is written with `/` and must also pass `platform::identity_path_rule`: a
  drive letter, `:` and `/` first; no backtick, `\`, second `:` or `//`; no component that is
  empty, `.`, `..`, ends in a dot or a space, or is a device name such as `NUL` or `COM1`. A path
  that fails gets no identity option, as above.
- **Test:** `arguments_are_never_interpreted_by_a_shell` (`crates/core/tests/it/runner.rs`).

### A name from the interface or a repository reaches Git after `--` or `--end-of-options`

- **Rule:** branch names, revisions, remote names, addresses, tag names and paths go after `--`,
  after `--end-of-options`, or inside a full reference name; a name starting with `-` is refused
  first.
- **Why:** no name can be read as an option (`branch_ops.rs`, `history_ops.rs`, `remote_ops.rs`
  module comments).
- **Where:** `history_ops::revision_arg`, `branch_ops`, `remote_ops`, `tag_ops`, `flow_ops`.
- **Test:** `branch_named_like_an_option_is_never_parsed_as_one` (`branch_ops.rs`).

### Paths are literal

- **Rule:** the commands that pass paths from the interface or a record set
  `GIT_LITERAL_PATHSPECS=1`, so each pathspec is a literal path, and paths go on standard input
  where the command can read them. The variable is set per command, not by `child_env`: a new
  command that passes a path sets it.
- **Why:** a file named `*.txt`, `:(top)x` or `--force` is that one file (`index_ops.rs` module
  comment).
- **Where:** `index_ops::literal`, `index_ops::from_stdin`; `merge_tool_ops`; `conflict_ops`
  (`git rm` under `--literal-pathspecs`); undo actions marked `literal` (`engine::run_action`).
- **Test:** `staging_a_file_named_dash_dash_force_and_one_with_quotes` (`index_ops.rs`),
  `take_and_mark_resolved_treat_paths_literally` (`conflict_ops.rs`).

### No prompt or editor opens, and the environment cannot redirect Git

- **Rule:** each child starts from an empty environment plus the login shell's (or, when that
  lookup fails, the one GitPerseus was started with), less `PWD`, `OLDPWD`, `SHLVL` and `_`
  (`SHELL_SESSION_VARS`) and the variables that redirect Git or that Git sets for its own
  children, with prompts and editors turned off.
- **Why:** `REDIRECT_VARS` would point Git at another repository, index, object store or
  configuration file (`GIT_CONFIG`: `git config` with no location option would read and write
  only that file, while every other command reads the repository's own, so the sign-in's
  configuration read could miss a blocking setting the run then uses);
  `GIT_CHILD_VARS` inherited from a hook would change what Git does; a prompt or editor would hang
  the command (`runner.rs`).
- **Where:** `runner::child_env`.
- **Test:** `redirecting_variables_tracing_and_lc_all_are_replaced` and
  `removed_variables_never_reach_the_child_and_nothing_else_changes` (`runner.rs` unit tests),
  `sets_every_required_environment_variable` (`crates/core/tests/it/runner.rs`),
  `delete_undo_writes_settings_only_to_the_repositorys_own_file` (`undo_refs.rs`),
  `git_config_in_the_environment_does_not_hide_a_blocking_setting` (`sign_in_plan.rs`).

### Git's program-running transports are never reached

- **Rule:** every run that talks to a server runs with `-c protocol.ext.allow=never -c
  protocol.fd.allow=never`: clone, fetch (also inside a pull), `pull_branch`, push and deleting a
  remote branch (`remote_ops`), pushing a tag (`tag_ops`), the pull request fetch (`pull_ops`)
  and the background fetch. The clone gate also refuses `<transport>::address`. Other commands,
  such as `git remote add` or `git config`, do not carry the settings.
- **Why:** neither a pasted address nor one stored in a configuration (or a submodule's) can make
  Git run a program (`remote_ops.rs` module comment).
- **Where:** `remote_ops::NO_PROGRAM_TRANSPORTS`; `clone_url::check_clone_url`.
- **Test:** `clone_url_with_ext_transport_is_refused` (`crates/core/tests/it/remote_ops.rs`).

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
  `git@github.com:OWNER/REPO` and `ssh://git@github.com/OWNER/REPO`, each with an optional
  `.git` and an optional trailing `/`, the host in any letter case (`github_remote.rs` module
  comment).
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
  (`crates/core/tests/it/remote_ops.rs`), `a_password_in_the_url_is_asked_for_instead_of_used`
  (`crates/askpass/tests/remote_prompt.rs`).

### Remote names follow one rule

- **Rule:** a remote GitPerseus adds has 1 to 255 bytes of letters, digits, `.`, `_` and `-`, does
  not start with `.` or `-`, does not end with `.` or `.lock`, has no `..`, and is not `HEAD` in
  any letter case.
  A name outside the rule is not kept in a step, not logged (`<name>`), and, when it could hold a
  secret, not quoted in a refusal.
- **Why:** `git remote remove` cannot remove a name with `]`, and other characters read like
  revisions or hide what they are; a name outside the rule may be an address with a token pasted
  into the wrong field (`remote_ops.rs`).
- **Where:** `remote_ops::is_remote_name`, `check_remote_name`, `kept_remote`,
  `may_hold_a_secret`.
- **Test:** `a_token_shaped_name_reaches_no_log_no_step_and_no_error` (`active_remote.rs`),
  `a_name_outside_the_rule_is_refused_before_git_runs` (`remote_add.rs`).

### One reading of where the user part of an address ends

- **Rule:** the screen and the undo records read the user part of an address by one rule: a
  local path (`/`, `./`, `../`, `~/` first, or exactly `~`) or an address with no `@` has none;
  otherwise it runs from after a scheme at the very start (or from the start) to the last `@`; it
  is a sign-in name only when it is a plain name (`[A-Za-z0-9._-]+`) and the scheme is not
  HTTP(S) or FTP(S); any other user part counts as a secret and is dropped whole. An HTTP(S) or
  FTP(S) address with a query or fragment also counts as holding a secret (`holds_secret_in`).
  Which settings are read as addresses and which as ref names is on
  [undo.md](undo.md#what-is-never-recorded).
- **Where the log differs, on purpose:** the log finds the user part by the same reading of where
  it ends (`user_part_of_text`, with no local-path test, since a word of running text is not one
  address), but only in a word holding `://`. There it drops every user part, a sign-in name too
  (`ssh://git@github.com/o/r.git` is logged as `ssh://github.com/o/r.git`), and the query and
  fragment. A word without `://` is left as it is, so a password in an scp-like address (a user
  name, `:`, the password, then `@host:path`) reaches a log line unless it is a registered secret.
- **Why:** the address is untrusted configuration. A token is often written as the user name over
  HTTP(S). Reading by the last `@`, without parsing the authority, means nothing from before it
  survives. The screen and a record agree because they use the same functions; the log reads
  running text, where a word without `://` may be an email address or prose
  (`remote_address.rs` module comment; the table's `about`).
- **Where:** `crates/core/src/write/remote_address.rs`: `user_part`, `user_part_of_text` (the
  same rule without the local-path test, for a word of running text), `cut` (what a tip or dialog
  shows: the user `git` of an SSH address is kept, the query and fragment go), `holds_secret_in`
  and `setting_holds_secret` (what a record may keep). The interface's twin is `splitUserInfo`,
  with `withoutPassword` and `userInfoShape`, in `src/features/remotes/CloneDialog.tsx`;
  `withoutPassword` keeps the query and fragment, unlike `cut`. The log's reading is
  `oplog::strip_url_credentials`.
- **Test:** both suites read one table, `crates/core/tests/fixtures/remote_addresses.json`
  (143 cases, each with `shown`, `shape`, `cut`, `secret`, `log` and an optional `pw` that `cut`
  may not show, nor the log for an address holding `://`): `the_table_shared_with_the_interface`
  (`remote_address.rs`),
  `the_address_table_shared_with_the_interface` (`oplog.rs`), and
  `src/features/remotes/addressTable.test.ts`. Seeded generated cases check that no three
  characters of a dropped part are shown (`a_generated_user_part_never_reaches_the_log`).

A rule for a change: a new place that shows, keeps or logs an address uses these functions; it
does not parse the address itself. A change to the reading changes the table, and both suites
must pass it.

### The references read gives each remote its address cut

- **Rule:** the address the interface receives for a remote is `cut`'s, with a flag when a user
  part was taken out.
- **Why:** the address the interface receives holds no password or token from the
  configuration.
- **Where:** `crates/core/src/read/refs.rs` (`remote_address::cut`, `cut_drops_user`).
- **Test:** `the_references_read_gives_each_remote_its_address_cut_of_secrets`
  (`crates/core/tests/it/remote_manage.rs`).

## Secrets: what never reaches a command line, the log, a record or an error

### The GitHub token and the device code

- **Rule:** the token and the device code are `Secret`s, registered with the log's redactions the
  moment they exist, never sent to the interface, and the token goes only to the API host and to a
  sign-in run's one question. It never goes on a command line, into Git's configuration, into a
  step record or into an event. Plain copies of it do stay in memory: the redaction lists keep it
  until the app quits, also after a disconnect (the full list is on
  [github.md](github.md#where-the-token-lives-and-where-it-may-go)).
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
  (`crates/core/tests/it/prompt.rs`), `answers_are_never_written_to_the_operation_log`
  (`crates/askpass/tests/roundtrip.rs`).

### Stored setting values an undo puts back

- **Rule:** an undo that puts a stored setting back, a remote's or a deleted branch's, logs,
  shows and reports the command with the value as `<value>`, the key only, and writes it with
  `git config --local --add --`; a remote's settings are not kept at all when any may hold a
  secret; an upstream setting is kept only when it passes the same question and the shape rule.
- **A deleted branch's settings** (a branch delete, or a worktree removal that deletes its
  branch):
  - Captured in the step's before-record from the repository's own common config file only
    (`<common git dir>/config`, read and parsed by `refs::local_config`): every entry of the
    `[branch "<name>"]` sections whose subsection is the branch's name byte for byte, in file
    order, keyed `branch.<name>.<var>`. Included files, `config.worktree`, the global and the
    system file are not read.
  - Checked by `refs::kept_branch_config`: only the vars `remote` and `merge`, by the shape rule
    (`upstream_value_passes`: `remote` is `.` or a remote name, `merge` is `refs/heads/NAME`).
    If either fails, both are left out. Every other entry (`pushRemote`, `description`, …) is
    kept as it is; no entry is asked `setting_holds_secret` or tested for being text, which is
    why its value is never shown.
  - Kept in memory only, in the tab's timeline (`RefsRecord::branch_config`), and gone with the
    tab.
  - Written back, after the branch is made again, with one
    `git config --local --add -- KEY VALUE` per entry in file order (a valueless entry as
    `true`), built by `refs::branch_settings_back` through `remotes::put_back` (`refs.rs`
    `undo_delete`, `worktrees.rs` `undo_remove`). A value that begins with `-` is a value. The
    runner removes an inherited `GIT_CONFIG` (`REDIRECT_VARS`), so the write lands in the
    repository's own file and the undo completes. Repeated entries come back in order; an
    empty value, one holding a newline, and one Git must quote or escape in the file (leading
    or trailing spaces, a tab, `#`, `;`, `"`, `\`) come back as Git read them.
  - Logged, planned and reported (the half-way error and the finishing plan included) as
    `git config --local --add -- KEY <value>`. Git's output for the command, which the log keeps
    and an error shows as its detail, does not carry the value either: Git's failures for it
    name the key or the file, and Git's tracing, which would print the whole argument list, is
    off for every run of the runner (see
    [No Git the runner starts carries Git's trace](#no-git-the-runner-starts-carries-gits-trace)).
  - Limits, not changed: a value that is not text (not valid UTF-8) is written back with each
    invalid sequence (one or more bytes) replaced by U+FFFD, and the plan does not say so. An
    entry written without a value comes back as `KEY = true`: the same meaning for a boolean
    key, but a string key so written (`pushRemote` with no `=`, which Git reads as a missing
    value) then names `true`.
  - Acted on only under a key `branch.<name>.<var>` of exactly that branch, with a variable name
    Git reads (a letter, then letters, digits and `-`; no dot, so Git reads the subsection as the
    name); any other key, or a name that is empty or holds a newline or a NUL, makes the undo not
    supported before anything is written. Git escapes a `"` of the name in the section header.
    Git's own `branch -D` leaves the section of a branch whose name holds a `]`, so the undo of that
    delete refuses with the line of settings that exist again.
- **Why:** the value is untrusted configuration and may be anything (`steps/remotes.rs`,
  `kept_settings`).
- **Where:** `ActionRun::Git::logged_as` (`steps/engine.rs`); `remotes::put_back`,
  `remotes::kept_settings`; `refs::branch_settings_back`; `upstreams` (`upstream_value_passes`).
- **Test:** `a_secret_in_any_setting_of_the_remote_makes_each_step_final_and_keeps_no_value`
  (`remote_manage.rs`); `delete_undo_never_shows_a_value_it_writes_back`,
  `delete_undo_writes_a_value_that_looks_like_an_option_back_as_a_value`,
  `delete_undo_writes_settings_only_to_the_repositorys_own_file`,
  `delete_undo_keeps_a_value_out_of_gits_trace`,
  `delete_undo_puts_back_repeated_empty_and_multi_line_values_as_git_stored_them`,
  `delete_undo_puts_back_values_git_quotes_and_escapes_byte_for_byte`,
  `delete_undo_of_a_branch_named_with_a_quote_and_a_dot_writes_its_own_section_only`,
  `delete_undo_of_a_branch_named_with_a_bracket_refuses_before_writing` (`undo_refs.rs`);
  `remove_undo_never_shows_a_value_it_writes_back`,
  `remove_undo_writes_a_value_that_looks_like_an_option_back_as_a_value`,
  `remove_undo_keeps_a_value_out_of_gits_trace` (`worktree_ops.rs`);
  `remote_undo_keeps_a_value_it_puts_back_out_of_gits_trace` (`remote_manage.rs`);
  `branch_settings_back_keeps_to_the_branchs_own_section_and_hides_values` (`steps/refs.rs`).

### No Git the runner starts carries Git's trace

- **Rule:** every Git the runner starts loses the inherited `GIT_TRACE*` (`GIT_TRACE`,
  `GIT_TRACE_PACKET`, `GIT_TRACE_CURL`, `GIT_TRACE2*` among them) and `GIT_CURL_VERBOSE`, and
  runs with `GIT_TRACE2=0`, `GIT_TRACE2_EVENT=0` and `GIT_TRACE2_PERF=0`. A value in the
  environment wins over a `trace2.normalTarget`, `eventTarget` or `perfTarget` in the person's
  global or system file (checked with Git 2.54). A variable the app sets for one run
  (`GitCmd::extra_env`) is kept.
- **Why:** a trace writes the command's whole argument list, and for a sign-in run the
  `Authorization` header, to standard error. The log keeps standard error as the command's
  output and an error shows it as its detail; the log's scrub reads only words holding `://`.
  So a value shown as `<value>` (an undo's put-back) or the token would be there in full. Trace
  lines would also break the parsing of Git's messages.
- **Cost:** Git's own tracing does not record the Git commands the runner starts; the operation
  log is the record of them. That includes trace2 telemetry an organisation sets up with a
  `trace2.*Target` in the system configuration file: the variables set to `0` win over it, so it
  records none of these runs either.
- **Not covered:** three Git starts do not go through the runner and keep an inherited
  `GIT_TRACE*` or `GIT_CURL_VERBOSE`, with trace2 not set to `0`: the status read's
  `git status` (`read/status.rs`, `run_git_status`), `git init` (`Repo::init`) and
  `git --version` at launch (`platform/mod.rs`, `git_version`)
  ([../reference/git-config.md](../reference/git-config.md#git-processes-started-outside-the-runner)).
- **Where:** `runner::TRACE_VARS` and `runner::TRACE2_OFF`, in `runner::child_env`.
- **Test:** `redirecting_variables_tracing_and_lc_all_are_replaced` (`runner.rs` unit tests);
  `delete_undo_keeps_a_value_out_of_gits_trace` (`undo_refs.rs`),
  `remove_undo_keeps_a_value_out_of_gits_trace` (`worktree_ops.rs`),
  `remote_undo_keeps_a_value_it_puts_back_out_of_gits_trace` (`remote_manage.rs`);
  `traces_injected_settings_and_key_logs_are_removed_and_the_token_is_in_no_environment`
  (`crates/askpass/tests/sign_in.rs`).

### Sign-in runs carry no key log or injected configuration

- **Rule:** a run the sign-in answers, and its configuration read, also lose `GIT_SSL_NO_VERIFY`,
  `SSLKEYLOGFILE` and the `GIT_CONFIG_COUNT` family from their environment.
- **Why:** a key log file would let a capture be read, token and all; injected configuration
  could set `http.*` or `url.*` past the repository-settings condition (`net.rs`,
  `SIGN_IN_ENV_REMOVE`).
- **Where:** `net::SIGN_IN_ENV_REMOVE`, applied through `GitCmd::env_remove` and the read's probe.
- **Hooks:** such a run also sets `core.hooksPath` to `platform::no_hooks_path()`, so no hook
  starts while the sign-in answers. On Unix that is `/dev/null`, which is not a folder. On
  Windows (written, not yet built or run there) it is an empty folder of GitPerseus's own. When that
  folder cannot be made safe or is not empty, the run is refused before Git starts
  (`platform::REFUSES_WITHOUT_HOOKS_PATH`, `GitCmd`'s refusal). When the folder is not empty, the sentence
  names it; otherwise it says the folder could not be prepared. The refusal is written to the operation log like a run that could not start. On Unix a
  failure here leaves the run plain, as before.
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

- **Rule:** an error from a write is the app's sentence where the code has one; otherwise
  `failure_message` quotes Git: the first `fatal:` or `error:` line of standard error, else its
  last non-empty line (which may be a hook's), redacted, else the exit code. The `detail` holds
  standard error, redacted. A sign-in failure and a denied sign-in push hold nothing of Git's.
  GitHub's text appears only in two places, through `shown_text`.
- **Why:** Git's and a server's text is untrusted and may hold anything; a sign-in failure says
  `SIGN_IN_FAILED` "with nothing of Git's" (`runner.rs`).
- **Where:** `GitRunner::failure`, `runner::sign_in_failure`, `runner::push_denied_failure`,
  `github::shown_text`.
- **Test:** `a_failure_shows_no_secret_in_message_or_detail` (`crates/core/tests/it/runner.rs`)
  holds the redaction of what is quoted;
  `each_failure_is_one_sentence_without_githubs_text_or_the_token` (`repos.rs`) holds GitHub's
  side.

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

- **Rule:** the interface shows text from Git, a remote or a hook through `visibleText`, and puts
  a name in a sentence through `oneLine`; the core cleans prompt text with `prompt::clean_text`
  and turns progress into the app's own phase names. (The interface's uses of the two functions
  were not traced one by one for this page.)
- **Why:** control characters, bidirectional marks and invisible format characters could reorder,
  hide or imitate what is around them; a name could add lines to a sentence
  (`src/features/oplog/text.ts`; `progress.rs`).
- **An error's message crosses as one line.** Every `CoreError` reaches the interface serialized (a
  command's `Err`, or a field of an event or an answer), and its `message` is serialized through
  `perseus_core::one_line` (`error.rs`): each character of the set the interface's `oneLine` shows
  as a code point (control characters, line breaks and tabs included, bidirectional marks,
  zero-width and invisible format characters, the line and paragraph separators) is written as
  its escape, as `{:?}` writes it (`\n`, `\u{202e}`); every other character, combining marks,
  quotes and backslashes included, is kept. The two sets are kept the same. So whatever an error
  sentence names (a path, a folder's name, a branch), it cannot add a line to the notice card or
  carry a raw hidden character, and an older core sentence that already quotes a name with
  `{:?}` crosses unchanged. Not covered: `detail` (Git's or a library's output, shown through
  `visibleText` with its line breaks); what the core holds,
  prints and logs (the message is cleaned only on its way out); and sentences carried as plain
  strings in other types (the session's notices, a step's refusal, an automatic resolution's
  failure), which follow their own rules.
- **Where:** `visibleText` and `oneLine` in `src/features/oplog/text.ts`; `prompt::clean_text`;
  `progress::parse_line`; `one_line` and `CoreError`'s `message` in `crates/core/src/error.rs`.
- **Test:** `prompt_text_is_capped_and_stripped_of_control_characters`
  (`crates/core/tests/it/prompt.rs`); the interface's tests in `src/features/oplog/oplog.test.tsx`;
  `a_message_crosses_to_the_interface_as_one_line`,
  `a_message_that_already_quotes_a_path_crosses_unchanged`, `one_line_keeps_combining_marks` and
  `one_line_escapes_exactly_the_interfaces_hidden_set` (`error.rs`);
  `a_gone_tabs_error_crosses_to_the_interface_as_one_line` (`src-tauri/src/state.rs`).

### The web view runs only the app's own scripts and shows repository content as text

- **Rule:** the content security policy lets the web view run only the app's own scripts, and the
  interface shows repository content as text only, never as HTML.
- **Why:** the interface has a terminal, so any script that runs in the web view can do what a
  shell of the user can do.
- **Where:** `app.security.csp` in `src-tauri/tauri.conf.json` (`default-src 'self'`, with no
  `script-src` of its own); no file under `src/` outside the tests sets `innerHTML` or uses
  `dangerouslySetInnerHTML`.
- **Test:** no test is named here for either part.

## The Keychain

- **Rule:** the GitHub sign-in is one generic password item in the login Keychain, service
  `com.gitperseus.app.github`, account `github.com`; `platform/github/macos.rs` is the only file that
  uses the Keychain, and the Keychain's own messages are not shown.
- **Why:** the token is kept across runs only in the Keychain (`account.rs`); the Keychain's
  message "says nothing the person can act on" (`platform/github/macos.rs`).
- **Where:** `KeychainStore` in `crates/core/src/platform/github/macos.rs`; read once, on first use,
  by `GithubAccount::loaded`. Starting the app does not read it, but a first use can come soon
  after launch without the person asking (see [github.md](github.md#sign-in-by-the-device-flow)).
- **Test:** `connecting_keeps_the_token_in_the_store_only` (`account.rs`, with `MemoryStore`)
  holds what is stored.
- **After the rename:** the item memegit (the app up to 0.2.5) kept, service
  `com.memegit.app.github`, is never read, written or deleted; the person signs in again and
  removes it by hand ([../user/installing.md](../user/installing.md#coming-from-memegit)). The
  same holds for the Windows credential of that name.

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
  branch, a commit, a pull request, a repository's pull requests, GitPerseus's access page in the
  person's settings, an organisation's sign-on page), each read back and rebuilt byte for byte
  before `/usr/bin/open` runs. An access finding's button sends a tab and a remote's name, never
  an address; the page is built from the app's own mark. GitHub's sign-on header is used only
  when the address it names parses as exactly `https://github.com/orgs/<owner>/sso?
  authorization_request=<value>` (the remote's owner, a value of unreserved bytes and `%XX`, at
  most 512 bytes); anything else falls back to the plain sign-on page, and nothing of the header
  is logged or shown.
- **Why:** an address from an answer or the interface could lead anywhere (`web.rs`).
- **Where:** `platform::github::open_device_page`, `open_github_page`, `is_github_page`; the
  comparison itself is in `web::GithubPage::parse` (`web.rs`), which rebuilds the address and
  accepts it only when it is the same bytes.
- **Test:** the cases in `platform/github/mod.rs`'s tests (`https://github.com/settings/tokens`,
  `https://github.com.evil.example/o/r/pull/1` and others are refused);
  `the_sign_on_header_is_used_only_when_it_is_exactly_the_owners_page` and
  `the_app_access_page_is_the_apps_own_and_parses_back` (`web.rs`).

## The access check

- **Rule:** after a failed network run only, against a remote whose one address Git fetches from
  or pushes to (its rewrites applied) passes the address check as a `github.com` repository, for
  at most 8 remotes per run, and only while connected, the app sends one `GET /repos/OWNER/REPO` with the token
  to the API host, through the shared agent (no redirect followed, the shared 5 s limit of the
  run's checks as its timeout), off the main thread. The configuration's values are only read
  through that check, never shown. Only `owner/name` of the address reaches the
  request path, the error, the event and the marks; an address holding a password gives
  nothing. Only the status, `permissions.push`, `X-GitHub-SSO` and the rate limit's headers are
  read; no body text is kept. The answers and the marks stay in memory.
- **Why:** to say why a run failed without turning it into another failure, and without ever
  sending the address, its credentials or the token anywhere else (`access.rs`).
- **Where:** `github::access::ask`, `AccessCache`; `src-tauri/src/access.rs` (`settle_error`).
- **Test:** `access.rs`'s tests in both crates
  (`one_get_of_the_repository_with_the_token_in_the_header_only`,
  `not_connected_another_host_or_credentials_in_the_address_send_no_request`).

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

### When the app's key is offered

- **Rule:** the app's own key is named for a command, through `-o IdentityFile` in that command's
  `GIT_SSH_COMMAND`, when at least one of the command's addresses is a `github.com` SSH address
  and the key is a regular file.
- **What this means today:** a command's addresses are every fetch and push address of the
  remotes it names (`remote_ops::remote_addresses`), and the option holds for every SSH host the
  command contacts. So for a remote that mixes a `github.com` SSH address with another SSH host
  (a fetch address on one host and a `pushurl` on another, or push addresses on several hosts),
  the app's key is offered to the other host as well.
- **Why:** the key was added to the person's GitHub account.
- **Where:** `GitRunner::ssh_command`, `runner::is_github_ssh`, `runner::identity_option`.
- **Test:** `every_github_ssh_form_counts_and_other_addresses_do_not` (`ssh_identity.rs`), for
  remotes with one address each.

### The person's Git configuration is never changed outside the repository

- **Rule:** the app writes configuration to the repository's own file only: with
  `git config --local` (upstreams, remotes, `perseus.activeRemote`, `gitflow.*`, and a deleted
  branch's settings in the undo of a branch delete or worktree removal). Settings for one
  command go through the environment or `-c`, never into a file.
- **Why:** the global and system settings are the person's; the sign-in "honours" them (`net.rs`).
  No `--global` or `--system` write exists in the core.
- **Where:** the `git config` calls in `branch_ops`, `remote_ops`, `flow_ops` and the undo actions;
  `GitCmd::config` and `NetPlan::apply`.
- **Test:** no test holds this; a search of `crates/core/src` for `--global` and `--system`
  outside tests is the check.

### Prompts never bypass the person's helpers outside a sign-in run

- **Rule:** a run the sign-in does not answer starts exactly as before, with the person's own
  credential helpers and prompts.
- **Why:** `net.rs` module comment: "its plan is plain and it starts exactly as before".
- **Where:** `net::net_plan` (every refusal returns a plan with no settings, at most a notice);
  `NetPlan::apply`.
- **Test:** `a_plain_plan_leaves_the_command_unchanged` (`net.rs`),
  `a_plain_run_still_asks_the_person` (`crates/askpass/tests/sign_in.rs`).

## What a removal may take

- **Worktree removal** is forced only for what the dialog named (uncommitted files, checked-out
  submodules), and deletes only the branch the dialog named, only after the worktree is gone
  (`worktree_ops::remove_in_turn`). Tests: `a_stale_confirmation_deletes_nothing` and
  `a_branch_the_dialog_did_not_name_is_never_deleted` (`worktree_ops.rs`).
- **Discard** checks every path first; a path outside the repository, reached through a link or a
  file, or a separate repository stops it before anything is deleted. A symbolic link is removed,
  never followed (`index_ops::discard`). Test:
  `discard_removes_an_untracked_symlink_to_a_folder_not_its_target` (`index_ops.rs`).
- **Branch delete** without force is refused for unmerged commits; the checked-out branch is always
  refused (`branch_ops::branch_delete`). Test: `delete_unmerged_without_force_is_not_merged`.
- **Remote removal** removes the `perseus.activeRemote` key only when it names the remote, and is
  refused when the remote changed since the dialog (`remote_manage::remote_remove`). The key of the
  app before its rename (`memegit.activeRemote`, read while the new one is absent:
  `refs::chosen_remote`) is never removed nor written; its value is checked as the new key's.
  Tests: `the_old_key_is_checked_as_the_new_one_and_nothing_of_it_reaches_git`,
  `a_removal_of_the_remote_the_old_key_names_touches_neither_key`.
- **Deleting a remote branch** uses `--force-with-lease` at the commit last fetched; one that moved
  is not deleted (`remote_ops::delete_remote_branch`).
- **Undo folders**: `UndoStore::sweep` removes only folders named for processes that ended, never a
  live process's, never one not named `<pid>-…`, and removes a file or link entry without following
  it (`steps/record.rs`).
- **A cancelled clone's files** are removed without following links out of the folder. Test:
  `cleanup_after_a_cancelled_clone_never_follows_links_out_of_the_folder` (`remote_ops.rs`).
- **The SSH key**: `key::remove` deletes only the two files of the key pair. A pending pair of
  another run is removed only when its process has ended, by `key::carry` before it carries
  memegit's key, and only in the key folder when that is a folder and not a link; a pending pair
  of a run that is still going is never touched (`key.rs`).

## Undo never overwrites what moved

- **Rule:** an undo's checks compare the repository with what the step recorded, never with the
  state as it is now, and every check runs before the first action.
- **Why:** an undo must not overwrite work done after the step; see
  [undo.md](undo.md#the-checks-what-an-undo-compares-with).
- **Where:** `steps/engine.rs` (`prepare`, `retake`), `steps/refs.rs` (`ref_at`), `steps/files.rs`
  (`paths_late`).
- **Test:** `undo_run_checks_again_and_refuses_what_moved_after_the_plan` (`undo_refs.rs`),
  `a_stuck_finish_refuses_a_tracked_file_edited_after_the_stop` (`steps/files.rs`).

## Automatic conflict resolution

The feature is described on [auto-resolve.md](auto-resolve.md). It reads three versions of a
file from the index and the working file, all repository content. It writes the working file,
its own record and saved copies under `<git dir>/perseus/auto-resolve/`, and, for a file added on
both sides, an empty blob into the object store (`git hash-object -w`).

### Repository content is merged behind caps, on a thread of its own

- **Rule:** a version is merged only when it is at most 300 KiB, UTF-8 text, nested at most
  256 brackets deep (or 512 leading spaces or tabs), and, for code, at most 1,024 levels deep in
  its syntax tree (measured without recursing, after parses that may take 2 s for the three
  versions together, stopped sooner by the run's limit or a cancel). The library's element
  merge, the one recursion that file content can drive without a limit of its own, counts its
  depth and refuses past the same 1,024 (a vendored change); the file is then left as too deep.
  The guard and the library run on one thread with a 96 MiB stack inside `catch_unwind`, and a
  run stops starting files after 200 files or 5 s.
- **Why:** "a stack overflow cannot be caught". The library re-parses line ranges it cuts out of
  a version on their own, and a range that starts in a string or a comment reads as code that
  the version's own tree does not show, so no check before the library can bound its depth: the
  counter in the library is the guarantee, and the tree measure an early refusal. Every other
  recursion the merge reaches is bounded by a limit named in `docs/architecture/auto-resolve.md`
  ("The depth guard"). A panic leaves one file (`Panicked`) instead of ending the app, which is
  why the release profile keeps `panic = "unwind"`; the size cap keeps one file near a tenth of
  a second (`pure.rs` comments on `MAX_SIDE_BYTES`, `MAX_DEPTH`, `STACK_BYTES`; `depth.rs` on
  `MAX_TREE_DEPTH`, with the stack arithmetic, and `PARSE_BUDGET`).
- **Not proven:** the stack per level was measured in debug builds and with
  `cargo test --release`, not in the app's own release build (fat LTO, one codegen unit), which
  inlines differently; nothing was measured on Windows. A file that parses fast and merges slowly
  can still hold a run past its 5 s (a one-line array of 38,000 elements took 6.5 s).
- **Where:** `resolve::pure::resolve_within`, `merge`, `on_own_thread`, `too_deep`;
  `resolve::depth::refusal`; `weave_core::MAX_MERGE_DEPTH` and `merge_went_too_deep`
  (`vendor/weave-core/src/elements.rs`); `sem_core`'s `parse_tree_until`;
  `resolve::ops::run` (`MAX_FILES`, `TIME_LIMIT`).
- **Test:** `a_file_nested_ten_thousand_deep_is_left_before_the_library_and_the_process_lives`
  (`auto_resolve_guards.rs`), `a_panic_in_the_library_leaves_the_file` and
  `a_version_over_the_size_limit_is_left_without_calling_the_library` (`auto_resolve.rs`),
  `a_bracket_free_operator_chain_at_the_size_cap_fits_the_stack` (`pure.rs`), the tests in
  `resolve/depth_tests.rs` (`a_bracket_free_chain_is_stopped_by_the_librarys_counter`,
  `a_version_exactly_at_the_cap_resolves_on_the_resolvers_thread`,
  `a_slow_parse_is_stopped_by_the_budget_and_by_the_run`, among others), and in
  `resolve/depth_hidden_tests.rs` (depth hidden in strings and comments, in child processes).

### A path from the interface is one the core has just listed as conflicted

- **Rule:** the run tries a path from the interface only when it is, byte for byte, a conflicted
  path of the index listed in its turn; accept and put back act on a path only while the index
  holds it as conflicted, with the stage ids the record was written for.
- **Why:** as for every other path from the interface: the list may be stale, and a value from
  outside must not name a file the person did not choose (`ops.rs` module comment).
- **Where:** `resolve::ops::run` (the paths asked for are filtered against `conflicted_paths`),
  `written_state` (accept), `put_back`; each calls `Repo::check_relative` or `stages_now`, which
  does.
- **Test:** `only_the_paths_asked_for_and_listed_now_are_tried` (`auto_resolve_write.rs`),
  `each_path_not_accepted_is_answered_by_its_kind` (`auto_resolve_accept.rs`, with a `../`
  path).

### The run's record is untrusted

- **Rule:** a record that cannot be read or parsed, or is of another stop, is an empty one; an
  entry that does not parse is dropped; an entry is used only while the index's stage ids and the
  working file's hash are those it recorded and its path is conflicted; the saved files are named
  from a hash of the path, never from the record. An entry and its saved bytes outlast an accept,
  a mark resolved and a side taken: `tidy` removes them at the next run, continue, skip or abort,
  or non-staging step in the app after the operation ended (in the app or outside it) or moved
  to another stop; until then `load` reads a record of another stop as empty.
- **Why:** the record is a file in the git directory that anything can write (`store.rs` module
  comment: "The record is untrusted input").
- **Where:** `resolve::store::load`, `readable_entries`, `original_path`, `tidy`;
  `resolve::ops::current`.
- **Test:** `the_record_is_untrusted_input` (`auto_resolve_write.rs`: a forged path and a
  malformed record), `an_unreadable_record_entry_does_not_hide_the_others`,
  `a_record_of_another_conflict_is_never_used`, `what_an_accepted_file_kept_goes_with_the_stop`
  and `after_an_undone_accept_a_changed_file_is_put_back_only_when_confirmed`
  (`auto_resolve_accept.rs`).

### A file is written only after Git's word, and only over what was read

- **Rule:** a resolved file is written only when Git merges it as text, writes it unconverted,
  and its working bytes are what Git's own merge of the three versions leaves; its bytes are
  saved and synced first; it is replaced only while it still holds what the run read, and never
  when it is read-only.
- **Why:** the merged text is in the stored form, so a file Git converts cannot take it; a file
  changed after the conflict holds the person's work; the saved bytes are the only way back
  (`ops.rs` module comment, `store.rs` `write_new`).
- **Where:** `resolve::ops::try_file` (`attributes`, `converted`, `git_left`, `same_conflict`),
  `write`; `write::conflict_ops::save_file_as` with `expected` and `person`.
- **Test:** `a_file_git_writes_with_crlf_line_endings_is_left`,
  `a_file_git_does_not_merge_as_text_is_left`, `a_conflict_block_resolved_by_hand_leaves_the_file`
  (`auto_resolve_git.rs`), `a_read_only_file_is_not_replaced` (`auto_resolve_accept.rs`).

### Accept stages only a file still as written

- **Rule:** accept marks a file resolved only when, inside its own turn, it is still conflicted,
  its record is of this conflict, and its working bytes hash to what was written; nothing is
  staged for any other path.
- **Why:** the file is marked resolved "only when, inside its turn, it is still conflicted, the
  record of it belongs to this conflict … and the working file holds exactly the bytes written"
  (`auto_accept` comment, `ops.rs`): what is staged is what the run wrote.
- **Where:** `resolve::ops::auto_accept`, `written_state`.
- **Test:** `accepting_marks_only_files_still_as_written` (`auto_resolve_accept.rs`).
- **Limit:** `git update-index` reads the file again after the check, so a save by another
  program in between is what is staged.

### The library reads no environment and writes no file

- **Rule:** the vendored library runs with a host that grants nothing (`Host::default()`: no
  process, no attribute reader), `validate_merge` is never called, and the vendored copies read
  no environment variable on the merge's path and keep their parse cache in memory only.
- **Why:** "no library in GitPerseus reads the environment or writes a file the person did not ask
  for" (`vendor/README.md`, changes 2 and 3).
- **Where:** `resolve::pure::call_library`; the `perseus:` changes in `vendor/`.
- **Test:** none is named for the environment reads; `vendor/README.md` gives the search to run
  when the crates are updated. The cache is emptied after each run:
  `a_run_empties_the_parse_cache_when_it_ends` (`crates/core/tests/auto_resolve_cache.rs`).

### What reaches the screen and the log

- **Rule:** the run's Git commands are unlogged, and the log gets one line of counts. A failed
  file carries its error's message (`Failed { message }`), not its `detail`. That message is the
  app's sentence, or, for a failed Git command, what `failure_message` builds, redacted:
  - usually `git <subcommand> failed: ` followed by one line of Git's standard error (its first
    `fatal:` or `error:` line, else its last non-empty line);
  - with no output, `git <subcommand> failed with exit code N.` (or `git <subcommand> ended
    without an exit code.`);
  - when standard error names `index.lock`, `Git could not lock the index: the file index.lock
    exists. Another Git process may be running in this repository; if none is, delete index.lock
    and try again.`

  The interface shows the message in the failure notice's details, through `visibleText` like the
  rest of a notice's text: hidden characters are shown as `[U+XXXX]`, and line breaks are kept.
  Names the interface takes from the answer (paths, the names of what was kept and what to check)
  reach the screen only through `oneLine`. No text of the library reaches the screen.
- **Why:** sentences shown are the app's own where the code has one (see
  [Sentences are the app's own](#sentences-are-the-apps-own)); a name from a repository can hold
  line breaks and control characters.
- **Limit:** the redaction removes the secrets registered with the log, and the credentials,
  query and fragment of addresses (`OpLog::redact`, see
  [What `scrub` does](#what-scrub-does-in-order)). It does not remove anything else from Git's line, such as a path or other repository text.
- **Where:** `resolve::ops::git` (`unlogged`, `Prompts::Refuse`), `auto_resolve` (the log line),
  `try_file` (`failed`), `GitRunner::failure` and `failure_message` (`write/runner.rs`); `Kept`
  and `KeptKind` in `pure.rs`; `names`, `keptLine`, `checkLine` in
  `src/features/conflicts/autoResolve.tsx`.
- **Test:** `the kept line names what was kept from which side, in the operation's words` and
  `a file left by the library is told plainly; the attributes and Git version reasons have their
  own words` (`autoResolve.test.tsx`).

## How tests keep away from the real machine

- **Home and Git configuration.** `TestRepo` (`crates/core/tests/common/mod.rs`) runs Git with
  `GIT_CONFIG_NOSYSTEM=1` and a global configuration of its own. `TestRepo::clean_env` builds an
  environment from nothing: `PATH`, `HOME` set to an empty folder of the test's own, and the
  isolation variables.
- **Network.** In tests built on `TestRepo`, Git may reach local folders only (`ONLY_FILES`,
  `GIT_ALLOW_PROTOCOL=file`); the app crate's tests take the same list from
  `src-tauri/src/test_git.rs` ([../develop/checks.md](../develop/checks.md)). The app's own code
  under test still opens repositories with `Repo::open`, which reads the developer's system, global
  and XDG Git configuration in-process. A test that needs a local HTTP listener on 127.0.0.1 adds
  `http` (`ALLOW_LOCAL_HTTP`), never `https`; a test with a stand-in `ssh` on `PATH` adds `ssh`
  (`ALLOW_STAND_IN_SSH`). Test: `the_test_environment_refuses_https_before_connecting`
  (`net_runs.rs`). GitHub requests go to a local server (`Endpoints::local`,
  `github/test_server.rs`); the agent then ignores a proxy from the environment.
- **Keychain.** Tests use `MemoryStore` (`github/mod.rs`) through `GithubAccount::new_at` or
  `AppState::use_github_store`. `KeychainStore` itself is compiled into test builds; nothing but
  these seams keeps a test from reaching it.
- **Clipboard and browser.** `copy_text` and the browser opener are not compiled into tests: their
  twins run nothing and fail (`No clipboard in tests.`, `No browser in tests.`). Tests:
  `tests_open_no_browser_and_copy_nothing` (`platform/github/mod.rs`),
  `tests_start_with_no_browser_and_no_clipboard` (`src-tauri/src/commands/github.rs`).
- **The sign-in's address check** has a test seam, `GitRunner::force_sign_in_for_tests`, and the
  hub's question one, `PromptHub::expect_sign_in_question_for_tests`; both exist only with the
  `test-support` feature, never in a build of the app.
