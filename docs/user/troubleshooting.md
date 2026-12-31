# Troubleshooting

This page lists the messages you are most likely to meet, what they mean and what to do.
For the full output of a failed command, choose **Show in operation log** on its card, when the
card has it.

## GitPerseus does not start

"GitPerseus needs Git 2.35 or newer" or "GitPerseus cannot find Git":

1. Install Git 2.35 or newer.
2. Choose **Retry**.

"GitPerseus could not start" shows the reason under it.
Fix what it names, then choose **Retry**.

## GitPerseus quits unexpectedly

GitPerseus writes how each run started and ended to `crash.log` in its local data folder:
`~/Library/Application Support/com.gitperseus.app/crash.log` on macOS,
`%LOCALAPPDATA%\com.gitperseus.app\crash.log` on Windows.
Its last lines tell whether GitPerseus was asked to close (`exit`), crashed (`panic`,
`native crash`) or was ended from outside (`unclean end` at the next start, with nothing before
it). [Building on Windows](../develop/windows.md#when-the-app-quits) explains each record.
On Windows a `native crash` line also says whether it happened on the main thread, where that
thread's stack is and how far it had grown, and up to 16 places in GitPerseus's own program it was
called from (offsets, which name functions for the developers). It holds no other memory: no
text, no passwords.
Passwords and tokens GitPerseus knows, and credentials in URLs, are removed from the file; it can
still show a repository path or your user name.
The file never leaves your computer; attach it to a bug report yourself.

## A repository will not open

- "<folder> is not a Git repository."
  The folder is in no repository.
  Choose the repository's folder, or create a repository there with **New…**.
- "<folder> is a bare repository, which has no working files to show."
  GitPerseus opens only repositories with a working tree.
  Clone the bare repository and open the clone.
- "That recent repository is no longer listed."
  Open it with **Open…** instead.

## A repository disappeared

If its folder was moved or deleted, the tab shows "This repository is no longer available." and
"Its folder was moved or deleted. Close this tab; if the folder is somewhere else now, open it from
there."
An action on that tab says "The folder <path> is missing. Close its tab, or restore the folder and
open it again."

If GitPerseus cannot tell, the tab shows "GitPerseus could not check whether this repository is still
available." with **Retry**.

## Nothing happens when I click

When a button is disabled, hover over it to read why.

"Wait for “<name>” to finish." means another write is running in the same repository.
Wait for it, or choose **Cancel** at the left end of the status bar.
See [Getting started](getting-started.md#one-write-at-a-time).

## Git asks for a password and fails

GitPerseus shows Git's password and passphrase questions in its own dialog.
If that cannot work, a notice at startup says "Git cannot ask you for a password or passphrase in
this run, so a command that needs one fails. A credential helper or an SSH agent that already holds
the key still works."
Its details give the reason:

- "GitPerseus could not start its credential prompt service, so Git cannot ask for a password or
  passphrase: a fetch, pull, push or clone that needs one fails."
- "The credential helper perseus-askpass was not found beside GitPerseus, so Git cannot ask for a
  password or passphrase: a fetch, pull, push or clone that needs one fails. Reinstall GitPerseus to
  restore it."

Until then, use a credential helper or an SSH agent, or run the command in the
[terminal](terminal.md).

A background fetch never asks for a password.
If it needs one, it fails, and the status bar shows "Auto fetch failing".
Fetch once with **Fetch** in the toolbar so that Git can ask you.

## "GitPerseus has no access to … on GitHub"

A fetch, pull or push on a GitHub remote failed, and GitHub says your sign-in cannot reach the
repository: its organisation has not approved GitPerseus, it uses single sign-on, or your account
cannot see the repository (or, after a push, GitHub does not let GitPerseus push to it). Press the notice's button, or
the same item on the remote's menu in the side panel: **Grant access on GitHub** opens GitPerseus's
page in your GitHub settings, where you grant the organisation or request access (an owner of the
organisation then has to approve it); **Sign in to the organisation** opens its single sign-on
page; **Open on GitHub** opens the repository. Then fetch again: the warning mark on the remote
goes once a run works. See [GitHub](github.md#when-gitperseus-has-no-access-to-a-repository).

## "GitHub refused the push: it changes a workflow file"

The push creates or changes a file under `.github/workflows`, and GitHub lets only a sign-in with
the `workflow` permission do that over HTTPS. A GitHub sign-in made in GitPerseus before it asked
for that permission lacks it: connect again in the GitHub section of [Settings](settings.md), then
push again. If the push used a token of your own, give that token the `workflow` permission on
GitHub. See [Pull, push and fetch](sync.md#if-something-goes-wrong).

## Hooks or signing cannot find their tools

GitPerseus runs Git with your login shell's environment, so your `PATH` applies.
If it cannot read that environment, a notice at startup says "GitPerseus could not read your login
shell’s environment, so Git commands run with the environment GitPerseus was started with. Hooks,
credential helpers and signing programs may not find their tools."
Its details give the reason.

Check that your login shell starts without errors, then quit and start GitPerseus again.

## A commit fails

See [Committing](committing.md#when-a-commit-fails) for each message.
The most common:

- "Git does not know who you are. …": set `user.name` and `user.email` in Git.
- "The commit was refused, most likely by a hook; see its output.": read the hook's output.
- A signing error ending with "Install a graphical pinentry (for example pinentry-mac) to sign
  commits from GitPerseus.": install a pinentry program that can ask for the passphrase in a window.

## Lines cannot be staged

Most refusals ask you to stage (or unstage) the whole file instead.
A file with conflicts must be resolved first.
When the diff changed under your selection, GitPerseus asks you to refresh and select again: click the
file again.
See [Working changes](working-changes.md#when-lines-cannot-be-chosen) for each sentence.

## "Staging went wrong"

"Staging went wrong: Git's result for "<file>" differed from the expected content, and its index
entry could not be restored. Check what is staged for "<file>" before committing."

Do not commit yet.
Read the file's diff in the **Staged** list.
If it is wrong, unstage the whole file with **−**, then stage it again.
See [When Git's result differs](working-changes.md#when-gits-result-differs).

## A diff shows no lines

See [Viewing changes](viewing-changes.md#when-the-diff-cannot-show-lines).

## A commit is not in the graph

- The graph loads only the newest commits, 1,000 by default.
  Raise **Commits loaded per repository** in [Settings](settings.md).
- The **Current branch** and **Mine** chips hide other commits.
  Choose **All**.
- **Mine** is disabled with "Set user.email in Git to see your commits." when Git has no email
  for you.

## Undo is refused

See [Undo](undo.md) for each reason.
The most common:

- "Everything before the push is published; undo stops here."
- "A <operation> is in progress. Abort it to go back to where it started, or finish it."
- "Nothing to undo in this repository: older steps are not kept (only the newest 30)."

## Settings were reset

If GitPerseus could not read your settings file, it starts with the defaults.
See [Where settings are kept](settings.md#where-settings-are-kept).

## A submodule did not change after a switch or a pull

GitPerseus does not update or change the files inside a submodule, even when your Git
configuration sets `submodule.recurse`.
After you switch branches, check out a commit, pull, merge, rebase, cherry-pick or abort one of
them, a submodule keeps the commit and the files it had, and the changes panel may list it as
changed.
When the action left a submodule at another commit than the branch now records, GitPerseus says
so once (a rebase that stops for a conflict and that you then finish may say it twice): "Submodule <path> is not at the commit this branch records. GitPerseus does not update
submodules: run "git submodule update" in the terminal." (for several: "<N> submodules are not
at the commits this branch records. …").
A submodule that was never set up in this folder (`git submodule update --init` never ran)
has nothing to be behind and gets no notice.
Do not stage and commit that row unless you mean to: the commit would record the submodule's
old commit on the branch.
To check out the commit the branch records, run `git submodule update` in the
[terminal](terminal.md).

Whether a pull also fetches the submodules' new commits:

- When GitPerseus signs in to GitHub for you (a remote on `https://github.com` while GitHub is
  connected), the pull fetches the superproject only, never its submodules.
- Otherwise the pull's fetch follows your Git configuration, as `git fetch` does: by default it
  fetches the submodule commits that the new superproject commits record.

`git submodule update` fetches whatever is still missing.

A Git hook that GitPerseus's actions start sees `submodule.recurse` as `false`: a hook that reads
the setting behaves as if it were off, and a `git push` the hook runs does not check or push
submodules.
A hook can still run `git submodule update` itself, for example a `post-checkout` hook, if you
want submodules to follow every switch.

GitPerseus also refuses to discard a submodule, or a path inside one: open the submodule as its
own repository to discard changes there.

## The terminal does not start

See [Terminal](terminal.md#when-the-terminal-does-not-start).

## GitPerseus never does these

- A drop, a hover or a selection never changes the repository: you always choose an action.
- It never discards, hard-resets or drops a stash without asking first.
- It never changes the files inside a submodule because of your Git settings
  (`submodule.recurse`). Removing a worktree deletes the submodules checked out in it, and
  says so first.
- It never asks for a password during a background fetch.
- It never saves a password typed into a clone address.
