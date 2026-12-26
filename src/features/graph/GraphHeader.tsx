/**
 * The graph's heading line, above the working row and outside the graph's scroller (rows
 * are found from the scroller's top): `BRANCH / TAG`, `GRAPH`, `COMMIT MESSAGE`, `AUTHOR`,
 * `DATE`, each where its column starts. The captions are decoration for sighted use and
 * hidden from assistive technology, since the graph is one element that names its rows.
 *
 * The divider at the branch column's right edge is not hidden: dragged, or moved 16 px
 * by Left and Right, it changes the branch column's width, between `REFS_MIN` and
 * `REFS_MAX`. It listens for pointer movement only while its button is down.
 *
 * The columns' left edges come from the History section's CSS variables: `--mg-refs-col`
 * (the branch column's width), `--mg-graph-col` (the graph column's, set by the graph;
 * taken at its least, `GRAPH_MIN`, before the first report) and `--mg-scrollbar` (the
 * width the graph's scrollbar takes, set by the graph: the author's and the date's
 * columns end where it starts). While the graph draws no author and date (a narrow History
 * section, which then carries `data-meta="off"`), their captions are hidden too, and
 * `COMMIT MESSAGE` runs to `PAD` from the right edge.
 *
 * `preview`, when given, is drawn over the captions and under the divider: the sentence of
 * an action about to be chosen while the working row is not shown. Nothing moves for it.
 */
import { useRef, type CSSProperties, type PointerEvent, type ReactNode } from "react";
import { SECOND_BAR } from "../layout/bars";
import { AUTHOR_WIDTH, DATE_WIDTH, GRAPH_MIN, PAD, REFS_MAX, REFS_MIN } from "./draw";
import { secondaryPress } from "../menu/contextGuard";

/** What the workspace hands the heading line. */
type Props = {
  /** The branch column's width. */
  refsWidth: number;
  /** The divider moved: the branch column's new width, rounded and kept between `REFS_MIN` and `REFS_MAX`. */
  onRefsWidth: (width: number) => void;
  /** Over the captions, under the divider. */
  preview?: ReactNode;
};

/** Every caption: placed absolutely in the line, cut with an ellipsis when its column is narrow. */
const CAPTION = "absolute top-0 bottom-0 truncate";
/** Author's and date's captions: hidden while the section says the graph draws neither. */
const META = `${CAPTION} in-data-[meta=off]:hidden`;
/** Where the author's and the date's columns start, from the right edge, as the graph draws them. */
const AUTHOR_FROM_RIGHT = PAD + DATE_WIDTH + PAD + AUTHOR_WIDTH;
/** Where the date's column starts, from the right edge, as the graph draws it. */
const DATE_FROM_RIGHT = PAD + DATE_WIDTH;
/** The graph column's width, until the graph reports it. */
const GRAPH_COL = `var(--mg-graph-col, ${GRAPH_MIN}px)`;
/** The width the graph's scrollbar takes at the section's right edge. */
const SCROLLBAR = "var(--mg-scrollbar, 0px)";
/** `COMMIT MESSAGE`'s right bound; `in-data-[meta=off]:right-2` (`PAD`) replaces it while author and date are hidden. */
const MESSAGE = `${CAPTION} right-(--mg-message-right) in-data-[meta=off]:right-2`;
/**
 * The divider's grab area, centred on the branch column's edge: a 1 px line at rest (the
 * background clipped inside 2 px of padding each side, as a pane divider), all 5 px of
 * accent on hover and focus.
 */
const GRAB = 5;

/** The captions, `preview` over them, and the branch column's divider (a vertical separator reachable by Tab). */
export function GraphHeader({ refsWidth, onRefsWidth, preview }: Props) {
  const drag = useRef<{ x: number; width: number } | null>(null);
  const set = (width: number) => onRefsWidth(Math.min(REFS_MAX, Math.max(REFS_MIN, Math.round(width))));
  return (
    <div style={{ height: SECOND_BAR }} className="relative shrink-0 border-b border-line bg-raised">
      <div
        aria-hidden="true"
        style={{ lineHeight: `${SECOND_BAR - 1}px` }}
        className="absolute inset-0 overflow-hidden text-[10px] tracking-wider text-fg-muted uppercase"
      >
        <span className={CAPTION} style={{ left: 0, width: "var(--mg-refs-col)", paddingLeft: PAD, paddingRight: PAD }}>
          BRANCH / TAG
        </span>
        <span className={CAPTION} style={{ left: "var(--mg-refs-col)", width: GRAPH_COL, paddingLeft: PAD }}>
          GRAPH
        </span>
        <span
          className={MESSAGE}
          style={
            {
              left: `calc(var(--mg-refs-col) + ${GRAPH_COL})`,
              "--mg-message-right": `calc(${AUTHOR_FROM_RIGHT + PAD}px + ${SCROLLBAR})`,
              paddingLeft: PAD + 2,
            } as CSSProperties
          }
        >
          COMMIT MESSAGE
        </span>
        <span
          className={META}
          style={{ left: `calc(100% - ${AUTHOR_FROM_RIGHT}px - ${SCROLLBAR})`, right: `calc(${DATE_FROM_RIGHT + PAD}px + ${SCROLLBAR})` }}
        >
          AUTHOR
        </span>
        <span className={META} style={{ left: `calc(100% - ${DATE_FROM_RIGHT}px - ${SCROLLBAR})`, right: SCROLLBAR }}>
          DATE
        </span>
      </div>
      {preview}
      <div
        role="separator"
        aria-orientation="vertical"
        aria-label="Resize branch column"
        aria-valuenow={refsWidth}
        aria-valuemin={REFS_MIN}
        aria-valuemax={REFS_MAX}
        tabIndex={0}
        style={{ left: refsWidth - (GRAB - 1) / 2, width: GRAB }}
        className="absolute top-0 bottom-0 cursor-col-resize bg-line bg-clip-content px-0.5 outline-none hover:bg-accent hover:bg-clip-border focus-visible:bg-accent focus-visible:bg-clip-border"
        onPointerDown={(e: PointerEvent<HTMLDivElement>) => {
          // A right click (on macOS a Control-click included) resizes nothing.
          if (secondaryPress(e)) return;
          e.currentTarget.setPointerCapture(e.pointerId);
          drag.current = { x: e.clientX, width: refsWidth };
        }}
        onPointerMove={(e) => {
          if (!drag.current) return;
          // No button down: the drag ended without its pointerup reaching here.
          if (e.buttons === 0) {
            drag.current = null;
            return;
          }
          set(drag.current.width + e.clientX - drag.current.x);
        }}
        onPointerUp={() => (drag.current = null)}
        onPointerCancel={() => (drag.current = null)}
        onLostPointerCapture={() => (drag.current = null)}
        onKeyDown={(e) => {
          if (e.key === "ArrowLeft") set(refsWidth - 16);
          else if (e.key === "ArrowRight") set(refsWidth + 16);
          else return;
          e.preventDefault();
        }}
      />
    </div>
  );
}
