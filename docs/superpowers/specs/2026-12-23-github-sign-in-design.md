# GitHub sign-in and an SSH key

The owner, 2026-12-23: "fix github integration. Add github oauth so we can use ssh to push/pull/fetch", then "follow what gitkraken does for Github. I believe it requests access".

This builds the sign-in the first design planned (`2026-12-21-memegit-design.md` §7.7, §8) and changes what it is for: there the token answered HTTPS prompts (scope `repo`); here it is used once, to add an SSH key to the person's account.

## Today

Push, pull and fetch over SSH run through the person's own `ssh`, agent and `~/.ssh/config`; passphrase and host-key questions are shown in the app. There is no GitHub API code, no sign-in, no stored secret. A person with no working SSH key for GitHub cannot fix that from the app.

## What the person gets

Settings gains a `GitHub` section.

**1. Connect.** `Connect to GitHub` opens a dialog:

```
Connect to GitHub

1. Copy this code:      WDJB-MJHT      [Copy]
2. Enter it on GitHub:                 [Open GitHub]

Waiting for GitHub…                    [Cancel]
```

`Open GitHub` opens `https://github.com/login/device` in the default browser. The person enters the code and approves; the dialog closes by itself and the section reads `Connected as LOGIN`, with `Disconnect`. The code expiring, the person refusing, or no network each end the dialog with one plain sentence and leave nothing behind.

**2. Add a key.** When connected and the app has no key: `Generate an SSH key and add it to GitHub`. The app makes a new key pair, adds the public half to the account, and the section reads `SSH key added to GitHub` with the key's fingerprint. From then on push, pull, fetch and clone to `github.com` over SSH can use that key.

**3. Remove.** `Remove key` deletes the key pair from this Mac and says `The key is still listed on GitHub. Delete it there: github.com/settings/keys.` `Disconnect` forgets the sign-in; the key, if any, stays and keeps working.

The person's own agent and `~/.ssh/config` keep working exactly as today, with or without the app's key.

## How it works

- Sign-in is GitHub's device flow: `POST https://github.com/login/device/code`, then polling `POST https://github.com/login/oauth/access_token` at the interval GitHub gives (slower when told `slow_down`), until approval, refusal or expiry. No callback address, no custom link scheme, no client secret. Scope asked for: `write:public_key`, nothing else. (Since `2026-12-23-remote-management-design.md`, Part 2: `write:public_key repo` in one request, `repo` used only to list the person's repositories.) The login name comes from `GET https://api.github.com/user`.
- The client id is the public id of an OAuth App the owner registers on GitHub with "Enable Device Flow" ticked. It lives in one constant. While that constant is empty the section reads `GitHub sign-in is not set up in this build.` and offers nothing.
- The token is kept in the Mac Keychain and nowhere else: not in settings, not in a file, not in the operation log, not in any error shown, and it never crosses to the interface, which is told only: connected or not, the login name, whether the app has a key and its fingerprint. A `401` from GitHub drops the token and the section says `GitHub no longer accepts this sign-in. Connect again.`
- The key: `/usr/bin/ssh-keygen -t ed25519`, no passphrase, comment `memegit`, in a folder of the app's own (next to its settings), folder mode `0700`, private key `0600`. The public half goes up with `POST https://api.github.com/user/keys`, title `memegit (YYYY-MM-DD)`. If the upload fails the new key pair is deleted again.
- Using the key: a Git command that talks to a remote gets `ssh -o IdentityFile=<the key>` (as `GIT_SSH_COMMAND`, the path quoted for the shell) when all of these hold: the app has a key; at least one address the command will use is a `github.com` SSH address by the app's own parser; the person has no `GIT_SSH_COMMAND` in their environment and no `core.sshCommand` in their Git configuration. Otherwise the command's environment is exactly today's. `IdentityFile` adds a key to try; it takes nothing away.
- All HTTPS requests are made in Rust, to the fixed hosts `github.com` and `api.github.com` only, with a timeout, never following a redirect to another host. The interface's content rules and capabilities do not change. Opening the browser is done from Rust with the one fixed address.

## Rules

- The security rules of the project hold: a token never reaches `git`, the operation log, a step's record, a title, a label or an error shown. The device code is treated like the token. The user code is shown only in the dialog.
- Text from GitHub's answers (error descriptions, the login name) is shown as plain text, never as markup, cut to a sane length; a login name that is not a GitHub login by shape is not shown.
- Platform code (Keychain, `open`, `ssh-keygen`) lives where the project keeps platform code.
- Tests never touch the network or the real Keychain: the two hosts' base addresses and the secret store can be replaced in tests only.
- Nothing here runs at launch except one Keychain read to know whether the app is connected; it must not slow the first window.

## Decided without the owner

- Scope `write:public_key` only (now also `repo`, for listing repositories: see `2026-12-23-remote-management-design.md`). Cost: HTTPS remotes still ask for a password or token as today; the app cannot delete its key on GitHub (that needs a wider permission), so `Remove key` points at GitHub's page.
- The key has no passphrase and sits in the app's folder, readable by the person's account only. Cost: anything that can read that folder as the person can use the key until it is deleted on GitHub.
- No GitHub Enterprise, no "use an existing key" chooser, no repository or pull-request features. Cost: none for what was asked.
- `Disconnect` keeps the key. Cost: two buttons to remove everything.

## What the owner must supply

One OAuth App on GitHub (Settings → Developer settings → OAuth Apps → New OAuth App; any homepage and callback address; tick "Enable Device Flow"). Its Client ID goes into the constant. Until then the feature is built and tested but says it is not set up.

## Anti-goals

A token or private key in a log, a settings file or an error. A request to any host but GitHub's two. A person's working SSH setup changed or bypassed.
