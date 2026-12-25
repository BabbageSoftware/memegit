# GitHub

You can connect memegit to your GitHub account.
The app then answers GitHub's password questions for you over HTTPS, lists your repositories,
creates and forks repositories, and works with pull requests.

## Connect to GitHub

1. Press **Sign in** at the right end of the toolbar.
   Or open [Settings](settings.md), section **GitHub**, and press **Connect to GitHub** in the
   **Account** row.
2. The dialog **Connect to GitHub** says `Asking GitHub for a code…`, then shows a short code.
3. The app opens GitHub's device page in your browser and copies the code.
   The dialog says `GitHub opened in your browser. The code is copied: paste it there.`
4. On GitHub, paste the code and approve memegit.
5. Meanwhile the dialog says `Waiting for GitHub…`.
   Once you approve, it closes by itself.

If the code could not be copied, the dialog says `GitHub opened in your browser. Copy this code
and paste it there.`
Press **Copy** beside the code; it then reads `Copied`.
If the browser could not be opened, it says `Could not open the browser. Copy the code, then open
GitHub.`
Press **Open GitHub** to open GitHub's device page.

Press **Cancel** or Escape to stop connecting.
Nothing is kept.

Once connected:

- the toolbar's profile button shows your login, and opens the GitHub settings;
- the **Account** row says `Connected as LOGIN`, with **Disconnect**;
- under it: `HTTPS to github.com uses this sign-in.`

When your sign-in cannot list your repositories, the row also says `memegit cannot list your
repositories yet.` with **Connect again**.
Connecting again keeps the old sign-in until the new one arrives; cancelling keeps it.

In a build where GitHub sign-in is not set up, the section says `GitHub sign-in is not set up in
this build.` and offers nothing.

## What the app can do once connected

- **Sign in over HTTPS.**
  A fetch, pull, push or clone to an `https://github.com/OWNER/REPO` address is answered by your
  sign-in, without a password prompt.
  The app does this only when the repository's own Git settings do not change how it connects,
  and only with Git 2.46 or newer.
  Otherwise your own credential helpers and prompts are used, as without memegit.
- **List your repositories** in the **GitHub** tab of Add a remote, and in **Choose from
  GitHub…** where a GitHub address is typed.
  See [Remotes](remotes.md).
- **Publish to GitHub…** (the **Remote** heading's menu, or the palette): creates the open
  repository on GitHub, adds it as a remote, and pushes the branch.
  The form has **Owner**, **Name**, **Description** and **Private** (ticked), and **Remote
  name** when `origin` is taken.
- **New repository** (the tab bar's `New…`), **On GitHub**: creates a repository on GitHub with
  the same fields and a folder.
- **Fork on GitHub…** (a GitHub remote's menu): forks the repository into your account and adds
  the fork as a remote.
  The dialog asks for the **Remote name**, prefilled with your login.
  While GitHub makes the fork it says `Waiting for GitHub to make the fork…`.
  The active remote does not change, and the fork is fetched once added.
- **Open on GitHub**, on the menu of a GitHub remote, of a remote branch of one, of a local
  branch whose upstream is on one, and of a commit when the active remote is on GitHub.
- **Pull requests**: see [Pull requests](pull-requests.md).

## Notices about the sign-in

- `Connect to GitHub to use HTTPS without a password.`, with **Connect…**, when a run could have
  used the sign-in and you are not connected.
- `This repository's own Git settings change how it connects. memegit will not use your GitHub
  sign-in here.`
- `This repository runs its own program when you push. memegit will not use your GitHub sign-in
  for pushes here.`

## The SSH key

memegit can make an SSH key of its own and add it to your GitHub account, so that SSH addresses
on `github.com` work without setting up a key yourself.

1. Connect to GitHub.
2. In the **SSH key** row, press **Generate an SSH key and add it to GitHub**.
   The button reads `Adding the key to GitHub…` meanwhile.
3. The row then says `SSH key added to GitHub`, with the key's fingerprint and **Remove key**.

- On GitHub, the key is titled `memegit` and the date it was made.
- The key has no passphrase.
- It is used only for SSH addresses on `github.com`.
- It is not used when you have set an SSH command of your own in Git or in your environment.
- A key is never made over an existing one.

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
- The Keychain is not read at launch: it is read the first time the app needs to know whether
  you are connected.
- The SSH key pair is kept in a folder of the app's own, next to its settings.
  The folder is private to you, and so is the private key.
- Nothing about your sign-in is written to Git's configuration.

## What is never stored or shown

- The token GitHub gives is never shown, never written to the operation log, and never sent to
  the app's window.
- The device code behind the short code is never shown or logged.
- Requests go only to `github.com` and `api.github.com`, over HTTPS.

## If something goes wrong

- `The code expired before it was entered on GitHub. Connect again to get a new one.`
  Press **Connect to GitHub** again.
- `Access was not granted on GitHub, so memegit is not connected.`
  You refused on GitHub; connect again if you meant to approve.
- `Could not reach GitHub. Check the connection and try again.`
- `Connecting to GitHub stopped before it finished. Connect again.`
- `GitHub gave an answer memegit does not understand. Try again later.`
- `Could not keep the sign-in in the Keychain, so memegit is not connected.`
  Check that the Keychain is unlocked, then connect again.
- `memegit could not sign in to GitHub for this run. Connect again, or ask the organisation to
  allow memegit.`
  The notice offers **Connect…**.
- `GitHub refused this push: your account cannot write to this repository. Fork it with Fork on
  GitHub… on the remote's menu, then push to your fork.`
- `memegit already has an SSH key. Remove it first to make a new one.`
