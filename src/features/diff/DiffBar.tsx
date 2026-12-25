/**
 * The bar over an open diff, one for the commit details and the working changes: a first
 * bar (`FIRST_BAR` tall on `surface`, a `line` under it) with the file's path (through
 * `oneLine`: it cannot add lines or reorder them), then the
 * sentence saying what is compared, and `Close diff` at the right.
 */
import type { KeyboardEvent } from "react";
import { FIRST_BAR } from "../layout/bars";
import { topLayer } from "../layout/layers";
import { oneLine } from "../oplog/text";

/**
 * What a panel tells the workspace the centre shows, from one place in the panel: a diff
 * or the conflict editor (`waiting: null`), or a remembered file still being restored
 * (`waiting`: its path), with `close`, which closes it or gives up the restore; or
 * `null` for nothing.
 */
export type CentreShown = { close: () => void; waiting: string | null } | null;

/** What a panel hands the bar over its open diff. */
type Props = {
  /** The file's path, shown through `oneLine` as text and as its tip. */
  path: string;
  /** What is compared, or that it is loading; absent when there is nothing to say. */
  sentence?: string;
  /** `Close diff` was pressed. */
  onClose: () => void;
};

/** The bar: the path, the sentence (muted, cut first when room is short) and `Close diff`. */
export function DiffBar({ path, sentence, onClose }: Props) {
  return (
    <div
      style={{ height: FIRST_BAR }}
      className="flex shrink-0 items-center gap-2 border-b border-line bg-surface pr-1 pl-3 text-xs whitespace-nowrap"
    >
      <span title={oneLine(path)} className="min-w-0 truncate text-fg">
        {oneLine(path)}
      </span>
      {sentence && <span className="min-w-0 shrink-[3] truncate text-fg-muted">{sentence}</span>}
      <button
        aria-label="Close diff"
        data-diff-close=""
        className="ml-auto shrink-0 rounded px-1.5 text-fg-muted hover:bg-raised hover:text-fg"
        onClick={onClose}
      >
        ×
      </button>
    </div>
  );
}

/**
 * Escape pressed in a diff closes it, unless the editor used the key or a layer (dialog,
 * confirmation, prompt) is open: a layer takes its keys first and marks them used.
 */
export function closeOnEscape(e: KeyboardEvent<HTMLElement>, close: () => void): void {
  if (e.key !== "Escape" || e.isDefaultPrevented() || topLayer() !== null) return;
  e.preventDefault();
  close();
}
