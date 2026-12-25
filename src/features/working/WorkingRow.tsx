/**
 * The working row: one row pinned above the commit graph, as tall as a graph row, that
 * shows the state of the working tree and stands for it. A hollow ring stands where lane
 * 0's dots are drawn, after the branch column (read from the History section's
 * `--mg-refs-col`, so it follows that column's width without a render), then, 12 px right
 * of it, `Working changes`, then the summary in the muted colour.
 *
 * It is a button, pressed while no commit is selected; choosing it shows the working
 * changes. A click gives it the focus (WebKit gives a clicked button none), so Down after
 * a click works. Down moves the focus to the graph; no other key does anything here.
 *
 * While a ghost is current (an action about to be chosen), its sentence stands in place of
 * the summary, in the accent colour, and is said again in a polite live region; the row
 * carries `data-ghost` with the outcome's name, and with `adds` the ring is dashed in the
 * accent colour.
 *
 * While something is dragged that could be dropped here (the pair has actions), the row is
 * a drop target: `data-drop="ready"` and, in place of the summary, `Drop X here to choose
 * what to do with B`; with the pointer on it, `data-drop="over"`, an outline in the accent
 * colour, and the ghost of the pair's first action.
 *
 * It reads the status, the ghost and the drag itself, so a change of any renders this row
 * and nothing around it; the workspace renders only when one of the facts that place the
 * row changes (`useWorkingRow`).
 * It is `ROW_HEIGHT` (28 px) tall whatever it holds: the graph's scroller below it redraws
 * whenever its height changes.
 *
 * Whether it is in the layout at all is the workspace's (`shown`, from `useWorkingRow`):
 * while it is not, only the polite live region is rendered, so what an action about to be
 * chosen would do is still said; its sentence is then shown in the graph's heading line
 * (`PreviewLine`).
 */
import type { CSSProperties, KeyboardEvent, MouseEvent, Ref } from "react";
import type { RepoId } from "../../ipc/bindings";
import { useStatus } from "../changes/statusStore";
import { useDrag } from "../drag/drag";
import { useGhost, type Ghost } from "../ghost/ghostStore";
import { ghostSentence } from "../ghost/ghostText";
import { LANE_0_X, ROW_HEIGHT } from "../graph/draw";
import { SECOND_BAR } from "../layout/bars";
import { nameOf, summaryOf, workingParts } from "./workingText";

/** The ring's diameter, in px: a commit dot's ring, a little larger. */
const RING = 9;
/** The ring's left edge and the text's start, from the branch column's right edge. */
const RING_LEFT = `calc(var(--mg-refs-col, 0px) + ${LANE_0_X - RING / 2}px)`;
/** Where the text starts: 12 px right of the ring. */
const TEXT_LEFT = `calc(var(--mg-refs-col, 0px) + ${LANE_0_X + RING / 2 + 12}px)`;

/** The outcome's name in lower case: "nothing", "moves", "adds", "copies", "moot", "unknown". */
function outcome(ghost: Ghost): string {
  const f = ghost.forecast;
  return (typeof f === "object" ? Object.keys(f)[0] : f).toLowerCase();
}

// No `outline-none`: in Tailwind 4 it sets `--tw-outline-style: none`, which `outline-2`
// then reads, and the focus ring would never show. `outline-solid` sets the style itself.
// The ring is drawn inside the row, which spans the pane between the search box and the graph.
const ROW =
  "relative flex w-full shrink-0 items-center gap-2 pr-3 text-left text-[13px] leading-none focus-visible:outline-2 focus-visible:outline-solid focus-visible:-outline-offset-2 focus-visible:outline-accent";

/** The outline while a drag is on the row. */
const DROP_OVER = "outline-2 outline-solid -outline-offset-2 outline-accent";

/** What the workspace hands the working row. */
type Props = {
  /** The repository whose working tree the row stands for. */
  repoId: RepoId;
  /** No commit is selected. */
  selected: boolean;
  /** The row is in the layout (default true); when not, only its live region is rendered. */
  shown?: boolean;
  /** The row was chosen: show the working changes. */
  onChoose: () => void;
  /** Down was pressed on the row. */
  onDown: () => void;
  /** Receives the row's button: Up from the graph's top row focuses it, and drops are found on it. */
  ref?: Ref<HTMLButtonElement>;
};

/** The working row (see the file's header) and its live region. A change of its status, ghost or drag renders it alone, not its owner; it also renders whenever its owner does. */
export function WorkingRow({ repoId, selected, shown = true, onChoose, onDown, ref }: Props) {
  const status = useStatus(repoId);
  // Worked out once a render, for the name and the summary.
  const parts = workingParts(status);
  const ghost = useGhost(repoId);
  const sentence = ghost === null ? null : ghostSentence(ghost);
  const kind = ghost === null ? undefined : outcome(ghost);
  const drag = useDrag(repoId);
  const drop = drag?.offered ? (drag.over?.kind === "Working" ? "over" : "ready") : undefined;
  // Outside the button, whose content assistive technology reads as its name only; in the
  // document whether the row is shown or not.
  const live = (
    <span aria-live="polite" className="sr-only">
      {sentence ?? ""}
    </span>
  );
  // One fragment either way: the live region keeps its place, and is not mounted again, as
  // the row comes and goes.
  return (
    <>
      {shown && (
        <button
          ref={ref}
          type="button"
          aria-label={nameOf(parts)}
          aria-pressed={selected}
          data-ghost={kind}
          data-drop={drop}
          style={{ height: `${ROW_HEIGHT}px`, paddingLeft: TEXT_LEFT }}
          className={`${ROW} ${selected ? "bg-(--mg-selection)" : "hover:bg-surface"} ${drop === "over" ? DROP_OVER : ""}`}
          onClick={(e: MouseEvent<HTMLButtonElement>) => {
            e.currentTarget.focus();
            onChoose();
          }}
          onKeyDown={(e: KeyboardEvent) => {
            if (e.key !== "ArrowDown") return;
            e.preventDefault();
            onDown();
          }}
        >
          <span
            aria-hidden="true"
            style={{ left: RING_LEFT, width: `${RING}px`, height: `${RING}px` }}
            className={`absolute top-1/2 -translate-y-1/2 rounded-full border ${kind === "adds" ? "border-dashed border-accent" : "border-fg-muted"}`}
          />
          <span className="shrink-0 text-fg">Working changes</span>
          {drop === "ready" ? (
            <span className="min-w-0 truncate text-fg-muted">{`Drop ${drag!.name} here to choose what to do with ${drag!.branch}`}</span>
          ) : sentence === null ? (
            <span className="min-w-0 truncate text-fg-muted">{summaryOf(parts)}</span>
          ) : (
            <span className="min-w-0 truncate text-accent">{sentence}</span>
          )}
        </button>
      )}
      {live}
    </>
  );
}

/** One line, centred in the heading line as its captions are. */
const PREVIEW: CSSProperties = { lineHeight: `${SECOND_BAR - 1}px` };

/**
 * The sentence of the action about to be chosen, in the graph's heading line while the
 * working row is not shown: over the column titles, in the accent colour, cut with an
 * ellipsis; nothing while there is none. Hidden from assistive technology: the row's live
 * region says it.
 */
export function PreviewLine({ repoId }: { repoId: RepoId }) {
  const ghost = useGhost(repoId);
  if (ghost === null) return null;
  return (
    <div
      aria-hidden="true"
      data-preview=""
      style={PREVIEW}
      className="absolute inset-0 truncate bg-raised px-2 text-xs text-accent"
    >
      {ghostSentence(ghost)}
    </div>
  );
}
