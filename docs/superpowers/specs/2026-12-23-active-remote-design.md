# The active remote

The owner's words (2026-12-23): "Add active remote - when remote is active, its the one that we
push to/pull from, etc".

## Intent

A repository can have several remotes. One of them is the **active remote**: the one the
toolbar's Fetch, Pull and Push work with. The person sees which it is in the left panel and
changes it there. Nothing about where a push or a pull goes is hidden: the toolbar's tips and the
command previews name the remote.

## Goals

- **Which remote is active.** The one the person chose, kept in the repository's own
  configuration under `memegit.activeRemote`. When none was chosen, or the chosen one no longer
  exists: `origin` when there is one, else the first remote by name. No remotes: none.
- **Where it shows.** Under `REMOTE` every configured remote has a line with its name, above its
  branches; the active one carries an `active` chip. (Today only a remote without branches has a
  line.) A remote without branches still says `no branches yet`.
- **How it is changed.** The remote line's menu: `Make NAME the active remote`. A double-click on
  the remote's line does the same. The palette: `Set the active remote…`, a picker of the remotes.
  On the active remote the entry is disabled with `NAME is the active remote`.
- **What uses it.**
  - **Fetch** fetches the active remote and prunes its gone branches
    (`git fetch --prune <active>`). The palette keeps `Fetch all remotes` for what Fetch did before.
  - **Push** pushes the current branch to the active remote. A branch whose upstream is on the
    active remote is pushed to that upstream branch, as today. Any other branch is pushed to the
    branch of its own name on the active remote; the upstream is set only when the branch has
    none.
  - **Pull.** A branch whose upstream is on the active remote pulls it, as today. Any other
    branch pulls the branch of its own name from the active remote
    (`git pull <active> <branch>`); its upstream setting is not changed.
- **A step like any other.** Choosing the active remote is a step with a receipt, and it can be
  undone (the earlier choice, or no choice, comes back).

## Non-goals

- Per-branch settings (setting or changing a branch's upstream) are a separate feature.
- Two remotes at once (fetch from one, push to another). A person who keeps that arrangement in
  Git's own settings (`remote.pushDefault`, `branch.<name>.pushRemote`) is outside this model.
- Removing or renaming a remote.

## Anti-goals

- A push that goes somewhere the window did not name. The Push button's tip and the preview say
  the remote and the branch before anything runs.
- A remote's name reaching Git as an option.

## Decided without the owner

Each is my call under the owner's standing delegation; each is one rule to change.

1. **The active remote wins over a branch's upstream on another remote**, for Push and Pull. It is
   what the owner said. Cost: the `↑↓` counts are still against the branch's upstream, so after a
   push to the active remote they do not move for such a branch.
2. **Git's own `remote.pushDefault` and `branch.<name>.pushRemote` are no longer read by Push.**
   The active remote replaces them. Cost: a repository that used them by hand pushes to the
   active remote instead; the tip names it.
3. **The setting is the app's own key** (`memegit.activeRemote`, in the repository's
   configuration), not `remote.pushDefault`, so command-line Git behaves as before.
4. **Fetch fetches one remote.** `Fetch all remotes` stays in the palette.
5. **Pull from the active remote does not check first** that the remote has the branch: Git's
   answer is shown as the usual notice.

## Approaches

- **A. An app setting passed to Git on each command** (chosen). One configuration key; Fetch, Pull
  and Push name the remote explicitly. Command-line Git is untouched; undo restores one key.
- **B. Write Git's own settings** (`remote.pushDefault`, and each branch's `remote`). Command-line
  Git would agree with the window, but making a remote active would rewrite every branch's
  upstream, and undoing that is a long list. Rejected.
- **C. The active remote only fills gaps** (used when a branch has no upstream). Never surprising,
  but then "active" would not be the one that is pushed to, which is what the owner asked for.

## Words

Chip `active`. Menu and double-click: `Make NAME the active remote`; disabled reason
`NAME is the active remote`. Palette: `Set the active remote…` (id `remote.setActive`), picker
title `Set the active remote: choose a remote`; `Fetch all remotes` (id `remote.fetchAll`). Write
label `Making NAME the active remote`; step title `Make NAME the active remote`. Toolbar tips:
Fetch `Fetch NAME and remove remote branches that are gone from it`; Pull
`Pull BRANCH from NAME into the current branch, as your Git settings say (merge or rebase)`; Push
as today, with the remote named. Refusal for a name that is not a remote:
`There is no remote named "NAME".`

## Left to the builder

How the remote's line is drawn within the left panel's one layout function; the exact Git
arguments, provided the remote's name can never be read as an option; where the previous value is
recorded for the undo.
