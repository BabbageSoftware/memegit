# Automatic conflict resolution

When a merge, rebase, cherry-pick or revert stops with conflicts, GitPerseus can resolve some of the
conflicted files for you.
It merges each file again by function, class and key, from the three versions Git kept.
A file is written only when every check passes; every other file is left as it is.
Nothing is accepted until you press **Accept** or **Accept all**.

Resolving conflicts by hand is described on [Conflicts](conflicts.md).

## When it runs

- When an operation you start in GitPerseus stops with conflicts, and the setting
  **Resolve conflicts automatically** is on, it runs at once.
  That includes a pull, and a new stop reached by **Continue** or **Skip**.
- Otherwise the line under the banner offers **Resolve automatically**.
  It is there when the setting is off, when the operation was started outside GitPerseus (in a
  terminal, say), or when the repository was opened already stopped.
  Its tip says: `Merges each conflicted file again by function, class and key where it safely
  can; nothing is accepted until you press Accept`.
- It runs once per stop.
  After a run that finished, **Resolve automatically** is no longer offered at that stop.
  After a run that was cancelled, it is offered again, also while files that run resolved are
  listed (see "Cancelling a run").
- Conflicts left by applying a stash are not resolved automatically: no operation is stopped,
  and the banner offers nothing for them.

A file you have unsaved edits to in the conflict editor, or saved from the editor and not yet
marked resolved, is not touched by a run.
If every conflicted file is like that, nothing runs.

When another change of the repository is still running at the stop, the automatic run does not
start, and **Resolve automatically** stays in the banner.

## The setting

**Settings** › **General** › **Conflicts** has the checkbox **Resolve conflicts automatically**.
It is on by default.
Under it:

`When a merge, rebase, cherry-pick, revert or pull you start here stops with conflicts, each file
whose two sides changed different functions, classes or keys is merged again and written, in the
languages it knows, where that is safe. Nothing is accepted until you press Accept or Accept
all.`

The setting is read at each stop.
Turning it off does not stop **Resolve automatically** from working when you press it.

## What you see

### Under the banner

A line under the operation's banner says what the run did:

- `2 of 5 files were resolved automatically. Look at them, then accept.`
  With one file: `1 of 5 files was resolved automatically. Look at it, then accept.`
- `None of the conflicted files could be resolved automatically.` (not after a run that was
  cancelled)
- **Accept all**, when at least one file can be accepted with it (see below).
- **Resolve automatically**, while no run was made at this stop and nothing is listed as
  resolved, and after a run that was cancelled.
- A folded list, `Why 1 file was left` or `Why 3 files were left`.
  Open it to see each file left and why, one line each, for example
  `src/app.ts: Files of this kind are not merged here.`
  It shows at most 20 files, then `and 4 more` (with the count).

When there is nothing to say or to press, the line is not shown.

The operation log gets one line per run, for example
`Resolved 2 of 5 conflicted files automatically; none is accepted yet.`
For a run that was cancelled:
`Resolved 2 of 5 conflicted files automatically before the run was cancelled; none is accepted
yet.`

### In the list of conflicted files

A file resolved automatically and not accepted is still under **Conflicted** in the working
changes.
Its row says `resolved automatically, not accepted`.
A file with a part to check (see below) says `resolved automatically, check it`.
`unsaved edits` takes the place of either when you left its editor with unsaved edits.

### In the conflict editor

Click the file to open it.
The editor shows the file as it was written, with no conflict markers.
Under the editor's bar:

- `Resolved automatically, not accepted yet. Look at the result, then accept it or put the
  conflict back.`
- What was kept from which side, for example
  `Kept both: function “parse” (current branch), function “render” (incoming change).`
  The side words are those of the banner (for a rebase, `branch being rebased onto` and
  `your commit`).
  A thing one side removed reads `removed function “old”`; a rename reads
  `function “a” renamed to “b”`.
  A data file merged by its keys reads `the whole file`.
  At most 20 things are named, then `, and 3 more` (with the count).
  When nothing is named: `Kept the changes of both sides.`
- For each part to check: `Check: Both sides changed parts of Store that sit side by side. Check
  that they still fit together.` (with the part's name).
- **Accept** and **Put the conflict back**.

The note under it says: `The file holds the automatic resolution, with no conflict markers.`
followed by how taking a side works.

## Look at a file before you accept it

1. Click the file under **Conflicted**.
2. Read the text in the editor, and the line that says what was kept.
3. Choose **Side by side** to see each side's version above the result.
4. Press **Accept**, or **Put the conflict back**.

Read an accepted result as you would read any merge: the checks prove that both sides' lines are
there and that the file parses, not that the program still works.

If you change the file and save it, it becomes an ordinary conflicted file.
Its row loses the mark, the editor loses **Accept** and **Put the conflict back**, and you finish
it with **Save and mark resolved**.

## Accept

Accepting marks the file resolved: Git stages the file as it is on disk, as **Save and mark
resolved** does.
GitPerseus accepts a file only while it holds exactly what was written, at the conflict it was
written for.

### Accept one file

Press **Accept** in the file's editor.
Its tip says `Marks this file resolved as it is on disk, if it still holds what was resolved`.

With unsaved edits in the editor, GitPerseus asks first: `Accept src/app.ts as it is on disk?`
(with the file's name), `It will be accepted as it is on disk. Your unsaved edits to src/app.ts
in the conflict editor are not part of it and will be dropped.`
Press **Accept** to go ahead.

### Accept all

Press **Accept all** under the banner.
It always asks first, for example `Accept the 2 files resolved automatically?` (one file:
`Accept the file resolved automatically?`).
The body names the files: `These will be accepted as they are on disk: a.ts and b.json.`
At most five names are given, then `, and 3 more` (with the count).
With unsaved edits to any of them in the conflict editor, the question adds that those edits
are not part of the files and will be dropped.
Press **Accept all** to go ahead.

**Accept all** leaves out a file with a part to check.
The question says so: `Left to accept on its own, since both sides changed parts that sit side by
side: store.ts.`
Open such a file and press **Accept** in its editor.

### When a file is not accepted

A file that changed since it was resolved is not accepted, and nothing is staged for it.
A notice names the files, one sentence per kind:

- `a.ts was not accepted. The file changed since it was resolved automatically. Open it and check
  it.` (several: `a.ts and b.ts were not accepted. The files changed since they were resolved
  automatically. Open them and check them.`)
- `a.ts was not accepted. The file is no longer in conflict.` (several: `… were not accepted. The
  files are no longer in conflict.`)
- `a.ts could not be accepted.`, with the reason in the notice's details.

When some files were accepted, the notice begins with `Accepted b.ts.` (with the names).

An accept can be undone with ⌘Z (Ctrl+Z on Windows and Linux), as **Save and mark resolved** can, also while the operation is
stopped (see [Undo](undo.md)).
The file is then conflicted again and keeps the resolved text.
While it still holds exactly what was written, it is marked as resolved automatically again, and
its editor offers **Accept** and **Put the conflict back** again: GitPerseus keeps the copy of its
earlier content until the stop ends.
The same holds for a file you mark resolved yourself, and for a side you take.
When the file holds your own edits, it is not marked as resolved automatically after the undo,
and neither **Accept** nor **Put the conflict back** is offered.

## Put the conflict back

**Put the conflict back** gives the file back what it held before it was resolved
automatically, conflict markers included.
Its tip says `Gives the file back what it held before it was resolved automatically, with its
conflict markers`.
The file stays conflicted, and you resolve it by hand.

- With unsaved edits in the editor, GitPerseus asks first: `Put the conflict back in src/app.ts?`,
  `src/app.ts gets back what it held before it was resolved automatically, with its conflict
  markers. Your unsaved edits to it in the conflict editor are kept there, and the editor says the
  file changed on disk.`
- When the file changed on disk after the list was last read, GitPerseus asks: `src/app.ts changed
  since it was resolved automatically. Put the conflict back anyway?`, `src/app.ts gets back what
  it held before it was resolved automatically, with its conflict markers. Your changes to it
  since then will be lost.`

Press **Put the conflict back** to go ahead.

**Put the conflict back** is offered while the file is conflicted and holds exactly what was
written.
Once the file is accepted, changed on disk or resolved another way, the button goes.
When an accept is undone, it comes back (see [Accept](#accept)).

## Which files it resolves

### Languages

A file is tried only when its name ends in one of these:

| Kind | Endings |
| --- | --- |
| TypeScript | `.ts`, `.mts`, `.cts`, `.tsx` |
| JavaScript | `.js`, `.jsx`, `.mjs`, `.cjs` |
| Python | `.py`, `.pyi` |
| Go | `.go` |
| Rust | `.rs` |
| Java | `.java` |
| JSON | `.json` |
| TOML | `.toml` |

A file with any other ending is left with `Files of this kind are not merged here.` (YAML,
Markdown, CSS and C among them), unless a rule below gives another reason.
A JSON file with comments does not parse as JSON, so it is left.
Vue, Svelte (`.svelte`, and names such as `.svelte.ts` and `.svelte.js`), Haskell and ERB files
are left with `Files of this kind merge better line by line.`

Lock files and generated files are left with `This file is generated.`:

- by name: `package-lock.json`, `npm-shrinkwrap.json`, `yarn.lock`, `pnpm-lock.yaml`,
  `Cargo.lock`, `Gemfile.lock`, `poetry.lock`, `composer.lock`, `go.sum`, and names ending in
  `.min.js`, `.min.css`, `.pb.go` or `_pb2.py`;
- by a mark: `@generated` or `DO NOT EDIT` in the first five lines of a version;
- by your Git settings: the `linguist-generated` attribute.

### Kinds of change

A file is a candidate only when both sides changed it, or both added it.
These changes can be resolved, when every check passes:

- each side adds a different function or method (Rust functions, TypeScript and Python class
  methods, for example);
- each side adds a different import (`import` lines, Rust `use` lines);
- each side changes different lines of one function;
- each side changes a different property of one object, even neighbouring ones;
- each side adds a different key to a JSON file (`package.json` dependencies, say) or to a TOML
  table (`Cargo.toml` dependencies, say).

These are left for you:

- both sides changed the same lines differently;
- both sides added a function, method or key with the same name and different content;
- both sides added a different file at the same path;
- both sides changed the same list, the same parameter list, the same `match` or `switch`, or
  added statements at the same place;
- one side deleted or renamed what the other changed;
- one side changed only whitespace or indentation (`One side changed only whitespace.`);
- both sides changed an enum, or both changed a struct, union or class in a file that holds a
  `#[repr(…)]` attribute (`Both sides changed an enum or the layout of a type.`);
- both sides added a member with the same value to one parent, such as two Python enum members
  or two constants of one Go `const` block given the same number
  (`Both sides added a member with the same value.`);
- a version nests too deep to merge safely (`The file nests too deeply to merge here.`): more
  than 256 brackets, a line indented by more than 512 spaces or tabs, or more than 1,024 levels
  in its syntax. Chains such as `a + b + c + …`, `a.b.c…` or `!!!a` nest in the syntax without
  brackets, so a very long one counts too, and so does one written inside a string or a comment
  when the merge reads it as code. Ordinary files stay far below these limits; the deepest file
  found among some 23,000 real ones is 361 levels deep;
- reading a version takes too long (`The file takes too long to merge here.`): its three
  versions take more than 2 seconds to read. Ordinary files take a small fraction of that.

A file is also left when Git does not write it as stored or does not merge it as text, or when
it was changed after the conflict.
The reasons are in the next section.

## Why a file was left

The list under the banner gives one of these sentences for each file left:

| Sentence | What it means |
| --- | --- |
| `The file is too large to merge here.` | A version is over 300 KiB. |
| `The file is not text.` | A version is binary or not UTF-8. |
| `Files of this kind are not merged here.` | Its name is not one of the endings above. |
| `Files of this kind merge better line by line.` | A Vue, Svelte, Haskell or ERB file. |
| `This file is generated.` | A lock file or a generated file (see above). |
| `This file could not be resolved automatically.` | The merge found a conflict, warned about its result, or could not keep both sides' text. |
| `The file has a line that reads as a conflict marker.` | A version, or the result, has a line of seven or more `<`, `=`, `>` or `\|` at its start, alone or followed by a space or a tab. |
| `The line endings or the end of the file could not be kept.` | The result would not keep the line endings, the byte order mark or the last line break of the file on disk. |
| `A version of the file does not parse.` | One side, or the result, has a syntax error. |
| `One side changed only whitespace.` | See above. |
| `Both sides changed an enum or the layout of a type.` | See above. |
| `The result would not keep every change from both sides.` | A line one side added or removed would be missing, or a line would be doubled or new. |
| `Both sides added a member with the same value.` | See above. |
| `The file nests too deeply to merge here.` | More than 256 brackets deep, a line indented by more than 512 spaces or tabs, or more than 1,024 levels deep in its syntax (a very long chain such as `a + b + …` counts, also inside a string or a comment). |
| `The file takes too long to merge here.` | Reading its three versions takes more than 2 seconds. |
| `The file could not be read as its language.` | The merge stopped unexpectedly on this file. |
| `The merge could not be started for this file.` | The computer could not start the merge (it was out of resources). |
| `The run ran out of time.` | The run reached its time limit of 5 seconds. |
| `Git converts this file when it writes it (line endings, encoding or a filter).` | Your Git settings change the file between what Git stores and what is on disk. |
| `Git does not merge this file as text.` | Your Git attributes give the file a merge driver, `-merge`, `binary`, `-text` or `-diff`. |
| `The file was changed after the conflict.` | The file no longer holds what Git's merge left at the stop. |
| `Git’s attributes file is in conflict. Resolve it first.` | A `.gitattributes` file is conflicted, so no file is tried. |
| `Automatic resolution needs Git 2.43 or newer.` | See "What it needs". |
| `It was not changed on both sides.` | One side deleted the file, for example. |
| `It is not a regular file.` | A version is a symbolic link or a submodule, or the file on disk is not a regular file GitPerseus can read (missing, a link, inside a linked folder, or larger than 8 MiB). |
| `It changed while it was being resolved.` | Something else wrote the file during the run; it is left as it is. |
| `The run reached its limit of files.` | A run tries at most 200 files. |
| `The file is read-only.` | The file is not replaced. |
| `Cancelled before this file was resolved.` | The run was cancelled before this file was written; it is left as it is. See "Cancelling a run". |
| `Something failed; it is left as Git wrote it.` | See "If something goes wrong". |

Two of these, `Git’s attributes file is in conflict. Resolve it first.` and `Automatic
resolution needs Git 2.43 or newer.`, concern the whole run, but the list repeats the sentence
for each file.

## Cancelling a run

While a run is going, the left end of the status bar shows it, with a **Cancel** button.
Pressing it ends the run:

- The files resolved before the cancel stay written and listed, as after any run.
- The file the run was on and every file after it are not written; each is listed with
  `Cancelled before this file was resolved.`
- A notice says `Automatic resolution was cancelled.`
  When files were resolved before the cancel, it adds the count, for example
  `Automatic resolution was cancelled. 1 of 3 files was resolved automatically.`
  A file that failed before the cancel is named in the notice's details, with what failed.
- **Resolve automatically** is offered again at that stop, also while files resolved before the
  cancel are listed.
  A new run leaves those files as they are, while they still hold what was written, and tries
  the others.

A cancel that comes after the last file has nothing left to stop: the run is told as one that
finished.

## What it needs

Git 2.43 or newer.
GitPerseus itself runs with Git 2.35 or newer.
With an older Git, from the first file that reaches Git's own merge, every file is left with
`Automatic resolution needs Git 2.43 or newer.`

## Limits

- It never accepts a file for you.
  A resolved file stays conflicted, and **Continue** stays disabled, until you accept it or
  resolve it another way.
- It looks at one file at a time and does not build or run your code.
  Two changes that each parse can still break the program together.
- A part to check (`Check: …`) is where both sides changed members side by side, such as two
  methods of one class.
  They are merged, but read them before you accept.
- The rule about members with the same value also leaves some correct merges, for example two
  Python enum members that both use `auto()`, or two fields that both start at `None` or `0`
  under one parent.
- That rule does not see every way to write a value: `2.0` and `2`, `1 << 1` and `2`, or `2u8`
  and `2` count as different values.
- The check that both sides' lines are kept counts lines, not where they are.
  Blank lines, spaces at the end of a line and one comma at the end of a line are not counted.
- A run tries at most 200 files and starts no new file after 5 seconds.
  The files it did not reach are left.
- Between **Accept**'s check and Git staging the file there is a short moment; a save made by
  another editor in that moment is what Git stages.
- After the last file is accepted, the keyboard focus can be on **Continue**.
  Pressing Enter then continues the operation.
- When an operation of a tab you are not looking at is ended outside GitPerseus and a new one of
  the same kind stops there, the tab can still count the old run.
  **Resolve automatically** is then not offered.

## If something goes wrong

- `Automatic resolution failed for a.ts; it is left as Git wrote it.` (several: `…; they are left
  as Git wrote them.`)
  Something failed while reading or writing the file; the notice's details say what.
  The file is left as it was. Resolve it by hand.
- `The list of files resolved automatically could not be read.`, with **Read again**.
  Until the list can be read, no file shows as resolved and nothing can be accepted from it.
  Press **Read again**.
- `The conflict tools could not be loaded.`
  The banner's line and the editor's panel do not show.
  They are loaded again the next time they are needed, for example when you come back to the tab
  or at the next stop.
- `Git’s attributes file is in conflict. Resolve it first.`
  Resolve the conflicted `.gitattributes` by hand and mark it resolved.
  Resolve the other files of this stop by hand too: a run is made once per stop.
- `Conflicts are resolved automatically only while a merge, rebase, cherry-pick or revert is
  stopped.`
  The operation ended (outside GitPerseus, perhaps) before the run.
- `"src/app.ts" was not resolved automatically, so there is no conflict to put back.`
  The file was resolved another way, or the conflict changed.
- `"src/app.ts" cannot be put back: its content from before it was resolved automatically was not
  found.`
  The copy GitPerseus kept is gone. Take a side, or edit the file by hand.

GitPerseus keeps the copies it needs to put a conflict back in the repository's Git folder.
It removes a file's copy when it is put back.
An accepted file, a file marked resolved in GitPerseus, and a file you took a side for keep their
copies until the stop ends, so that undoing the accept, the mark or the side taken can offer
**Put the conflict back** again while the file holds exactly what was written.
Once a continue, skip or abort you start in GitPerseus has left the stop, every copy of that stop
is removed; so is it after a commit or any other action in GitPerseus that ends the operation or
moves it to another stop.
A file resolved with the merge tool or outside GitPerseus keeps its copy until then.
After an operation ended outside GitPerseus, or moved to another stop there, they go the next time
a run starts, or after the next continue, skip, abort or other step in GitPerseus (see
[Undo](undo.md)).
Some actions do not count, among them staging and unstaging, taking a side, marking resolved
(Accept included), the merge tool, saving in the conflict editor, and putting a conflict back.
