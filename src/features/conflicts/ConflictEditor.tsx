/**
 * Resolves one conflicted file: its text in an editor (CodeMirror, loaded on first use
 * through the diff editor's chunk), with conflict markers marked, and the ways out:
 * take one side whole, save, or save and mark resolved.
 *
 * Saving writes through `file_write` (atomic; the core keeps the path inside the
 * repository) and then, for "Save and mark resolved", `conflict_mark_resolved`. If the
 * write fails nothing is marked; if marking fails the file stays written and the
 * failure is shown. Text that still has conflict markers is marked resolved only after
 * the person confirms it (Git allows it). Every write goes through the repository's
 * write gate.
 *
 * Unsaved edits are never written without the person's action. Close asks before dropping
 * them; anything else that closes the editor (choosing another file or a commit, switching
 * tab) keeps them as a draft, restored when the file is opened again, unless the editor's
 * stop has ended (they go with it: a Skip or Abort confirmation names them) or the file is
 * no longer conflicted (they are dropped, and a notice says so). Taking a side over edits
 * asks first. While the editor has unsaved
 * edits they are registered in `drafts.ts`, so a Skip or Abort confirmation names them.
 *
 * The editor belongs to one stop of one operation: the working changes key it by the
 * path, the operation in progress and the stop number (`drafts.ts`), so after a
 * Continue, Skip or Abort, or when the operation changes, it is a new editor that reads
 * the file afresh. Within a stop the file is read again on every working-tree or index
 * change: an unedited editor shows the new content; one with unsaved edits keeps them,
 * says the file changed on disk, and Save asks before replacing the newer content.
 * Every save reads the file first and asks the same when it is not the text the editor
 * was loaded from. The write then carries the text of that read (`expected`): the core
 * writes nothing and answers `FileChanged` when the file is no longer exactly that, and
 * the editor keeps its text, says the file changed on disk and reads it again.
 *
 * A file the editor cannot show (binary, too large, not UTF-8, absent from the working
 * tree) still offers taking a side, and marking it resolved as the working tree has it.
 *
 * Block by block and side by side: the text editor, the line of actions above each
 * conflict block, the count and arrows (F7, Shift+F7), the working `Text | Side by side`
 * switch, the two sides' panes and their read all load with the editor's code
 * (`ConflictWorkbench.tsx`, in its chunk), not with the first screen; the bar keeps a place
 * for them. Until then, when that code cannot be loaded, and when the file cannot be shown
 * here, the switch is shown disabled and says why. With no marker line left (no block,
 * none in no block), `Save and mark resolved` is the default button; while any is left, of
 * any length the blocks are read in (`blocks.ts`), it asks first.
 *
 * A merge tool: `Open in TOOL` when Git's settings name one (`MergeToolButton.tsx`), in
 * the bar of both views.
 *
 * A file resolved automatically and not accepted shows, under the bar, what was kept from
 * which side, `Accept` and `Put the conflict back` (`autoResolve.tsx`, loaded then).
 */
import { Suspense, useEffect, useRef, useState } from "react";
import { commands, type ConflictSide, type OpKind, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { onRepoChanged } from "../../ipc/events";
import { confirm } from "../confirm/confirm";
import type { TextHandle } from "../diff/DiffEditor";
import { LazyWorkbench, loadedEditor, loadEditor } from "../diff/editorChunk";
import { FIRST_BAR } from "../layout/bars";
import { gatedWrite } from "../layout/gatedWrite";
import { runningWrite, useWriteInFlight } from "../layout/writeGate";
import { notifyError } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { busyText } from "../actions/types";
import { LazyAutoPanel, useAutoResolved } from "./autoState";
import { dropDraft, getDraft, savedEdits, setDraft, setLiveEdits, setSavedEdits, stopNumber } from "./drafts";
import { conflictLabels } from "./labels";
import { MergeToolButton } from "./MergeToolButton";
import { ViewSwitch } from "./ViewSwitch";

/** What the working changes give the editor of one conflicted file. */
type Props = {
  /** The repository the file is in. */
  repoId: RepoId;
  /** The conflicted file, repo-relative. */
  path: string;
  /** The operation in progress; null for conflicts from applying a stash. */
  op: OpKind | null;
  /** Closes the editor; called by Close (after its question when there are unsaved edits). */
  onClose: () => void;
  /**
   * Whether `path` is still conflicted, as last read. Asked when the editor goes away:
   * edits to a file that is no longer conflicted are dropped, and the person told.
   */
  isConflicted?: () => boolean;
};

/**
 * Where the editor is with the file: being read, read as text (`base`: the text on disk;
 * `initial`: what the editor starts with, a restored draft or `base`; `note`: a line for
 * the bar's note), or not shown here, with the core's reason.
 */
type Phase =
  | { k: "reading" }
  /** `version` changes when the file is shown afresh, so the editor starts over. */
  | { k: "text"; base: string; initial: string; note: string | null; version: number }
  | { k: "unreadable"; reason: string };

/**
 * The editor of `path`: its bar (the file's name, `unsaved edits`, `changed on disk`, the
 * view switch, disabled, while the workbench is not shown (the file being read or
 * unreadable, the editor's code loading or failed), `Open in TOOL`, the take buttons, Save,
 * `Save and mark resolved` or `Mark resolved as it is`, Close), automatic resolution's part
 * for a file resolved automatically, a note on the sides, and the text or side-by-side view
 * (`ConflictWorkbench.tsx`, once its code is in). It reads the file with `file_read` and
 * writes with `file_write`, `conflict_mark_resolved` and `conflict_take`, each through the
 * write gate (the merge tool button and automatic resolution's part send their own writes,
 * through the gate too). The file's path is shown through `oneLine` in the bar and its
 * title, the section's and the editor's labels, the `Reading …` line and tip, the notice of
 * dropped edits and the confirmations. The write labels hold it as it is and are shown
 * through `oneLine` (among them the disabled reasons, the running indicator and its Cancel
 * button, the busy notice and the merge tool button's tip).
 */
export function ConflictEditor({ repoId, path, op, onClose, isConflicted }: Props) {
  const [phase, setPhase] = useState<Phase>({ k: "reading" });
  const [editorCode, setEditorCode] = useState<"loading" | "ready" | "failed">(loadedEditor() ? "ready" : "loading");
  const [dirty, setDirty] = useState(false);
  // The file on disk is no longer the text the editor was loaded from.
  const [diskChanged, setDiskChanged] = useState(false);
  const running = useWriteInFlight(repoId);
  // What came of the last run of the merge tool, and the file's text it is about (null:
  // not known): it goes when the file is shown afresh with other text, or edited.
  const [toolNote, setToolNote] = useState<{ note: string; about: string | null } | null>(null);
  // The conflict blocks left in the text, and marker lines in no block, as the editor
  // reports them (null: not known).
  const [left, setLeft] = useState<{ blocks: number; unread: number } | null>(null);
  // Increases with every index change: the two sides are read from the index.
  const [indexChanges, setIndexChanges] = useState(0);
  // Where the editor's code puts its part of the bar.
  const [barSlot, setBarSlot] = useState<HTMLElement | null>(null);
  const editor = useRef<TextHandle>(null);
  const dirtyNow = useRef(false);
  const diskChangedNow = useRef(false);
  const alive = useRef(true);
  // Withdraws this editor's confirmations when it goes.
  const lifetime = useRef(new AbortController());
  // The file's text the editor was loaded from (or last saved).
  const baseNow = useRef("");
  // Increases with every read of the file and around every save: only the newest
  // read's answer is used, and none that may have started before a save ended.
  const readRequest = useRef(0);
  // Increases every time the file is shown afresh (loaded, reloaded): a save is bound
  // to the number at its click and abandoned once it changes.
  const loaded = useRef(0);
  // The saves under way; aborted by a reload, which withdraws their questions.
  const attempts = useRef(new Set<AbortController>());
  const stillConflicted = useRef(isConflicted);
  stillConflicted.current = isConflicted;
  // The stop this editor was opened in.
  const stop = useRef(stopNumber(repoId));
  const labels = conflictLabels(op);
  // Resolved automatically and not accepted: what was kept, Accept, Put the conflict back.
  const auto = useAutoResolved(repoId).some((f) => f.path === path);
  // The path as it is shown: it cannot add lines or reorder them.
  const shown = oneLine(path);

  function markDiskChanged(changed: boolean) {
    diskChangedNow.current = changed;
    setDiskChanged(changed);
  }

  /** Shows `text`, the file as on disk now, from scratch. */
  function load(text: string, note: string | null = null, initial = text) {
    // What the editor shows is no longer what any save under way was asked for.
    loaded.current++;
    for (const attempt of attempts.current) attempt.abort();
    attempts.current.clear();
    baseNow.current = text;
    markDiskChanged(false);
    setToolNote((was) => (was && was.about === text ? was : null));
    setPhase((was) => ({ k: "text", base: text, initial, note, version: was.k === "text" ? was.version + 1 : 0 }));
  }

  useEffect(() => {
    alive.current = true;
    const life = new AbortController();
    lifetime.current = life;
    const request = ++readRequest.current;
    commands.fileRead(repoId, path).then(
      (text) => {
        if (!alive.current || request !== readRequest.current) return;
        const draft = getDraft(repoId, path);
        if (!draft) return load(text);
        load(
          text,
          draft.base === text
            ? "Your unsaved edits are restored."
            : "Your unsaved edits are restored, but the file changed on disk since you made them: saving replaces what is on disk with them.",
          draft.text,
        );
        if (draft.base !== text) markDiskChanged(true);
      },
      (e) => alive.current && request === readRequest.current && setPhase({ k: "unreadable", reason: toCoreError(e).message }),
    );
    // The file changed on disk (Git, a terminal, another editor): read it again.
    const stopListening = onRepoChanged(repoId, (scopes) => {
      if (scopes.includes("Index")) setIndexChanges((n) => n + 1);
      if (scopes.includes("Worktree") || scopes.includes("Index")) reread();
    });
    return () => {
      alive.current = false;
      life.abort();
      stopListening();
      setLiveEdits(repoId, path, false);
    };
  }, [repoId, path]);

  /**
   * Reads the file again. Unedited, the editor shows it; with unsaved edits, their text
   * stays and the editor says the file changed on disk, and Save asks first.
   */
  function reread() {
    const request = ++readRequest.current;
    commands.fileRead(repoId, path).then(
      (text) => {
        if (!alive.current || request !== readRequest.current || text === baseNow.current) return;
        if (dirtyNow.current) markDiskChanged(true);
        else load(text);
      },
      // The file may be gone or unreadable now; the status says whether it is still
      // conflicted, and Save reads it again before writing.
      () => {},
    );
  }

  useEffect(() => {
    if (editorCode !== "loading") return;
    let current = true;
    loadEditor().then(
      () => current && setEditorCode("ready"),
      (e) => {
        console.error("could not load the editor", e);
        if (current) setEditorCode("failed");
      },
    );
    return () => {
      current = false;
    };
  }, [editorCode]);

  /** The editor went away: its unsaved edits become a draft, or are dropped, said so. */
  function keep(text: string) {
    // A stop that has ended took its edits with it, as its confirmation said.
    if (!dirtyNow.current || stopNumber(repoId) !== stop.current) return dropDraft(repoId, path);
    if (stillConflicted.current && !stillConflicted.current()) {
      dropDraft(repoId, path);
      notifyError({
        kind: "Internal",
        message: `Your unsaved edits to ${shown} were dropped: it no longer has a conflict to resolve.`,
        detail: null,
      });
      return;
    }
    setDraft(repoId, path, { base: baseNow.current, text });
  }

  function onDirty(d: boolean) {
    dirtyNow.current = d;
    setDirty(d);
    if (d) setToolNote(null);
    if (stopNumber(repoId) === stop.current) setLiveEdits(repoId, path, d);
  }

  /**
   * A confirmation bound to this editor's lifetime. One whose yes leads to a write (`writes`)
   * waits while another write of the repository runs; closing over unsaved edits writes
   * nothing and does not wait.
   */
  function ask(options: { title: string; body: string; action: string }, writes = true) {
    const life = lifetime.current;
    return confirm({ ...options, danger: true, signal: life.signal, repoId: writes ? repoId : undefined }).then(
      (yes) => yes && !life.signal.aborted && alive.current,
    );
  }

  /** The merge tool closed: `note` says what came of it, about the file as it is now. */
  function toolClosed(note: string) {
    commands.fileRead(repoId, path).then(
      (text) => alive.current && setToolNote({ note, about: text }),
      () => alive.current && setToolNote({ note, about: null }),
    );
  }

  function close() {
    if (!dirtyNow.current) return onClose();
    ask({
      title: `Discard your unsaved edits to ${shown}?`,
      body: `The editor closes and your unsaved edits to ${shown} are lost. The file on disk stays as it is, still conflicted.`,
      action: "Discard edits",
    }, false).then((yes) => {
      if (!yes) return;
      dirtyNow.current = false;
      dropDraft(repoId, path);
      onClose();
    });
  }

  /**
   * Saves the text in the editor, as one attempt bound to the editor as it was at the
   * click: its text, the file content it was loaded from, and the load number. If the
   * file is shown afresh at any later step (a reload while a question of this save is
   * open withdraws the question), the attempt is abandoned with a notice and nothing is
   * written or marked. Before writing, the file is read and compared with the content
   * captured at the click; a difference asks first, a failed read is shown and ends it.
   */
  function save(markResolved: boolean) {
    const text = editor.current?.text();
    if (text === undefined) return;
    const base = baseNow.current;
    const version = loaded.current;
    const attempt = new AbortController();
    const life = lifetime.current;
    const end = () => {
      attempts.current.delete(attempt);
      life.signal.removeEventListener("abort", follow);
    };
    const follow = () => attempt.abort();
    life.signal.addEventListener("abort", follow, { once: true });
    attempts.current.add(attempt);

    /** Whether the attempt still stands; says so when a reload ended it. */
    const current = () => {
      if (!alive.current || life.signal.aborted) return false;
      if (loaded.current === version && !attempt.signal.aborted) return true;
      notifyError({ kind: "Internal", message: "The file changed while you were saving. Nothing was written.", detail: null });
      return false;
    };
    const ask = (options: { title: string; body: string; action: string }) =>
      confirm({ ...options, danger: true, signal: attempt.signal, repoId }).then((yes) => (current() ? yes : false));

    // The file's text as read just before writing; the write is conditional on it.
    let expected: string | null = null;
    // The editor's code is in (the text came from it): the blocks' own marker test, so any
    // marker line counts, of any length, in a block or not.
    const markers =
      markResolved && (loadedEditor()?.hasMarkerLine(text) ?? true)
        ? ask({
            title: `Mark ${shown} resolved with conflict markers in it?`,
            body:
              `${shown} still has lines that look like conflict markers (<<<<<<<, =======, >>>>>>>). ` +
              `Marking it resolved records them as part of the file. Git allows it, but it is rarely what you want.`,
            action: "Mark resolved anyway",
          })
        : Promise.resolve(true);
    markers
      .then((yes) => {
        if (!yes) return false;
        // The file as on disk now, compared with what the editor was loaded from. The
        // write is conditional on exactly this text (`expected`): if anything changes the
        // file after this read, the core refuses the write as `FileChanged`.
        return commands.fileRead(repoId, path).then(
          (disk) => {
            if (!current()) return false;
            expected = disk;
            if (disk === base && !diskChangedNow.current) return true;
            markDiskChanged(true);
            return ask({
              title: `${shown} changed on disk. Replace it?`,
              body:
                `${shown} is no longer the text this editor was loaded from: something changed it since (Git, a terminal, ` +
                `another editor). Saving replaces the newer content on disk with the text in the editor; that newer content is lost.`,
              action: "Replace it",
            });
          },
          (e) => {
            if (alive.current) notifyError(toCoreError(e));
            return false;
          },
        );
      })
      .then((yes) => {
        if (!yes || !current()) return end();
        let written = false;
        let marked = false;
        let abandoned = false;
        let changedMeanwhile = false;
        readRequest.current++;
        gatedWrite(repoId, markResolved ? `Resolving ${path}` : `Saving ${path}`, async (opId) => {
          // The last moment before anything is sent.
          if (loaded.current !== version || attempt.signal.aborted) {
            abandoned = true;
            return;
          }
          try {
            await commands.fileWrite(repoId, path, text, expected, opId);
          } catch (e) {
            changedMeanwhile = toCoreError(e).kind === "FileChanged";
            throw e;
          }
          written = true;
          // Cancelled while the file was written: it is saved, but not marked resolved.
          if (markResolved && !runningWrite(repoId)?.cancelling) {
            await commands.conflictMarkResolved(repoId, path, opId);
            marked = true;
          }
        }).then((r) => {
          end();
          // Reads that may have started before the write ended are not used.
          readRequest.current++;
          if (abandoned) current();
          if (written) {
            baseNow.current = text;
            markDiskChanged(false);
            setSavedEdits(repoId, path, text);
            if (alive.current) editor.current?.saved(text);
          }
          // A mark skipped by a Cancel leaves the file saved and not resolved.
          if (r?.ok && marked) {
            setSavedEdits(repoId, path, null);
            dropDraft(repoId, path);
          }
          // Refused because the file changed after the check: the text stays in the editor
          // (the notice says so), the file is read again, and the next Save asks first.
          if (changedMeanwhile && alive.current) {
            markDiskChanged(true);
            reread();
          }
        });
      });
  }

  /**
   * Takes one side for the whole file. It asks first when that loses something: edits
   * made here, or (when the editor holds the file's text) content on disk that is not
   * what the editor read, such as the file resolved in another editor. The file is read
   * again for that; a failed read is shown and nothing is taken.
   */
  function take(side: ConflictSide) {
    const name = side === "Ours" ? labels.ours : labels.theirs;
    // Saved edits count, also after the file was changed further elsewhere; not over a file
    // that holds conflict markers again where the saved text had none (a new conflict).
    const kept = savedEdits(repoId, path);
    const marker = loadedEditor()?.hasMarkerLine;
    const conflictedAgain = kept !== undefined && phase.k === "text" && marker !== undefined && marker(baseNow.current) && !marker(kept);
    const edited = dirtyNow.current || (kept !== undefined && !conflictedAgain);
    const base = baseNow.current;
    const disk: Promise<"same" | "changed" | "failed"> =
      phase.k !== "text"
        ? Promise.resolve("same")
        : commands.fileRead(repoId, path).then(
            (now) => (now === base && !diskChangedNow.current ? "same" : "changed"),
            (e) => {
              if (alive.current) notifyError(toCoreError(e));
              return "failed";
            },
          );
    const check = disk.then((on) => {
      if (on === "failed" || !alive.current) return false;
      if (on === "changed") {
        return ask({
          title: `${shown} changed on disk. Replace it with “${oneLine(name)}”?`,
          body:
            `${shown} is no longer the text this editor read: something changed it since (Git, a terminal, another editor). ` +
            `Taking “${oneLine(name)}” replaces it, whole, and marks it resolved; what is on disk now is lost` +
            (edited ? `, and so are the edits you made to it here.` : "."),
          action: `Take ${name}`,
        });
      }
      if (!edited) return true;
      return ask({
        title: `Replace ${shown} with “${oneLine(name)}”?`,
        body: `${shown} becomes the “${oneLine(name)}” version, whole, and is marked resolved. The edits you made to it are lost.`,
        action: `Take ${name}`,
      });
    });
    check.then((yes) => {
      if (!yes) return;
      gatedWrite(repoId, `Taking “${name}” for ${path}`, (opId) => commands.conflictTake(repoId, path, side, opId)).then((r) => {
        if (!r?.ok) return;
        dirtyNow.current = false;
        setLiveEdits(repoId, path, false);
        setSavedEdits(repoId, path, null);
        dropDraft(repoId, path);
      });
    });
  }

  function markAsIs() {
    gatedWrite(repoId, `Resolving ${path}`, (opId) => commands.conflictMarkResolved(repoId, path, opId));
  }

  const busy = running !== null;
  const busyTitle = busyText(running) ?? undefined;
  const button = "rounded border border-border px-2 py-px hover:bg-raised disabled:opacity-50 disabled:hover:bg-transparent";
  const takeButtons = (
    <>
      <button className={button} disabled={busy} title={busyTitle} onClick={() => take("Ours")}>
        Take {labels.ours}
      </button>
      <button className={button} disabled={busy} title={busyTitle} onClick={() => take("Theirs")}>
        Take {labels.theirs}
      </button>
    </>
  );
  // Why the switch is shown disabled, while the editor's code is not there to run it.
  const switchReason =
    phase.k === "reading"
      ? `Reading ${shown}…`
      : phase.k === "unreadable"
        ? `${phase.reason} The two sides cannot be shown here.`
        : editorCode === "loading"
          ? "The editor is loading."
          : editorCode === "failed"
            ? "The editor could not be loaded."
            : null;
  const takeHelp = `Taking a side replaces the file with that side's version, whole, and marks it resolved (the file is deleted if that side deleted it).`;

  return (
    // Focusable, so focus can be put in it when it covers what had focus (`Workspace`).
    <section aria-label={`Resolve ${shown}`} tabIndex={-1} className="flex h-full min-h-0 flex-col outline-none">
      {/* A first bar, like the diff's: it sits in the same place, over the History section. */}
      <header style={{ height: FIRST_BAR }} className="flex shrink-0 items-center gap-2 border-b border-line bg-surface pr-1 pl-3 text-xs">
        <span className="truncate font-medium" title={shown}>
          {shown}
        </span>
        {dirty && <span className="shrink-0 text-warn">unsaved edits</span>}
        {diskChanged && <span className="shrink-0 text-danger">changed on disk</span>}
        <span ref={setBarSlot} className="ml-auto flex min-w-0 items-center gap-2" />
        {switchReason !== null && <ViewSwitch reason={switchReason} />}
        <span className="flex shrink-0 items-center gap-1">
          <MergeToolButton repoId={repoId} path={path} op={op} edited={() => dirtyNow.current} ask={ask} onNote={toolClosed} className={button} />
          {phase.k !== "reading" && takeButtons}
          {phase.k === "text" && (
            <>
              <button className={button} disabled={busy || !dirty} title={busyTitle} onClick={() => save(false)}>
                Save
              </button>
              <button
                className={left && left.blocks === 0 && left.unread === 0 ? `${button} border-accent text-accent` : button}
                disabled={busy || editorCode !== "ready"}
                title={busyTitle}
                onClick={() => save(true)}
              >
                Save and mark resolved
              </button>
            </>
          )}
          {phase.k === "unreadable" && (
            <button className={button} disabled={busy} title={busyTitle ?? "Stages what the working tree holds at this path now"} onClick={markAsIs}>
              Mark resolved as it is
            </button>
          )}
          <button aria-label="Close editor" className="rounded px-1.5 hover:bg-raised hover:text-fg" onClick={close}>
            ×
          </button>
        </span>
      </header>
      {auto && (
        <Suspense fallback={null}>
          <LazyAutoPanel repoId={repoId} path={path} op={op} />
        </Suspense>
      )}
      <p role="note" className="shrink-0 border-b border-line px-3 py-1 text-xs text-fg-muted">
        {phase.k === "unreadable" ? (
          <>
            <span className="select-text">{phase.reason}</span> It cannot be edited here. {takeHelp} “Mark resolved as it is” stages what the working tree
            holds at this path now (its deletion, if the file is gone).
          </>
        ) : auto ? (
          <>
            The file holds the automatic resolution, with no conflict markers. {takeHelp}
          </>
        ) : (
          <>
            Between <code>&lt;&lt;&lt;&lt;&lt;&lt;&lt;</code> and <code>=======</code>: {labels.ours}. Between{" "}
            <code>=======</code> and <code>&gt;&gt;&gt;&gt;&gt;&gt;&gt;</code>: {labels.theirs}. {takeHelp} If one side
            deleted the file, there are no markers: take the side you want.
          </>
        )}
        {toolNote && <span className="block">{toolNote.note}</span>}
        {phase.k === "text" && phase.note && <span className="block text-warn">{phase.note}</span>}
        {phase.k === "text" && diskChanged && !phase.note && (
          <span className="block text-danger">
            The file changed on disk since it was opened here. Your edits are kept; saving asks before it replaces the newer content.
          </span>
        )}
      </p>
      <div className="min-h-0 flex-1">
        {phase.k === "reading" && <p className="px-3 py-1 text-xs text-fg-muted">Reading {shown}…</p>}
        {phase.k === "text" && editorCode === "failed" && (
          <p className="px-3 py-1 text-xs text-fg-muted">The editor could not be loaded. Open the file again to retry.</p>
        )}
        {phase.k === "text" && editorCode === "ready" && (
          <Suspense fallback={null}>
            <LazyWorkbench
              key={phase.version}
              repoId={repoId}
              path={path}
              labels={labels}
              handle={editor}
              initial={phase.initial}
              base={phase.base}
              onDirty={onDirty}
              onUnmount={keep}
              bar={barSlot}
              onLeft={setLeft}
              indexChanges={indexChanges}
            />
          </Suspense>
        )}
      </div>
    </section>
  );
}
