/**
 * The chip that follows the pointer while something is dragged: the reference's short
 * name, or the commit's 7 characters and its summary, cut to fit 240 px. It renders when
 * a drag starts and ends; the drag moves it by writing its style.
 */
import type { RepoId } from "../../ipc/bindings";
import { oneLine } from "../oplog/text";
import { setChip, useDrag } from "./drag";

export function DragChip({ repoId }: { repoId: RepoId }) {
  const drag = useDrag(repoId);
  if (drag === null) return null;
  const { source } = drag;
  return (
    <div
      ref={setChip}
      data-drag-chip=""
      aria-hidden="true"
      className="pointer-events-none fixed top-0 left-0 z-50 max-w-[240px] truncate rounded border border-accent bg-bg px-2 py-0.5 text-xs text-fg shadow-lg"
    >
      {source.kind === "Commit" ? (
        <>
          <span className="font-mono">{drag.name}</span> {oneLine(source.commit.summary)}
        </>
      ) : (
        drag.name
      )}
    </div>
  );
}
