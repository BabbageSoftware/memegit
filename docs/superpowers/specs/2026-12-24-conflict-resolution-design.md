# Resolving conflicts: block by block, side by side, and in a merge tool

The owner, 2026-12-24: "do it", to the list of what conflict resolution lacks: picking a side per conflict block, a three-pane merge view, opening an external merge tool. The companion document is `2026-12-24-interactive-rebase-design.md`.

## Today

A conflicted file opens in an editor with its conflict markers marked. The ways out are: take one side for the whole file, edit by hand, save, save and mark resolved. Unsaved edits are kept as drafts. The conflict banner offers `Continue`, `Skip` and `Abort`.

## Part 1: block by block

Each conflict block in the editor gets a line of actions above it, and the editor's bar gets a count and two arrows:

```
 conflict.ts                     2 of 5 conflicts left   [↑] [↓]   [Text | Side by side]
 ────────────────────────────────────────────────────────────────────────────────────
   12  const retries = 3;
       Take current branch · Take incoming change · Take both · Take both, incoming first
   13  <<<<<<< HEAD
   14  const timeout = 30;
   15  =======
   16  const timeout = 60;
   17  >>>>>>> feature/login
```

- The two sides are named as the editor already names them (`Current branch` / `Incoming change`; during a rebase `Branch being rebased onto` / `Your commit`), so the actions read `Take current branch`, `Take incoming change`, `Take both`, `Take both, incoming first` (with the rebase's words during a rebase).
- An action replaces that block, markers included, with the chosen text. It is an edit in the editor like typing: unsaved until `Save`, and undone with Cmd+Z.
- A block written in the three-part style (with a `|||||||` section for the common ancestor) is understood; the ancestor's part is never taken.
- `N of M conflicts left` (`1 of 1 conflict left` when `M` is one) counts blocks still in the text. `↑` / `↓` (and F7 / Shift+F7) move to the previous and next block. With none left the count reads `No conflicts left` and `Save and mark resolved` is the default button.
- Markers that do not form a whole block are left as text and not counted; nothing is guessed.
- A marker line is a run of seven or more of its character (Git's `conflict-marker-size`), alone on its line or followed by a space or tab, and never holds a line break. A run of marker lines is a conflict block only when it reads one way: one start line, at most one ancestor line (`|||||||`), exactly one separator, exactly one end line, in that order, all of the same marker length, with no other marker line of that length between the start line and the next start line (or the end of the file), and not after a start line of that length that was never ended. Anything else (a second start before the end, a second end, a second separator such as a Markdown heading rule inside a side, a block inside another) is not a block: it is left as text, gets no actions and is not counted. Inside a block, a marker line of another length is text.
- When the text holds marker lines that are in no block, the bar says, after the count: `Some conflict markers cannot be read as blocks. Resolve them by hand.`
- `M` is the most blocks the text has had since the file was shown. The arrows and F7 wrap round from the last block to the first.
- While blocks are left, `Save and mark resolved` is a plain button; with none left it has the default button's accent, as it has today.

## Part 2: side by side

The switch `Text | Side by side` in the editor's bar changes the view; the choice is kept for the session.

```
 Current branch                         │ Incoming change
 ───────────────────────────────────────┼───────────────────────────────────────
   13  const timeout = 30;   [Take ▸]   │   13  const timeout = 60;   [◂ Take]
 ───────────────────────────────────────┴───────────────────────────────────────
 Result
   13  <<<<<<< HEAD
   14  const timeout = 30;
   …
```

- The two upper panes are read-only: the file as each side has it. The lower pane is the same editable text as the `Text` view, with the same drafts, the same saving and the same block actions.
- Each conflict block is marked in all three panes. `Take` beside a block in an upper pane does what `Take current branch` / `Take incoming change` does. Choosing a block in any pane scrolls the other two to it.
- A side that has no such file (deleted there) shows `Deleted on this side.`
- The view is offered only when the file can be shown as text within the size limit the diff already uses; otherwise the switch is disabled and says why. It loads the two sides when first opened for a file, and nothing before.
- When neither side can be shown as text (binary, too large, not UTF-8), the switch is disabled too, says why, and the editor shows the `Text` view; one side that cannot be shown says why in its pane.
- The sides are shown as stored in the index (no filter or line-ending conversion runs). A block is marked in a side only where it really is: its expected place is worked out from the result (the text between blocks taken as the side's own), and the block's lines for that side, with the result's lines just around the block, must be there; only when they are not is the side searched outward from that place, nearest first (a `\r` at a line's end ignored). A block whose place cannot be determined (not found, two places equally near, an empty part with no line around it) is not marked in that pane and has no `Take` there; its actions in the result still work. When the file is read again, the sides are read again; the marks are worked out again as the result is edited. A block resolved in the result is no longer a block: its mark and `Take` leave the upper panes, whose text stays. A part edited by hand in the result is not found, so it has no mark there.

## Part 3: a merge tool

When the person's Git settings name a merge tool (`merge.tool`), the editor's bar has `Open in TOOL`.

- It runs the person's tool on that one file through Git (`git mergetool`), without Git's question. While the tool is open the editor shows `Waiting for TOOL…` with `Stop`, and the app stays usable; no other write of the app runs in that repository until the tool closes.
- When the tool closes, the file and the conflict list are read again. What the tool resolved is resolved; what it left is left. Nothing is marked resolved by the app on the tool's behalf.
- `Stop` ends the tool the app started and changes nothing more.
- Unsaved edits in the editor: the app asks before opening the tool, since the tool will write the file: `The tool does not see your unsaved edits. If it resolves the file, they are lost.` When the tool resolves the file, the file is no longer conflicted and its editor closes, unsaved edits with it; `TOOL closed. Git marked FILE resolved.` is then the app's ordinary notice. When the tool leaves the file conflicted, the editor stays, edits and all, and its note says so.
- Not shown when no tool is set. No tool is ever chosen or installed by the app.

## Rules

- The project's security rules hold. A path from the interface is acted on only when it is byte for byte a path the core's fresh look lists as conflicted; paths go to Git after `--`. The tool's name comes from Git's settings, is checked against a strict shape (letters, digits, `.`, `_`, `-`; no leading `-`) and reaches Git as `--tool=NAME`; the interface never sends a command. The app runs only `git mergetool`; what that tool then runs is the person's own Git configuration, as when they type the command.
- The two sides' texts are read in-process from the index, bounded by the diff's size limit, and shown as plain text.
- The app stops only the tool process it started, by its process id.
- Speed: nothing new on launch, on a pointer move or on a graph frame; the editor's code and the side-by-side view load on first use only; block actions and the count are instant on a file at the size limit.
- Every write goes through the repository's write gate, as the editor's saves do today.

## Decided without the owner

- The side-by-side view is two sources above one result, not three columns. Cost: on a narrow window the upper panes are tight.
- Four block actions; no "take neither", no line-by-line picking inside a block. Cost: finer choices are made by typing.
- The merge tool button appears only when `merge.tool` is set. Cost: a person without that setting must set it in Git first.
- While the tool is open the repository takes no other write from the app. Cost: a forgotten tool window blocks commits until `Stop`.

## Anti-goals

A block action that changes text outside its block. A file marked resolved that the person did not resolve. A tool the app cannot stop. An editor that is slower to open than today.
