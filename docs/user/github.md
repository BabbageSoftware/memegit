# GitHub

You can connect GitPerseus to your GitHub account.
The app then answers GitHub's password questions for you over HTTPS, lists your repositories,
creates and forks repositories, and works with pull requests.

## Connect to GitHub

1. Press **Sign in** at the right end of the toolbar.
   Or open [Settings](settings.md), section **GitHub**, and press **Connect to GitHub** in the
   **Account** row.
2. The dialog **Connect to GitHub** says `Asking GitHub for a code…`.
3. When GitHub sends the code, the app does two things, once for each connection:
   it puts the short code on the clipboard, then it opens GitHub's device page
   (`https://github.com/login/device`) in your default browser.
   Only the short code is copied.
4. The dialog shows `1. Copy this code:` with the code and **Copy**, and `2. Enter it on
   GitHub:` with **Open GitHub**.
   Above them it says `GitHub opened in your browser. The code is copied: paste it there.`
5. On GitHub, paste the code and approve GitPerseus.
   GitHub lists what the sign-in may do: add SSH keys to your account (`write:public_key`),
   read and write your repositories (`repo`), and push changes to the files under
   `.github/workflows` (`workflow`), which GitHub refuses over HTTPS without it.
6. Meanwhile the dialog says `Waiting for GitHub…`.
   Once you approve, it closes by itself.

If the code could not be copied, the dialog says `GitHub opened in your browser. Copy this code
and paste it there.`
Press **Copy** beside the code; it then reads `Copied`.
If the browser could not be opened, it says `Could not open the browser. Copy the code, then open
GitHub.`
Press **Open GitHub** to open GitHub's device page; it opens no other address.
If the browser cannot be opened, a notice says `Could not open the browser. Go to
github.com/login/device yourself.`
When a connection ends without success, the dialog shows why, with **Close**.

Press **Cancel** or Escape to stop connecting.
Nothing is kept.

Once connected:

- the toolbar's profile button shows your login, and opens the GitHub settings;
- the **Account** row says `Connected as LOGIN` (or `Connected to GitHub`), with
  **Disconnect**;
- under it: `HTTPS to github.com uses this sign-in.`

When your sign-in cannot list your repositories, the row also says `GitPerseus cannot list your
repositories yet.` with **Connect again**.
Connecting again keeps the old sign-in until the new one arrives; cancelling keeps it.

In a build where GitHub sign-in is not set up, the section says `GitHub sign-in is not set up in
this build.` and offers nothing.

## What the app can do once connected

- **Sign in over HTTPS.**
  A fetch, pull, push or clone to an `https://github.com/OWNER/REPO` address is answered by your
  sign-in, without a password prompt.
  The app does this only when every address of the run is exactly `https://github.com/OWNER/REPO`
  (after Git's own address rewrites), the remote has one fetch address, the repository's own
  Git settings do not change how it connects, and Git is 2.46 or newer.
  Otherwise your own credential helpers and prompts are used, as without GitPerseus.
- **List your repositories** in the **GitHub** tab of Add a remote, and in **Choose from
  GitHub…** where a GitHub address is typed.
  See [Remotes](remotes.md).
- **Publish to GitHub…**, **New repository** and **Fork on GitHub…**: see
  [Create, publish or fork a repository](#create-publish-or-fork-a-repository).
- **Open on GitHub**, on the menu of a GitHub remote, of a remote branch of one, of a local
  branch whose upstream is on one, and of a commit when the active remote is on GitHub.
- **Pull requests**: see [Pull requests](pull-requests.md).

## Create, publish or fork a repository

### Publish the open repository

Choose **Publish to GitHub…** on the **Remote** heading's menu, or in the palette.
It creates the open repository on GitHub, adds it as a remote, makes that remote's branch of
the same name the current branch's upstream, and pushes the current branch when it has a commit.

1. Fill in **Owner**, **Name**, **Description** and **Private** (ticked at first).
   When `origin` is taken, the form also asks for a **Remote name**, prefilled with your login.
2. Press **Publish**.
   While it runs, the dialog says `Publishing to GitHub…`, and **Cancel** stops it.

Like every push, the publish ends undo for the steps before it.

### Create a new repository on GitHub

1. Choose `New…` in the tab bar.
2. Choose **On GitHub**.
   With **Local only**, the main button reads `Choose folder…` and makes a repository on your
   Mac only.
3. Under **Folder**, press **Choose…**; the line says `No folder chosen` until you choose.
4. Fill in **Owner**, **Name** (prefilled from the folder's name), **Description** and
   **Private**.
5. Press **Create**.
   While it runs, the dialog says `Creating the repository on GitHub…`, then `Cancelling…` once
   you press **Cancel**.

While you are not connected, **On GitHub** is disabled, and a line says `Connect to GitHub to
create repositories there.` with **Connect…**.
In a build without GitHub sign-in, the line says `GitHub sign-in is not set up in this build.`

### Fork a repository

1. Choose **Fork on GitHub…** on a GitHub remote's menu.
2. Check the **Remote name**, prefilled with your login.
3. Press **Fork**.
   While GitHub makes the fork, the dialog says `Waiting for GitHub to make the fork…`.
   It waits up to 30 seconds, and **Cancel** stops the wait.

The fork is added as a remote and fetched at once.
The active remote does not change.
While you are not connected, a line says `Connect to GitHub to fork repositories.` with
**Connect…**.

### The new remote's address

A remote added by Publish or by Fork gets an SSH address (`git@github.com:OWNER/REPO.git`) when
GitPerseus has its own SSH key, else an HTTPS address (`https://github.com/OWNER/REPO.git`).

### Field checks

The Publish and New repository forms check the fields as you type:

| Sentence | What it means |
| --- | --- |
| `Give the repository a name.` | The name is empty. |
| `Use only letters, digits, ".", "-" and "_".` | The name has another character. |
| `A name is at most 100 characters.` | The name is too long. |
| `A name cannot be ".", ".." or ".git".` | The name is reserved. |
| `A name cannot start with "-".` | Change the first character. |
| `A description is at most 350 characters.` | Shorten the description. |
| `A description is one line of plain text.` | Remove line breaks and hidden characters. |

## Notices about the sign-in

- `Connect to GitHub to use HTTPS without a password.`, with **Connect…**, when a run could have
  used the sign-in and you are not connected.
  It is shown once per repository while the app runs.
- `This repository's own Git settings change how it connects. GitPerseus will not use your GitHub
  sign-in here.`
  Only a few settings in the repository's own `.git/config` cause this: certificates it trusts
  beyond your system's (`http.sslCAInfo`, `http.sslCAPath`), a partial clone, a `remote.<name>.vcs`
  helper, or bundle URIs. Everything else that tools leave there (credential helpers, proxies, an
  extra header from a CI checkout, `core.fsmonitor`, maintenance settings) does not: GitPerseus's
  sign-in settings override them for its own runs. The run still goes ahead, with your own
  credential helpers.
- `This repository runs its own program when you push. GitPerseus will not use your GitHub sign-in
  for pushes here.`

## When GitPerseus has no access to a repository

When a fetch, pull or push (by hand, or the automatic fetch) fails on a remote whose address is
a `github.com` repository while you are connected, GitPerseus asks GitHub once whether your sign-in
can reach that repository: the one Git really fetches from or pushes to (the remote's address, or
its push address, after your `insteadOf` and `pushInsteadOf` rules); when that is not one
`github.com` repository, nothing is asked. A run that fails on many remotes asks about at most 8
of them; the others are asked about at a later failure. It asks nothing before a run, after a run that worked, when you are
not connected, or for another server, and it remembers the answer for five minutes.

The failure is never held up for long: GitPerseus waits at most five seconds for GitHub's answers
(the remotes of one run are asked at the same time), and **Cancel** shows the failure at once.
Without an answer by then, the failure is shown as Git said it, and GitPerseus does not ask about
that repository again for a minute.

When the answer explains the failure, the failure's notice says so instead of Git's line, gives
the reason, keeps Git's own words under it, and offers a button:

| The notice says | Why | The button opens |
| --- | --- | --- |
| `GitPerseus has no access to OWNER/REPO on GitHub`, with `GitHub refused GitPerseus access to OWNER/REPO. If it belongs to an organisation, the organisation may need to approve GitPerseus…` | GitHub refused the sign-in: usually the organisation has turned on OAuth app access restrictions and has not approved GitPerseus. | **Grant access on GitHub**: GitPerseus's page in your GitHub settings (Settings › Applications › Authorized OAuth Apps › GitPerseus). Each organisation is listed there with **Grant** (if you are an owner of it) or **Request** (an owner of the organisation then has to approve the request). |
| `GitPerseus has no access to OWNER/REPO on GitHub`, with `GitHub does not show this repository to your GitHub account…` | GitHub answers as if the repository did not exist: the address is wrong, your account has no access to it, or its organisation has not approved GitPerseus. | **Grant access on GitHub**: the same settings page. If the organisation is not listed there, check the address and your access to the repository. |
| `GitPerseus has no access to OWNER/REPO on GitHub`, with `The organisation OWNER uses single sign-on…` | The organisation uses SAML single sign-on and your sign-in has not been authorised for it yet. | **Sign in to the organisation**: the organisation's single sign-on page on GitHub (`github.com/orgs/OWNER/sso`). |
| `Your GitHub account, or GitPerseus's access, does not allow pushing to OWNER/REPO` | After a failed push only: GitHub lets your sign-in read the repository but not push to it. Your account may lack write access, or (for a public repository) its organisation may not have approved GitPerseus. | **Open on GitHub**: the repository's page, where you can fork it or ask for access. Beside it, **Grant access on GitHub** opens GitPerseus's settings page. |

The account is named by its login when GitPerseus knows it. Any other answer, or no answer, leaves
the failure as Git said it. When a **Fetch all** finds something on several remotes, each gets a
notice of its own, with its own repository and button.

While a finding is held, the remote's line in the side panel shows a warning mark (its tip is the
headline) and the remote's menu offers the same buttons, ending in `…`. The mark goes:

- as soon as a fetch, pull or push on that remote works; the "does not allow pushing" mark only
  when a push works, since a fetch says nothing about pushing;
- when the remote is renamed, removed or given another address;
- for every remote, when you disconnect or connect another account.

The automatic fetch shows its notice once per finding and remote, not every minute. Nothing of
this is saved: a restart starts without marks. The button of an older notice whose finding has
gone opens nothing and says `GitPerseus no longer finds an access problem with OWNER/REPO. Fetch or
push again to check.`

The repository list (Add a remote's **GitHub** tab, **Choose from GitHub…**) ends with `Missing a
repository? Its organisation may not have approved GitPerseus.` and **Grant access on GitHub**,
which opens the same settings page.

## The SSH key

GitPerseus can make an SSH key of its own and add it to your GitHub account, so that SSH addresses
on `github.com` work without setting up a key yourself.

1. Connect to GitHub.
2. In the **SSH key** row, press **Generate an SSH key and add it to GitHub**.
   The button reads `Adding the key to GitHub…` meanwhile.
3. The row then says `SSH key added to GitHub`, with the key's fingerprint and **Remove key**.

- On GitHub, the key is titled `GitPerseus (YYYY-MM-DD)`, with the local date it was made, for
  example `GitPerseus (2026-12-25)`.
- The key has no passphrase.
- It is used for a remote when any of that remote's addresses is an SSH address on
  `github.com`.
  If the same remote also has an address on another server, the key is offered there as well.
- It is not used when you have set an SSH command of your own in Git or in your environment.
- A key is never made over an existing one.
- It needs a connection: without one the app says `Connect to GitHub first.`

**Remove key** deletes the key from your Mac.
It stays listed on GitHub: the row says `The key is still listed on GitHub. Delete it there:
github.com/settings/keys.`

## Disconnect

Press **Disconnect** in the **Account** row.

- The sign-in is forgotten: it is deleted from the Keychain and from memory.
- The SSH key stays, and is still shown.
- The pull request chips go at once.

## What is stored, and where

- Your sign-in is kept in the macOS Keychain, and in memory while the app runs.
  It is not written anywhere else.
- A sign-in made in memegit (the app's name up to 0.2.2) is not used: connect again. How to
  remove it: [Coming from memegit](installing.md#coming-from-memegit).
- The Keychain is not read at launch: it is read the first time the app needs to know whether
  you are connected.
- The SSH key pair is kept in a folder of the app's own, next to its settings.
  The folder is private to you, and so is the private key.
- Nothing about your sign-in is written to Git's configuration.

## What is never stored or shown

- The token GitHub gives is never shown, never written to the operation log, and never sent to
  the app's window.
- The device code behind the short code is never shown or logged.
- GitPerseus's own requests go only to `github.com` and `api.github.com`, over HTTPS.
  Git itself contacts whatever addresses your remotes name.

## If something goes wrong

- `The code expired before it was entered on GitHub. Connect again to get a new one.`
  Press **Connect to GitHub** again.
- `Access was not granted on GitHub, so GitPerseus is not connected.`
  You refused on GitHub; connect again if you meant to approve.
- `Could not reach GitHub. Check the connection and try again.`
- `Connecting to GitHub stopped before it finished. Connect again.`
- `GitHub refused the sign-in: device flow is not enabled for GitPerseus's GitHub app.`
  This build cannot connect; there is nothing you can change in the app.
- `GitHub no longer accepts this sign-in. Connect again.`
  GitHub refused the sign-in GitPerseus kept, so it was forgotten.
  Press **Connect to GitHub**.
- `Could not delete the sign-in from the Keychain.`
  Disconnecting did not finish; check that the Keychain is unlocked, then press **Disconnect**
  again.
- `Could not copy the code. Select it and press ⌘C.` (Ctrl+C on Windows and Linux)
- `GitHub gave an answer GitPerseus does not understand. Try again later.`
- `Could not keep the sign-in in the Keychain, so GitPerseus is not connected.`
  Check that the Keychain is unlocked, then connect again.
- `GitPerseus could not sign in to GitHub for this run. Connect again, or ask the organisation to
  allow GitPerseus.`
  The notice offers **Connect…**.
- `GitHub refused this push: your account cannot write to this repository. Fork it with Fork on
  GitHub… on the remote's menu, then push to your fork.`
- `GitHub refused the push: it changes a workflow file under .github/workflows, and the sign-in
  used lacks the workflow permission. If you are connected to GitHub in GitPerseus, connect again
  in the GitHub section of Settings, then push again.`
  A sign-in made before GitPerseus asked for the `workflow` permission lacks it; connecting again
  asks for it.
- `GitPerseus already has an SSH key. Remove it first to make a new one.`
- `An SSH key is already being made.`
  Wait for the first press to finish.
- `GitHub did not add the key:` followed by GitHub's reason, for example `key is already in use.`
  No key is left on your Mac.
- `Half of GitPerseus's SSH key is left from before: FILE, without its private key. The key may
  still be listed on GitHub: github.com/settings/keys. Delete the file to make a new key.`
  Delete that file, and the key on GitHub if it is listed, then make a new key.
- `A leftover file could not be removed: FILE. GitPerseus does not use it; you can delete it.`

When creating, publishing or forking fails, the dialog stays open with your fields, or a notice
says what was made:

- `OWNER already has a repository named NAME.`
  Choose another name.
- `OWNER does not allow you to create repositories there.`
  Choose another owner.
- `The GitHub sign-in lacks permission for this. Connect again in the GitHub section of Settings.`
  Connect again.
- `GitHub did not accept that.`
  GitHub refused the request.
- `GitHub did not answer, so it may have done it all the same. Look on GitHub before trying again.`
  Check GitHub first.
- `GitHub's request limit is reached. Try again later.`
  Wait, then try again.
- `Sign in to GitHub again.`
  Connect again.
- `Could not reach GitHub. Try again.`
  Check the connection.
- `OWNER/NAME was created on GitHub, but the push failed. Push again from the toolbar.`
  The repository and remote exist; press **Push**.
- `The fork is still being made. Add it from "Add a remote" in a minute.`
  GitHub took longer than 30 seconds; add the fork yourself.
