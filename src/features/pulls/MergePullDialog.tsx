/**
 * Merging a pull request on GitHub: `Merge #N into BASE on GitHub?`, the
 * title, a choice of `Create a merge commit` / `Squash and merge` / `Rebase and merge`
 * (only those the repository allows, the first chosen), and the button `Merge #N`.
 * Mounted while open only.
 *
 * It sends the head commit id the list showed, so a pull request that moved since is
 * refused by the core (`#N changed on GitHub. Refresh and look again.`). A draft or a
 * blocked one has the button disabled with the reason. The merge cannot be undone and the
 * dialog says so. Like every dialog that cannot be undone, focus starts on Cancel, Enter is
 * not a default for the merge, and a press of `Merge #N` counts only once the dialog is
 * armed (a held key or a double click as it opens sends nothing); Escape cancels. After
 * the request, whatever its outcome, the list and the chips are asked again; a refusal is
 * the usual notice with the core's sentence; a merge done gives a notice with `Fetch`,
 * which runs the toolbar's fetch. Nothing local is changed. The title is shown here only:
 * never in a notice.
 */
import { useId, useRef, useState } from "react";
import { commands, type MergeMethod, type PullItem_Serialize as PullItem } from "../../ipc/bindings";
import { busyText } from "../actions/types";
import { Modal } from "../layout/Modal";
import { useWriteInFlight } from "../layout/writeGate";
import { notifyInfo } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { write } from "../refs/actions";
import { fetchRepo } from "../remotes/ops";
import { refreshList } from "./listStore";
import type { PullsHost } from "./PullsSection";
import { refreshPulls } from "./store";

/** The words of each merge method's choice. */
export const METHOD_WORDS: Record<MergeMethod, string> = {
  Merge: "Create a merge commit",
  Squash: "Squash and merge",
  Rebase: "Rebase and merge",
};

/** Why `Merge #N` is disabled for a draft. */
export const DRAFT_REASON = "This is a draft";
/** Why it is disabled when the core says checks block it. */
export const CHECKS_FAILED = "Checks have failed";
/** Why it is disabled when the core says a review blocks it. */
export const CHANGES_REQUESTED = "Changes were requested";
/** Said in every merge dialog: GitHub's merge has no undo. */
export const FINAL = "This cannot be undone.";
/** Why it is disabled when the repository allows none of the three methods. */
export const NO_METHOD = "The repository on GitHub allows no merge method.";

/** `Merge #N into BASE on GitHub?` (without a base kept: `Merge #N on GitHub?`). */
export const mergeQuestion = (n: number, base: string | null) => (base === null ? `Merge #${n} on GitHub?` : `Merge #${n} into ${oneLine(base)} on GitHub?`);
/** The merge button: `Merge #N`. */
export const mergeButton = (n: number) => `Merge #${n}`;
/** The notice after a merge; no title in it. */
export const merged = (n: number, base: string | null) => (base === null ? `Merged #${n} on GitHub.` : `Merged #${n} into ${oneLine(base)} on GitHub.`);
/** The action of the notice after a merge: runs the toolbar's fetch. */
export const FETCH = "Fetch";

/**
 * Why `Merge #N` is disabled for `item`, or null: a draft first; then, when it is blocked,
 * why the core says it is (the checks, when both hold).
 */
export function mergeReason(item: PullItem): string | null {
  if (item.draft) return DRAFT_REASON;
  if (item.blocked_by === "Checks") return CHECKS_FAILED;
  if (item.blocked_by === "Review") return CHANGES_REQUESTED;
  return null;
}

/** What the merge dialog is opened with. */
type Props = {
  /** The panel owner's workbench and the repository's name (for the fetch after a merge). */
  host: PullsHost;
  /** The pull request, as the list showed it: its head commit id is what is sent. */
  item: PullItem;
  /** The merge methods the repository allows, in the dialog's order. */
  methods: MergeMethod[];
  /** Closes the dialog: Cancel, Escape, or after the request whatever its outcome. */
  onClose: () => void;
};

export default MergePullDialog;

/** The dialog for merging `item` on GitHub; see the header. */
export function MergePullDialog({ host, item, methods, onClose }: Props) {
  const { bench, name } = host;
  const repoId = bench.repoId;
  const n = item.number;
  const [method, setMethod] = useState<MergeMethod | null>(methods[0] ?? null);
  const [sending, setSending] = useState(false);
  const cancel = useRef<HTMLButtonElement>(null);
  const titleId = useId();
  const busy = busyText(useWriteInFlight(repoId));
  // Why the button is disabled, said with it: the pull request's reason, else no method allowed.
  const reason = mergeReason(item) ?? (method === null ? NO_METHOD : null);
  const reasonId = useId();
  const disabled = reason !== null || busy !== null || sending;

  function send(armed: () => boolean) {
    if (disabled || method === null || !armed()) return;
    setSending(true);
    const base = item.base;
    write(bench, `Merging #${n} on GitHub`, (opId) => commands.prMerge(repoId, n, method, item.head_oid, opId)).then((r) => {
      refreshList(repoId);
      refreshPulls(repoId);
      if (r?.ok) {
        notifyInfo(merged(n, base), {
          label: FETCH,
          repoId,
          run: (dismiss) => {
            dismiss();
            void fetchRepo(repoId, name);
          },
        });
      }
      onClose();
    });
  }

  return (
    <Modal
      rank="dialog"
      initialFocus={() => cancel.current}
      onEscape={() => !sending && onClose()}
    >
      {({ armed }) => (
        <div
          role="dialog"
          aria-modal="true"
          aria-labelledby={titleId}
          className="flex max-h-full w-full max-w-lg flex-col gap-3 overflow-y-auto rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
        >
          <h2 id={titleId} className="font-semibold break-words">
            {mergeQuestion(n, item.base)}
          </h2>
          <p className="truncate" title={oneLine(item.title)}>
            {oneLine(item.title)}
          </p>
          <fieldset className="flex flex-col gap-1" disabled={sending}>
            <legend className="sr-only">Merge method</legend>
            {methods.map((m) => (
              <label key={m} className="flex items-center gap-2 self-start">
                <input type="radio" name={`merge-${titleId}`} checked={method === m} onChange={() => setMethod(m)} />
                <span>{METHOD_WORDS[m]}</span>
              </label>
            ))}
          </fieldset>
          <p className="text-xs text-fg-muted">{FINAL}</p>
          {reason !== null && (
            <p id={reasonId} className="text-xs text-danger">
              {reason}
            </p>
          )}
          {busy && <p className="text-xs text-fg-muted">{busy}.</p>}
          <div className="flex justify-end gap-2">
            <button ref={cancel} type="button" disabled={sending} className="rounded border border-border px-3 py-1 hover:bg-surface disabled:text-fg-muted" onClick={onClose}>
              Cancel
            </button>
            <button
              type="button"
              disabled={disabled}
              title={reason ?? undefined}
              aria-describedby={reason === null ? undefined : reasonId}
              onClick={() => send(armed)}
              className="rounded border border-accent px-3 py-1 font-medium text-accent hover:bg-surface disabled:border-border disabled:text-fg-muted disabled:hover:bg-transparent"
            >
              {mergeButton(n)}
            </button>
          </div>
        </div>
      )}
    </Modal>
  );
}
