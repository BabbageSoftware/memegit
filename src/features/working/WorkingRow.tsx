/**
 * The working row: one row pinned above the commit graph, as tall as a graph row, that
 * shows the state of the working tree and stands for it. A hollow ring stands where lane
 * 0's dots are drawn, then `Working changes`, then the summary in the muted colour.
 *
 * It is a button, pressed while no commit is selected; choosing it shows the working
 * changes. Down moves the focus to the graph; no other key does anything here.
 *
 * It reads the status itself, so a status change renders this row and nothing around it.
 * It is 24 px tall whatever it holds, before the first status too: the graph's scroller
 * below it redraws whenever its height changes.
 */
import type { KeyboardEvent, Ref } from "react";
import type { RepoId } from "../../ipc/bindings";
import { useStatus } from "../changes/statusStore";
import { ROW_HEIGHT } from "../graph/draw";
import { workingName, workingSummary } from "./workingText";

/** The x of lane 0's dots in the graph (`PAD + LANE_WIDTH / 2` in `draw.ts`). */
const LANE_0_X = 13;
const RING = 7;

// No `outline-none`: in Tailwind 4 it sets `--tw-outline-style: none`, which `outline-2`
// then reads, and the focus ring would never show. `outline-solid` sets the style itself.
// The ring is drawn inside the row, which spans the pane between the search box and the graph.
const ROW =
  "relative flex w-full shrink-0 items-center gap-2 pr-3 pl-6 text-left text-[12px] leading-none focus-visible:outline-2 focus-visible:outline-solid focus-visible:-outline-offset-2 focus-visible:outline-accent";

type Props = {
  repoId: RepoId;
  /** No commit is selected. */
  selected: boolean;
  onChoose: () => void;
  /** Down was pressed on the row. */
  onDown: () => void;
  ref?: Ref<HTMLButtonElement>;
};

export function WorkingRow({ repoId, selected, onChoose, onDown, ref }: Props) {
  const status = useStatus(repoId);
  return (
    <button
      ref={ref}
      type="button"
      aria-label={workingName(status)}
      aria-pressed={selected}
      style={{ height: `${ROW_HEIGHT}px` }}
      className={`${ROW} ${selected ? "bg-(--mg-selection)" : "hover:bg-surface"}`}
      onClick={onChoose}
      onKeyDown={(e: KeyboardEvent) => {
        if (e.key !== "ArrowDown") return;
        e.preventDefault();
        onDown();
      }}
    >
      <span
        aria-hidden="true"
        style={{ left: `${LANE_0_X - RING / 2}px`, width: `${RING}px`, height: `${RING}px` }}
        className="absolute top-1/2 -translate-y-1/2 rounded-full border border-fg-muted"
      />
      <span className="shrink-0 text-fg">Working changes</span>
      <span className="min-w-0 truncate text-fg-muted">{workingSummary(status)}</span>
    </button>
  );
}
