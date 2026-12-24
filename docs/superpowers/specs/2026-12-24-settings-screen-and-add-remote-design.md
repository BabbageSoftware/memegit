# Settings screen and Add remote: design

Date: 2026-12-24. Owner's request, with four screenshots of GitKraken: "I want you to set up
settings screen like that. and i want you to update add remote modal to have options like
seen in this image. run in parallel". Standing instruction: follow GitKraken closely; where
something is simpler or safer, do that instead; decide the details without asking.

## Intent

The settings are one narrow dialog with everything in a column, and a remote is added by
typing an address. The owner wants both arranged the way GitKraken arranges them: settings
as a full screen with a list of sections on the left and one section's rows on the right,
repository-specific settings (Git flow) in their own group; Add remote with a choice between
typing an address and choosing a repository from GitHub, with a way to fork from there.

## Goals

- Settings fill the window: a navigation column on the left, the chosen section on the right.
- Every setting the app has today is there, behaving as today. Git flow's settings for the
  open repository are a section.
- Add remote offers `URL` and `GitHub`; `GitHub` lists the account's repositories in the
  dialog itself, names the remote, and offers to fork.

## Non-goals

- No new setting. No section for something the app does not have (profiles, terminal,
  editor, commit signing, hooks, LFS, other hosting services). GitHub is the only service.
- No change to what any setting does, to what the core saves, or to any command.
- No "add an existing SSH key" (GitKraken browses for one): the person's own SSH setup is
  never read or changed. The app's own key stays the only one it handles.

## Anti-goals

- A section that is empty or only says "coming soon".
- A copy of GitKraken's look: the arrangement is followed; colours come from this app's
  tokens, icons are drawn for this app, words are this app's.
- Anything new at launch: the settings screen, the Add remote dialog and the repository
  list stay out of the first load, and nothing asks the core or GitHub before it is shown.
- A second copy of any form's rules (Git flow's checks, the remote name and address checks,
  the repository listing).

## Constraints (binding)

1. Reference names, repository names, logins, paths and addresses reach the screen, a tip or
   a spoken name only through `oneLine` / `visibleText`; a name that would not show as it is
   is never put raw into a field, an `<option>` or a `value`.
2. The token never reaches the interface; the account store holds a login and flags only.
3. Only `github.com` addresses are accepted; the address of a chosen repository is built by
   the app; what GitHub answers is untrusted.
4. No request to GitHub until the `GitHub` tab of Add remote is first shown; none on a
   pointer move; building a menu or the palette calls nothing in the core.
5. Interface calls follow `commands.x().then(use, e => report(toCoreError(e)))`; a rejected
   promise never vanishes. The core owns all state; the interface re-reads, never predicts.
6. A write goes through the repository's one write gate (`write(bench, …)`) as today.
7. The settings screen and the Add remote dialog are layers of the existing layer stack
   (`layout/Modal`): focus stays inside, Escape closes, a credential prompt or confirmation
   above makes them inert, focus returns to what had it.
8. No Rust change is expected. If one turns out to be needed, the builder stops and says so.

## Approaches

Settings screen:
- **A full-window layer of the existing dialog stack, with a navigation column** (chosen).
  Keeps the focus, Escape and layering rules that already hold, and looks like the
  screenshots: the window is the settings while they are open.
- A separate route that replaces the workspace. Closer to how GitKraken is built, but the
  app has no routes, and prompts and confirmations would need new layering rules.
- Keep the narrow dialog and add tabs. Least work; not what was asked for.

Add remote:
- **Tabs in the existing dialog; the repository list shown in the `GitHub` tab by sharing
  the picker's list** (chosen). One listing, one set of checks.
- A drop-down select as in the screenshot. A native select cannot filter, page or show the
  `Related` group, and repository names would sit in `<option>`s.
- Keep the `Choose from GitHub…` button that opens the picker over the dialog. Already
  works; it is the thing the owner asked to change.

## Part 1: the settings screen

**Shape.** `Settings` opens as a layer that fills the window. Left: a navigation column.
Right: the chosen section, with its name as the heading. The section's rows are a grid: the
row's label in a left column, right-aligned; its control in the right column, with its help
text in muted type under the control and its error under that. The right column scrolls;
the navigation does not.

**Navigation.** Top: `Close` (an arrow-out icon and the word; also Escape). Then the group
`Preferences`: `General`, `Appearance`, `GitHub`. Then, only while a repository tab is the
active one, the group `This repository` with the tab's name under it, and `Git flow`.
Each entry is a button with an icon drawn for this app; the current one is marked
(`aria-current="page"` and the selection colour). Up and Down move between entries.
Focus starts on the current entry.

**Which section opens.** `General`, unless a section was asked for: the profile button and
every `Connect…` that opens Settings open it at `GitHub` (today's "show the GitHub section"
flag becomes "open at this section").

**General.** The rows, in order, each as today:
- `Auto fetch`: `every [60] seconds`; help `0 turns it off. A background fetch never asks
  for a password and never interrupts what you are doing.`; error as today.
- `Commits loaded per repository`: the field and `Apply`; help and error as today.
- `Merging`: the checkbox `Fast-forward merges when possible`; help as today.
- `Default pull`: the three choices.

**Appearance.** `Theme`: Light, Dark, System, with today's note that System follows the
system's appearance.

**GitHub.** What the GitHub section shows today, in rows:
- `Account`: a card. Connected: `Connected as LOGIN`, `Disconnect`, and under them
  `HTTPS to github.com uses this sign-in.` Not connected: `Connect to GitHub`. Not set up in
  this build: today's sentence. The notices of today (sign-in no longer accepted; cannot
  list repositories, with `Connect again`) stay, in the card.
- `SSH key`: with none, `Generate an SSH key and add it to GitHub`; with one, `SSH key added
  to GitHub`, its fingerprint, `Remove key`, and today's sentence after a removal.
Everything still comes from the core's status, re-read after each action.

**Git flow** (this repository). The form of today's Git flow dialog, in the section: under
`Branches`, `Production` and `Development`; under `Prefixes`, `Feature`, `Release`,
`Hotfix`, `Version tag`; then the button, `Set up git flow` when it is not set up and `Save`
when it is. The same checks, the same refusals in the same places, the same steps
(`Create branch` when the development branch is new, then `Set up git flow`). One form,
used by the dialog and by the section. The existing dialog stays where it is opened today
(the palette, the refs panel). After a save the section shows what the repository now has.

**Kept.** Each setting takes effect once the core has saved it. Validation sentences stay
word for word. The screen is loaded only when opened.

## Part 2: Add remote

**Shape.** The dialog `Add a remote` gets two tabs under its title: `URL` and `GitHub`,
each with an icon drawn for this app. Left and Right move between tabs. It opens on
`GitHub` when the interface already knows the account is connected, else on `URL`.

**URL.** Today's form: `Name`, `GitHub address`, the hint, the checks, `Add remote`. The
`Choose from GitHub…` button leaves this dialog (the `GitHub` tab replaces it); it stays in
`Change address…`.

**GitHub.**
- Not set up in this build: today's sentence. Not connected: `Connect to GitHub to choose
  from your repositories.` and `Connect…`, which opens the connect dialog; once connected
  the tab shows the list. Connected but unable to list: today's sentence and `Connect again`.
- Connected: `Repository`, a filter field and under it the list the picker shows today
  (`Related` first when the open repository has a GitHub remote, then the person's own),
  with the picker's paging and its choice of address form. Choosing a line selects it and
  shows `OWNER/REPO` as chosen. Then `Name`: `origin` when free; otherwise the chosen
  repository owner's login when it is a valid remote name and free; otherwise empty. A name
  the person typed is never replaced. Then `Add remote`, enabled when a repository is
  chosen and the name passes today's checks; it adds the remote as the `URL` tab does, with
  the address the app builds for the chosen repository. Refusals show under the field they
  are about, as today.
- Under that, when the open repository has a remote on GitHub and none of its remotes
  already points at a repository owned by the connected login: a box, `Fork OWNER/REPO on
  GitHub and add your fork as a remote.` with `Fork and add remote…`, which closes this
  dialog and opens today's `Fork on GitHub…` dialog for that remote (the active remote when
  it is on GitHub, else the first GitHub remote in the list). The sentence makes no claim
  about whether a fork exists: that cannot be known without asking GitHub for every page.

**Kept.** The address check, the remembered Enter, the write's label, where a refusal is
shown. The list is asked of GitHub only when the `GitHub` tab is first shown.

## Exact words

`Settings`, `Close`, `Preferences`, `General`, `Appearance`, `GitHub`, `This repository`,
`Git flow`, `Auto fetch`, `Commits loaded per repository`, `Merging`, `Default pull`,
`Theme`, `Account`, `SSH key`, `Branches`, `Prefixes`, `Production`, `Development`,
`Feature`, `Release`, `Hotfix`, `Version tag`, `Set up git flow`, `Save`, `URL`,
`Repository`, `Name`, `Add remote`, `Connect…`, `Connect to GitHub to choose from your
repositories.`, `Fork OWNER/REPO on GitHub and add your fork as a remote.`, `Fork and add
remote…`. Sentences of today's dialogs stay as they are.

## Left to the builder

Widths, spacing, which existing tokens; the icons' drawing; how the open repository's
workbench reaches the Git flow section; how the picker's list is shared; file layout.

## Known limits

- The fork box does not say whether the person already has a fork.
- The settings screen has four sections; it grows only when the app gains a setting.
