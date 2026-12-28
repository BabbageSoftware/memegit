# Conventions

The rules a change to GitPerseus keeps, and where each one is written down in full. The architecture
pages state the rules with their reasons; this page names them and points there.

## Layers

From the top: the interface (`src/`), the command layer (`src-tauri/src/`), the core
(`crates/core/`), and Git run as a child process. A layer calls only the layers below it. The
command layer reaches the interface through events and channels, not by a call. What each layer
may and may not do is in [../architecture/layers.md](../architecture/layers.md); its "Rules a
change must keep" are the ones to read before a change that crosses a layer.

In short:

- The core has no Tauri dependency and knows nothing of tabs, settings or windows.
- The command layer holds no Git logic. A command looks the repository up, runs the core's
  function off the main thread, and reports the change. `layers.md` names the one place it runs
  Git itself: `On GitHub`'s `git init`, through `GitRunner` (`init_folder` in `commands/repo.rs`,
  called by `commands/github_repos.rs`).
- The interface reaches the system only through the commands in `src/ipc/bindings.ts`. It gets no
  new Tauri capability.

## Naming

What the code does today:

- A command is a Rust function in snake case (`stage_lines`, in `src-tauri/src/commands/index.rs`).
  The generated bindings give it the same name in camel case (`commands.stageLines`), with its
  arguments in the same order.
- An event is a Rust struct in Pascal case (`RepoChanged`, in `src-tauri/src/events.rs`). The
  interface listens to it as `events.repoChanged`; on the wire it is `repo-changed`.
- A write command and the `RepoWriter` method it calls usually share a name (`stage` and
  `RepoWriter::stage`). The step lists in `crates/core/src/steps/spec.rs` (`STEPS`) and
  `crates/core/src/write/preview.rs` (`OPERATIONS`) are keyed by those method names.
- Command modules are named by subject: `src-tauri/src/commands/` has `repo`, `read`, `index`,
  `history`, `remote` and the others listed in `layers.md`. The core's writes live in
  `crates/core/src/write/<family>.rs` and its reads in `crates/core/src/read/<subject>.rs`.
- In `src/`, a React component's file has the component's name (`ChangesPanel.tsx`); other modules
  are in camel case (`statusStore.ts`, `gatedWrite.ts`). Each subject has a folder under
  `src/features/`.
- A test's name is a sentence of what must hold:
  `head_oid_is_heads_commit_or_none_before_the_first_commit` in Rust,
  `"clicking Stage on a file calls stage with its path"` in Vitest.
- Where tests go: an interface test file sits beside its code (`*.test.ts`, `*.test.tsx`); a Rust
  unit test is a `#[cfg(test)] mod tests` in the file it tests; a core integration test is a module
  of `crates/core/tests/it/` (`<module>.rs`), or one of the four programs kept on their own beside
  it; the askpass and fixtures crates have their own `tests/` folders ([checks.md](checks.md)).

## Errors

A core operation that can fail returns `perseus_core::Result<T>`, whose error is `CoreError`:
"The one error type every core operation returns" (`crates/core/src/error.rs`). It has four fields:

- `kind`: an `ErrorKind`, "for the interface to choose how to present it";
- `message`: "The sentence shown to the person, in the app's own words";
- `detail`: more about the failure, often Git's own output, shown under the message;
- `log_entry`: the operation log entry of the Git command that failed, when one ran.

`ErrorKind` has 24 variants. Each variant's doc comment in `error.rs` says when it is used; read
them there before choosing one. A new failure takes the kind whose comment fits it; `GitFailed` is
for "a reason no other kind names". `CoreError::new(kind, message)` makes one with no detail.

In the interface, `toCoreError` (`src/ipc/errors.ts`) turns any rejection into a `CoreError`. The
pattern is described in [../architecture/layers.md](../architecture/layers.md) ("Types that
cross"). A rejected promise is handled: shown, or taken by the caller (`handled` in
`gatedWrite`).

The message is the app's own sentence, plain, with no text of Git's or of a library unless that
place quotes Git by design; [../architecture/security.md](../architecture/security.md) ("Sentences
are the app's own") says where it does. It is one line: do not put a line break in it (more text
goes in `detail`). When it crosses to the interface it is written through `one_line`, which escapes
the same characters the interface's `oneLine` marks, so a name it holds cannot add a line or carry
a raw hidden character: put the name in as it is, and do not quote or escape it again in the
sentence.

## Comments

- A new file starts with a comment that says what it holds (`//!` in Rust, a `/** … */` block in
  TypeScript). Most files do; some older ones do not.
- A comment on an item says what it is for, what it promises, and why it is built so when the
  reason is not plain from the code.
- Plain words, short sentences. Name the function or file a reader should look at in backticks.
- A comment describes the code as it is. It says nothing of how the code came to be (no "used
  to", no "was changed to"), and carries no ticket or task ids. Many comments in the code, most
  of them in tests, still carry such ids; do not add more.

## Security rules a change keeps

The whole model, rule by rule with its reason, is
[../architecture/security.md](../architecture/security.md). The ones a new contributor breaks
first:

- **Values go after `--`.** A branch name, revision, remote name, address, tag name or path goes to
  Git after `--`, after `--end-of-options`, or inside a full reference name, and a name starting
  with `-` is refused first ("A name from the interface or a repository reaches Git after `--` or
  `--end-of-options`"). [security.md](../architecture/security.md) names two exceptions: a merge
  tool's name goes as `--tool=NAME` after its strict shape check, and an undo writes a deleted
  branch's settings back as `git config --add KEY VALUE`. A command that passes paths sets
  `GIT_LITERAL_PATHSPECS=1` itself, so each is a literal path ("Paths are literal"). Git runs with
  an argument vector, not through a shell; the one shell line is the composed `GIT_SSH_COMMAND`, and
  nothing but the key path is put in it ("Git runs with an argument vector, never through a
  shell").
- **Untrusted names are compared, not passed on raw.** A worktree path, a conflicted path, a remote
  name or a stash entry from the interface is acted on only when it is, byte for byte, one the core
  lists inside the same write turn ("A path or name is acted on only when it is one the core has
  just listed"); a shape check is not enough for these. A remote name must be one `git remote`
  lists, read inside the turn (`remote_ops::listed_remote`). A command that changes a remote's
  settings (rename, change of address, removal) also requires the remote to be set up in the
  repository's own settings and nowhere else (`remote_manage`). An existing worktree is acted on
  only by its listed path, never the main worktree (`worktree_ops::linked_at`), and a removal never
  takes the one the tab shows (`remove_in_turn`; "Worktree paths"). Other values pass their checks:
  a repository-relative path `Repo::check_relative`, and `Repo::resolve_inside` before its content
  is read or written; a commit id `parse_oid`. A folder the core writes into is the one the picker
  returned, or for a clone is made inside it ("A folder the core writes into is one a picker
  returned").
- **Nothing secret in the log or in an error.** A password or token is not shown, logged or
  recorded. The GitHub token never goes on a command line, into Git's configuration, into a step
  record or into an event. A secret answer to a credential prompt is registered with the log's
  redactions before it is sent on. Text shown outside the log (an error's detail, Git's error
  lines) is redacted first (`OpLog::redact`, `oplog::scrub`). See "Secrets: what never reaches a
  command line, the log, a record or an error" and "Redaction".
- **Text from a repository is shown through `oneLine` or `visibleText`.** A name put in a sentence
  goes through `oneLine`; multi-line text (a message, Git's output) through `visibleText`
  (`src/features/oplog/text.ts`). Repository text is rendered as React text or drawn with
  `fillText`, never as markup ([../architecture/interface.md](../architecture/interface.md),
  "Showing repository text").
- **A write goes through the gate and the queue.** In the interface through `gatedWrite` (the pull
  request create, `pulls/create.ts`, calls the gate's `runWrite` itself); in the core through the
  repository's `RepoWriter`
  ([../architecture/writes.md](../architecture/writes.md)).
- **A confirmation is checked again.** A removal, a forced push and an undo drop are refused when
  what is there now differs from what the confirmation showed ("What a confirmation named is
  compared again inside the turn").
- **No check is weakened.** A confirmation, a re-check inside a write turn, a redaction or an
  undo's check stays as strong as it is.

## Speed rules a change keeps

GitPerseus's promise is that it is quick. The rules, with their reasons, are under "The rules that
shape everything" in [../architecture/index.md](../architecture/index.md):

- **Nothing at launch that can wait.** Outside measurement mode, `setup` opens no repository, reads
  no Keychain and contacts no host.
- **Nothing asked of the core per frame.** The graph draws from a small window of row pages it
  already holds; text widths, dates, counts and marks are worked out once and kept. Nothing new
  runs per pointer move. See [../architecture/graph.md](../architecture/graph.md) ("Rules a change
  must keep").
- **Nothing per keystroke or per event that a pause could coalesce.** See
  [../architecture/watcher.md](../architecture/watcher.md) and
  [../architecture/state-and-events.md](../architecture/state-and-events.md).
- **Reads are bounded.** The graph reads at most its commit limit; each read in `read/` has its
  caps, listed in [../architecture/reads.md](../architecture/reads.md) ("Rules a change must
  keep").
- **Nothing new in the hot paths.** Add no work at launch, in the references read, the graph, the
  status, per frame, per keystroke or per pointer move. The gates that hold these numbers are in
  [benchmarks-and-gates.md](benchmarks-and-gates.md).

## Formatting and lint

- Rust: `cargo fmt` with rustfmt's defaults (the repository has no `rustfmt.toml`), and clippy with
  `cargo clippy --workspace --all-targets -- -D warnings`: a warning fails the check.
- TypeScript: `tsc --noEmit` with `strict`, `noUnusedLocals` and `noUnusedParameters`
  (`tsconfig.json`). The repository has no ESLint or Prettier configuration, so TypeScript
  formatting is not checked by a tool.
- `npm run check` runs all of them ([checks.md](checks.md)).

## Interface patterns

See [../architecture/interface.md](../architecture/interface.md) and
[../architecture/state-and-events.md](../architecture/state-and-events.md) for each:

- An action is defined once, as an `Action` in `src/features/actions/`, and the menus, the
  toolbar, the banners, the status bar's running indicator and the palette build from it
  ([adding-a-command.md](adding-a-command.md)).
- State that must outlive a tab switch lives in a store outside React, keyed by repository, whose
  reads its listeners share (`src/features/changes/statusStore.ts`,
  `src/features/steps/store.ts`).
- A rarely used dialog is a lazy dialog (`lazyDialog`, `src/features/layout/lazyDialog.tsx`), so its
  code stays out of the launch bundle.

## Tests first

- New behaviour: write a failing test first, then the code.
- A change that must not alter behaviour (an optimisation, a refactor): the existing tests stay
  green without being changed. Where the gain is a count (calls, renders, reads, processes), first
  write a test that counts, and see it at the old number.
- Run only the tests that prove the change while working: `npx vitest run <file>`,
  `cargo test -p <crate> --test <program>` or `--lib <module>`, and for the core's integration tests
  `cargo test -p perseus-core --test it <module>::`. Run `npm run check` once before the change is
  merged ([checks.md](checks.md)).
- A core test's Git gets the clean environment of `crates/core/tests/common/`
  ([checks.md](checks.md)). A test keeps away from the network, the real Keychain, the real
  clipboard and a browser through the seams listed in
  [../architecture/security.md](../architecture/security.md) ("How tests keep away from the real
  machine"); that section also says where those seams do not cover everything.

## Commit messages

As the history shows them (`git log --oneline`):

```text
<type>(<scope>): <what changed, in plain words>
```

- `<type>` is one of the types the history uses. Among the 400 newest commits that are not merges
  they are `fix`, `docs`, `perf`, `test`, `refactor`, `build`, `feat`, `style`, `bench`, `revert`
  and `chore`, from the most common to the least.
- `<scope>` is the subject or module touched: `docs(graph)`, `test(core)`, `fix(remotes)`.
  Several scopes are joined with commas: `docs(graph,refs,diff,working)`.
- The summary says what is now true rather than what was done: "the kept renames are keyed by the
  trees and bounded". Many subjects in the history are a review round (`fix round 2`) or end with
  task ids in parentheses; a new commit does neither.
- A body, when there is one, says what changed and why, wrapped short.
- A branch is merged into `main` with a merge commit whose subject is
  `Merge <branch>: <what the branch did>`.
- One commit per change that belongs together.
