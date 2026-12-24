/**
 * The conflict editor's text, block by block and side by side. Loaded with the editor's
 * code, in its chunk (`diff/chunk.ts`), never with the first screen: the conflict editor
 * keeps a place in its bar (`bar`) and this puts its part there.
 *
 * - The text editor (`TextEditor`, the same one in both views, so switching views loses
 *   nothing, not even its undo), with a line of actions above each conflict block.
 * - In the bar: `N of M conflicts left` (or `No conflicts left`; `M` is the most blocks
 *   the text has had since the file was shown), the arrows, and `Text | Side by side`.
 *   When marker lines are in no block, it says so after the count. F7 and Shift+F7, in
 *   the editor's section, move to the next and previous block.
 * - Side by side: the file as each side has it, read from the index (`conflict_sides`)
 *   when the view is first opened for this text and never before, in two read-only panes
 *   above the text. The conflict editor makes this afresh whenever it reads the file
 *   again, so the sides are read again then too. The choice of view is kept for the
 *   session (`conflictView.ts`); the view is not offered when neither side can be shown.
 */
import { useEffect, useRef, useState, type Ref } from "react";
import { createPortal } from "react-dom";
import { commands, type ConflictSides, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { TextEditor, type TextHandle } from "../diff/DiffEditor";
import { SidePanes } from "../diff/SidePane";
import type { Block } from "./blocks";
import { conflictView, setConflictView } from "./conflictView";

type Props = {
  repoId: RepoId;
  path: string;
  labels: { ours: string; theirs: string };
  handle: Ref<TextHandle>;
  initial: string;
  base: string;
  onDirty: (dirty: boolean) => void;
  onUnmount: (text: string) => void;
  /** The place in the conflict editor's bar for the count, the arrows and the switch. */
  bar: HTMLElement | null;
  /** How many blocks are left, whenever that changes. */
  onLeft: (left: number) => void;
};

type Sides = { k: "idle" } | { k: "loading" } | { k: "ready"; sides: ConflictSides } | { k: "failed"; reason: string };
type Chosen = { index: number; from: string; seq: number };

const BUTTON = "rounded border border-border px-2 py-px hover:bg-raised disabled:opacity-50 disabled:hover:bg-transparent";

/** How long after the last edit the panes' marks are worked out again. */
const RELOCATE_MS = 150;

export function ConflictWorkbench({ repoId, path, labels, handle, initial, base, onDirty, onUnmount, bar, onLeft }: Props) {
  const editor = useRef<TextHandle | null>(null);
  const [blocks, setBlocks] = useState<readonly Block[] | null>(null);
  const [unread, setUnread] = useState(0);
  const [total, setTotal] = useState(0);
  const [view, setView] = useState(conflictView);
  const [sides, setSides] = useState<Sides>({ k: "idle" });
  const [chosen, setChosen] = useState<Chosen | null>(null);
  // Changes with the text (shortly after the last edit) while the panes are shown.
  const [revision, setRevision] = useState(0);
  const relocate = useRef<ReturnType<typeof setTimeout> | null>(null);
  const alive = useRef(true);
  const showingSides = useRef(false);

  // The editor's handle is the conflict editor's too (it saves through it).
  function setHandle(h: TextHandle | null) {
    editor.current = h;
    if (typeof handle === "function") handle(h);
    else if (handle) (handle as { current: TextHandle | null }).current = h;
  }

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      if (relocate.current) clearTimeout(relocate.current);
    };
  }, []);

  // F7 and Shift+F7 anywhere in the conflict editor's section (the bar's).
  const section = bar?.closest("section");
  useEffect(() => {
    if (!section) return;
    const keys = (e: KeyboardEvent) => {
      if (e.key !== "F7" || e.metaKey || e.ctrlKey || e.altKey) return;
      e.preventDefault();
      editor.current?.moveToBlock(e.shiftKey ? -1 : 1);
    };
    section.addEventListener("keydown", keys);
    return () => section.removeEventListener("keydown", keys);
  }, [section]);

  const shown = sides.k === "ready" ? [sides.sides.ours, sides.sides.theirs] : [];
  const notOffered =
    shown.length > 0 && shown.every((s) => s !== "Absent" && s.CannotShow !== undefined)
      ? `Neither side can be shown as text. ${(shown[0] as { CannotShow: string }).CannotShow}`
      : null;
  const sideBySide = view === "side" && notOffered === null;
  showingSides.current = sideBySide;

  useEffect(() => {
    if (!sideBySide || sides.k !== "idle") return;
    setSides({ k: "loading" });
    commands.conflictSides(repoId, path).then(
      (read) => alive.current && setSides({ k: "ready", sides: read }),
      (e) => alive.current && setSides({ k: "failed", reason: toCoreError(e).message }),
    );
  }, [sideBySide, sides.k, repoId, path]);

  function changed(dirty: boolean) {
    onDirty(dirty);
    if (!showingSides.current) return;
    if (relocate.current) clearTimeout(relocate.current);
    relocate.current = setTimeout(() => alive.current && setRevision((r) => r + 1), RELOCATE_MS);
  }

  function found(next: readonly Block[], markers: number) {
    setBlocks(next);
    setUnread(markers);
    setTotal((t) => Math.max(t, next.length));
    onLeft(next.length);
  }

  function choose(index: number, from: string) {
    if (index >= 0) setChosen((was) => ({ index, from, seq: (was?.seq ?? 0) + 1 }));
  }

  function pick(next: "text" | "side") {
    setConflictView(next);
    setView(next);
  }

  const left = blocks?.length ?? 0;
  const count = blocks === null || total === 0 ? null : left === 0 ? "No conflicts left" : `${left} of ${total} ${total === 1 ? "conflict" : "conflicts"} left`;
  const barPart = (
    <>
      {count !== null && <span aria-live="polite">{count}</span>}
      {unread > 0 && <span className="min-w-0 truncate text-warn">Some conflict markers cannot be read as blocks. Resolve them by hand.</span>}
      {count !== null && (
        <span className="flex shrink-0 items-center gap-1">
          <button className={BUTTON} aria-label="Previous conflict" title="Previous conflict (Shift+F7)" disabled={left === 0} onClick={() => editor.current?.moveToBlock(-1)}>
            ↑
          </button>
          <button className={BUTTON} aria-label="Next conflict" title="Next conflict (F7)" disabled={left === 0} onClick={() => editor.current?.moveToBlock(1)}>
            ↓
          </button>
        </span>
      )}
      <ViewSwitch side={sideBySide} reason={notOffered} onPick={pick} />
    </>
  );

  return (
    <div className="flex h-full min-h-0 flex-col">
      {bar && createPortal(barPart, bar)}
      {sideBySide && (
        <div className="h-1/2 min-h-0 shrink-0 border-b border-line">
          <SidePanes
            sides={sides.k === "ready" ? sides.sides : sides.k === "failed" ? sides.reason : null}
            labels={labels}
            blocks={blocks ?? []}
            revision={revision}
            lines={() => editor.current?.lines() ?? []}
            onTake={(index, side) => editor.current?.takeBlock(index, side)}
            onChoose={(index, side) => {
              choose(index, side);
              editor.current?.revealBlock(index);
            }}
            chosen={chosen}
          />
        </div>
      )}
      {sideBySide && <h3 className="shrink-0 border-b border-line px-3 py-px text-xs font-medium text-fg-muted">Result</h3>}
      <div className="min-h-0 flex-1" role={sideBySide ? "region" : undefined} aria-label={sideBySide ? "Result" : undefined}>
        <TextEditor
          handle={setHandle}
          initial={initial}
          base={base}
          label={`Resolve ${path}`}
          onDirty={changed}
          onUnmount={onUnmount}
          conflicts={{ labels, onBlocks: found, onCursorBlock: (index) => choose(index, "result") }}
        />
      </div>
    </div>
  );
}

/**
 * `Text | Side by side`. Disabled, with `reason` as its title, when the side-by-side view
 * cannot be offered; with no `onPick`, it only shows why (the file cannot be shown here).
 */
export function ViewSwitch({ side = false, reason, onPick }: { side?: boolean; reason: string | null; onPick?: (view: "text" | "side") => void }) {
  const why = onPick ? reason : `${reason} The two sides cannot be shown here.`;
  const option = (which: "text" | "side", name: string) => (
    <button
      className={`px-2 py-px disabled:opacity-50 ${side === (which === "side") ? "bg-raised text-fg hover:bg-raised" : "text-fg-muted hover:bg-raised"}`}
      aria-pressed={side === (which === "side")}
      disabled={!onPick || (which === "side" && why !== null)}
      title={which === "side" && why !== null ? why : undefined}
      onClick={() => onPick?.(which)}
    >
      {name}
    </button>
  );
  return (
    <span role="group" aria-label="View" className="flex shrink-0 overflow-hidden rounded border border-border">
      {option("text", "Text")}
      {option("side", "Side by side")}
    </span>
  );
}
