# Git configuration keys

This page lists the Git configuration keys GitPerseus names in its own code: the keys it reads,
the keys it writes to a repository's configuration, and the settings it gives one Git command
only. Git and the library the core reads repositories with (gix) read many more keys
themselves (`core.excludesFile` for the ignore rules, the keys a fetch refspec or an upstream
lookup needs); those are not listed unless the app's code names them.

Rules that hold across the page:

- Each `git config` write the app runs carries `--local`, which names the repository's own
  file. The core holds no `--global` or `--system` write
  ([../architecture/security.md](../architecture/security.md#the-persons-git-configuration-is-never-changed-outside-the-repository)).
- A value read from the configuration is untrusted. Where the app acts on one, the check is
  named in the tables below.
- A name a key is built from (a branch, a remote) reaches Git inside the key, which
  `git config` takes after `--`: `git config --local <option> -- <key> [<value>]`. The other
  commands of the next table take a name after `--` (`git remote add|rename|set-url|remove
  -- …`, `git branch --unset-upstream -- <b>`). Some commands carry a name inside an option;
  among them:
  - `git branch --set-upstream-to=<remote>/<name> -- <b>` carries the remote and the remote
    branch's name, both checked first (see the table);
  - `git switch --create <local> --track --end-of-options refs/remotes/<remote>/<name>`
    carries the new branch's name as the value of `--create`;
  - a forced push, and the deletion of a remote branch, carry the remote branch's ref in
    `--force-with-lease=<target>:<commit>`
  ([../architecture/security.md](../architecture/security.md#a-name-from-the-interface-or-a-repository-reaches-git-after----or---end-of-options)).

## Written to the repository's configuration

| Key | How | Feature | Value written |
| --- | --- | --- | --- |
| `perseus.activeRemote` | `git config --local --replace-all -- perseus.activeRemote <name>` | choosing the active remote (`remote_set_active`); adding a remote (`remote_add`): the new remote when it is the first, or the remote active before when the add alone would change which one is active | refused unless the name is, byte for byte, one `git remote` lists, does not start with `-` and is not `.`; a name outside the remote name rule is logged as `<name>` |
| `perseus.activeRemote` | `git config --local --replace-all -- perseus.activeRemote <name>` | renaming a remote (`remote_rename`), after `git remote rename`: the new name when the key named the old one; otherwise the remote active before, when the rename alone would make another remote active | the new name passed the add-remote name check; the remote active before is one `git remote` listed; logged as it is |
| `perseus.activeRemote` | `git config --local --unset-all -- perseus.activeRemote`, run by the app after `git remote remove` | removing the remote the key names (`remote_remove`) | — |
| `perseus.activeRemote` | `--replace-all` or `--unset-all`, as above | the undos of choosing the active remote, adding, renaming and removing a remote | see [Undo](#what-undo-does-with-a-key) |
| `branch.<b>.remote`, `branch.<b>.merge` | `git branch --set-upstream-to=<remote>/<name> -- <b>` when the remote branch is fetched here, else `git config --local --replace-all -- <key> <value>` for each | setting an upstream (`set_upstream`), a push that sets the upstream, matching upstreams after adding a remote | the remote is, byte for byte, one `git remote` listed in the turn and may reach Git; the name passes `git check-ref-format --branch` and the app's shape check; `merge` is `refs/heads/<name>`; a cancel never leaves one setting without the other, on either route (it is seen once, before the first write: then nothing is written; `git branch --set-upstream-to`, the `git config` writes and any putting back run with a token that never fires; removing the upstream with `git branch --unset-upstream` is the same: a cancel before it removes nothing, and once it starts it finishes); when the second write fails, the first is put back (`put_back`) when every earlier entry is `.` or a usable configured remote, else unset; each value logged as `<value>` |
| `branch.<b>.remote`, `branch.<b>.merge` | `git branch --unset-upstream -- <b>` | removing an upstream | refused when none is configured |
| `branch.<b>.remote`, `branch.<b>.merge` | written by Git | `git push --set-upstream`; checking out a remote branch (`git switch --create <local> --track --end-of-options refs/remotes/<remote>/<name>`); a clone | — |
| `remote.<n>.url`, `remote.<n>.fetch` and the rest of a remote's section | written by Git | `git remote add -- <name> <url>`, `git remote rename -- <old> <new>`, `git remote set-url -- <name> <url>`, `git remote remove -- <name>`; a clone | the address passes the add-remote check ([../architecture/security.md](../architecture/security.md#which-addresses-are-accepted)); Git's rename and removal also move or remove the `branch.<b>.remote`, `branch.<b>.pushRemote` and `remote.pushDefault` entries that name the remote |
| `gitflow.branch.master`, `gitflow.branch.develop`, `gitflow.prefix.feature`, `gitflow.prefix.release`, `gitflow.prefix.hotfix`, `gitflow.prefix.versiontag` | `git config --local --replace-all -- <key> <value>`, one per key, in that order | setting up git flow (`flow_setup`) | refused before Git runs: no commits; the same branch twice; a branch that is not an existing local branch; an empty prefix, one that cannot begin a branch name, or one that begins another; a branch that begins with a prefix; a version tag prefix that cannot begin a tag name |
| `gitflow.prefix.bugfix`, `gitflow.prefix.support` | as above | setting up git flow | `bugfix/` and `support/`, written only when unset in every scope |

## Read

| Key | Read how | Feature | How the value is treated |
| --- | --- | --- | --- |
| `perseus.activeRemote` | in-process, the repository's own file only (local, level 0: no include, no global or system file) | the active remote in the references read, every write that defaults to it | text only; compared, byte for byte, with the configured remotes' names that may reach Git (not empty, not starting with `-`, not `.`); no match: `origin`, else the first remote by name; never passed to Git as read. Only an undo writes back a value it recorded, and only one that passes the remote name rule and names a configured remote (see [Undo](#what-undo-does-with-a-key)) |
| `memegit.activeRemote` | in-process, as `perseus.activeRemote`, and only while `perseus.activeRemote` is absent from the repository's own file | as `perseus.activeRemote` | the key GitPerseus wrote while it was called memegit (up to 0.2.2). Treated exactly as `perseus.activeRemote`: text only, compared with the configured remotes' names, never passed to Git, logged or shown as read. Never written nor removed: choosing, renaming or removing a remote writes or removes `perseus.activeRemote` only, so both keys can be in one file (an older copy of the app may still read the old one), and `perseus.activeRemote` wins whenever it is there, even with a value that names no remote |
| `branch.<b>.remote` | in-process, every file Git reads; the last value | upstreams: the branch list, push, pull, the pull request dialog | counts only when it is `.` or, byte for byte, a configured remote that may reach Git; a value that is not text counts as unset; anything else is "no upstream" and is never carried ([../architecture/reads.md](../architecture/reads.md#upstreams)) |
| `branch.<b>.merge` | in-process, every file Git reads | as above | counts only when set exactly once, as `refs/heads/NAME` with a valid NAME not starting with `-`; otherwise "no upstream"; the reads never place a value that fails in an argument or a log. One exception: the undo of removing a remote writes back each tracking branch's `branch.<b>.merge` as stored, checked only for being text and for secrets, not for this shape; it goes after `--` and is logged as `<value>` (`steps/remotes.rs`) |
| `branch.<b>.mergeoptions` | in-process, presence only | the forecast | set for the current branch: a merge's forecast is `Unknown` |
| `branch.<b>.pushRemote`, `remote.pushDefault` | in-process, the repository's own file | removing a remote: which branches track it and whether `remote.pushDefault` names it; its undo records the entries that name the remote and writes them back; the undo of adding a remote checks them (`not_an_upstream`) | compared, byte for byte, with the remote's name; never shown; a push does not read them |
| `remote.<n>.url` | in-process, the first value | the references read, the pull request dialog, creating and forking on GitHub | UTF-8 only; shown with every part that may hold a user name, password or token cut out, and `holds_secret` set when one was there ([../architecture/security.md](../architecture/security.md#the-references-read-gives-each-remote-its-address-cut)); the owner and repository for pull requests only through the add-remote check |
| `remote.<n>.pushurl` | in-process, presence | the references read (`separate_push`) | presence only |
| `remote.<n>.url`, `remote.<n>.pushurl`, `url.<base>.insteadOf`, `url.<base>.pushInsteadOf` | in-process through gix's remote (`remote_addresses`) | which commands get the app's SSH key | rewrites applied; never shown or logged; compared with the `github.com` SSH address forms |
| `remote.<n>.fetch` | in-process, every file | removing and renaming a remote: which remote branches go or move | destinations parsed (a leading `+` dropped, negative ones skipped); matched as refspec patterns |
| `user.email` | in-process, every scope, the repository's own winning | the graph's `Mine` scope; sent in `GraphProgress` | trimmed; empty is none |
| `merge.tool` | in-process, every scope, fresh each call | the merge tool (`merge_tool_name`) | given only in the strict shape: ASCII letters, digits, `.`, `_`, `-`, not starting with `-` |
| `mergetool.keepBackup`, `mergetool.writeToTemp` | in-process | running the merge tool | true only when set to true; unset or unreadable is false |
| `mergetool.<tool>.cmd`, `mergetool.<tool>.path` | in-process | whether the merge tool can start | decoded lossily; only looked for, never run by the core (Git runs it); an empty value counts as unset |
| `merge.verifySignatures` | in-process | the forecast | true, or a value that cannot be read: a merge's forecast is `Unknown` |
| `rebase.rebaseMerges` | in-process | the forecast | anything but unset or false: a rebase with merges ahead and nothing behind is `Unknown` |
| `filter.<name>.clean`, `.smudge`, `.process` | in-process, every scope | the status read; staging part of a file | a driver set anywhere: the status is read by `git status` instead of in-process; staging lines of a file a driver applies to is refused |
| `core.sparseCheckout`, `core.splitIndex` | in-process | undo | either true: no step can be undone in that repository |
| `core.fileMode` | in-process, default true | staging lines of an untracked file | true and the file executable: mode `100755`, else `100644` |
| `core.bare` | in-process | the worktree list, read from a linked worktree | true: the main repository has no working folder |
| `core.sshCommand` | `git config --get core.sshCommand`, run with the source environment and the required variables (not the command's own removals or settings); not logged | whether the app sets `GIT_SSH_COMMAND` | exit code 1 (unset): the app may set it; set, or any other answer: the person's setup is left as it is ([../architecture/writes.md](../architecture/writes.md#the-environment-of-a-git-process-the-runner-starts)) |
| `gitflow.branch.*`, `gitflow.prefix.*` | in-process, every scope, the last value winning | git flow: the references read, the finish plan | a value that is not UTF-8 is shown lossily and never counted valid; `bugfix` and `support` read to see whether they are unset |
| the keys of the next section | `git config -z --show-scope --get-regexp` | the GitHub sign-in | see below |

Automatic conflict resolution names no key. The Git commands it runs read what they read
themselves: `git check-attr` reads the attributes; `git cat-file --filters` applies the
conversions Git makes when it writes a file, such as line endings and `ident` (a file with a
`filter` or `working-tree-encoding` attribute is left before that command runs); and
`git merge-file`, by the code's comment, reads the repository's conflict style
([../architecture/auto-resolve.md](../architecture/auto-resolve.md)).

### The GitHub sign-in read

Before each fetch (the background fetch included), pull, push and clone, `net::net_plan` runs
one `git config -z --show-scope --get-regexp <CONFIG_KEYS>` where the run will start (at `/`
for a clone), with the environment the run gets less `SIGN_IN_ENV_REMOVE`. It runs only when
Git is 2.46.0 or newer (`MIN_SIGN_IN_GIT`) and the runner has a prompt hub; otherwise the run
is plain, without the sign-in. It asks for:

- every key under `url.` and `bundle.`;
- `http.sslCAInfo` and `http.sslCAPath`, generally or for any address
  (`http.<url>.sslCAInfo`);
- `extensions.partialClone`, `fetch.bundleURI`, `transfer.bundleURI`;
- for any remote, `remote.<n>.url`, `.pushurl`, `.promisor`, `.partialCloneFilter`, `.vcs`.

How the answer is used:

- A key of these, other than `remote.<n>.url`, `remote.<n>.pushurl` and the `url.` rewrites,
  set in the repository's own files (scope `local` or `worktree`, included files among them)
  keeps the sign-in out of the run: these are the settings the sign-in's own command-line
  settings cannot take back. A foreground run sends `GithubSignInBlocked`
  ([events.md](events.md#github-sign-in-notices)). Only the key's presence and scope count. The
  global and system files are honoured. Any other setting in the repository's own files
  (credential helpers, proxies, extra headers, `core.fsmonitor`, maintenance, includes, …) does
  not block: the sign-in's settings go last and win.
- `remote.<n>.url` (exactly one), `remote.<n>.pushurl` and the `url.<base>.insteadOf` and
  `pushInsteadOf` rewrites give the run's addresses. Each must be exactly
  `https://github.com/OWNER/REPO`, with an optional `.git`, accepted by the GitHub address
  check.
- An exit code other than 0 or 1, or any doubt: the run starts as before.

The conditions and their reasons are on
[../architecture/github.md](../architecture/github.md#when-the-token-answers-git).

## Given to one command only

Nothing here is written to a file. A setting given with `-c` appears in the command as logged;
one given through the environment (`GIT_CONFIG_COUNT`, `GIT_CONFIG_KEY_<n>`,
`GIT_CONFIG_VALUE_<n>`, numbered after the inherited ones) does not.

| Key and value | How | Commands | Why |
| --- | --- | --- | --- |
| `protocol.ext.allow=never`, `protocol.fd.allow=never` | `-c`, before the subcommand (`NO_PROGRAM_TRANSPORTS`) | clone, fetch (also in a pull and a pull request checkout), push, deleting a remote branch, pushing a tag, the background fetch | no address can reach Git's program-running transports ([../architecture/security.md](../architecture/security.md#gits-program-running-transports-are-never-reached)) |
| `credential.helper=` (empty), `credential.useHttpPath=false`, `credential.https://github.com.useHttpPath=false`, `credential.https://github.com.username=x-access-token` | `-c`, after the command's own leading `-c` settings (`NetPlan::apply`) | a run the GitHub sign-in answers | no helper is asked or told the token; the one question is the password question |
| `http.sslVerify=true`, `http.proactiveAuth=basic`, `http.emptyAuth=false`, also as `http.<address>.<name>` for each of the run's addresses | as above | a run the sign-in answers | certificates checked; the answer spent before the first request |
| `core.hooksPath=/dev/null`, `maintenance.auto=false`, `gc.auto=0` | as above | a fetch or clone the sign-in answers | no hook, maintenance or gc runs inside the run |
| `push.recurseSubmodules=no` | as above | a push the sign-in answers | no submodule push inside the run |
| `submodule.recurse=false` | environment (`command_config`), after the command's own settings; a command whose arguments set `submodule.recurse` is refused | every command except `fetch`, `push`, `ls-remote` and `config` (`KEEPS_SUBMODULE_RECURSE`) | no command changes the files inside a submodule's working tree ([../architecture/writes.md](../architecture/writes.md#no-command-reaches-into-a-submodule)) |
| `gc.auto=0`, `maintenance.auto=false` | environment (`hold_gc`) | every command run through the repository's write turn while a step of a kind `refs::holds_gc` lists can be undone or finished | gc must not remove what an undo needs |
| `commit.cleanup=verbatim`, `i18n.commitEncoding=UTF-8`, `rebase.updateRefs=false`, `rebase.rebaseMerges=false` | environment (`GitCmd::config`, `steering_config`) | every run of an interactive rebase the app started | each message's bytes kept as typed and labelled UTF-8; no other branch moved |
| `mergetool.keepBackup=false` | `-c` | `git mergetool`, when the person's `mergetool.keepBackup` is not true | no `.orig` copy left beside the file |
| `alias.perseus-tool-check=…` | `-c`, not logged | the check that the merge tool's program can be found | runs Git's own `get_merge_tool_path`; the tool's name is an argument, never part of the script |

## What undo does with a key

How each kind of step is undone, and what is never recorded, is on
[../architecture/undo.md](../architecture/undo.md#what-is-never-recorded).

| Key | Step | Undo |
| --- | --- | --- |
| `perseus.activeRemote` | choosing the active remote | the earlier value written back with `--replace-all`, or the key unset when there was none. Not supported when the step's own record does not show the name it wrote (the name was not kept), or when the key held several values, or one that was not kept, before the step. Refused when the key no longer holds what the step wrote (`The active remote was changed since this step …`), when the remote the step made active is gone, or when the earlier remote is gone. A value is kept only when it passes the remote name rule and names a configured remote |
| `perseus.activeRemote` | renaming or removing a remote | put back as it was before the step, when the step changed it: `--replace-all` with its one earlier value, or `--unset-all` when it was unset. Refused when it held several values, or one outside the remote name rule or naming no configured remote, or when that remote is gone and the same undo does not bring it back |
| `perseus.activeRemote` | adding a remote | unset when the add wrote it, as the first remote or to keep the remote active before; the remote is then removed |
| `branch.<b>.remote`, `branch.<b>.merge` | setting or removing an upstream | `git config --local --unset-all -- <key>` of what the step left, then `--add -- <key> <value>` of each earlier value, once they are still what the step left. Kept only when it is text, free of secrets, and in the upstream shape |
| `branch.<b>.remote`, `branch.<b>.merge` | matching upstreams | the upstreams it set that are still as it set them are removed |
| every `branch.<name>.*` entry of the repository's own file (`<common git dir>/config`) | deleting a branch; removing a worktree that deletes its branch | after the branch is made again, `git config --local --add -- <key> <value>` per entry, in file order; an entry written without a value goes back as `true`. The log, the plan and the half-way error show the value as `<value>`. Only `remote` and `merge` are checked, by shape: when either fails, both are left out. Nothing is asked about secrets, and a value that is not UTF-8 goes back with its invalid bytes replaced. The undo is not supported, before anything is written, when a key is not `branch.<name>.<var>` of exactly that branch with a variable name Git reads, or the name is empty or holds a newline or a NUL. Git's `branch -D` leaves the section of a branch whose name holds `]`, so that undo is refused ([../architecture/security.md](../architecture/security.md#stored-setting-values-an-undo-puts-back)) |
| a remote's section, and the `branch.*` and `remote.pushDefault` entries Git changes with it | renaming, changing the address of, or removing a remote | put back after `--`, logged as `<value>`; when any value may hold a password or token, or is not text, or the name is outside the rule, nothing is kept and the step cannot be undone. The `branch.<b>.merge` values come back as stored, with no shape check |
| a remote's section | adding a remote | `git remote remove -- <name>`; none of it is written back |
| `gitflow.*` | setting up git flow | no undo: the step cannot be undone |
| settings given to one command | — | nothing to undo |

## The environment of a Git process

The runner (`crates/core/src/write/runner.rs`, `child_env`) starts each Git child from an empty
environment and gives it, in this order:

1. The source environment: the person's login shell's, looked up once at launch
   (`EnvSource::start`, `write/env.rs`, at most `LOOKUP_TIMEOUT` = 5 s), less `PWD`, `OLDPWD`,
   `SHLVL` and `_`; or the environment GitPerseus was started with when the lookup fails. From
   it the runner removes:

   | Removed | Why |
   | --- | --- |
   | `GIT_CONFIG`, `GIT_DIR`, `GIT_WORK_TREE`, `GIT_INDEX_FILE`, `GIT_OBJECT_DIRECTORY`, `GIT_ALTERNATE_OBJECT_DIRECTORIES`, `GIT_COMMON_DIR`, `GIT_NAMESPACE` (`REDIRECT_VARS`) | they would point Git at another repository, index, object store or configuration file; with `GIT_CONFIG` set, `git config` with no location option reads and writes only that file, while every other command reads the repository's own |
   | every `GIT_TRACE*` (`GIT_TRACE`, `GIT_TRACE_PACKET`, `GIT_TRACE_CURL`, `GIT_TRACE2*` among them) and `GIT_CURL_VERBOSE` (`TRACE_VARS`) | a trace writes the command's whole argument list, and for a run the GitHub sign-in answers the request's `Authorization` header, to standard error, which the log keeps and an error shows |
   | `GIT_CONFIG_PARAMETERS`, `GIT_EXEC_PATH`, `GIT_QUARANTINE_PATH`, `GIT_PREFIX`, `GIT_REFLOG_ACTION` (`GIT_CHILD_VARS`) | Git sets them for its own children; inherited, they would change what Git does |
   | `LC_ALL` | it would override `LC_MESSAGES`; its value is kept as `LANG` |
   | `PERSEUS_ASKPASS_SOCK`, `PERSEUS_ASKPASS_TOKEN` | an inherited prompt socket or token is never used |
   | each name in the command's `env_remove` | for a run the GitHub sign-in answers: the names in `SIGN_IN_ENV_REMOVE` (`write/net.rs`) |

2. The required variables:

   | Set | Value |
   | --- | --- |
   | `GIT_TERMINAL_PROMPT` | `0` |
   | `GIT_ASKPASS`, `SSH_ASKPASS` | the prompt helper; for a command whose prompts are refused, the program that answers nothing, except in a run the GitHub sign-in answers (a background fetch, for one), which keeps the prompt helper |
   | `SSH_ASKPASS_REQUIRE` | `force` |
   | `GIT_EDITOR`, `GIT_SEQUENCE_EDITOR` | `true` |
   | `GIT_MERGE_AUTOEDIT` | `no` |
   | `LC_MESSAGES` | `C` |
   | `GIT_TRACE2`, `GIT_TRACE2_EVENT`, `GIT_TRACE2_PERF` | `0` (`TRACE2_OFF`): a value in the environment wins over a `trace2.normalTarget`, `trace2.eventTarget` or `trace2.perfTarget` in the person's global or system file |

   The command's own variables (step 5) may set a removed name again; the removal applies to
   the inherited environment only.

3. With `hold_gc`, then the command's `config`, then `submodule.recurse=false` (every command
   but `fetch`, `push`, `ls-remote` and `config`): the settings of the previous
   section, as `GIT_CONFIG_KEY_<n>` and `GIT_CONFIG_VALUE_<n>` numbered after the inherited
   `GIT_CONFIG_COUNT` settings, and the new `GIT_CONFIG_COUNT`.
4. The prompt socket and the run's token (`PERSEUS_ASKPASS_SOCK`, `PERSEUS_ASKPASS_TOKEN`),
   when the run has a token.
5. The command's own variables (`extra_env`), last, so they win. The runner adds two:
   - first among them, `GIT_SSH_COMMAND`, the one the app composes, when the command contacts a
     remote and the person has no SSH command of their own (`GIT_SSH_COMMAND` or `GIT_SSH` in
     the environment, `core.sshCommand` in the arguments or the configuration); it holds
     `-o BatchMode=yes` for a command whose prompts are refused, and the app's own key for a
     `github.com` SSH address
     ([../architecture/security.md](../architecture/security.md#the-persons-ssh-command-wins));
   - after them, `GCM_INTERACTIVE=never` for a command whose prompts are refused.

   Commands set their own:

   | Variable | Commands |
   | --- | --- |
   | `GIT_LITERAL_PATHSPECS=1` | staging, unstaging and discarding paths (`index_ops`), the merge tool run, undo actions on paths |
   | `GIT_OPTIONAL_LOCKS=0` | the merge tool run, the check that a resolved file changed (`conflict_ops`) |
   | `GIT_SEQUENCE_EDITOR`, `GIT_EDITOR` and the rebase's own file variables | an interactive rebase, whose editors are the app's scripts |

Each child the runner starts for a command leads a process group of its own
(`platform::lead_own_group`), so a cancel ends everything it started. The runner's probes
(`GitRunner::probe` and the `core.sshCommand` read) do not; they are ended when dropped
(`kill_on_drop`).

### Git processes started outside the runner

| Process | Environment |
| --- | --- |
| `git status --porcelain=v2 -z` (the status read when a filter driver is configured) | the login shell's environment when one is given, else the one GitPerseus was started with; less `REDIRECT_VARS` and `GIT_CHILD_VARS`, plus `NO_PROMPT_ENV` and `GIT_OPTIONAL_LOCKS=0`; stopped after 10 s |
| `git init --quiet` (`Repo::init`) | the environment GitPerseus was started with, plus `NO_PROMPT_ENV` |
| `git --version`, at launch (`platform/mod.rs`) | the environment GitPerseus was started with, plus `LC_MESSAGES=C` |

`NO_PROMPT_ENV` (`crates/core/src/repo.rs`) is `GIT_TERMINAL_PROMPT=0`,
`SSH_ASKPASS_REQUIRE=force`, `GIT_EDITOR=true`, `GIT_SEQUENCE_EDITOR=true`,
`GIT_MERGE_AUTOEDIT=no`, `LC_MESSAGES=C`.

None of these three removes Git's tracing: an inherited `GIT_TRACE*` or `GIT_CURL_VERBOSE`
reaches them, and the trace2 variables are not set to `0`. The status read removes an inherited
`GIT_CONFIG` (it is in `REDIRECT_VARS`); `git init` and `git --version` keep it.
