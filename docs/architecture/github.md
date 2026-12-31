# The GitHub client and passwords for Git

This page covers two things that meet at one point. First, the app's own GitHub client: sign-in
by the device flow, the token, the requests, repositories, pull requests and the app's SSH key.
Second, how Git's questions for a password reach the person and how the answer goes back,
including the one case where the GitHub token answers Git itself.

The code: `crates/core/src/github/`, `crates/core/src/platform/github/`,
`crates/core/src/write/github_remote.rs`, `crates/core/src/write/net.rs`,
`crates/core/src/prompt/`, `crates/askpass/`, and the commands in
`src-tauri/src/commands/github.rs`, `github_repos.rs` and `pulls.rs`.

## The client id

The OAuth App's public client id is the constant `GITHUB_CLIENT_ID` in
`crates/core/src/github/mod.rs`. `AppState::github` in `src-tauri/src/state.rs` passes it to
`GithubAccount::new`. When it is empty, the feature says `GitHub sign-in is not set up in this
build.` (`account::NOT_SET_UP`) and offers nothing. The permissions asked for are `SCOPE`:
`write:public_key repo workflow` (`workflow`: GitHub refuses a push over HTTPS that creates
or changes a file under `.github/workflows` from a sign-in without it).

## Sign-in by the device flow

`crates/core/src/github/device_flow.rs` and `GithubAccount` in `account.rs`:

1. The interface calls `github_connect_start`. `GithubAccount::connect_start` cancels a connect
   still running, so two never poll GitHub at once, and starts a thread of its own. It reads no
   store and makes no request itself, so it may run on the main thread.
2. `device_flow::request_code` sends `POST /login/device/code` to `https://github.com` with the
   client id and the scope. The answer's device code must be 1 to 255 visible ASCII characters
   (`is_opaque`) and the user code 4 to 16 capital letters, digits and `-` (`is_user_code`),
   else the connect fails with `UNEXPECTED`. GitHub's interval is clamped to 1 to 120 seconds
   and its expiry to at most 30 minutes.
3. The device code is registered with the operation log's redactions at once. The status
   becomes `ConnectStatus::Waiting { user_code }`.
4. The interface polls `github_connect_status` (once a second while the dialog is open). Once
   it has a code it calls `github_connect_show`. The first call for a connect puts the user code
   on the clipboard through `/usr/bin/pbcopy` and opens `https://github.com/login/device` with
   `/usr/bin/open` (`platform::github::copy_text`, `open_device_page`). A later call does
   neither and gives the same answer. Only the user code is ever copied, never the device code.
5. `device_flow::wait_for_token` asks `POST /login/oauth/access_token` no more often than the
   interval, 5 seconds longer after each `slow_down`, until GitHub gives a token, a refusal or
   the expiry.
6. The token is registered with the redactions. `api::user_login` (`GET /user`) reads the login
   name, kept only when it has a login's shape (`is_login`).
7. Under the `saving` lock, the sign-in is saved to the Keychain and taken into memory in one
   turn: a connect replaced meanwhile never writes an older sign-in over a newer one, nor over
   a disconnect.

Every ending is one of the app's sentences: `Could not reach GitHub. Check the connection and
try again.`, `The code expired before it was entered on GitHub. Connect again to get a new
one.`, `Access was not granted on GitHub, so GitPerseus is not connected.`, `GitHub refused the
sign-in: device flow is not enabled for GitPerseus's GitHub app.`, `GitHub gave an answer GitPerseus
does not understand. Try again later.`, `Connecting to GitHub was cancelled.` None holds the
device code, the token or anything of the request. For an unknown error code, GitHub's
description goes into the error's detail, cleaned by `shown_text`.

`GithubAccount::disconnect` deletes the Keychain item and the session in memory; the key stays.
An API answer `401` drops the sign-in with `GitHub no longer accepts this sign-in. Connect
again.` (`api::UNAUTHORIZED`). Git's own failure never drops it: only the API's `401` does
(`GithubAccount::git_token`).

Starting the app reads no Keychain: `AppState::github` makes the account on first use, and the
account reads the store once, on its first use (`GithubAccount::loaded`). That first use can come
soon after launch without the person asking, from these places:

- a pull request refresh (`pr_refresh`) for a tab, asked when the tab is first shown, when its
  current branch is on a GitHub remote (`commands/pulls.rs`, `refresh` asks `signed_in`);
- the pull request list (`pr_list`), asked when the `PULL REQUESTS` section is first shown
  unfolded in a repository on GitHub (`startList` in `src/features/refs/RefsPanel.tsx`;
  `pull_panel::list` asks `standing` and `signed_in`);
- the sign-in decision of a fetch, push or clone (`net_plan`), once the run passed the Git
  version check, its configuration was read, and every address is eligible; the
  repository-settings and push-hooks conditions come after it. The background fetch is one such
  run: it starts once the window is first shown, at once when the active tab's last fetch is
  older than the interval (`src-tauri/src/auto_fetch.rs`).

The interface's own status read (`github_status` through `readAccountIfUnknown`) also runs
unasked, but only after a pull request answer said an able account exists, so the store was
already read. Every other reader runs on something the person does: opening a dialog or
Settings, pressing the profile button, connecting, disconnecting, making the key, choosing
`Create pull request…`, or acting on a pull request.

When sign-in is not set up in the build, nothing reads the store.

## Where the token lives, and where it may go

The token and the device code are `Secret`s (`github/mod.rs`). A `Secret` has no `Display`, its
`Debug` prints `Secret([hidden])`, its text is reached only through `Secret::expose` (inside
the crate), and its bytes are overwritten when it is dropped.

Every place in the app's own code where a copy of the token exists while the app runs, and how
long it lives (copies inside libraries, such as the HTTP client's header map, the TLS buffers or
the Security framework's return buffer, are not covered):

- **The Keychain**: one generic password item, service `com.gitperseus.app.github`, account
  `github.com` (`KeychainStore` in `platform/github/macos.rs`). The value is one text: a mark
  (`perseus-github-v2`), the login name, whether the token can list repositories, and the
  token, a line each (`account::stored`). It stays until a disconnect deletes it.
- **The account's session**: the `Secret` in the `Session` of `GithubAccount`, until a
  disconnect, a new connect or an API `401`.
- **Copies for one use**: `GithubAccount::git_token` and the request paths make a new `Secret`
  for one request or one answer; it is overwritten when it is dropped.
- **The redaction lists**: registering the token with the log (`OpLog::add_redaction`) keeps a
  plain `String` in that log's list and in the process-wide `KNOWN_SECRETS` (`oplog.rs`). These
  stay until the app quits, also after a disconnect, and are not overwritten.
- **Plain text made on the way**: the `Bearer …` header text of each API request (`http.rs`),
  the text `KeychainStore::load` returns, the line built by `account::stored` for a save, and
  the `secrets` lists that `connect_steps` and `generate_key` pass to `account::hide`. Each
  lives for one call and is not overwritten when it is freed.

The device code has the same kinds of copies: its `Secret`, its entry in the redaction lists, and
the `connect_steps` list.

Where a copy of the token may go:

- The `Authorization: Bearer` header of a request to the API host, `https://api.github.com`.
  `Endpoints::get_limited` and `Endpoints::send_json` refuse any address not on the API host
  (`Endpoints::on_api`) before sending.
- The prompt hub's one answer to a Git run marked "sign-in" (below): a frame on the private
  socket to the helper, which prints it to Git on standard output.

Where it may not go, and what keeps it out:

- The interface: `GithubStatus` and `ConnectStatus` hold the login name, the user code and the
  key's fingerprint, never the token or the device code. The token does pass through the app
  crate: the closures the commands give `GithubAccount::with_token` and `with_token_noting`
  (`commands/github_repos.rs`, `pulls.rs`, `pull_panel.rs`) receive it and hand it to the core's
  request functions. No command returns it and no event carries it to the interface.
- The operation log, errors and events: the token is registered with the redactions the moment
  it exists (`GithubAccount::new`'s `redact`, wired to `OpLog::add_redaction` in
  `AppState::github`). The errors of a connect and of making the key also pass through
  `account::hide`, which replaces it with `[hidden]`.
- A step record: records hold references, the repository's file contents and remote settings,
  never anything of the account (`steps/record.rs`).
- The device-flow host: `Endpoints::post_form` sends no token.
- Git's configuration, a command line or a credential helper: a sign-in run empties the list of
  credential helpers (`credential.helper=`) and gets its answer through the prompt helper only.
- The environment of a Git process: the run gets the prompt socket and a per-run prompt token,
  never the GitHub token. A test checks it is in no environment
  (`traces_injected_settings_and_key_logs_are_removed_and_the_token_is_in_no_environment`,
  `crates/askpass/tests/sign_in.rs`).

## Requests: two hosts, the token to one, no redirects

`crates/core/src/github/http.rs` is the one way the app itself makes an HTTPS request; every
other network use is a Git run.

- `Endpoints::github` names the two hosts, `https://github.com` (the device flow) and
  `https://api.github.com` (the REST API). Only tests can make another (`Endpoints::local`,
  behind the `test-support` feature). The token goes only to the API host.
- The agent (`agent`) is `https` only, follows no redirect (`max_redirects(0)`), has a
  whole-request timeout of 20 seconds, and sends `User-Agent: GitPerseus`. It is shared, so
  connections are reused. It keeps the person's proxy settings from the environment; only the
  tests' local agent turns the proxy off.
- A `301`, `302`, `307` or `308` answer fails as `Failure::Moved`, any other `3xx` as
  `Failure::Redirect`. A redirect's address is never read.
- An answer is read up to `MAX_BODY` (64 KiB) unless the request gives its own limit; a
  longer one fails as `Failure::TooLarge`. The requests that read a list or a repository give
  `repos::MAX_PAGE_BODY` (4 MiB): the repository list, creating, forking and reading a
  repository, the pull request list, a branch's open pull requests, creating a pull request, and
  the pages of people and labels.
- Only the headers in `KEPT_HEADERS` are kept (`x-oauth-scopes`, `x-ratelimit-remaining`,
  `x-ratelimit-reset`, `retry-after`, `link`, `x-github-sso`); every other header is dropped
  unread.
- No text of the request goes into a failure.

Paging: the next page is asked for by its number, never by an address from the answer. Of the
`Link` header only the fact that it names a next page is read (`repos::fetch_page`, and the list
reader in `pulls.rs`). The pages are bounded: the repository list reads at most `repos::PAGES` (20)
pages of 100 and keeps at most `repos::LIMIT` (1,000); the people and label lists keep at most
`pulls::MOST` (1,000).

Addresses are built by the app. `repos_write.rs`, `pulls.rs` and `pull_list.rs` build every
request address from fixed parts and names already checked, each percent-encoded
(`web::encode`). The pull request list sends one GraphQL request to `/graphql` with a constant
query; the owner and repository travel only as GraphQL variables.

## How answers are treated

What GitHub answers is untrusted.

- **Names are validated.** An owner is kept only when it passes `is_login` (1 to 39 ASCII
  letters, digits, `-` and `_`, not starting or ending with `-`, no `--`); a repository name only
  when it passes `is_repo_name` (1 to 100 ASCII letters, digits, `.`, `_` and `-`; not `.`, `..`
  or `.git`; not starting with `-`). Entries that fail are dropped without a word.
- **Only listed fields are kept.** The repository list keeps the two names and whether the
  repository is private; no address or other text. A pull request keeps its number (1 to
  999,999,999), draft flag, a base that is one of the branches the caller listed, logins, a
  label's name and colour. The pull request list also keeps a title, trimmed and cut to 256
  characters; there an entry with any of its values of another shape is left out whole
  (`pull_list.rs`).
- **Addresses are built by the app.** The interface builds a remote's address from the two checked
  names (`RepoList.tsx`), and the core accepts it only through `GithubRemote::parse`. A page opened
  on GitHub is a `GithubPage` (`web.rs`): its parts are checked, its address built by
  `GithubPage::address`, and `platform::github::open_github_page` opens only an address
  `GithubPage::parse` reads back to the same bytes.
- **No body text is shown, with two exceptions.** Failures are the app's own sentences
  (`RepoProblem`, `PullProblem`, the `repos` constants). The exceptions: an unknown device-flow
  error code puts GitHub's description in the error's detail, and a refused key shows GitHub's
  reason after `GitHub did not add the key`. Both pass through `shown_text`, which drops control
  and format characters and cuts at 200 characters. A pull request merge (`pull_merge.rs`) is
  decided by the status alone; its body is never read.

## Access after a failed run

`access.rs` (core) and `src-tauri/src/access.rs` (app). When a fetch, pull or push (a branch's, a
tag's, a remote branch's delete, a pull request's, and the automatic fetch) fails, the writer has
noted which remotes its Git runs failed against, and whether each was a push
(`RepoWriter::take_remote_runs`, by operation id; the push after creating a repository on GitHub
takes its note and checks nothing). The repository asked about is where Git really goes, read by
gix: for a fetch the `url` with `insteadOf` applied (`repos_write::fetch_repo`); for a push the
`pushurl`, else the `url`, with `insteadOf` and `pushInsteadOf` applied as Git applies them
(`repos_write::push_repo`). Only when that is exactly one address and the address check reads it
as a `github.com` repository (which it never does for an address holding a password). Only while
an account is connected, the app sends one `GET /repos/OWNER/REPO` per remote with the token
(`access::ask_within`), through the shared agent, for at most 8 remotes per failed run (the first
with no kept answer, in Git's order; the others are left for a later failure). Nothing is asked before a run, after a run that
worked, for a cancelled run or a push refused as behind, or for another host.

The asks of one failed run run on their own threads at once and share one limit,
`access::DEADLINE` (5 s): each request is given what is left of it as its whole-request timeout.
The command waits for them, for the operation's cancel, or for the limit (plus a margin),
whichever comes first; on a cancel or the limit the failure is returned unchanged, and a check
still running ends by itself, its answers kept and its findings dropped. The automatic fetch
waits the same way, on the fetch's own cancel.

Read of the answer: the status; on a `200`, `permissions.push`; on a `403`, `X-GitHub-SSO`; the
rate limit's headers. `200` with `push` false after a push is `ReadOnly`; `404` is `NotVisible`;
`403` with `X-GitHub-SSO` is `SignOnNeeded`; a rate-limited `403` or a `429` finds nothing; any other
`403` is `OrgNotApproved`; a `401` drops the sign-in as every `401` does; anything else, no answer
or a timeout, finds nothing, and the run's failure is shown as Git said it. Answers are kept per
`owner/name` (letter case aside) and account for five minutes (`AccessCache`); no answer (no
connection, past the limit) for one minute, so the next failures do not wait again; a `401` not at
all. The login is read with the token (`GithubAccount::with_token_as`), so an answer is never put
down to another account. A run on the repository that works forgets its answer, and an ask begun
before that is not kept (`Ticket`).

The findings go on the run's error (`CoreError::access`: one note per remote, each with tab,
remote, owner, name, login, finding), and a mark per tab and remote is kept in memory
(`GithubAccessChanged`). A mark goes when a run on its remote works (a `ReadOnly` one only when a
push works), when the remote is renamed, removed or given another address, when the tab closes,
and every mark and kept answer goes when the sign-in goes or another account signs in (checked
at each check, `githubStatus` and `githubDisconnect`). A check begun before any of these leaves no
mark (a generation per tab and remote, an epoch per tab for its close, and one for the account). The button opens a page the app
builds from its own mark (`githubAccessOpen`, which answers `false` and opens nothing once no
finding is held): `GithubPage::AppAccess`
(`https://github.com/settings/connections/applications/<client id>`, the client id checked to be
ASCII letters and digits) for `OrgNotApproved` and `NotVisible`; `GithubPage::OrgSignOn`
(`https://github.com/orgs/<org>/sso`) for `SignOnNeeded`; the repository's page for `ReadOnly`
(whose notice also offers `AppAccess`).
The sign-on page carries GitHub's `?authorization_request=<value>` only when the header holds
`required; url=<address>` and that address parses as exactly that page (`web::sign_on_page`):
`<org>` equal to the remote's owner (ASCII letter case aside) and `<value>` of `A`–`Z`, `a`–`z`,
`0`–`9`, `-`, `_`, `.`, `~` and `%XX`, at most 512 bytes. Nothing of the header is logged or shown.

## Repositories and pull requests

- `repos.rs`: one page of `GET /user/repos?affiliation=owner,collaborator,organization_member&
  sort=pushed&per_page=100&page=N`, for the picker. Listing needs the `repo` permission
  (`LIST_SCOPE`).
- `repos_write.rs`: creating a repository, forking one and waiting for the fork, and the
  repositories related to one.
- `pulls.rs`, `pull_list.rs`, `pull_merge.rs`: the open pull requests of a branch, creating one
  and setting its assignees, labels and reviewers, the list with review and check state, and a
  merge with the head commit id the list showed, so a pull request that moved since is refused.

The command layer (`src-tauri/src/commands/github_repos.rs`, `pulls.rs`) runs every request off
the main thread and outside every write turn. The order is always: local checks, then the
request, then the local writes through the ordinary steps. What the interface sends is checked
by shape or compared with what the core reads or holds; the owner and repository of a remote
come only from its address, through `GithubRemote::parse`.

## The app's SSH key

`crates/core/src/github/key.rs`: `perseus_ed25519` and `perseus_ed25519.pub` in the folder
`ssh` next to the app's settings (`KEY_FOLDER`), folder mode `0700`, private key `0600`. It is
made by `/usr/bin/ssh-keygen -t ed25519` with no passphrase and the comment `GitPerseus`, never over
an existing key, under a pending name, and takes the key's names only once GitHub has accepted
its public half (`POST /user/keys`, titled `GitPerseus (YYYY-MM-DD)`). If adding fails the pair is
deleted again.

`GitRunner::use_ssh_key` gives the runner the private key's path. `GitRunner::ssh_command` adds
it to the command's `GIT_SSH_COMMAND` when at least one of the command's addresses is a
`github.com` SSH address, while the path is a regular file, and not when the person has an SSH
command of their own (see [writes.md](writes.md)). The addresses of a command are every fetch
and push address of the remotes it names (`remote_ops::remote_addresses`). The option holds for
the whole command, so for a remote whose addresses mix a `github.com` SSH address with another
SSH host (a `pushurl` elsewhere, say), the app's key is offered to the other host too.
`github_remove_key` deletes the key from this Mac; it stays listed on GitHub.

## Passwords for Git: the prompt hub and the helper

When Git or SSH needs a username, password or passphrase, it runs the askpass helper. The helper
asks the prompt hub over a private local socket; the hub raises the prompt in the interface and
sends the answer back.

The pieces:

- `src-tauri/src/prompts.rs` (`PromptService::start`) makes a new, randomly named owner-only
  folder and starts the hub there. The helper is found beside the running binary, never on
  `PATH` (`askpass_path`). When the hub cannot start or the helper is missing, the app says so at
  startup (`AppState::prompt_notice`).
- `crates/core/src/prompt/hub.rs` (`PromptHub`) listens on `askpass.sock`, checks each helper's
  token, shows one prompt at a time, and sends the answer back.
- `crates/askpass/src/main.rs` (`perseus-askpass`) is the helper. It needs only the standard
  library.

How a question travels:

1. `GitRunner::run` issues a token for the run (`PromptHub::issue_token`): 32 random bytes,
   valid while the command runs. The token carries a `PromptContext` the core sets from what it
   knows about the run (its `op_id`, the operation, the repository tab or the clone), never from
   the helper, Git's text or the interface.
2. The child gets `GIT_ASKPASS` and `SSH_ASKPASS` (the helper), `SSH_ASKPASS_REQUIRE=force`,
   `GIT_TERMINAL_PROMPT=0`, `PERSEUS_ASKPASS_SOCK` and `PERSEUS_ASKPASS_TOKEN`.
3. Git runs `perseus-askpass "<prompt text>"`. The helper sends two frames: its token, then the
   prompt text. A frame is a 4-byte big-endian length and at most `MAX_FRAME` (64 KiB) bytes.
4. The hub refuses an unknown or ended token by closing the connection with no frame. It never
   says why.
5. The hub cleans the text (`prompt::clean_text`: escape sequences, control characters other than
   line breaks, and bidirectional overrides removed; at most 1,000 characters) and raises
   `PromptEvent::Requested` with a `PromptRequest`. Username and host-key prompts are shown as
   typed; every other answer is typed hidden.
6. The person answers or cancels (`PromptHub::answer`). A secret answer is registered with the
   operation log's redactions before it is sent (`PromptHub::attach_log`).
7. The helper prints the answer and a newline and exits 0. It refuses an answer holding a line
   break, carriage return or NUL, which would inject a second credential field. On any failure it
   prints nothing and exits 1. It never prints the token.

Timeouts: a prompt shown for `PROMPT_TIMEOUT` (5 minutes) is cancelled. The helper waits 5
minutes and 30 seconds, so the hub always answers first. A cancelled or timed-out prompt marks
the token refused; the run then fails as `PromptRefused`, and the same Git command raises no
new prompt. When the command ends, its token is dropped, which withdraws any prompt still pending.

A run with `Prompts::Refuse` (the background fetch) gets `GCM_INTERACTIVE=never` and no prompt token
of its own (none that can ask the person), so no question reaches the person. Unless the sign-in
answers it, its askpass is the program that answers nothing. A background fetch the sign-in answers
gets the helper and a sign-in token, and only the hub's one answer (below) is given.

## When the token answers Git

A fetch, push or clone to GitHub over HTTPS can be answered by the sign-in instead of the
person. `crates/core/src/write/net.rs` decides it in the run's turn (`net_plan`). A run is
eligible only when all of these hold; otherwise its plan is plain and it starts exactly as
before, with the person's own credential helpers and prompts. `net_plan` asks them in this order:
the Git version (4), one configuration read, the addresses (2), the token's availability (1),
the repository's settings (3), then for a push the hooks (5).

1. GitHub is connected and the Keychain gives a token (`PromptHub::sign_in_available`; the
   token is dropped at once).
2. Every address the run will use is exactly `https://github.com/OWNER/REPO`, with an optional
   `.git` (`is_eligible_address`): the host in lower case, no user, no port, no trailing `/`.
   Git's own rewrites (`url.<base>.insteadOf`, and `pushInsteadOf` for a push without a
   `pushurl`) are applied first, as Git applies them. A push goes by every `pushurl`. A remote
   with more than one `url` is never eligible.
3. The repository's own configuration (local, per-worktree and included files) sets none of
   the settings the sign-in's own settings cannot take back: certificates trusted beyond the
   system's (`http.sslCAInfo`, `http.sslCAPath`, which would let whoever holds them read the
   request, token and all), a partial clone (`extensions.partialClone`,
   `remote.<n>.promisor`, `.partialCloneFilter`: its missing objects come in a second fetch,
   whose question the one answer cannot meet), a remote helper (`remote.<n>.vcs`) or bundle
   URIs (`bundle.*`, `fetch.bundleURI`, `transfer.bundleURI`). Everything else in it (credential
   helpers, proxies, extra headers, `url.` rewrites, `core.fsmonitor`, maintenance, includes) is
   allowed: the settings below go last on the command line and win, and a rewrite only changes
   the addresses condition 2 checks. That repository files are written by tools, not cloned,
   is why: a CI checkout's extra header or a filesystem monitor kept the sign-in out of
   ordinary repositories. The person's global and system settings are honoured.
4. Git is 2.46 or newer (`MIN_SIGN_IN_GIT`), so it honours `http.proactiveAuth`.
5. For a push, the hooks folder Git uses holds no `pre-push` or `reference-transaction` entry.

The addresses and condition 3 come from one fresh `git config` read started where and as the run
will be. Any doubt (the read fails) gives a plain plan.

An eligible run gets, last on its command line (`sign_in_settings`): `credential.helper=` (no helper
is asked or told the token), `credential.useHttpPath=false`, the username `x-access-token` for
`https://github.com`, `core.fsmonitor=false` (no monitor program inside the run), and generally
and for each address `http.sslVerify= true`, `http.proactiveAuth=basic`, `http.emptyAuth=false`
and `http.extraHeader=` (the list of extra headers emptied, so no header of the repository's is
sent beside the token's). Git takes the most specific address match and the last of equals, so
these beat the same settings in any file, the repository's own included. A fetch also runs no hooks
(`core.hooksPath=/dev/null`), no maintenance (`maintenance.auto=false`, `gc.auto=0`) and no
submodule fetch (`--no-recurse-submodules`). A push gets `push.recurseSubmodules=no`. A clone gets
the same hooks and maintenance settings and runs with `--no-checkout --no-recurse-submodules`, then
checks out its files in a second, plain run (`check_out_cloned`) (`net::sign_in_plan`). The run also
loses, like every run, every `GIT_TRACE*` and `GIT_CURL_VERBOSE` (a trace writes the
`Authorization` header to standard error and the log; `runner::TRACE_VARS`, with trace2 set to
`0`), and `SIGN_IN_ENV_REMOVE` from its inherited environment: `GIT_SSL_NO_VERIFY`,
`SSLKEYLOGFILE`, and the `GIT_CONFIG_COUNT` family (which could set `http.*` or `url.*` past
condition 3). The rest of the person's environment stays, as for any run: certificate settings such
as `GIT_SSL_CAINFO` or `CURL_CA_BUNDLE`, proxy variables such as `HTTPS_PROXY`, and
`GIT_CONFIG_GLOBAL` or `GIT_CONFIG_SYSTEM`.

The answer itself (`PromptHub::issue_sign_in_token`, `hub.rs`): a sign-in run's first question is
answered with the token read from the source at that moment, but only when the question is byte
for byte `SIGN_IN_QUESTION`, `Password for 'https://x-access-token@github.com': `. Any other
question, and any later one, is refused silently. No dialog and no event is raised either way.
`http.proactiveAuth=basic` makes Git ask before its first request, so the one answer is spent
first, and any program the run starts later gets nothing.

Why the token never answers for another host: the address check (condition 2) runs before the
run, and the question is compared byte for byte, so a question that names any other host is
refused.

A plain plan may carry a notice, raised once per repository per app run before a foreground run
(`SignInNotice::NotConnected`, `RepoSettings`, `PushHooks`). A sign-in run that fails after a
refused question, or with GitHub refusing the token, ends with `GitPerseus could not sign in to
GitHub for this run. Connect again, or ask the organisation to allow GitPerseus.` A push GitHub
refuses for want of permission ends with `GitHub refused this push: your account cannot write to
this repository. Fork it with Fork on GitHub… on the remote's menu, then push to your fork.`

## Tests

Tests are built to reach no GitHub host. `Endpoints::local` points both hosts at a local server
(`github/test_server.rs`); `MemoryStore` stands in for the Keychain; the browser and the
pasteboard are not compiled into tests (`tests_open_no_browser_and_copy_nothing`). See
[security.md](security.md#how-tests-keep-away-from-the-real-machine).
