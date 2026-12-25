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
 *   again, so the sides are read again then too; and after every index change
 *   (`indexChanges`), which can change the sides and leave the file's text as it was, they
 *   are read again when they are next shown (at once, if they are shown). The choice of view is kept for the
 *   session (`conflictView.ts`); the view is not offered when both sides are in the index
 *   and neither can be shown as text.
 */
import { useEffect, useRef, useState, type Ref } from "react";
import { createPortal } from "react-dom";
import { commands, type ConflictSides, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { TextEditor, type TextHandle } from "../diff/DiffEditor";
import { SidePanes } from "../diff/SidePane";
import { oneLine } from "../oplog/text";
import type { Block } from "./blocks";
import { conflictView, setConflictView } from "./conflictView";
import { ViewSwitch } from "./ViewSwitch";

/** What `ConflictEditor.tsx` gives its workbench. */
type Props = {
  /** The repository the file is in. */
  repoId: RepoId;
  /** The conflicted file, repo-relative; the text editor's accessible name is `Resolve PATH`. */
  path: string;
  /** The words for the two sides (`labels.ts`). */
  labels: { ours: string; theirs: string };
  /** Receives the text editor's handle, which the conflict editor saves through. */
  handle: Ref<TextHandle>;
  /** The text to start from: the file, or a restored draft. */
  initial: string;
  /** The file's text on disk; the editor's text is unsaved while it differs. */
  base: string;
  /** Told after each edit whether the text differs from `base`. */
  onDirty: (dirty: boolean) => void;
  /** Told the text as edited when the text editor goes away. */
  onUnmount: (text: string) => void;
  /** The place in the conflict editor's bar for the count, the arrows and the switch. */
  bar: HTMLElement | null;
  /** How many blocks are left, and marker lines in no block, whenever that changes. */
  onLeft: (left: { blocks: number; unread: number }) => void;
  /** Increases with every change of the index seen while this is shown. */
  indexChanges: number;
};

/** The sides, as read for the index as it was after `at` changes. */
type Sides = { k: "idle" } | { at: number } & ({ k: "loading" } | { k: "ready"; sides: ConflictSides } | { k: "failed"; reason: string });
/** The block last chosen in a pane or by the cursor (`from`: where), `seq` changing on each choice. */
type Chosen = { index: number; from: string; seq: number };

/** The classes of the arrow buttons in the bar. */
const BUTTON = "rounded border border-border px-2 py-px hover:bg-raised disabled:opacity-50 disabled:hover:bg-transparent";

/** How long after the last edit the panes' marks are worked out again. */
const RELOCATE_MS = 150;

/**
 * The text editor of the file, its part of the conflict editor's bar (the count, the
 * arrows, the view switch), and, side by side, the two sides' panes read with
 * `conflict_sides`. It writes nothing itself: its edits reach the file through the
 * conflict editor's Save.
 */
export function ConflictWorkbench({ repoId, path, labels, handle, initial, base, onDirty, onUnmount, bar, onLeft, indexChanges }: Props) {
  const editor = useRef<TextHandle | null>(null);
  const [blocks, setBlocks] = useState<readonly Block[] | null>(null);
  const [unread, setUnread] = useState(0);
  const [total, setTotal] = useState(0);
  const [view, setView] = useState(conflictView);
  const [read, setSides] = useState<Sides>({ k: "idle" });
  // Read for an older index: read again before they are shown.
  const sides: Sides = read.k !== "idle" && read.at === indexChanges ? read : { k: "idle" };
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
    const at = indexChanges;
    setSides({ k: "loading", at });
    // An answer for an older index is not used.
    const use = (next: Sides) => alive.current && setSides((was) => (was.k !== "idle" && was.at === at ? next : was));
    commands.conflictSides(repoId, path).then(
      (both) => use({ k: "ready", sides: both, at }),
      (e) => use({ k: "failed", reason: toCoreError(e).message, at }),
    );
  }, [sideBySide, sides.k, indexChanges, repoId, path]);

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
    onLeft({ blocks: next.length, unread: markers });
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
          label={`Resolve ${oneLine(path)}`}
          onDirty={changed}
          onUnmount={onUnmount}
          conflicts={{ labels, onBlocks: found, onCursorBlock: (index) => choose(index, "result") }}
        />
      </div>
    </div>
  );
}
