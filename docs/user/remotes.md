# Remotes

A remote is another copy of the repository, usually on a server, that you fetch from and push
to.
The remotes are listed under **Remote** in the left panel.

## The remotes panel

Under **Remote**, each remote has a line:

- a fold arrow (none when the remote has no branches yet);
- an icon of its server;
- its name;
- `active` on the active remote;
- the number of its branches, or `no branches yet`.

The line's tip shows the remote's address, with any user name, password or token cut out.
The remote's branches follow its line, each without the remote's name: `main` under `origin`,
not `origin/main`.
Their tip gives the full name.
Branches that share a prefix are grouped into folders, as under **Local**; see
[Branches](branches.md).
Click the arrow, or press Left or Right on the line, to fold or open a remote.

A remote branch that belongs to no configured remote is listed after the last remote, with its
full name.

The heading's number counts remote branches.

## Remote icons

The icon comes from the remote's address alone.
GitHub (`github.com`), GitLab (`gitlab.com`) and Bitbucket (`bitbucket.org`) have their own
marks, on an exact match of the host name.
Every other server, and a local path, gets a plain server icon.
The graph's remote branch pills start with the same icons.
The graph's local branch pills start with the screen icon of the **Local** heading.

## Add a remote

Press the plus beside **Remote** (tip `Add remote`), or choose `Add a remote…` in the palette.
The dialog **Add a remote** has two tabs: **URL** and **GitHub**.
It opens on **GitHub** when you are connected to GitHub and the app already knows it (it has
read your account earlier in this run), else on **URL**.
Left and Right move between the tabs.
Each tab keeps what you typed while the other is shown.

### The URL tab

1. Type a **Name**.
   It is prefilled with `origin` when the repository has no remote of that name.
2. Type or paste the **GitHub address**.
   The line under the field says, for example, `owner/repository on GitHub` once the address
   is accepted, or why it is not.
3. Press **Add remote**.

**Add remote** waits until the address is checked.
Enter pressed before that is remembered and sent once the address is accepted.

### The GitHub tab

1. When you are not connected, the tab says `Connect to GitHub to choose from your
   repositories.` with **Connect…**.
   When your sign-in cannot list repositories, it says `GitPerseus cannot list your repositories
   yet.` with **Connect again**.
   See [GitHub](github.md).
2. Once connected, the tab shows your repositories under **Repository**.
   Type in the filter field (`filter…`) to narrow the list by any part of `owner/name`.
   Press **Refresh** to ask GitHub for the list again.
   A private repository is marked `private`.
3. Click a repository to choose it.
4. Choose the address form, **SSH** or **HTTPS**.
   **SSH** is chosen at first; without an SSH key for GitHub, choose **HTTPS** or make a key
   (see [GitHub](github.md)).
   The choice is kept until you quit.
5. Check the **Name**.
   It is `origin` when that is free, else the repository owner's login when that is a valid
   name and free, else empty.
6. Press **Add remote**.

The list:

- says `Loading repositories…` at first, `Loading more…` while later pages arrive,
  `No repositories.` when you have none and `No repository matches.` when the filter keeps none;
- says `The list stopped before it was complete. Try again.` with **Retry** when GitHub stopped
  answering;
- shows at most 1,000 repositories: `Showing the first 1,000. Type the address for others.`
- leaves out repositories of an organisation that has not approved GitPerseus: `Missing a repository?
  Its organisation may not have approved GitPerseus.`, with **Grant access on GitHub**, which opens
  GitPerseus's page in your GitHub settings (see [GitHub](github.md#when-gitperseus-has-no-access-to-a-repository));
- shows, for a repository that already has a GitHub remote, a **Related** group first: the
  repository it was forked from, marked `parent`, then its forks.

When the repository has a GitHub remote and none of its remotes points at your own account,
the tab offers `Fork OWNER/REPO on GitHub and add your fork as a remote.` with **Fork and add
remote…**.
See [GitHub](github.md).

### After adding

The dialog closes, and the new remote is fetched at once, with its progress at the bottom of
the window.
If the fetch fails, the remote stays added.

When the new remote is the repository's only remote, its branches are matched by name: each
local branch with no upstream that has a branch of the same name on the remote gets it as its
upstream.
A notice says, for example, `Matched 2 branches with origin by name.`

The first remote you add becomes the active remote.
Adding another remote never changes which remote is active.

## Which addresses are accepted

For now, only GitHub addresses can be added, in these forms:

- `https://github.com/OWNER/REPO`
- `git@github.com:OWNER/REPO`
- `ssh://git@github.com/OWNER/REPO`

Each may end with `.git` and with `/`.
The field's hint says: `Only GitHub addresses for now: https://github.com/… or
git@github.com:…`

The app refuses, among others:

- another host, a local path, `http://`, `git://` and `file://`;
- a user name, password or token in the address (Git asks for the password when it is needed);
- an SSH user other than `git`, and an SSH host alias;
- a port, a `?` or a `#`;
- any path that is not exactly the owner and the repository.

Every refusal starts with `This address cannot be added:` and never repeats the address.

Remote names may hold letters, digits, `.`, `_` and `-`.
A name may not start with `.` or `-`, end with `.` or `.lock`, contain `..`, or be `HEAD`.
Two remotes may not have names that differ only in letter case.

## The active remote

One remote is the active remote, marked `active`.
It is the default wherever a branch has no upstream to decide:

- the remote preset when you push a branch that has no upstream on a remote;
- the remote preset in **Set upstream…** for a branch with no upstream;
- where tags are pushed;
- where pull requests are read, when the current branch has no upstream;
- where `Open on GitHub` opens a commit;
- where git flow takes a development branch from when it creates one.

**Pull**, **Push**, `Pull NAME` and `Push NAME` of a branch whose upstream is on a remote follow
that upstream, not the active remote.
A branch whose upstream is another local branch is asked where to push each time.

When you have not chosen one, the active remote is `origin` when there is one, else the first
remote by name.

To choose it, double-click the remote's line, or choose `Make NAME the active remote` on its
menu.
On the active remote, the entry is disabled with `NAME is the active remote`.

## The remote's menu

Right-click a remote's line, or press the context-menu key or Shift+F10 on it:

- `Make NAME the active remote`
- `Fetch NAME`
- `Rename NAME…`
- **Change address…**
- `Remove NAME…`
- `Open on GitHub` and **Fork on GitHub…**, for a remote on `github.com` (see
  [GitHub](github.md))

Right-click the **Remote** heading for **Publish to GitHub…**.
The palette offers `Set the active remote…`, `Rename a remote…`, `Change a remote's address…`
and `Remove a remote…`.

## Change a remote's address

1. Choose **Change address…** on the remote's menu.
2. In `Change the address of NAME`, edit the **GitHub address**.
   It is filled with the current address, with any user, password or token cut out.
3. Or press **Choose from GitHub…** to pick one of your repositories.
4. Press **Change address**.

The same addresses are accepted as for adding.
The dialog may also say:

- `NAME pushes to a different address. It is not changed.`
- `The stored address holds a password. Saving removes it, and this cannot be undone.`
- `The stored address has a sign-in name that is not shown here. Saving drops it.`

## Rename a remote

1. Choose `Rename NAME…`.
2. In `Rename the remote NAME`, type the new **Name**.
3. Press **Rename remote**.

The remote's branches, every upstream that names it, and the active remote follow the new
name.

## Remove a remote

1. Choose `Remove NAME…`.
2. The dialog `Remove the remote NAME?` says what goes.
3. Press **Remove remote**, or **Cancel**.

The dialog says `Looking at the remote…` first, then what goes:

- `Its 4 branches leave the list. Nothing on the server is touched.` (or `Its 1 branch leaves
  the list.`, or `It has no branches in the list.`)
- `2 local branches lose their upstream: main, feature/login.`
  After five names it ends with `and N more`.
- `origin becomes the active remote.` or `No remote is left. Push, Pull and Fetch will have
  nowhere to go.`
- `Pushes go to this remote by default (remote.pushDefault). Git removes that setting with it.`
- `An undo puts its branches back, but not their reflogs.`
- `This cannot be undone.`, when something about the remote cannot be kept for an undo.

Focus starts on **Cancel**.
Enter presses only the button that has focus.

## Delete a branch on the server

1. Right-click the remote branch and choose `Delete REMOTE/NAME…`.
2. The dialog `Delete NAME on REMOTE?` says `This removes the branch on the server for everyone.
   GitPerseus cannot undo it.`
   When a local branch tracks it, it says, for example, `Your local branch feature tracks it.
   It is kept.`
3. Press `Delete REMOTE/NAME`.

The branch is deleted only if it is still at the commit you saw.
A remote's `HEAD` cannot be deleted.

## If something goes wrong

Every address refusal starts with `This address cannot be added:`, followed by, among others:

- `only addresses on github.com can be added for now.`
  Use a GitHub address.
- `GitHub addresses use https://, not http://.`
  Write `https://`.
- `git:// addresses are not accepted: use https://github.com/OWNER/REPO or
  git@github.com:OWNER/REPO.`
- `a user name or token is not accepted in an https:// address. Git asks for it when it is
  needed.`
  Remove the user name or token from the address.
- `a password is not accepted in the address. Git asks for it when it is needed.`
  Remove the password.
- `an SSH address must use the user git, as in git@github.com:OWNER/REPO.` (or `as in
  ssh://git@github.com/OWNER/REPO.`)
- `the only user name accepted is git, in git@github.com:OWNER/REPO or
  ssh://git@github.com/OWNER/REPO.`
- `an "@" is accepted only in git@github.com:OWNER/REPO or ssh://git@github.com/OWNER/REPO. A
  password or token never needs to be in the address: Git asks for it when it is needed.`
- `a port is not accepted in a GitHub address.`
  Remove the `:` and the number after the host.
- `use https://github.com/OWNER/REPO or git@github.com:OWNER/REPO.`
  The address has none of the accepted forms.
- `an SSH host alias cannot be shown to be GitHub: use git@github.com:OWNER/REPO.`
- `a "?" or "#" is not part of a GitHub repository's address.`
  Remove what follows the repository's name.
- `its path must be exactly OWNER/REPO:` followed by the rule.
  Copy the address from the repository's page on GitHub.

Remote names, checked as you type:

- `That is not a valid remote name: use letters, digits, ".", "_" and "-".`
- `Give the remote a name.`
- `A remote named NAME already exists.`

The same rules are checked again when you press the button, which can say:

- `"NAME" is not a valid remote name: use letters, digits, ".", "_" and "-".`
- `A remote named "NAME" already exists.`
- `A remote named "NAME" already exists; names that differ only in letter case would share its
  branches.`
  Choose a name that differs in more than letter case.

Rename, address and remove:

- `The name is unchanged.` or `The address is unchanged.`
- `"NEW" differs from "OLD" only in letter case, which Git cannot rename a remote to. Choose
  another name.`
- `There are branches under refs/remotes/NEW/ already; the branches of OLD cannot move there.`
  Choose another name, or delete those branches in the [terminal panel](terminal.md).
- `The branches of NAME would not follow the rename: its fetch setting (remote.NAME.fetch) was
  changed by hand, and Git renames only the usual one. Rename it with git remote rename.`
  Rename it in the [terminal panel](terminal.md).
- `The remote "NAME" has more than one address; GitPerseus changes only a remote with one.`
- `The remote "NAME" is set up outside this repository's own settings; GitPerseus changes only
  this repository's.`
  Change it where it is set up, in your own Git settings.
- `The remote "NAME" cannot be used: its name starts with "-".`
  Rename it in the [terminal panel](terminal.md).
- `There is no remote named "NAME".`
  It was removed or renamed meanwhile.
- `The remote changed since you confirmed. Open the dialog again.`
  The remote's branches or the active remote changed while the removal dialog was open.
- `The branch NAME has more than one upstream setting (branch.NAME.remote); Git would not remove
  them with the remote. Nothing was changed.`
  Fix that branch's settings in the [terminal panel](terminal.md), then remove again.

Deleting a branch on the server:

- `REMOTE/NAME has moved since you looked at it (it is at 1a2b3c4 now). Look at it again, then
  delete it if you still want to.`
- `REMOTE/NAME was not deleted: it has moved on the server since the last fetch. Fetch, look at
  what changed, and decide again.`
- `There is no branch REMOTE/NAME now: it may have been deleted already. Fetch to see the
  remote's branches.`

After adding:

- `Fetched NAME, but could not match its branches by name.`
  The remote was added and fetched; set the upstreams yourself.
