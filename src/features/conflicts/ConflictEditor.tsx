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
 * Unsaved edits are never written without the person's action and never lost silently:
 * Close asks before dropping them; anything else that closes the editor (choosing
 * another file or a commit, switching tab) keeps them as a draft, restored when the file
 * is opened again. Taking a side over edits asks first.
 *
 * A file the editor cannot show (binary, too large, not UTF-8, absent from the working
 * tree) still offers taking a side, and marking it resolved as the working tree has it.
 */
import { Suspense, useEffect, useRef, useState } from "react";
import { commands, type ConflictSide, type OpKind, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { refreshStatus } from "../changes/statusStore";
import { confirm } from "../confirm/confirm";
import type { TextHandle } from "../diff/DiffEditor";
import { LazyTextEditor, loadedEditor, loadEditor } from "../diff/editorChunk";
import { runWrite, useWriteInFlight } from "../layout/writeGate";
import { notifyError } from "../oplog/Notice";
import { discardEpoch, dropDraft, getDraft, setDraft } from "./drafts";
import { conflictLabels } from "./labels";

type Props = {
  repoId: RepoId;
  /** The conflicted file, repo-relative. */
  path: string;
  /** The operation in progress; null for conflicts from applying a stash. */
  op: OpKind | null;
  onClose: () => void;
  /**
   * Whether `path` is still conflicted, as last read. Asked when the editor goes away:
   * edits to a file that is no longer conflicted are dropped, and the person told.
   */
  isConflicted?: () => boolean;
};

type Phase =
  | { k: "reading" }
  | { k: "text"; base: string; initial: string; note: string | null }
  | { k: "unreadable"; reason: string };

/** A line that looks like a conflict marker. */
const MARKER = /^(<{7}|={7}|>{7}|\|{7})(\s|$)/m;

/** Edits saved here and not yet resolved: taking a side over them asks first. */
const savedEdits = new Set<string>();

export function ConflictEditor({ repoId, path, op, onClose, isConflicted }: Props) {
  const [phase, setPhase] = useState<Phase>({ k: "reading" });
  const [editorCode, setEditorCode] = useState<"loading" | "ready" | "failed">(loadedEditor() ? "ready" : "loading");
  const [dirty, setDirty] = useState(false);
  const running = useWriteInFlight(repoId);
  const editor = useRef<TextHandle>(null);
  const dirtyNow = useRef(false);
  const alive = useRef(true);
  // Withdraws this editor's confirmations when it goes.
  const lifetime = useRef(new AbortController());
  const baseNow = useRef("");
  const stillConflicted = useRef(isConflicted);
  stillConflicted.current = isConflicted;
  const labels = conflictLabels(op);
  const key = `${repoId}\u0000${path}`;

  useEffect(() => {
    alive.current = true;
    const life = new AbortController();
    lifetime.current = life;
    let current = true;
    commands.fileRead(repoId, path).then(
      (text) => {
        if (!current) return;
        baseNow.current = text;
        const draft = getDraft(repoId, path);
        if (!draft) return setPhase({ k: "text", base: text, initial: text, note: null });
        setPhase({
          k: "text",
          base: text,
          initial: draft.text,
          note:
            draft.base === text
              ? "Your unsaved edits are restored."
              : "Your unsaved edits are restored, but the file changed on disk since you made them: saving replaces what is on disk with them.",
        });
      },
      (e) => current && setPhase({ k: "unreadable", reason: toCoreError(e).message }),
    );
    return () => {
      current = false;
      alive.current = false;
      life.abort();
    };
  }, [repoId, path]);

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

  const epoch = useRef(discardEpoch(repoId));

  /** The editor went away: its unsaved edits become a draft, or are dropped, said so. */
  function keep(text: string) {
    if (!dirtyNow.current || discardEpoch(repoId) !== epoch.current) return dropDraft(repoId, path);
    if (stillConflicted.current && !stillConflicted.current()) {
      dropDraft(repoId, path);
      notifyError({
        kind: "Internal",
        message: `Your unsaved edits to ${path} were dropped: it no longer has a conflict to resolve.`,
        detail: null,
      });
      return;
    }
    setDraft(repoId, path, { base: baseNow.current, text });
  }

  function onDirty(d: boolean) {
    dirtyNow.current = d;
    setDirty(d);
  }

  function ask(options: { title: string; body: string; action: string }) {
    const life = lifetime.current;
    return confirm({ ...options, danger: true, signal: life.signal }).then((yes) => yes && !life.signal.aborted && alive.current);
  }

  function close() {
    if (!dirtyNow.current) return onClose();
    ask({
      title: `Discard your unsaved edits to ${path}?`,
      body: `The editor closes and your unsaved edits to ${path} are lost. The file on disk stays as it is, still conflicted.`,
      action: "Discard edits",
    }).then((yes) => {
      if (!yes) return;
      dirtyNow.current = false;
      dropDraft(repoId, path);
      onClose();
    });
  }

  function save(markResolved: boolean) {
    const text = editor.current?.text();
    if (text === undefined) return;
    const check =
      markResolved && MARKER.test(text)
        ? ask({
            title: `Mark ${path} resolved with conflict markers in it?`,
            body:
              `${path} still has lines that look like conflict markers (<<<<<<<, =======, >>>>>>>). ` +
              `Marking it resolved records them as part of the file. Git allows it, but it is rarely what you want.`,
            action: "Mark resolved anyway",
          })
        : Promise.resolve(true);
    check.then((yes) => {
      if (!yes) return;
      let written = false;
      runWrite(repoId, markResolved ? `Resolving ${path}` : `Saving ${path}`, async () => {
        await commands.fileWrite(repoId, path, text);
        written = true;
        if (markResolved) await commands.conflictMarkResolved(repoId, path);
      }).then((r) => {
        if (r === null) notifyError({ kind: "Busy", message: "Another change is still running. Save again when it has finished.", detail: null });
        if (written) {
          baseNow.current = text;
          savedEdits.add(key);
          if (alive.current) editor.current?.saved(text);
        }
        if (r && !r.ok) notifyError(r.error);
        if (r?.ok && markResolved) {
          savedEdits.delete(key);
          dropDraft(repoId, path);
        }
        refreshStatus(repoId);
      });
    });
  }

  function take(side: ConflictSide) {
    const name = side === "Ours" ? labels.ours : labels.theirs;
    const edited = dirtyNow.current || savedEdits.has(key);
    const check = edited
      ? ask({
          title: `Replace ${path} with “${name}”?`,
          body: `${path} becomes the “${name}” version, whole, and is marked resolved. The edits you made to it are lost.`,
          action: `Take ${name}`,
        })
      : Promise.resolve(true);
    check.then((yes) => {
      if (!yes) return;
      runWrite(repoId, `Taking “${name}” for ${path}`, () => commands.conflictTake(repoId, path, side)).then((r) => {
        if (r === null) notifyError({ kind: "Busy", message: "Another change is still running. Try again when it has finished.", detail: null });
        else if (!r.ok) notifyError(r.error);
        else {
          dirtyNow.current = false;
          savedEdits.delete(key);
          dropDraft(repoId, path);
        }
        refreshStatus(repoId);
      });
    });
  }

  function markAsIs() {
    runWrite(repoId, `Resolving ${path}`, () => commands.conflictMarkResolved(repoId, path)).then((r) => {
      if (r === null) notifyError({ kind: "Busy", message: "Another change is still running. Try again when it has finished.", detail: null });
      else if (!r.ok) notifyError(r.error);
      refreshStatus(repoId);
    });
  }

  const busy = running !== null;
  const busyTitle = busy ? `Wait for “${running}” to finish` : undefined;
  const button = "rounded border border-border px-2 py-px hover:bg-surface disabled:opacity-50 disabled:hover:bg-transparent";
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
  const takeHelp = `Taking a side replaces the file with that side's version, whole, and marks it resolved (the file is deleted if that side deleted it).`;

  return (
    <section aria-label={`Resolve ${path}`} className="flex h-full min-h-0 flex-col">
      <header className="flex h-7 shrink-0 items-center gap-2 border-b border-border bg-surface pr-1 pl-3 text-xs">
        <span className="truncate font-medium" title={path}>
          {path}
        </span>
        {dirty && <span className="shrink-0 text-accent">unsaved edits</span>}
        <span className="ml-auto flex shrink-0 items-center gap-1">
          {phase.k !== "reading" && takeButtons}
          {phase.k === "text" && (
            <>
              <button className={button} disabled={busy || !dirty} title={busyTitle} onClick={() => save(false)}>
                Save
              </button>
              <button
                className={`${button} border-accent text-accent`}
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
          <button aria-label="Close editor" className="rounded px-1.5 hover:bg-bg hover:text-fg" onClick={close}>
            ×
          </button>
        </span>
      </header>
      <p role="note" className="shrink-0 border-b border-border px-3 py-1 text-xs text-fg-muted">
        {phase.k === "unreadable" ? (
          <>
            {phase.reason} It cannot be edited here. {takeHelp} “Mark resolved as it is” stages what the working tree
            holds at this path now (its deletion, if the file is gone).
          </>
        ) : (
          <>
            Between <code>&lt;&lt;&lt;&lt;&lt;&lt;&lt;</code> and <code>=======</code>: {labels.ours}. Between{" "}
            <code>=======</code> and <code>&gt;&gt;&gt;&gt;&gt;&gt;&gt;</code>: {labels.theirs}. {takeHelp} If one side
            deleted the file, there are no markers: take the side you want.
          </>
        )}
        {phase.k === "text" && phase.note && <span className="block text-accent">{phase.note}</span>}
      </p>
      <div className="min-h-0 flex-1">
        {phase.k === "reading" && <p className="px-3 py-1 text-xs text-fg-muted">Reading {path}…</p>}
        {phase.k === "text" && editorCode === "failed" && (
          <p className="px-3 py-1 text-xs text-fg-muted">The editor could not be loaded. Open the file again to retry.</p>
        )}
        {phase.k === "text" && editorCode === "ready" && (
          <Suspense fallback={null}>
            <LazyTextEditor
              handle={editor}
              initial={phase.initial}
              base={phase.base}
              label={`Resolve ${path}`}
              onDirty={onDirty}
              onUnmount={keep}
            />
          </Suspense>
        )}
      </div>
    </section>
  );
}
