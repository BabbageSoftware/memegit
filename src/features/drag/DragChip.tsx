/**
 * The chip that follows the pointer while something is dragged: the reference's short
 * name, the commit's 7 characters and its summary, or `N commits` for a run, cut to fit 240 px. Over a branch
 * that takes the drop, it names both: `dragged → target` (a commit by its 7 characters).
 * It renders when a drag starts, changes target and ends; the drag moves it by writing
 * its style.
 */
import type { RepoId } from "../../ipc/bindings";
import { oneLine } from "../oplog/text";
import { setChip, useDrag } from "./drag";

/** The chip of the drag in `repoId`; nothing when none is under way. Every name in it is put through `oneLine`. */
export function DragChip({ repoId }: { repoId: RepoId }) {
  const drag = useDrag(repoId);
  if (drag === null) return null;
  const { source, over } = drag;
  return (
    <div
      ref={setChip}
      data-drag-chip=""
      aria-hidden="true"
      className="pointer-events-none fixed top-0 left-0 z-50 max-w-[240px] truncate rounded border border-accent bg-bg px-2 py-0.5 text-xs text-fg shadow-lg"
    >
      {over?.kind === "Branch" ? (
        <>
          <span className={source.kind === "Commit" ? "font-mono" : undefined}>{drag.name}</span> → {oneLine(over.name)}
        </>
      ) : source.kind === "Commit" ? (
        <>
          <span className="font-mono">{drag.name}</span> {oneLine(source.commit.summary)}
        </>
      ) : (
        drag.name
      )}
    </div>
  );
}
