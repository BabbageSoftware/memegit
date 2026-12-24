# Settings screen and Add remote Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Settings become a full-window screen with a navigation column and sections (General, Appearance, GitHub, and Git flow for the open repository); Add remote gets `URL` and `GitHub` tabs, the repository list in the dialog, and a way to fork.

**Architecture:** Interface only (`src/`). Task 1 rebuilds `SettingsDialog` as a full-window layer of the existing dialog stack and shares the Git flow form between its dialog and the new section. Task 2 adds tabs to `AddRemoteDialog` and shares the repository picker's list between the picker and the new tab. The two tasks touch different features and are built in parallel, each in its own worktree.

**Tech Stack:** React 19, TypeScript, Tailwind 4 tokens, Vitest; Tauri commands through `src/ipc/bindings.ts` (generated, never edited by hand).

**Spec:** `docs/superpowers/specs/2026-12-24-settings-screen-and-add-remote-design.md`

## Global Constraints

- No Rust change, no new command, no change to `src/ipc/bindings.ts`. If one seems needed, stop and report NEEDS_CONTEXT.
- No change to what any setting does or to any validation sentence; every sentence that exists today stays word for word. New words are exactly those in the spec's "Exact words".
- Reference names, repository names, logins, paths and addresses reach the screen, a tip or a spoken name only through `oneLine` / `visibleText`; a name that would not show as it is (`oneLine(n) !== n`) is never put raw into a field, an `<option>` or a `value`.
- The token never reaches the interface. Only `github.com` addresses are accepted; a chosen repository's address is built by the app; what GitHub answers is untrusted.
- No request to GitHub until the `GitHub` tab of Add remote is first shown; none on a pointer move; building a menu or the palette calls nothing in the core; nothing new is asked of the core at launch.
- Interface calls follow `commands.x().then(use, e => report(toCoreError(e)))`; a rejected promise never vanishes. The interface re-reads; it never predicts a result.
- A write goes through the repository's one write gate (`write(bench, …)`).
- Both surfaces are layers of `layout/Modal` (rank `dialog`): focus stays inside, Escape closes, inert under a prompt or confirmation, focus returns to what had it.
- Launch bundle: the settings screen, the Add remote dialog, the repository list, the Git flow form and the connect dialog stay out of the initial bundle (`scripts/check-bundle.sh` reports its size; say the size before and after).
- Colours from existing tokens; icons drawn for this app in `src/features/icons/icons.tsx` in the existing style; nothing copied from another product's look.
- One copy of every rule: Git flow's checks, the remote name and address checks, the repository listing each live in one place used by both of their surfaces.
- Tests contact no network host and start no browser; never the real Keychain; never launch the app; never read `TIDEWATER_SPEC.md`.

## Review Focus

- A setting typed but not applied, then another section chosen: what was typed is not lost silently and not saved silently (it stays in its field when the section is shown again within the same opening).
- Settings opened with no repository tab active, and the active tab closed or changed while Settings is open: the `This repository` group follows; a Git flow form for a repository that is gone starts no write.
- A prompt or confirmation raised over the settings screen: the screen is inert, and focus returns to the entry or control that had it.
- Add remote: the account disconnects, or GitHub refuses the listing, while the `GitHub` tab is shown; a repository is chosen, then the tab is changed and changed back; Enter in `Name` with nothing chosen.
- A repository or owner name from GitHub that would not show as it is: never raw in a field or a line; the remote's default name is then left empty.

---

### Task 1: The settings screen

**Files:**
- Modify: `src/features/settings/SettingsDialog.tsx` (may be split into `src/features/settings/` files per section), `src/features/github/GithubSection.tsx`, `src/features/github/account.ts` (the "show the GitHub section" flag becomes "open at this section"), `src/features/flow/FlowSetupDialog.tsx` (its form is extracted and shared), `src/App.tsx` (what the screen needs about the active tab), `src/features/icons/icons.tsx`
- Create: `src/features/flow/FlowForm.tsx` (or the name the builder finds fits), section components under `src/features/settings/`
- Test: `src/features/settings/settings.test.tsx`, `src/features/flow/*.test.tsx`, `src/features/github/github.test.tsx`, `src/features/icons/icons.test.tsx`
- Docs: `docs/smoke/milestone-18-settings.md`

**Interfaces:**
- Consumes: `commands.settingsGet`, `settingsSetTheme`, `settingsSetGraphCommitLimit`, `settingsSetMergeFastForward`, `settingsSetPullMode`, `settingsSetAutoFetchSeconds`, `githubStatus` and the GitHub section's commands, `flowSetup`, `flowSetupCheck`; the account store (`src/features/github/account.ts`); `layout/Modal`.
- Produces: `SettingsDialog` keeps its default export and `{ onClose, onError? }` props (plus what it needs for the active repository); a way to ask Settings to open at a section, used by the profile button and `Connect…`.

- [ ] **Step 1: Tests first.** In `settings.test.tsx`: the screen shows the navigation with `Close`, `Preferences` (`General`, `Appearance`, `GitHub`) and, with an active repository, `This repository`, its name and `Git flow`; with none, no such group. It opens on `General`; asked for GitHub it opens on `GitHub`. Choosing an entry shows that section and marks the entry (`aria-current="page"`); Up and Down move between entries. Every existing behaviour test of the settings (theme, commit limit and its refusal sentence, auto fetch and its refusal sentence, fast-forward, default pull, GitHub section, focus kept inside, Escape, inert under a prompt) passes against the new screen, each reaching its control through its section. The Review Focus cases of this task: typed-not-applied text survives a change of section; the repository group follows the active tab; a form for a repository that is gone starts no write.
- [ ] **Step 2: Run them; they fail** for the right reason (no navigation yet).
- [ ] **Step 3: Build the screen** as the spec's Part 1 says: full-window layer, navigation column, sections `General`, `Appearance`, `GitHub` with the rows and words given there.
- [ ] **Step 4: Share the Git flow form.** Extract the form of `FlowSetupDialog` (fields, checks, the `Create branch` then `Set up git flow` steps, where refusals show) into one component used by the dialog and by the `Git flow` section. The dialog's existing tests pass unchanged; add the section's tests (set up; save; a refusal shown under the form; nothing sent after the repository is gone).
- [ ] **Step 5: Icons** for `Close`, the four sections, in `icons.tsx`, with their entries in `icons.test.tsx`.
- [ ] **Step 6: Smoke list** `docs/smoke/milestone-18-settings.md`: steps a person follows in the window, each with what to see.
- [ ] **Step 7: Checks.** `npm run bindings` prints no difference; `npm run check` exits 0. Report vitest and cargo counts and the initial bundle size before and after.
- [ ] **Step 8: Commit.**

### Task 2: Add remote with `URL` and `GitHub`

**Files:**
- Modify: `src/features/remotes/AddRemoteDialog.tsx`, `src/features/github/RepoPicker.tsx` (its list is extracted and shared), `src/features/github/ChooseFromGithub.tsx` (only if the sharing needs it), `src/features/layout/Workspace.tsx` (the dialog is loaded lazily; `Fork and add remote…` opens the fork dialog), `src/features/icons/icons.tsx`
- Create: `src/features/github/RepoList.tsx` (or the name the builder finds fits)
- Test: `src/features/remotes/AddRemoteDialog.test.tsx`, `src/features/github/picker.test.tsx`, `src/features/icons/icons.test.tsx`
- Docs: `docs/smoke/milestone-18-add-remote.md`

**Interfaces:**
- Consumes: `commands.githubRemoteCheck`, `remoteAdd`, `githubStatus`, the listing commands the picker uses today, `githubRelated`; the account store (`knownAccount`, `tellAccount`); `remoteNameProblem` (in `NewRepositoryDialog.tsx`); the fork dialog's opening in `Workspace.tsx`; `hasGithubRemote`.
- Produces: `AddRemoteDialog` keeps `{ bench, taken, onClose }` (plus a callback to open the fork dialog for a remote); the shared repository list component, used by `RepoPicker` and the new tab.

- [ ] **Step 1: Tests first.** In `AddRemoteDialog.test.tsx`: the dialog shows the tabs `URL` and `GitHub`; it opens on `GitHub` when the account store says connected, else on `URL`; Left and Right move between tabs. `URL`: every existing test of the form passes (the `Choose from GitHub…` button is gone from this dialog; its tests move to the tab or to `Change address…`). `GitHub`: not set up, not connected (`Connect to GitHub to choose from your repositories.` and `Connect…`), cannot list, each shows its sentence and asks GitHub for nothing; connected shows the filter and the list, `Related` first when the repository has a GitHub remote; no listing command is called while the `URL` tab is the only one shown; choosing a line shows it chosen and fills `Name` by the rule (`origin` when free; else the owner's login when valid and free; else empty; a typed name kept); `Add remote` is disabled with nothing chosen and adds with the built address when chosen; a refusal shows under its field; the fork box is shown only when the repository has a GitHub remote and no remote points at a repository of the connected login, with the sentence naming `OWNER/REPO` through `oneLine`, and `Fork and add remote…` closes the dialog and asks for the fork dialog for the right remote. The Review Focus cases of this task.
- [ ] **Step 2: Run them; they fail** for the right reason (no tabs yet).
- [ ] **Step 3: Share the picker's list.** Extract `RepoPicker`'s list (filter, groups, paging, the address form's choice, the stale-answer guards) into one component; `RepoPicker` keeps its behaviour and its tests pass unchanged.
- [ ] **Step 4: Build the tabs and the `GitHub` tab** as the spec's Part 2 says.
- [ ] **Step 5: Lazy loading.** `AddRemoteDialog` is loaded lazily in `Workspace.tsx` like the other lazy dialogs; the list and the connect dialog stay out of the initial bundle.
- [ ] **Step 6: Icons** for the two tabs in `icons.tsx` (the GitHub mark the app already draws is reused), with entries in `icons.test.tsx`.
- [ ] **Step 7: Smoke list** `docs/smoke/milestone-18-add-remote.md`.
- [ ] **Step 8: Checks.** `npm run bindings` prints no difference; `npm run check` exits 0. Report vitest and cargo counts and the initial bundle size before and after.
- [ ] **Step 9: Commit.**
