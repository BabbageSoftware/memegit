/**
 * The window's last line: the active branch with its ahead and behind counts on the
 * left, and on the right the receipt of the last Git command, a button that opens it in
 * the operation log. One line of fixed height; not a live region, so commands are not
 * announced.
 */
import { showLogEntry } from "../layout/panelState";
import { entryStatus, shortCommand, visibleText } from "../oplog/text";
import type { HeadState, Refs_Serialize } from "../../ipc/bindings";
import { branchSpoken, branchText } from "./head";
import { middleCut, RECEIPT_MAX_CHARS, useLastReceipt } from "./receipt";

export const STATUS_BAR_HEIGHT = "h-6";

export function StatusBar({ head, refs }: { head: HeadState | null | undefined; refs: Refs_Serialize | null }) {
  const e = useLastReceipt();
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
      {e && (
        <button
          type="button"
          className={`ml-auto min-w-0 font-mono ${e.exit_code === 0 ? "text-fg-muted" : "text-danger"}`}
          title={`${visibleText(e.command)} · ${entryStatus(e)}`}
          aria-label={`Last command: ${visibleText(e.command)}, ${entryStatus(e)}. Show in the operation log.`}
          onClick={() => showLogEntry(e.seq)}
        >
          <bdi>{visibleText(middleCut(shortCommand(e.command), RECEIPT_MAX_CHARS))}</bdi> · {entryStatus(e)}
        </button>
      )}
    </footer>
  );
}
