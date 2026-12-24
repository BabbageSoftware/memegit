# Which branches are on a remote: an icon per remote server

The owner, 2026-12-24: "we need to show which branch has its own on remote server. Add icons for each remote server, then when that branch is pushed, add the same icon next to branch name in git tree only".

## Today

A local branch and its counterpart on a remote are two separate things in the graph (`main` and `origin/main`), each with its own pill. Nothing on the local branch's pill says whether it has been pushed, and a remote's line in the left panel shows the same icon whatever server it is on.

## What the person sees

**Each remote has the icon of its server.** In the left panel, a remote's line starts with it:

```
REMOTE                                +
  ◉ origin                   active   ⋯        ◉ = the server's mark
      main
  ◉ upstream                          ⋯
```

- `github.com` → GitHub's mark; `gitlab.com` → GitLab's mark; `bitbucket.org` → Bitbucket's mark; any other server → a plain server glyph drawn for this app.
- The server is read from the remote's address (its SSH or HTTPS form), compared exactly with those three host names, letter case ignored. Anything else, an address that cannot be read, or a local path is "another server".
- The line's tip already shows the address; it gains nothing.

**In the graph, a local branch that is on a remote carries that remote's icon** inside its pill, after the name:

```
  ● [ main ◉ ]  [ origin/main ]   Merge pull request …
  ● [ feature/login ]             wip            ← not pushed: no icon
  ● [ fix/typo ◉ ▣ ]              Fix the typo   ← on a GitHub remote and on another server
```

- A branch is "on" a remote when its upstream is a branch of that remote, or the remote has a branch of the same name. This is what the last fetch saw; it says nothing about being up to date.
- One icon per kind of server, not per remote: a branch on `origin` and on `upstream`, both on GitHub, shows GitHub's mark once. The order is the remotes' order in the left panel (the active remote first). At most three icons; then `+N`.
- The pill's hover card says where, one line per remote, in that order: `On origin (github.com)`; for another server its host name as far as the address gives one, else `On NAME`.
- A pill shortened for lack of room shortens the name, never the icons; the hidden-labels `+N` chip and its list show the icons too.
- Only local branches' pills, and only in the graph. Remote branches' pills, tags, worktree pills and the left panel's branch lines are unchanged ("in git tree only").

## Rules

- The three marks are the servers' own published marks, used unaltered and only to say "this is on that server". They are never used as the app's own icon and never recoloured beyond the pill's single text colour. The server glyph for other hosts is drawn for this app in its one icon style.
- Speed: the graph draws at its frame rate with no allocation per frame for this. Which icons a branch carries is worked out when the references change, not while drawing; each mark is prepared once. Nothing new on launch or on a pointer move. No new Git process and no new request: everything comes from the references already read.
- The address is untrusted text: it is only parsed for its host name, never shown raw beyond what the panel already shows, never used to load anything. No icon is ever fetched from a network.
- Colours only from the existing tokens; the icon takes the pill's text colour in both themes and stays legible at the pill's size.
- Screen readers: the remote's line says the server's name (`origin, on GitHub`); the graph's accessible description of a branch says `on origin`.

## Decided without the owner

- The servers' real marks for the three known hosts, where the standing rule is that icons are drawn for this app: a mark the person already knows answers "which server" at a glance, and an invented glyph for GitHub would not. Cost: three third-party marks in the app; swapping them for own-drawn glyphs later is one file.
- Only `github.com`, `gitlab.com` and `bitbucket.org` are recognised. Cost: a company's own GitLab shows the plain server glyph.
- "On a remote" includes a same-named branch without an upstream. Cost: two unrelated branches that share a name on a fork look pushed.
- One icon per kind of server. Cost: the pill does not tell `origin` from `upstream` when both are on GitHub; the hover card does.
- No sign of ahead/behind on the icon. Cost: a pushed branch with unpushed commits looks the same; the left panel's counts say it.

## Anti-goals

A slower graph. An icon on a branch that is on no remote. A mark that is redrawn, distorted or tinted.
