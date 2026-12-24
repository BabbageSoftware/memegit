# Pull requests

Date: 2026-12-24. Status: approved in conversation by the owner (the approach and the design as sketched, with reviewers, assignees and labels added by them); the details marked "(call)" are mine.

## Why

The owner's words: "i want to add PRs. we must be able to open PRs from current branch to any other branch that we choose. when PR is opened, we need to show that when we are on that branch. at the very top, next to the branch name add pr number chip (when clicked, it should open pr in the remote." And, on the form: "we want reviewers, assignees and labels. this needs to be in the first version. other stuff is ok".

The aim (my reading, not corrected): finish a branch without leaving the app. Push, open the pull request, and see at a glance that one is open.

The two pictures the owner sent are of another program. They show the mechanics wanted (an entry on a branch's menu, a form with from, into, title, description, reviewers, assignees, labels, draft). The look is this app's own: its dialog, its fields, its tokens, icons drawn for it.

## What the owner decided

- A pull request is created from the current branch into a branch the person picks.
- The form has reviewers, assignees and labels in the first version, with title, description, the target branch and draft.
- While the current branch has an open pull request, its number is a chip next to the branch's name at the top of the window. A click opens the pull request on GitHub.
- The rest of the sketch "is ok": where it starts from, `Push and create pull request`, when the app asks GitHub, the not-signed-in entry, failures in the app's own words, and what is left out.

## Goals

- From the current branch, a pull request on GitHub in one dialog, pushing first when that is needed.
- Reviewers, assignees and labels picked in that dialog.
- The chip, kept true without the person asking.
- Nothing about it makes the app slower: no request to GitHub ever runs on the interface's thread or inside a repository's write turn, and no window waits for GitHub.

## Not goals

- Merging, closing, reviewing, commenting on or editing a pull request.
- A list of the repository's pull requests; marks in the graph or the left panel.
- Pull requests between forks (the head and the base are in the same repository on GitHub).
- Teams as reviewers (the sign-in has no permission to read an organisation's teams).
- Milestones, projects, linked issues, templates (`PULL_REQUEST_TEMPLATE`).
- Servers other than `github.com` (the app accepts no other address for a remote).
- Avatars (they would be fetched from another host).

## Anti-goals

- The token, or anything GitHub answered that was not checked, reaching Git, the operation log, a step's record, an event, a title, or an error shown.
- A request to any host but the API host in `Endpoints`, a redirect followed, or an address GitHub sent being opened.
- A pull request created against a branch other than the one the dialog named, or from a branch the person did not see named.
- A chip that lies: a number shown for a branch it does not belong to, or kept after the pull request is known to be closed.
- A failed or slow request to GitHub that blocks committing, switching, fetching or anything else.

## Constraints (binding, in addition to the security rules that already bind the GitHub code)

1. **The token** stays in the Keychain and in the core; it is sent only in the `Authorization` header of requests to the API host. It never crosses to the interface, to Git, or into any text kept or shown.
2. **Hosts.** Requests go only to the API host in `Endpoints`, over HTTPS, no redirect followed, the next page asked for by number. Nothing is fetched from an address GitHub answered.
3. **Owner and repository** come only from the active remote's address as the core reads it (the existing check: `github.com`, owner and name of the accepted shape). Never from the interface, never from an answer.
4. **Branch names.** The head and the base sent to GitHub are names the core has just listed: the head is the current branch's branch on the active remote, the base is byte for byte one of the active remote's branches. What the interface sends is only compared with that fresh list.
5. **What GitHub answers is untrusted.** Of an answer the app keeps only:
   - a pull request's number: a positive whole number of at most 9 digits; its `draft` flag; its base branch only when it is byte for byte one of the active remote's branches the core lists, else nothing;
   - a person's login, when `is_login` accepts it; others are dropped;
   - a label's name: at most 50 characters after control characters and line breaks are refused (a name with any is dropped), shown only as plain text on one line; and its colour, exactly six hexadecimal digits, else no colour;
   - for a refusal, which of a closed list of known reasons it is (see Failures), found by comparing; its text is never shown or logged;
   - for the follow-up requests of Part 3 (steps 4 and 5), the status alone.
   No other text of an answer (titles, bodies, descriptions, messages, addresses) is kept, shown or logged.
6. **Labels are the one free text from GitHub that is shown.** A label's name is shown in the picker and in the dialog's chosen list only; it is never logged, never put in a title, tip, notification or step record, never handed to Git, and is sent back only to the same repository's API as a JSON value.
7. **What the person typed** (title, description) travels only as JSON in the request's body. It is never part of a command line, an address, the operation log, a step record or an event. The log's line for the action names the two branches and, on success, the number: nothing else.
8. **Opening the browser.** The app opens `https://github.com/OWNER/REPO/pull/N`, built by the core from the owner and repository of rule 3 and a number of rule 5 that the core itself has listed for the current branch or has just created. The interface sends the number; the core refuses one it does not hold. With the sign-in page, these are the only addresses the app opens.
9. **Answers' size.** An answer is read up to the limit the repository list already uses (4 MiB), not the 64 KiB of the small requests: GitHub's answer to a create repeats the description. A larger answer is unreadable (Part 3 says what then).
10. **Memory only.** The people, the labels and the pull requests found are kept in memory, per open repository, and are gone when it closes. Nothing is written to disk.
11. **Builders and reviewers** never contact GitHub (the real client id is set), never touch the real Keychain, never open the browser, never launch the app. Everything is tested against the local test server.
12. Exact words below are used verbatim.
13. **The permission.** Everything here uses the `repo` permission the sign-in already asks for. The remote management design's sentence that `repo` is used "for one thing, listing the person's repositories" is amended with this work to name pull requests too, and so is the comment on `SCOPE` in the core. No new permission is asked for.

## Approaches

**Where the requests are made.** In the core's GitHub module, beside the sign-in and the repository list (one HTTP client, one `Endpoints`, the existing failure types and the test server). Rejected: the `gh` command line (not installed for everyone, its own sign-in, its output is text to parse and would be shown); requests from the interface (the token would cross to it); opening GitHub's "compare" page in the browser with the fields prefilled (no token needed, but the person leaves the app, reviewers and labels cannot be preset reliably, and the chip would still need the API). The owner approved the in-app dialog.

**How the chip stays true.** Asked for at the moments the answer can have changed (below), not on a timer of its own. Rejected: a poll every few seconds (requests and wake-ups for nothing; the app's selling point is speed); webhooks (a desktop app has no address to call).

**Reviewers, assignees, labels.** The owner chose to have them in the first version over leaving them to `Open on GitHub`. Two ways to send them: with the pull request in one request (GitHub's create request does not take them), or after it in follow-up requests. Only the second exists, so a pull request can be created and a follow-up can fail; the design says what the person is told then.

## Part 1. Starting it

- **Palette:** `Create pull request…` (id `github.createPullRequest`).
- **The current branch's menu** (left panel and graph): `Create pull request…`.
- **Another local or remote branch's menu:** `Create pull request from CURRENT into THIS…`, where THIS is that branch's name on the active remote; the dialog opens with it preset as the target. Offered on a local branch only when a branch of the active remote is its counterpart (its upstream there, else the same name there), and on a remote branch only when it belongs to the active remote.

The entry is disabled, with the reason as its tip, when:

| Condition | Reason |
|---|---|
| HEAD is detached or the branch has no commits | `Check out a branch first.` |
| There is no active remote, or its address is not a GitHub repository's | `The active remote is not a GitHub repository.` |
| An operation is in progress | (the write gate's existing reason) |

When no GitHub account is signed in, the entry reads `Sign in to GitHub to create pull requests…` and opens the existing sign-in dialog; nothing else happens.

When the signed-in account lacks the `repo` permission (the account's existing `can_list` is false), the entry reads `Connect GitHub again to create pull requests…` and runs the same `Connect again` the GitHub section of Settings offers for that account. The chip is not asked for with such an account.

## Part 2. The dialog

```
Create pull request                                   [x]
  From   main                     (this branch; not editable)
  Into   [ develop            v ]
  Title  [ Fix the invite radius default               ]
  Description
         [                                             ]
         [                                             ]
  Reviewers  [ Add reviewers…                        v ]   octocat x   hubot x
  Assignees  [ Add assignees…                        v ]
  Labels     [ Add labels…                           v ]   bug x
  [ ] Draft
  This branch is 2 commits ahead of origin/main. They are pushed first.
                         [ Cancel ]  [ Push and create pull request ]
```

- **What the dialog opens with** comes from the core in one read of the repository (no request to GitHub): the current branch; the branch it would be pushed to on the active remote and that branch's name there (the existing push's own choice of target, so a branch with no upstream and a same-named branch on the remote is compared with that branch); how the two stand (not on the remote, same commit, ahead by N, behind or diverged), counted against that remote branch as the repository has it now, not taken from the upstream's counts; the active remote's branches; the preset target; the newest commit's subject. A configured upstream whose branch is gone from the remote counts as not on the remote.
- **From:** the current branch's name, as text. Under it, when the branch on the remote has another name (its upstream's), `as NAME on REMOTE`.
- **Into:** a picker of the active remote's branches without the head's own branch, with a type-to-filter field. Preset: the target the menu gave; else the branch the remote's own `HEAD` points at in the repository (`refs/remotes/REMOTE/HEAD`), when there is one and it is listed; else the first of `main`, `master`, `develop` that is listed; else nothing chosen. GitHub is not asked. The branches are the ones the repository has for the remote now; the dialog does not fetch first, so a branch deleted on GitHub since the last fetch can still be offered (Part 4 has its sentence). (call)
- **Title:** required. Preset with the subject of the branch's newest commit. At most 256 characters.
- **Description:** optional, plain text (Markdown is GitHub's to render), at most 65,536 characters.
- **Reviewers, Assignees:** each a picker over the people GitHub lists as assignable in the repository, by login, with a type-to-filter field; chosen ones are shown as removable chips. The signed-in account is left out of Reviewers (GitHub refuses the author). At most 15 reviewers and 10 assignees. (call: one list for both; it is the list every signed-in reader of the repository may read)
- **Labels:** a picker over the repository's labels, each with a dot of its colour and its name, with a type-to-filter field; chosen ones as removable chips. At most 20.
- **The three lists** are asked for when the dialog opens, at once and each by itself, and are kept for the repository while it is open (asked again when the dialog is opened again). While one loads its picker says `Loading…`; when it fails, `Could not load the reviewers.` (`…the assignees.`, `…the labels.`) with `Try again`. A list that has not loaded never blocks creating. Each list holds at most the first 1,000 entries; with more, the picker's last line says `Showing the first 1,000.`
- **Draft:** a checkbox, off.
- **The line above the buttons** and the button's words say what will happen:
  - the branch is not on the active remote: `This branch is not on REMOTE yet. It is pushed first.` and `Push and create pull request`;
  - it is ahead: `This branch is N commits ahead of REMOTE/NAME. They are pushed first.` (`1 commit … It is pushed first.`) and `Push and create pull request`;
  - it is behind or has diverged: `This branch and REMOTE/NAME have diverged. Pull or push it yourself first.`; the button is disabled;
  - otherwise no line, and `Create pull request`.
- The button is also disabled while the title is blank or no target is chosen.
- **While it runs** the dialog stays, its fields disabled, the button reading `Pushing…` then `Creating…`. `Cancel` during the push cancels the push as today; during the requests to GitHub it is disabled (a request already sent may have been carried out).
- Keyboard: as the app's other dialogs (Escape cancels while idle, focus kept inside, first field focused, Cmd+Enter presses the button).

## Part 3. What creating does

In order, each step only when the one before succeeded:

1. **Fresh look**, in the repository's write turn: the current branch is still the one the dialog named, the active remote is unchanged, the target is still one of its branches. Otherwise nothing is done: `The branch or the remote changed. Open the dialog again.`
2. **Push**, when the dialog said so: the existing push of the current branch to the active remote (setting the upstream as that push does), with its own step record as any push. A failed push ends here with the push's own error.
3. **Create**, outside the write turn: `POST /repos/OWNER/REPO/pulls` with `title`, `head`, `base`, `body`, `draft`. The number is read from the answer.
4. **Assignees and labels**, when any were chosen: one request, `PATCH /repos/OWNER/REPO/issues/N` with `assignees` and `labels`.
5. **Reviewers**, when any were chosen: `POST /repos/OWNER/REPO/pulls/N/requested_reviewers` with `reviewers`.

Then the dialog closes, the chip appears, and a notification says `Pull request #N created.` with the action `Open on GitHub`.

**When the create was sent and its answer cannot be read** (the connection was cut or timed out after the request went, the answer is too large, is not what was expected, or has no acceptable number), the pull request may exist. The app then asks once for the open pull requests from this branch into this target (Part 5's request, with `base=TARGET`). When exactly one is found, steps 4 and 5 are not run (it cannot be told from one that was already there), the dialog closes, the chip appears, and the notification says `Pull request #N is open, but GitHub's answer could not be read. Check it on GitHub.` with `Open on GitHub`. When none is found, or that request fails too, it is a failure of step 3: `Could not reach GitHub. Try again.` (call)

When step 3 succeeded and step 4 or 5 failed, the pull request exists. The dialog closes, the chip appears, and the notification says `Pull request #N was created, but its assignees and labels could not be set.` or `… but its reviewers could not be requested.` (both: `… but its reviewers, assignees and labels could not be set.`), with `Open on GitHub`. Nothing is retried and nothing is undone. (call)

The operation log gets one entry for the action: `Create pull request BRANCH into TARGET`, with `#N` as its output on success and the sentence shown on failure. It is a log entry only: creating a pull request is not a step of the repository's timeline and is not offered to Undo. The push, when made, has its own entry and step as today.

## Part 4. Failures, in the app's words

Found from the status and, for a refusal with status 422, by comparing the answer's error with a closed list; GitHub's text is never shown.

| What happened | Sentence |
|---|---|
| A pull request from this branch into that target is already open | `A pull request from BRANCH into TARGET is already open.` (the chip is refreshed) |
| The two branches have no commits apart | `BRANCH has no commits that TARGET lacks.` |
| Draft pull requests are not available for the repository | `This repository does not take draft pull requests. Untick Draft and try again.` |
| GitHub does not know the target branch | `TARGET is not a branch on GitHub. Fetch, then choose again.` |
| GitHub does not know this branch | `BRANCH is not on GitHub. Push it, then try again.` |
| Any other 422 | `GitHub refused the pull request.` (the chip is refreshed) |
| 401 | the existing signed-out handling, and `Sign in to GitHub again.` |
| 403 or 404 | `GitHub did not allow this. The repository's organization may need to approve memegit, or your account may not have access.` |
| Rate limit (403 or 429 with the limit's headers) | `GitHub's request limit is reached. Try again later.` |
| No network, timeout, 5xx, anything else | `Could not reach GitHub. Try again.` |

The closed list is matched on the answer's error entries: the two unknown-branch rows by the entry's field (`base`, `head`) with the code `invalid`; the first three rows by how the entry's message starts (`A pull request already exists`, `No commits between`, `Draft pull requests are not supported`). GitHub does not promise those words, so anything that matches none is the generic row, never a guess.

The HTTP layer gains what this needs and no more: a `PATCH`, and a way to get a refusal's status together with its body for this matching. Both keep the existing rules (the API host only, no redirect, the token in the header only).

A failure of step 3 leaves the dialog open with the sentence in it and every field as it was.

## Part 5. The chip

- **Where:** in the bar at the top of the window that shows the current branch's name, straight after the name.
- **What:** `#123`, one chip per open pull request whose head is the current branch's branch on the active remote, lowest number first, at most three; with more, a last chip `+N` that does nothing. A draft's chip reads `#123 draft`.
- **Click, Enter, Space:** opens the pull request in the browser (constraint 8). Its name for a screen reader and its tip: `Open pull request #123 on GitHub`; when the base is known, the tip adds a second line `into TARGET`.
- **Only open pull requests.** A closed or merged one has no chip.
- **When the app asks GitHub** (`GET /repos/OWNER/REPO/pulls?state=open&head=OWNER:BRANCH`, first page of 100), always off the interface's thread and outside the write turn:
  - a repository is opened or its tab is first shown;
  - the current branch changes;
  - the active remote changes or its address changes;
  - a fetch, pull or push ends (the automatic fetch included);
  - a pull request was created or a create was refused as already open;
  - an account signs in.
  What is held is held for one repository, one owner and repository on GitHub, and one head branch together. A request is not started while one for the same three is in flight; an answer is dropped when any of the three has changed since it was asked for, and the numbers the core will open (constraint 8) are only those held for the three as they are now.
- **No chip, silently,** when: no account is signed in, the active remote is not a GitHub repository, HEAD is not on a branch, the branch is not on the active remote, or the request failed. A failed refresh keeps the chips already shown for that same branch, and shows no notification. A 401 goes through the existing signed-out handling. (call: the chip is a convenience; an error banner every minute would be worse than a chip that is briefly stale)
- **The same answer** gives the dialog its "already open" knowledge: none is needed up front; GitHub's refusal is the check.

## Exact words

- Entries: `Create pull request…`; `Create pull request from CURRENT into THIS…`; `Sign in to GitHub to create pull requests…`; `Connect GitHub again to create pull requests…`.
- Reasons: `Check out a branch first.`; `The active remote is not a GitHub repository.`
- Dialog: title `Create pull request`; labels `From`, `Into`, `Title`, `Description`, `Reviewers`, `Assignees`, `Labels`, `Draft`; placeholders `Add reviewers…`, `Add assignees…`, `Add labels…`; `as NAME on REMOTE`; `Loading…`; `Could not load the reviewers.`, `Could not load the assignees.`, `Could not load the labels.`; `Try again`; `Showing the first 1,000.`; the three lines of Part 2; buttons `Cancel`, `Create pull request`, `Push and create pull request`, `Pushing…`, `Creating…`.
- After: `Pull request #N created.`; the three "was created, but" sentences of Part 3; `Pull request #N is open, but GitHub's answer could not be read. Check it on GitHub.`; `Open on GitHub`; `The branch or the remote changed. Open the dialog again.`
- Failures: the table of Part 4.
- Chip: `#N`, `#N draft`, `+N`; `Open pull request #N on GitHub`; `into TARGET`.
- Log: `Create pull request BRANCH into TARGET`; output `#N`.

## Left to the builder

- The commands between the interface and the core and their types (regenerated bindings; never hand-edited), and the store that holds a repository's pull requests, people and labels in memory.
- The pull request icon and the dialog's layout in the app's look; the pickers may reuse the repository picker's list and filter.
- How the closed list of 422 reasons is matched (by the error's fields; the test server replays GitHub's documented shapes).
- Whether the refresh after a fetch is started by the core or by the interface, as long as the list of moments in Part 5 holds and nothing waits on it.
- Tests, against the local test server only. At least: every constraint above has a test that would fail if it were broken (the token in no log, event or error; a redirect not followed; an unlisted base refused; an unknown number not opened; an answer's title and body never kept; a label with a control character dropped; a login of another shape dropped); the order of Part 3, each partial failure, and the unreadable answer (found, not found, a description of 65,536 characters repeated in the answer); each row of Part 4; each moment of Part 5 and the dropped late answer; the dialog's four states of the line and the button; lists loading, failing and capped; the entry's disabled reasons and the signed-out entry.
- A smoke list under `docs/smoke/`, to be run by the owner against a real repository.

## Known limits, accepted

- A pull request opened, closed or merged on GitHub shows up or goes at the next of the moments in Part 5, not at once.
- The person lists hold assignable people only; someone with read access alone cannot be picked as a reviewer here.
- More than 1,000 people or labels: the rest cannot be picked here.
- An organisation that restricts third-party applications must approve memegit before any of this works for its repositories; the app can only say so.
- A pull request whose follow-up requests failed is left as created; the person finishes it on GitHub.

## Settled while building

Decided by the builder's controller under the owner's standing delegation, after the task reviews and the review of the whole feature. Where a line here differs from a part above, this line is what was built.

- **A login's shape** also takes `_`: accounts of enterprises with managed users are named `name_shortcode`, and without it both people pickers would be empty there.
- **A moved repository.** GitHub answers a renamed or transferred repository with a redirect, which is never followed. A create or a list read then says `This repository has moved on GitHub. Change the remote's address, then try again.` (a list keeps its `Could not load …` line); the chip stays silent.
- **The fresh look (Part 3, step 1) compares more:** also the branch's name on the remote, and the owner and repository behind the remote as they were when the dialog opened. After a push it looks again before the first request.
- **Cancel** is honoured until the first request to GitHub is about to be sent; the core then tells the dialog, which switches from `Pushing…` to `Creating…`.
- **What the core opens:** a number it holds for the repository, owner/repository and head as they are now, or one it created (or found by the recheck) in this session for the same repository and owner/repository, so `Open on GitHub` on a notice still works after a branch switch.
- **The entry's words follow the account** without a request when a menu opens: the chip's refresh also says how the account stands (able, none, lacks the permission). Before its first answer the entry reads `Create pull request…`; choosing it signed out opens the sign-in either way.
- **The Keychain** is read by the first refresh for a repository on GitHub, right after its tab is first shown, off the main thread and after the first window; before this work it was read only when Settings was opened.
- **A list of pull requests is filtered again by the app:** an entry is kept only when its head (and base, when one was asked for) is byte for byte the one asked for.
- **People and labels** are kept per repository in memory: a second open of the dialog shows the last lists at once and asks again in the background.
- **A picker's list** opens on a click, on typing or on Down, not on focus; Escape closes an open list first, then the dialog.
- **Limits count characters**, not UTF-16 units, in the interface as in the core.
- **Empty follow-ups are not sent:** an empty list of assignees or labels is left out of the request, so labels automation added meanwhile are not cleared.
- **`+1`** is spoken `1 more pull request`.
- **Sentences the design did not list** and the app can show: `This pull request is not one memegit knows for this branch.`, `Could not open the browser.` Guards the interface cannot normally reach have their own: `The title is empty.`, the two length sentences, `Choose at most 15 reviewers, 10 assignees and 20 labels.`, `A chosen reviewer, assignee or label cannot be sent to GitHub.`

Known limits added:

- A remote's address that holds a user name or a token (`https://user:token@github.com/o/r`) counts as not a GitHub repository here, as the app's address check refuses it everywhere.
- The dialog can sit in `Creating…` for up to about 80 seconds (four requests of 20 seconds each at worst) with Cancel and Escape off; the repository is not blocked meanwhile.
- A branch moved from a terminal can show the previous chips until the references are read again.
- Each request opens its own connection to GitHub; a list of 1,000 entries is ten requests.
