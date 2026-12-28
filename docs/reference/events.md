# Events

Events go from the command layer (`src-tauri/src/`) to the interface (`src/`), one way.
Each is a Rust type registered in `events::all()` (`src-tauri/src/events.rs`). Registration
also puts it in the generated `src/ipc/bindings.ts` as `events.<name>`, with a `listen`
function and its wire name. There are 17. How state and events fit together, and the path
from a change on disk to the screen, is on
[../architecture/state-and-events.md](../architecture/state-and-events.md).

Nothing in the command layer waits for an event to arrive. A failed send is printed to
standard error (`perseus: could not send …`) or ignored, with the comment "Only fails once
the window is gone". The interface listens to none of Tauri's built-in window events
(`tauriEvents` in the bindings).

## Summary

| Event | Wire name | Scope | Paced |
| --- | --- | --- | --- |
| `RepoChanged` | `repo-changed` | one repository | the watcher groups a burst; commands send at once |
| `RepoGone` | `repo-gone` | one repository | no |
| `GraphProgress` | `graph-progress` | one repository's graph | at most one per 100 ms per graph |
| `StepsChanged` | `steps-changed` | one repository | no |
| `OpLogAdded` | `op-log-added` | app-wide | no |
| `OpProgress` | `op-progress` | one operation (`op_id`) | at most one per 100 ms per operation |
| `ClonePasswordIgnored` | `clone-password-ignored` | one clone (`op_id`) | once per clone |
| `PrCreateSending` | `pr-create-sending` | one create (`id`, `op_id`) | once per create |
| `PromptRequested` | `prompt-requested` | app-wide | one prompt shown at a time |
| `PromptWithdrawn` | `prompt-withdrawn` | app-wide | no |
| `GithubSignInBlocked` | `github-sign-in-blocked` | one repository | once per working folder per run |
| `GithubSignInNeeded` | `github-sign-in-needed` | one repository, or clones | once per working folder per run; once for clones |
| `GithubSignInPushBlocked` | `github-sign-in-push-blocked` | one repository | once per working folder per run |
| `FetchStatusChanged` | `fetch-status-changed` | one repository | only when the status changed |
| `AutoFetchFailed` | `auto-fetch-failed` | one repository | once per failure streak, and once per access finding and remote |
| `GithubAccessChanged` | `github-access-changed` | one repository | only when its marks changed |
| `MergeNotRecorded` | `merge-not-recorded` | one repository | once per merge record |
| `SubmodulesLeftBehind` | `submodules-left-behind` | one repository | at most once per write |

`RepoId` is the tab's id (`state::RepoId`, a `u32`). The `src/ipc/events.ts` helpers
(`onRepoChanged`, `onRepoGone`, `onGraphProgress`, `onPrCreateSending`) filter by that id and
return a function that stops listening, safe to call before the listener is in place.

## Repository changes

### `RepoChanged`

- **Payload:** `RepoChanged { id: RepoId, scopes: Vec<ChangeScope> }`. `ChangeScope` is
  `Worktree` (files in the working tree), `Index` (the staging area) or `Refs` (branches,
  tags, HEAD, operations in progress) (`crates/core/src/watch.rs`).
- **Cause:** `events::repo_changed`, the one place a change is handled. Three kinds of caller:
  - the repository's file watcher (core, `watch::watch_with_gone`), after `QUIET` = 100 ms
    without file events, at most `MAX_WAIT` = 500 ms into a continuous storm
    ([../architecture/watcher.md](../architecture/watcher.md));
  - the write commands (command layer), as soon as they return, with the scopes they may
    have changed. Most send on success and on failure. `github_create` sends only when a
    repository came back, and `github_fork` only when it added the remote
    (`commands/github_repos.rs`);
  - the priority-list commands, with `Refs`, for the open tabs whose list changed:
    `priority_branches_set` (every tab of the repository), `follow_rename` after a branch
    rename (every tab of the repository but the one the rename reports itself) and
    `flow_setup` (`commands/priority.rs`, `commands/flow.rs`).

  The background fetch calls it with `Refs` when a fetch changed something, and only when no
  file watcher runs for the tab; otherwise the watcher reports the same change
  (`AppHost::changed`, `report_fetch_change`, `auto_fetch.rs`).
- **Before it is sent:** `AppState::repo_changed` runs first; a `Refs` scope starts a new graph
  for the tab, or queues one behind a replacement still walking.
- **Listeners:**

  | Where | Scopes it acts on | What it does |
  | --- | --- | --- |
  | `changes/statusStore.ts` | any | reads `status` again (one read at a time, one queued) |
  | `changes/ChangesPanel.tsx` | `Worktree` or `Index` | reads the open file's diff again |
  | `layout/Workspace.tsx` | `Refs` | marks the references as behind and calls `RefsPanel.refresh` (`refs_list`) |
  | `conflicts/autoResolve.tsx` (`AutoBanner`) | any | reads `conflict_auto_resolved` again, while the banner's line for automatic resolution is shown |
  | `conflicts/ConflictEditor.tsx` | `Worktree` or `Index` | reads the conflicted file again; with unsaved edits it keeps them and says the file changed on disk; `Index` also counts index changes |
  | `ghost/ghostStore.ts` | `Refs` | asks the standing forecast again, when one stands |
  | `remotes/push.ts` (`watchRefs`, `offerForce`) | `Refs` | reads `refs_list` and withdraws a force-push offer whose destination moved |

- **Carries:** the id and the scopes. No path, no name, no text.

### `RepoGone`

- **Payload:** `RepoGone { id: RepoId }`.
- **Cause:** one of two:
  - the watcher found the repository's folder missing (`events::repo_gone`, which first
    calls `AppState::mark_gone`);
  - a `session_restore` call (any call, not only the first) checked an open tab not already
    gone, could not read its HEAD, and the folder no longer opens as a repository
    (`AppState::restore_telling`, `commands/repo.rs`).

  A saved tab that cannot be reached at launch becomes an unreachable tab with a notice; no
  `RepoGone` is sent for it. From the event on, the tab's commands fail.
- **Listeners:**

  | Where | What it does |
  | --- | --- |
  | `layout/Workspace.tsx` | shows the gone state, discards the repository's conflict drafts, aborts everything it had asked, closes its menu and dialog; it listens with a `ready` callback so a `RepoGone` sent before it listened is not missed |
  | `changes/statusStore.ts` | stops reading the status |
  | `changes/ChangesPanel.tsx` | ends the panel's reads |
  | `remotes/push.ts` | aborts a force-push offer's watch |
  | `remotes/ops.ts` | cancels the repository's running operations (`cancelOp`) |

- **Carries:** the id only.

### `GraphProgress`

- **Payload:** `GraphProgress { id, generation: u32, known: u32, complete: bool, truncated:
  bool, scope: GraphScope, limit: u32, email: Option<String> }`. `generation` numbers the
  graph: rows read from an older generation belong to a graph since replaced. `truncated`:
  the walk stopped at the commit limit with older history left. `limit`: the commit limit
  the graph was built with. `email`: `user.email` when the graph started, `None` when Git
  has none.
- **Cause:** the graph store's walk thread (core, `graph/store.rs`), through
  `graph_progress` in `src-tauri/src/lib.rs`, which also hands the length to
  `AppState::graph_progressed`.
- **Pacing:** at most once every `REPORT_EVERY` = 100 ms per graph; the last call for a graph
  has `complete: true`. Nothing is sent once the store is dropped.
- **Listeners:**

  | Where | What it does |
  | --- | --- |
  | `graph/GraphCanvas.tsx` (`GraphView.apply`) | moves the row cache to the new generation and redraws; within a generation it never goes back to fewer rows or from complete to walking; tells the scope, limit and email to its owner when they change |
  | `graph/SearchBox.tsx` | clears the matches of a replaced graph and searches again; searches again when an incomplete answer's graph completes |
  | `palette/commitSearch.ts` | the same, for the palette's commits section |

- **Carries:** counts, the scope, the limit and the `user.email` value as Git resolves it,
  trimmed (`Repo::user_email`).

### `StepsChanged`

- **Payload:** `StepsChanged { id: RepoId }`.
- **Cause:** a repository's step timeline changed: a step filed, a state changed
  (`RepoWriter::on_steps_changed`, `crates/core/src/steps/wrap.rs`), relayed by
  `AppState::on_steps_changed` in `lib.rs`.
- **Listener:** `steps/store.ts` reads `steps_list` again for that repository, only when
  someone asked about it. Its first read waits until the listener is in place, so a change
  announced in between is not missed.
- **Carries:** the id only.

### `SubmodulesLeftBehind`

- **Payload:** `SubmodulesLeftBehind { id: RepoId, paths: Vec<String> }`.
- **Cause:** a step moved HEAD and left submodules checked out at another commit than HEAD's
  new commit records and the index stages, where HEAD's old commit recorded another commit for
  the path too (`RepoWriter::on_submodules_left_behind`, `crates/core/src/steps/wrap.rs` and
  `steps/submodules.rs`), relayed by `AppState::on_submodules_left_behind` in `lib.rs`. Looked
  at after the write frees the repository's turn and returns its result, on its own; dropped
  for a tab closed meanwhile. At most once per write, never with an empty
  list; not after a commit or an amend. A rebase that stops and is then finished is two writes
  and may send it twice. A submodule never initialised here, a conflicted one, and one whose
  own move the person staged are not sent; a `.git` file that points elsewhere is followed,
  read only.
- **Listener:** `changes/submodulesLeftBehind.ts` (started once, in `main.tsx`) raises one
  information notification under the repository: `Submodule <path> is not at the commit this
  branch records. GitPerseus does not update submodules: run "git submodule update" in the
  terminal.`, or `<N> submodules are not at the commits this branch records. …` for several.
- **Carries:** the submodules' paths, the repository's own text: shown only through `oneLine`,
  never logged.

## The operation log

### `OpLogAdded`

- **Payload:** `OpLogAdded(OpLogEntry)` (`crates/core/src/oplog.rs`): `seq`, `command`,
  `started_ms`, `duration_ms`, `exit_code`, `output`, `repo` (tab id, `None` for a clone or
  the login-shell lookup), `step`, `main`, `automatic` (a background fetch), `replaces` (the
  entry a failed background fetch replaced).
- **Cause:** an entry was added to the operation log (core), through the callback
  `start_writes` gives the `OpLog` in `lib.rs`.
- **Listener:** `oplog/OpLogPanel.tsx` merges the entry into the list it shows. Entries that
  arrive before its first `oplog_list` answer are held and merged into that answer.
- **Carries:** `command` "as a person would type it, redacted"; `output` "standard output
  then standard error, redacted and capped". The redaction is on
  [../architecture/security.md](../architecture/security.md#redaction).

## Operations

### `OpProgress`

- **Payload:** `OpProgress { op_id: String, phase: String, percent: Option<u8> }`.
- **Cause:** a clone, fetch, pull or push reports progress (core, `write/progress.rs`),
  relayed by `events::op_progress`. These report through it too: a pull request create's
  push, a pull request checkout's fetch (`pull_panel.rs`), a tag push (`push_tag`,
  `flow.rs`) and the push of a new GitHub repository (`github_repos.rs`).
- **Pacing:** `Throttle::trailing` (`remote_ops.rs`, `pull_ops.rs`): at most one update per
  `Throttle::INTERVAL` = 100 ms; the newest held back is delivered after a quiet interval
  and by `flush` at the end, so the last update is not lost.
- **Listener:** `remotes/ops.ts` updates that operation's phase and percent. It listens only
  while an operation runs, and an operation starts only once the listener is in place.
- **Carries:** `phase` is one of 11 phase names in `PHASES` (`Receiving objects`,
  `Resolving deltas`, …), the module's own text, never the line Git or the server printed.
  `percent` is from 0 to 100.

### `ClonePasswordIgnored`

- **Payload:** `ClonePasswordIgnored { op_id: String }`.
- **Cause:** the address given to a clone held a password (command layer, `clone` in
  `commands/remote.rs`). The password is not used: Git asks for it through the credential
  prompt, and the new repository's stored address has none. Sent before Git runs.
- **Listener:** `remotes/ops.ts` marks the operation (`passwordIgnored: true`).
- **Carries:** the operation id only, never the address or the password.

### `PrCreateSending`

- **Payload:** `PrCreateSending { id: RepoId, op_id: String }`.
- **Cause:** a pull request create ended its push (or had none) and is about to make its
  first request to GitHub (`pr_create`, `commands/pulls.rs`).
- **Listener:** `pulls/create.ts` (`onPrCreateSending`, matching both `id` and `op_id`)
  switches the dialog's phase to creating; the dialog reads `Creating…`. The dialog also
  switches when the call ends without the event.
- **Carries:** the two ids. "Nothing else of the create is told."

## Credential prompts

### `PromptRequested`

- **Payload:** `PromptRequested(PromptRequest)` (`crates/core/src/prompt/mod.rs`):
  `prompt_id`, `text`, `secret` (type the answer hidden), and `context` with `op_id`,
  `operation` (`Fetch`, `Pull`, `Push`, `Clone`, `OtherGitCommand`) and `asker`
  (`Repository { id, name }` or `Clone { folder, address }`).
- **Cause:** Git or SSH asks for a username, password or passphrase through the askpass
  helper; the prompt hub (core, `prompt/hub.rs`) queues it and sends the front one
  (`show_next`). One prompt is shown at a time.
- **Listener:** `remotes/prompts.tsx` (`PromptRequests`) adds it and shows the oldest pending
  prompt in the prompt dialog. Prompts raised before the listener was in place are read
  from the core once it is.
- **Carries:** `text` "as plain text: at most `MAX_TEXT_CHARS` (1000) characters, no control
  characters except line breaks". `context` is set by the core "never from the helper, from
  Git's text, or from the interface" and "holds nothing secret and nothing the remote
  sent". A clone's `address` has no user name or password. The answer never travels in an
  event: the interface sends it with `prompt_answer`.

### `PromptWithdrawn`

- **Payload:** `PromptWithdrawn { prompt_id }`.
- **Cause:** the prompt is no longer wanted (core, `prompt/hub.rs`):
  - its Git command ended, which revokes the run's token;
  - it was shown and timed out;
  - the person refused an earlier prompt of the same run, or let it time out: the run's other
    queued prompts are withdrawn with it (`withdraw_queued`);
  - the hub shut down.

  A prompt not shown yet can be withdrawn too.
- **Listener:** `remotes/prompts.tsx` closes it without answering.
- **Carries:** the id only.

## GitHub sign-in notices

The three come from the prompt hub (`PromptEvent::SignIn`), relayed in `lib.rs` setup. The
runner raises one before a foreground fetch, pull, push or clone starts, when the plan
`net_plan` made for the run carries a notice; the run then goes on as before, without the
sign-in. The hub sends each kind at most once per working folder per app run (each worktree of
a repository counts once), and once for clones. Why each condition exists is on
[../architecture/github.md](../architecture/github.md#when-the-token-answers-git).

All three have the payload `{ id: Option<RepoId>, op_id: Option<String> }` and carry
"nothing from Git or from the address". One listener handles all three:
`github/SignInLayer.tsx`, which raises an information notification under the repository
(`None`: the app's own), whichever tab is shown.

| Event | Cause | Notification |
| --- | --- | --- |
| `GithubSignInNeeded` | GitHub is not connected, or the Keychain gave no token, and the run goes to an eligible `https://github.com/…` address; `id` is `None` for a clone | `Connect to GitHub to use HTTPS without a password.` with `Connect…`; the card does not leave by itself |
| `GithubSignInBlocked` | the repository's own Git settings change how it connects (see [git-config.md](git-config.md#the-github-sign-in-read)); never sent for a clone | `This repository's own Git settings change how it connects. GitPerseus will not use your GitHub sign-in here.` |
| `GithubSignInPushBlocked` | the hooks folder holds a `pre-push` or `reference-transaction` entry; pushes only | `This repository runs its own program when you push. GitPerseus will not use your GitHub sign-in for pushes here.` |

## Auto fetch

### `FetchStatusChanged`

- **Payload:** `FetchStatusChanged { id, status: FetchStatus, by_hand: bool }`.
  `FetchStatus { failing, last_fetched_ms, log_entry }`: whether background fetches are
  failing, when the last successful fetch ended, and while failing the log line of the
  streak's last failure.
- **Cause:** the auto fetch timer (command layer, `src-tauri/src/auto_fetch.rs`): after a
  background fetch (`AppHost::status`, `by_hand: false`), or after a fetch or push the person
  ran, when the status changed (`auto_fetch::by_hand`, `by_hand: true`).
- **Listener:** `remotes/autoFetch.ts` (started once, in `main.tsx`) stores the status (the
  status bar shows `Auto fetch failing` from it) and tells its fetched listeners.
  `pulls/store.ts` and `pulls/listStore.ts` subscribe there and read a repository's pull
  requests again when `by_hand` is false (a background fetch), not after a run of the
  person's.
- **Carries:** the id, `by_hand`, a flag, a time and a log line number.

### `AutoFetchFailed`

- **Payload:** `AutoFetchFailed { id, error: CoreError }`.
- **Cause:** a background fetch failed after one that succeeded, or after none
  (`AppHost::failed`). Later failures of the same streak send nothing, except one that carries
  an access finding (`error.access`, see `GithubAccessChanged`) not yet told for its remote; only
  the findings not yet told stay on it, and a failure whose findings were all told is not sent.
- **Listener:** `remotes/autoFetch.ts` (`notifyAutoFetchFailed`) raises one error
  notification, kept out of the status bar, linked to the log line; a `SignInFailed` failure
  offers `Connect…`.
- **Carries:** `message` `Auto fetch failed for <name>`, the repository's name; `detail`;
  `log_entry`. `detail` is one of (`write/background_fetch.rs`):
  - usually Git's standard error, redacted by the runner (`GitRunner::failure`);
  - for a fetch stopped at its time limit, Git's last 20 lines, redacted; for a sign-in run
    stopped there, none;
  - when the references could not be read, the I/O error's text;
  - when `git remote` failed while listing the remotes, its error's detail, redacted;
  - when Git could not start or was ended by a signal, that error's detail, redacted
    (`failed_early`).

### `GithubAccessChanged`

- **Payload:** `GithubAccessChanged { id: RepoId, marks: Vec<AccessNote> }`
  (`src-tauri/src/access.rs`). `AccessNote` is `{ tab, remote, owner, name, login, finding }`,
  `finding` one of `NotVisible`, `ReadOnly`, `SignOnNeeded`, `OrgNotApproved`.
- **Cause:** a network run on a GitHub remote failed and the access check found why (a mark
  added or changed); a run on a marked remote worked (its mark removed; a `ReadOnly` one only by
  a push); the remote was renamed, removed or given another address; the sign-in went or another
  account signed in (every tab that had marks). Every mark the tab holds is sent; `pr_create`
  sends the tab's marks after each create.
- **Listener:** `github/access.ts` (started once, in `main.tsx`) keeps the marks; the side
  panel's remote line shows a warning mark and the remote's menu the finding's button.
- **Carries:** remote names `git remote` listed, the owner and repository as the address check
  read them (nothing else of the address), the account's login when known. Shown only through
  `oneLine`. In memory only.

## Pull requests

### `MergeNotRecorded`

- **Payload:** `MergeNotRecorded { id: RepoId, message: String }`
  (`src-tauri/src/commands/pull_panel.rs`).
- **Cause:** a merge GitHub made could not be recorded as a step. Sent once per record, from
  the repository's record queue.
- **Listener:** `pulls/mergeNotRecorded.ts` (started once, in `main.tsx`) raises an error
  notification under the repository, kept out of the status bar's receipt.
- **Carries:** the app's sentence, `Pull request #<number> was merged, but the step could not
  be recorded, so this merge cannot be undone from here.`, where the number is the one the
  app sent, "never by text from an answer".

## Not events

- The terminal's output uses a Tauri `Channel` given to `term_open`, with flow control, not
  an event ([../architecture/state-and-events.md](../architecture/state-and-events.md#events)).
- The GitHub token is never sent to the interface
  ([../architecture/github.md](../architecture/github.md#where-the-token-lives-and-where-it-may-go)).
