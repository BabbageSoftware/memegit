/**
 * The commit message and the Commit button, with Amend. Commit needs something staged
 * and a message that is not blank; amending needs only the message, so the last commit
 * can be reworded. Turning Amend on fills an empty message box with the last commit's
 * message. A failed commit keeps the message and shows Git's output as a notice.
 *
 * The draft message is kept per repository while its tab is open, so it survives
 * choosing a commit in the graph or switching tabs. When a commit is undone, its message
 * comes back here if the box is empty; a message already written stays.
 */
import { useEffect, useRef, useState } from "react";
import { commands, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { notifyError } from "../oplog/Notice";
import { onChangesRequest } from "./requests";

const drafts = new Map<RepoId, string>();

/** Forgets repository `id`'s draft message: its tab has closed. */
export function forgetCommitDraft(id: RepoId): void {
  drafts.delete(id);
}

type Props = {
  repoId: RepoId;
  /** Something is staged. */
  hasStaged: boolean;
  /** A write is under way: nothing else is sent until it ends. */
  busy: boolean;
  /** Runs a write unless one is under way; resolves whether it ran and succeeded. */
  write: (op: (opId: string) => Promise<unknown>) => Promise<boolean>;
};

export function CommitBox({ repoId, hasStaged, busy, write }: Props) {
  const [message, setMessageState] = useState(() => drafts.get(repoId) ?? "");
  const [amend, setAmend] = useState(false);
  // The last-message request in flight; a late answer after Amend was turned off, or
  // turned on again, is dropped.
  const amendRequest = useRef(0);
  const messageNow = useRef(message);
  const amendNow = useRef(amend);
  amendNow.current = amend;
  const box = useRef<HTMLTextAreaElement>(null);

  // The palette's Commit… moves focus to the message; Amend last commit… turns Amend on
  // (never off: it says "amend"), then moves focus there.
  useEffect(
    () =>
      onChangesRequest(repoId, ["focusMessage", "amend"], (r) => {
        if (r.kind === "amend" && !amendNow.current) toggleAmend(true);
        box.current?.focus();
      }),
    [repoId],
  );

  useEffect(
    () =>
      onChangesRequest(repoId, ["undoneMessage"], (r) => {
        if (r.kind === "undoneMessage" && messageNow.current.trim() === "") setMessage(r.message);
      }),
    [repoId],
  );

  function setMessage(text: string) {
    drafts.set(repoId, text);
    messageNow.current = text;
    setMessageState(text);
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
          if (!stale() && messageNow.current.trim() === "") setMessage(details.message);
        });
      },
    ).then(undefined, (e) => notifyError(toCoreError(e)));
  }

  function commit() {
    const sent = message;
    write((opId) => commands.commit(repoId, sent, amend, opId)).then((ok) => {
      if (!ok) return;
      if (messageNow.current === sent) setMessage("");
      amendRequest.current++;
      setAmend(false);
    });
  }

  const blank = message.trim() === "";
  const disabled = busy || blank || (!amend && !hasStaged);
  return (
    <div className="flex shrink-0 flex-col gap-2 border-t border-border p-3">
      <textarea
        ref={box}
        aria-label="Commit message"
        placeholder="Commit message"
        rows={3}
        value={message}
        spellCheck
        onChange={(e) => setMessage(e.target.value)}
        className="min-h-16 resize-y rounded border border-border bg-bg px-2 py-1 font-mono text-xs text-fg outline-none placeholder:text-fg-muted focus:border-accent"
      />
      <div className="flex items-center justify-between gap-2 text-xs">
        <label className="flex items-center gap-1.5 text-fg-muted">
          <input type="checkbox" checked={amend} onChange={(e) => toggleAmend(e.target.checked)} className="accent-accent" />
          Amend last commit
        </label>
        <button
          disabled={disabled}
          title={!amend && !hasStaged ? "Stage changes first" : blank ? "Write a message first" : undefined}
          onClick={commit}
          className="rounded border border-accent px-3 py-1 font-medium text-accent hover:bg-surface disabled:border-border disabled:text-fg-muted disabled:hover:bg-transparent"
        >
          {amend ? "Amend" : "Commit"}
        </button>
      </div>
    </div>
  );
}
