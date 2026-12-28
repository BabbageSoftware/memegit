# Pull requests

When a repository's remote is on GitHub and you are connected to GitHub, you can open pull
requests, see the open ones, check one out and merge one, without leaving the app.
See [GitHub](github.md) to connect.

## Which repository

Pull requests belong to the remote of the current branch's upstream.
When the current branch has no upstream on a remote, they belong to the active remote.
See [Remotes](remotes.md).

## Open a pull request

1. Choose `Create pull request…` on the current branch's menu, or press the plus beside
   **Pull requests** in the left panel.
   To choose the target at once, right-click another branch (local or remote) and choose
   `Create pull request from CURRENT into NAME…`.
2. Fill in the dialog **Create pull request**.
3. Press **Create pull request**, or ⌘Enter (Ctrl+Enter on Windows and Linux).

When you are not connected, the entry reads `Sign in to GitHub to create pull requests…` and
opens the connection first.
When your sign-in cannot do it, it reads `Connect GitHub again to create pull requests…`.

### The fields

- **From**: the current branch.
  When it is pushed under another name, the line adds, for example, `as feature on origin`.
- **Into repository**: only when the repository is a fork.
  Choose its parent (chosen at first) or the fork itself.
- **Into**: the branch to merge into, one of the target repository's branches.
- **Title**: at most 256 characters.
- **Description**: at most 65,536 characters.
- **Reviewers** (`Add reviewers…`): people who can be asked; your own login is not offered.
- **Assignees** (`Add assignees…`).
- **Labels** (`Add labels…`): the repository's labels, with their colours.
- **Draft**: tick it to open a draft.

In each picker, type to filter, use Up and Down to move, and Enter to choose or unchoose.
Backspace in an empty field removes the last chosen entry.
A picker shows `Loading…` while it loads; when it fails, it says so with **Try again**.
A list cut at 1,000 says `Showing the first 1,000.`

### Pushed first

A line above the buttons tells you when the branch is pushed first:

- `This branch is not on origin yet. It is pushed first.`
- `This branch is 2 commits ahead of origin/feature. They are pushed first.` (or `This branch
  is 1 commit ahead of origin/feature. It is pushed first.`)

The button then reads **Push and create pull request**, and shows `Pushing…`, then
`Creating…`.

When the branch and its remote branch have diverged, the dialog says `This branch and
origin/feature have diverged. Pull or push it yourself first.`

### After creating

A notice says, for example, `Pull request #12 created.`, with **Open on GitHub**.
When the pull request was made but some of its details were not set, the notice says which:

- `Pull request #12 was created, but its reviewers could not be requested.`
- `Pull request #12 was created, but its assignees and labels could not be set.`
- `Pull request #12 was created, but its reviewers, assignees and labels could not be set.`

Set them on GitHub.

## The pull request chips

The open pull requests of the current branch appear as chips right after the branch's name in
the top bar: `#12`, or `#15 draft`.

- The lowest number comes first.
- At most three are shown, then `+N` for the rest.
- Click a chip, or press Enter or Space on it, to open the pull request on GitHub.
  Its tip says, for example, `Open pull request #12 on GitHub`.

## The Pull requests section

When the repository's remote is on GitHub, the left panel has a **Pull requests** section,
after **Remote**.

- When you are not connected, it has one line, `Connect to GitHub to see pull requests`, which
  opens the connection.
- Each line shows a state mark (ready, waiting or blocked), the number, the title, the author's
  login, and `draft` for a draft.
- The tip gives the title, then the head branch `into` the base branch.
- The heading's chooser shows **Mine** (your own pull requests, the default) or **All**.
  The choice is kept per repository until you quit.
- The newest 100 open pull requests are read, newest first.
  **Mine** is taken from those 100: in a busy repository, an older pull request of yours may not
  be listed.
  Use `More on GitHub…` to see the rest.
  When GitHub has more, the last line is `More on GitHub…`, which opens the list on GitHub.
- The panel's filter field also filters these lines, by number, title or author.

Right-click the heading for **Refresh**.

### What you can do with one

Right-click a line, or press the context-menu key or Shift+F10 on it:

- **Check out**: switches to its head branch.
  When the head is in this repository, its remote branch is switched to, fetched first if
  needed.
  When the head is in a fork, it is fetched as the branch `pr/N` (`pr/12`), then switched to.
- **Open on GitHub**
- **Merge…**: merges it on GitHub.
- **Copy number**: copies `#N`.

Double-click a line to check it out.

## Merge a pull request on GitHub

1. Choose **Merge…** on a pull request's line.
2. The dialog asks, for example, `Merge #12 into main on GitHub?` (or `Merge #12 on GitHub?`
   when the base branch is not known) and shows the title.
3. Choose how: **Create a merge commit**, **Squash and merge** or **Rebase and merge**.
   Only the ways the repository allows are offered; the first is chosen.
4. The dialog says `This cannot be undone.`
5. Press `Merge #12`.

The button is disabled with the reason when:

- `This is a draft`
- `Checks have failed`
- `Changes were requested`

When the repository allows no way to merge, the dialog says `The repository on GitHub allows no
merge method.`

Nothing in your local repository changes.
A notice says, for example, `Merged #12 into main on GitHub.`, with **Fetch** to bring the
result in.

## If something goes wrong

- `Creating the pull request in REPOSITORY was refused.` followed by the reason.
  The dialog was gone (its tab was closed) before GitHub answered; the reason is one of the
  sentences below.
- `GitHub refused the pull request.`
  GitHub gave no more reason; look at the branches on GitHub.
- `Pull request #12 is open, but GitHub's answer could not be read. Check it on GitHub.`
- `Could not load the reviewers.` (or assignees, labels)
  Press **Try again** in that picker.
- `A pull request from feature into main is already open.`
  Open the existing one from its chip.
- `feature has no commits that main lacks.`
  There is nothing to propose; choose another target.
- `This repository does not take draft pull requests. Untick Draft and try again.`
- `main is not a branch on GitHub. Fetch, then choose again.`
- `feature is not on GitHub. Push it, then try again.`
- `The branch or the remote changed. Open the dialog again.`
- `Could not compare the branch with the branch it pushes to, so nothing is pushed first. Push
  the branch yourself if it has new commits.`
- `GitHub did not allow this. The repository's organization may need to approve GitPerseus, or
  your account may not have access.`
- `Sign in to GitHub again.`
  Connect again; see [GitHub](github.md).
- `GitHub's request limit is reached. Try again later.`
- `Could not reach GitHub. Try again.`
- `#12 changed on GitHub. Refresh and look again.`
  The pull request moved since the list was read.
  Refresh the list, then merge again.
- `GitHub did not allow this merge.`
  Branch protection or the repository's settings stop it; look on GitHub.
- `Check out a branch first.`
  HEAD is detached; switch to a branch.
- `This branch's remote is not a GitHub repository.`
