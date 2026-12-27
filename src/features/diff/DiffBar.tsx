/**
 * The bar over an open diff, one for the commit details and the working changes: a first
 * bar (`FIRST_BAR` tall on `surface`, a `line` under it) with the file's path (through
 * `oneLine`: it cannot add lines or reorder them), then the
 * sentence saying what is compared, the `Blame` switch when the diff offers it, and
 * `Close diff` at the right. With `onFileHistory` the bar has a context menu (right click,
 * or the context-menu key or Shift+F10 on the path) with `File history`.
 */
import { useState, type KeyboardEvent, type MouseEvent } from "react";
import type { RepoId } from "../../ipc/bindings";
import { FIRST_BAR } from "../layout/bars";
import { topLayer } from "../layout/layers";
import { Menu } from "../menu/Menu";
import { oneLine } from "../oplog/text";
import { toggleBlame, useBlameOn } from "./blameStore";

/** The file a diff shows, for the palette's file history and blame: its path, and the commit it is of (null: the working tree or the index). */
export type OpenFile = { path: string; from: string | null };

/**
 * What a panel tells the workspace the centre shows, from one place in the panel: a diff
 * or the conflict editor (`waiting: null`), or a remembered file still being restored
 * (`waiting`: its path), with `close`, which closes it or gives up the restore, and `file`,
 * which reads the file the diff shows now (null for the conflict editor and a restore; read
 * when asked, so choosing another file tells the workspace nothing new); or `null` for nothing.
 */
export type CentreShown = { close: () => void; waiting: string | null; file?: () => OpenFile | null } | null;

/** What a panel hands the bar over its open diff. */
type Props = {
  /** The file's path, shown through `oneLine` as text and as its tip. */
  path: string;
  /** What is compared, or that it is loading; absent when there is nothing to say. */
  sentence?: string;
  /** `Close diff` was pressed. */
  onClose: () => void;
  /** The repository whose Blame switch the bar shows; no switch when absent. */
  blameRepo?: RepoId;
  /** Why this diff cannot be blamed (the switch is then disabled, with this as its tip); null when it can. */
  blameRefused?: string | null;
  /** Opens the file's history: the bar's context menu offers it. */
  onFileHistory?: () => void;
};

/** The bar: the path, the sentence (muted, cut first when room is short), Blame and `Close diff`. */
export function DiffBar({ path, sentence, onClose, blameRepo, blameRefused = null, onFileHistory }: Props) {
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  const blameOn = useBlameOn(blameRepo ?? null);
  return (
    <div
      style={{ height: FIRST_BAR }}
      className="flex shrink-0 items-center gap-2 border-b border-line bg-surface pr-1 pl-3 text-xs whitespace-nowrap"
      onContextMenu={
        onFileHistory &&
        ((e: MouseEvent) => {
          e.preventDefault();
          setMenu({ x: e.clientX, y: e.clientY });
        })
      }
    >
      <span
        title={oneLine(path)}
        tabIndex={onFileHistory ? 0 : undefined}
        className="min-w-0 truncate text-fg outline-none focus-visible:underline"
        onKeyDown={
          onFileHistory &&
          ((e: KeyboardEvent<HTMLSpanElement>) => {
            if (e.key !== "ContextMenu" && !(e.key === "F10" && e.shiftKey)) return;
            e.preventDefault();
            const box = e.currentTarget.getBoundingClientRect();
            setMenu({ x: box.left + 24, y: box.bottom });
          })
        }
      >
        {oneLine(path)}
      </span>
      {sentence && <span className="min-w-0 shrink-[3] truncate text-fg-muted">{sentence}</span>}
      {blameRepo !== undefined && (
        <button
          aria-pressed={blameOn && blameRefused === null}
          disabled={blameRefused !== null}
          title={blameRefused ?? (blameOn ? "Hide who changed each line" : "Show who changed each line, and when")}
          className="ml-auto shrink-0 rounded border border-border px-2 py-px text-fg-muted hover:bg-raised hover:text-fg disabled:opacity-50 disabled:hover:bg-transparent aria-pressed:bg-raised aria-pressed:text-fg"
          onClick={() => toggleBlame(blameRepo)}
        >
          Blame
        </button>
      )}
      {menu && onFileHistory && (
        <Menu label={`File ${oneLine(path)}`} x={menu.x} y={menu.y} items={[{ label: "File history", onSelect: onFileHistory }]} onClose={() => setMenu(null)} />
      )}
      <button
        aria-label="Close diff"
        data-diff-close=""
        className={`${blameRepo !== undefined ? "" : "ml-auto "}shrink-0 rounded px-1.5 text-fg-muted hover:bg-raised hover:text-fg`}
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
