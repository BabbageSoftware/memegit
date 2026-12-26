/**
 * The commit message, as a one-line summary and a description, and the Commit button,
 * with Amend. Commit needs something staged and a summary that is not blank; amending
 * needs only the summary, so the last commit can be reworded. What is sent is the
 * summary, and a blank line and the description when it is not blank (`joinMessage`).
 * Turning Amend on fills an empty box with the last commit's message, split into the
 * two fields (`splitMessage`), and so is a text of several lines pasted into the summary
 * while the description is empty. A failed commit keeps both fields and shows the core's
 * error as a notice (the write gate's reporting; a refusing hook's output, redacted, is in its
 * detail). A counter shows what is left of 72 characters in the summary; nothing is
 * refused.
 *
 * The draft is kept per repository, as its two fields, while its tab is open, so it
 * survives choosing a commit in the graph or switching tabs. When a commit is undone, its
 * message comes back here, split, if both fields are blank; anything already written
 * stays.
 *
 * Keys: Return in the summary (outside an input method's composition) moves to the
 * description; no shortcut commits. The commit is sent only by the Commit button (a click, or
 * Space or Return while the button has focus), through the panel's write (the repository's
 * write gate).
 */
import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { commands, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { FIELD_FOCUS } from "../layout/bars";
import { notifyError } from "../oplog/Notice";
import { joinMessage, splitMessage } from "./message";
import { onChangesRequest } from "./requests";
import { tellCommitted } from "../working/committed";

/** The summary's length Git's tools show in full; past it the counter turns red. */
const SUMMARY_LIMIT = 72;

/**
 * The two fields, and the whole message last put into them (amend's, an undone
 * commit's) with how it was split: while the fields still hold exactly that split, the
 * message is sent as it was, so an amend that changes nothing changes nothing.
 */
type Draft = { summary: string; description: string; original?: { message: string; summary: string; description: string } };
/** A box with nothing written. */
const EMPTY: Draft = { summary: "", description: "" };

/** Each open tab's draft, kept outside React so it survives the box unmounting. */
const drafts = new Map<RepoId, Draft>();

/** Forgets repository `id`'s draft message: its tab has closed. */
export function forgetCommitDraft(id: RepoId): void {
  drafts.delete(id);
}

/** Nothing is written in either field. */
const isEmpty = (d: Draft) => d.summary.trim() === "" && d.description.trim() === "";

/** The commit box's props. */
type Props = {
  /** The repository committed to; its draft is the one shown. */
  repoId: RepoId;
  /** Something is staged. */
  hasStaged: boolean;
  /** Why a write is under way (the write gate's reason), or null: nothing else is sent until it ends. */
  busy: string | null;
  /** Runs a write unless one is under way; resolves whether it ran and succeeded. */
  write: (op: (opId: string) => Promise<unknown>) => Promise<boolean>;
};

/**
 * The commit box of `repoId`'s working changes: Amend, the summary with its counter, the
 * description and the Commit (or Amend) button, disabled while `busy` (its tip then the
 * reason), with a blank summary, or with nothing staged and Amend off.
 */
export function CommitBox({ repoId, hasStaged, busy, write }: Props) {
  const [draft, setDraftState] = useState<Draft>(() => drafts.get(repoId) ?? EMPTY);
  const [amend, setAmend] = useState(false);
  // The last-message request in flight; a late answer after Amend was turned off, or
  // turned on again, is dropped.
  const amendRequest = useRef(0);
  const draftNow = useRef(draft);
  const amendNow = useRef(amend);
  amendNow.current = amend;
  const summaryBox = useRef<HTMLInputElement>(null);
  const descriptionBox = useRef<HTMLTextAreaElement>(null);
  // Where the caret goes once a split paste is rendered: where the pasted text ended.
  const caret = useRef<{ box: HTMLInputElement | HTMLTextAreaElement | null; at: number } | null>(null);
  useLayoutEffect(() => {
    const c = caret.current;
    if (c === null) return;
    caret.current = null;
    c.box?.focus();
    c.box?.setSelectionRange(c.at, c.at);
  });
  const tooLongId = useId();

  // The palette's Commit… moves focus to the summary; Amend last commit… turns Amend on
  // (never off: it says "amend"), then moves focus there.
  useEffect(
    () =>
      onChangesRequest(repoId, ["focusMessage", "amend"], (r) => {
        if (r.kind === "amend" && !amendNow.current) toggleAmend(true);
        summaryBox.current?.focus();
      }),
    [repoId],
  );

  useEffect(
    () =>
      onChangesRequest(repoId, ["undoneMessage"], (r) => {
        if (r.kind === "undoneMessage" && isEmpty(draftNow.current)) putMessage(r.message);
      }),
    [repoId],
  );

  function setDraft(next: Draft) {
    drafts.set(repoId, next);
    draftNow.current = next;
    setDraftState(next);
  }

  /** Puts whole message `message` into the box, split, and remembers it as it was. */
  function putMessage(message: string) {
    const split = splitMessage(message);
    setDraft({ ...split, original: { message, ...split } });
  }

  function toggleAmend(on: boolean) {
    amendNow.current = on;
    setAmend(on);
    const request = ++amendRequest.current;
    if (!on) return;
    const stale = () => request !== amendRequest.current;
    commands.refsList(repoId).then(
      (refs) => {
        if (stale()) return;
        const head = refs.head;
        const oid =
          "Detached" in head && head.Detached !== undefined
            ? head.Detached
            : "Branch" in head && head.Branch !== undefined
              ? refs.locals.find((b) => b.name === head.Branch)?.oid
              : undefined;
        if (!oid) {
          setAmend(false);
          notifyError({ kind: "Internal", message: "There is no commit to amend yet.", detail: null });
          return;
        }
        return commands.commitDetails(repoId, oid).then((details) => {
          if (!stale() && isEmpty(draftNow.current)) putMessage(details.message);
        });
      },
    ).then(undefined, (e) => notifyError(toCoreError(e)));
  }

  function commit() {
    const sent = draft;
    const o = sent.original;
    const message =
      o && o.summary === sent.summary && o.description === sent.description ? o.message : joinMessage(sent.summary, sent.description);
    // The new commit's id is told on success: the working row takes HEAD from it, reading no references.
    write((opId) => commands.commit(repoId, message, amend, opId).then((oid) => (tellCommitted(repoId, oid), oid))).then((ok) => {
      if (!ok) return;
      const now = draftNow.current;
      if (now.summary === sent.summary && now.description === sent.description) setDraft(EMPTY);
      amendRequest.current++;
      setAmend(false);
    });
  }

  const blank = draft.summary.trim() === "";
  const disabled = busy !== null || blank || (!amend && !hasStaged);
  const left = SUMMARY_LIMIT - draft.summary.length;
  return (
    <div className="flex shrink-0 flex-col gap-1.5 border-t border-line p-2">
      <label className="flex items-center gap-1.5 text-xs text-fg-muted">
        <input type="checkbox" checked={amend} onChange={(e) => toggleAmend(e.target.checked)} className="accent-accent" />
        Amend last commit
      </label>
      <div className="relative">
        <input
          ref={summaryBox}
          type="text"
          aria-label="Commit summary"
          aria-describedby={left < 0 ? tooLongId : undefined}
          placeholder="Summary"
          value={draft.summary}
          spellCheck
          onChange={(e) => setDraft({ ...draftNow.current, summary: e.target.value })}
          onPaste={(e) => {
            // A text of several lines would land on one line here (WebKit turns its line
            // breaks into spaces): with the description empty, it is split as an arriving
            // message is. Otherwise the paste is the browser's.
            const text = e.clipboardData.getData("text/plain");
            if (!/[\r\n]/.test(text) || draftNow.current.description !== "") return;
            e.preventDefault();
            const field = e.currentTarget;
            const at = field.selectionStart ?? field.value.length;
            const to = field.selectionEnd ?? at;
            const tail = field.value.slice(to);
            const whole = field.value.slice(0, at) + text.replace(/\r\n?/g, "\n") + tail;
            const split = splitMessage(whole);
            // What followed the selection ends the last line: the caret goes just before it.
            const [box, line] = split.description !== "" ? [descriptionBox.current, split.description] : [summaryBox.current, split.summary];
            caret.current = { box, at: Math.max(0, line.length - tail.trimEnd().length) };
            setDraft({ ...draftNow.current, ...split });
          }}
          onKeyDown={(e) => {
            // Enter moves on to the description; no key in this field commits.
            if (e.key !== "Enter" || e.nativeEvent.isComposing) return;
            e.preventDefault();
            descriptionBox.current?.focus();
          }}
          className={`w-full rounded border border-border bg-raised py-1 pr-9 pl-2 text-fg placeholder:text-fg-muted ${FIELD_FOCUS}`}
        />
        <span
          aria-hidden="true"
          className={`pointer-events-none absolute inset-y-0 right-2 flex items-center text-xs tabular-nums ${left < 0 ? "text-danger" : "text-fg-muted"}`}
        >
          {left}
        </span>
        {left < 0 && (
          <span id={tooLongId} className="sr-only">
            The summary is longer than {SUMMARY_LIMIT} characters.
          </span>
        )}
      </div>
      <textarea
        ref={descriptionBox}
        aria-label="Commit description"
        placeholder="Description"
        rows={2}
        value={draft.description}
        spellCheck
        onChange={(e) => setDraft({ ...draftNow.current, description: e.target.value })}
        className={`resize-y rounded border border-border bg-raised px-2 py-1 text-fg placeholder:text-fg-muted ${FIELD_FOCUS}`}
      />
      <button
        disabled={disabled}
        title={busy ?? (!amend && !hasStaged ? "Stage changes first" : blank ? "Write a message first" : undefined)}
        onClick={commit}
        className="w-full rounded bg-accent py-1.5 font-semibold text-bg hover:brightness-110 disabled:opacity-50 disabled:hover:brightness-100"
      >
        {amend ? "Amend" : "Commit"}
      </button>
    </div>
  );
}
