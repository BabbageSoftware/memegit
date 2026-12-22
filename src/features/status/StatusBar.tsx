/**
 * The window's last line: the active branch with its ahead and behind counts on the
 * left, and on the right the receipt of the active repository's newest step (its main
 * command and its duration), a button that opens that step in the operation log. One line
 * of fixed height; not a live region, so commands are not announced.
 */
import { showStep } from "../layout/panelState";
import { oneLine, shortCommand, visibleText } from "../oplog/text";
import type { HeadState, RepoId, Refs_Serialize } from "../../ipc/bindings";
import { useSteps } from "../steps/store";
import { branchSpoken, branchText } from "./head";
import { middleCut, RECEIPT_MAX_CHARS, stepReceipt } from "./receipt";

export const STATUS_BAR_HEIGHT = "h-6";

export function StatusBar({ repoId, head, refs }: { repoId: RepoId | null; head: HeadState | null | undefined; refs: Refs_Serialize | null }) {
  const r = stepReceipt(useSteps(repoId));
  // The command as logged, or, for a step that ran none, its title as one line.
  const shown = r === null ? "" : r.command === null ? oneLine(r.title) : visibleText(r.command);
  const spoken = branchSpoken(head, refs);
  return (
    <footer
      aria-label="Status bar"
      className={`flex ${STATUS_BAR_HEIGHT} shrink-0 items-center gap-3 overflow-hidden border-t border-border bg-surface px-3 text-xs whitespace-nowrap`}
    >
      <span className="min-w-0 truncate text-fg-muted">
        {spoken === null ? (
          branchText(head, refs)
        ) : (
          <>
            <span aria-hidden="true">{branchText(head, refs)}</span>
            <span className="sr-only">{spoken}</span>
          </>
        )}
      </span>
      {r && repoId !== null && (
        <button
          type="button"
          className={`ml-auto min-w-0 font-mono ${r.failed ? "text-danger" : "text-fg-muted"}`}
          title={`${shown} · ${r.status}`}
          aria-label={`Last step: ${oneLine(r.title)}, ${r.status}. Show in the operation log.`}
          onClick={() => showStep(repoId, r.step)}
        >
          <bdi>{r.command === null ? middleCut(shown, RECEIPT_MAX_CHARS) : visibleText(middleCut(shortCommand(r.command), RECEIPT_MAX_CHARS))}</bdi> · {r.status}
        </button>
      )}
    </footer>
  );
}
