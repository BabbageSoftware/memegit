/**
 * The commit graph: one canvas the size of the viewport, redrawn in an animation frame
 * whenever the scroll position, the rows or the theme change, over a scroll element
 * whose content is only an empty block as tall as the history. Rows are identified by
 * index while scrolling and by commit id for selection.
 *
 * A commit's menu opens with a right click on its row, or the context-menu key or
 * Shift+F10 on the selected row; the owner is handed the commit itself (id, summary,
 * whether it is a merge), never a row number. With a run selected, a right click on a row
 * of the run, or the context-menu key or Shift+F10 (below the far end's row), opens the
 * run's menu (`onRunMenu`, handed the run); a right click on any other row selects that row
 * alone first, then opens its menu. With no run a right click selects nothing. A right click on a branch's or a tag's pill
 * (found as a press finds it, the current branch's ticked pill included) opens that
 * reference's menu instead (`onRefMenu`); on HEAD's pill, the count, a ghost's pill, the
 * scrollbar's column or below the last row nothing opens. A secondary or a Control-press
 * starts no drag, hides no card and cancels no reveal.
 *
 * A graph holds at most the newest N commits (the core's limit). When the completed walk
 * stopped there with older history left, one line below the last row says so; it
 * scrolls with the rows, and Down from the last row reads it out. A commit asked for
 * (a reference to show, or the selection) that the walk reached and did not load gets an
 * informational notice saying it is older than the commits loaded.
 *
 * Every graph is built in a scope (All, Current branch, Mine) the core reports with it;
 * the owner hears the scope, the limit and the e-mail through `onInfo`, and `setScope`
 * asks the core for another. A complete Mine graph with no rows says why, in the place of
 * the end line. A commit to show that the scope left out changes the scope to All, once,
 * and a notice says so when its row is found. After a scope change the view goes to the
 * selected commit, or to the top when the selection is dropped or there is none.
 *
 * A press, a click, the card and the arrow keys act on the rows the last frame drew, never
 * on rows the screen does not show: while a replaced graph's rows are still drawn (the new
 * graph's rows there have not arrived), on those. A row of it chosen is found in the graph
 * in place, and the view goes to it once found, as after a scope change. Up or Down to a row
 * of the graph in place whose page is not in memory asks for that row and selects it.
 *
 * The view follows its repository's ghost itself (no React render): a changed ghost
 * schedules a frame, which draws its marks on the rows in view.
 *
 * The rows are drawn in columns (`draw.ts`); the branch column's width comes from the owner
 * (`refsWidth`), and the graph column's, which grows with the lanes seen, is told to the
 * owner when it changes (`onGraphWidth`), never per frame. Which branch is current is
 * read from `refs` on each render (before the first read, from the tab's own `head`): a change (a switch between two branches at one
 * commit changes no row) or a new branch column width schedules one frame.
 *
 * A press (the primary button, no modifier key) on the pill of a local branch (the current
 * one's ticked pill included), a remote branch or a tag may become a drag (`drag/drag.ts`)
 * of that reference, on any row. Elsewhere on a row (HEAD's, a ghost's and a worktree's
 * pill and the count are the row) it depends on the row: on a selected row (the commit, or
 * any commit of the run) the press may become a drag of the selection, the commit or the
 * run; on any other row it may become a sweep (`sweep.ts`): once moved 4 px, the pressed
 * row is chosen (the anchor) and the run extends to the row under the pointer, the core
 * being asked when that row changes; within 24 px of the scroller's top or bottom edge, or
 * past it, the graph scrolls on animation frames (6 px a frame, up to 24 px 48 px past the
 * edge) and the row under the pointer is asked for again. A sweep cancelled (Escape, the
 * window losing focus, `pointercancel`) leaves the anchor alone selected; the click after
 * a sweep selects nothing. Nothing starts from the rightmost 16 px (the scrollbar), from a
 * row whose data is not loaded, or below the last row. The scroller holds the pointer while
 * dragging or sweeping. What is dragged is held by name and commit ids, never by row. Such a
 * press cancels its `mousedown`'s default (no text selection to scroll the graph by
 * itself), so it gives the scroller the focus itself.
 *
 * The selection is one commit (`selectedOid`), or a run anchored at it: two or more commits
 * along one line, as the core answers them (`graph_run`), held by the owner (`run`,
 * `onRun`) by commit ids. Shift+click on a row asks for the run from the anchor to it;
 * Shift+Down and Shift+Up move the far end one commit along the line (toward the anchor:
 * one fewer, without asking), and the far end is scrolled into view; Escape leaves the
 * anchor alone. A click, an arrow without Shift, a search result or a reveal selects one
 * commit, and the run goes. One `graph_run` is on its way at a time; a newer ask waits, and
 * replaces any other waiting. An answer from another graph than the one in place is not
 * taken: it is asked again once the view has the newer graph. A run taken is drawn (its ids
 * made into a set once, which each frame tests its rows against) and said in the live
 * region (`3 commits selected`, and when the run stopped at its most commits, that too).
 * When the graph is read again with a run selected, the run is asked again from the anchor
 * to its far end: the same commits keep it, anything else leaves the anchor alone.
 *
 * During a drag the graph is one of the repository's drop surfaces: a local branch's pill
 * under the pointer, found by the layout that draws it, takes the drop; nothing else in
 * the graph does, and nothing at all while the graph is inert under an open diff. The
 * view follows the drag's target outside React, as it follows the ghost: a change of
 * target schedules one frame, which rings that pill on its commit's row.
 *
 * Hovering a row's part of the branch column for 120 ms, when that row hides something
 * there (a name cut, a `+N`), shows a card over the row with every label in full
 * (`HoverCard`). It is the one listener for pointer movement with no button down: it does
 * arithmetic on a box read on resize and scroll, and touches state only when the row or
 * the side of the column under the pointer changes. On a row where nothing is hidden, the
 * card shows only while the pointer rests on a pill that carries servers' marks (their x
 * spans are laid out once when the pointer reaches the row; a move on it compares x with
 * them): there too that pill carries its marks, and one line per remote it is on says where
 * (`On origin (github.com)`). A press on the card
 * does what a press on the row does; leaving the row and the card, a scroll, a key, a press
 * elsewhere, a drag and new rows hide it. A right click hides it only by opening a menu
 * from the graph.
 *
 * A double-click on a local or a remote branch's pill, in the row or in the card, hands the
 * owner that branch to switch to (`onSwitch`; the card hides); each click of the pair still
 * selects the row. It is found as a press finds it (`labelAt`), once, on the `dblclick`
 * alone: nothing is added to the frame or to the pointer's other events.
 */
import { Fragment, useEffect, useImperativeHandle, useLayoutEffect, useRef, useState, type KeyboardEvent, type MouseEvent, type PointerEvent, type Ref } from "react";
import { commands, type GraphLength, type GraphRow, type GraphRun, type GraphScope, type HeadState, type RefLabel, type Refs_Serialize, type RepoId, type RunTo } from "../../ipc/bindings";
import { onGraphProgress } from "../../ipc/events";
import { markFirstGraphRows, scrollIfMeasuring } from "../../measure/measure";
import { addDropSurface, currentDrag, inertNow, redoDropTarget, subscribeDrag, useDrag, watchPress, type DragSource, type DropAt } from "../drag/drag";
import { currentGhost, subscribeGhost, type Ghost } from "../ghost/ghostStore";
import { ghostMarks, type GhostMarks } from "../ghost/ghostText";
import { HostIcon } from "../icons/HostIcon";
import { notifyInfo } from "../oplog/Notice";
import type { CommitTarget } from "../refs/actions";
import type { RefTarget } from "../refs/RefMenu";
import { oneLine } from "../oplog/text";
import type { HostKind } from "../remotes/host";
import { worktreeAt, worktreeTarget } from "../worktrees/worktrees";
import {
  BAR_WIDTH,
  currentBranch,
  drawGraph,
  fullLabels,
  GRAPH_MIN,
  hiddenLabels,
  labelAt,
  markedSpans,
  PAD,
  paintColour,
  pillAt,
  PILL_HEIGHT,
  PILL_STYLES,
  readTheme,
  REFS_DEFAULT,
  ROW_HEIGHT,
  TextFitter,
  type CurrentBranch,
  type Theme,
  visibleRange,
} from "./draw";
import { endLine, NO_EMAIL, noneMine, olderThanLoaded, SHOWING_ALL } from "./limitText";
import { MARK_GAP, MARK_SIZE, marksOf, pillMarks, remoteKind, rowOnRemote, type BranchMarks, type PillMarks } from "./remoteMarks";
import { createRowCache, type RowCache } from "./rowCache";
import { CAPPED, far, idsOf, runOf, sameRun, selectedText, shorter, type Run } from "./run";
import { edgeStep, watchSweep } from "./sweep";

/**
 * What the graph in place was built with, as the core reports it: its scope, its commit
 * limit, and `user.email` when it started (`null` when Git has none).
 */
export type GraphInfo = { scope: GraphScope; limit: number; email: string | null };

/** What other parts of the interface can ask of the graph. */
export type GraphHandle = {
  /** Re-reads the graph's length and generation; a replaced graph is fetched afresh. */
  refresh(): void;
  /**
   * Selects commit `oid` and scrolls to it, now or when the walk reaches it. Does
   * nothing if the walk completes without it, except when the walk reached it and stopped
   * at its limit before loading it: then a notice says the commit is older than the
   * commits loaded. A commit the graph's scope left out changes the scope to All (once)
   * and is shown there, with a notice saying so. Scrolling by hand (Space included; not the
   * tail of a wheel gesture begun before it), choosing a row or another selection cancels it.
   */
  reveal(oid: string): void;
  /**
   * Selects row `index` of graph `generation` (a search match) and scrolls it into view.
   * Does nothing if the graph has been replaced since: the row is another commit now.
   */
  showRow(index: number, generation: number): void;
  /** Moves focus to the graph. */
  focus(): void;
  /**
   * Asks the core to rebuild the graph in `scope` and follows the graph it answers with,
   * whatever its scope: the owner learns the scope through `onInfo`, never from here.
   */
  setScope(scope: GraphScope): void;
  /**
   * The selected row as the view last found it; null while unknown. Optional in the type
   * only so stand-in handles in tests need not have it; `GraphCanvas`'s always does.
   */
  selectedCommit?(): CommitTarget | null;
};

type Props = {
  repoId: RepoId;
  selectedOid: string | null;
  /** A row was chosen, or the selected commit no longer exists (`null`). */
  onSelect: (oid: string | null) => void;
  onError?: (e: unknown) => void;
  /** A commit's menu was asked for, at a point in the window. */
  onMenu?: (commit: { oid: string; summary: string; isMerge: boolean }, x: number, y: number) => void;
  /** A branch's or a tag's menu was asked for (a right click on its pill), at a point in the window. */
  onRefMenu?: (target: RefTarget, x: number, y: number) => void;
  /** Where to scroll to once the graph is long enough (a tab shown again); read on mount. */
  scrollTop?: number;
  /** The scroll position, as it changes (kept for when the tab is shown again). */
  onScrolled?: (top: number) => void;
  /** The scope, limit or e-mail of the graph in place changed (first: when it is known). */
  onInfo?: (info: GraphInfo) => void;
  /** Up was pressed with the first row selected or with no commit selected. Without it, Up behaves as before. */
  onLeaveTop?: () => void;
  /** The references as last read: which local branch is current (its pill is ticked and drags the commit). */
  refs?: () => Refs_Serialize | null;
  /** The tab's own head: which local branch is current until the references are read. */
  head?: HeadState | null;
  /** The branch column's width, in CSS pixels (`REFS_DEFAULT` when not given). */
  refsWidth?: number;
  /**
   * The graph column's width, whether author and date are drawn (`meta`), or the width
   * the scroller's scrollbar takes (`scrollbar`: 0 for an overlay scrollbar) changed
   * (first: after the first frame); never called per frame otherwise.
   */
  onGraphWidth?: (width: number, meta: boolean, scrollbar: number) => void;
  /**
   * A local or a remote branch's pill was double-clicked: switch to it if possible. True when
   * something ran, false when nothing did (the hover card stays); with no answer, the view
   * judges by the branch alone.
   */
  onSwitch?: (target: RefTarget) => boolean | void;
  /**
   * The selected run, as the owner holds it (anchored at `selectedOid`); null when one
   * commit or none is selected. Optional in the type only so tests that select no run need
   * not pass it; the workspace always does.
   */
  run?: Run | null;
  /** The person selected a run, or went back to the anchor alone (`null`). */
  onRun?: (run: Run | null) => void;
  /** The run's menu was asked for, at a point in the window. */
  onRunMenu?: (run: Run, x: number, y: number) => void;
  ref?: Ref<GraphHandle>;
};

/**
 * The current local branch: from `refs` once read, else from the tab's own `head`; null
 * when HEAD is detached or unborn, or neither is known.
 */
function headBranch(refs: Refs_Serialize | null | undefined, head: HeadState | null | undefined): string | null {
  const now = refs?.head ?? head;
  return now && "Branch" in now && now.Branch !== undefined ? now.Branch : null;
}

/**
 * Where the end line starts: where messages start, after the branch column, the graph
 * column (at its least until the graph reports it), the bar and its padding.
 */
const END_LEFT = `calc(var(--mg-refs-col) + var(--mg-graph-col, ${GRAPH_MIN}px) + ${BAR_WIDTH + PAD}px)`;

/** The rightmost px of the scroller, where the scrollbar is drawn: no drag starts there. */
const SCROLLBAR = 16;

/** A press of the primary button with no modifier key: only such a press drags or sweeps. */
const plainPress = (e: globalThis.PointerEvent) => e.button === 0 && !e.ctrlKey && !e.metaKey && !e.shiftKey && !e.altKey;

/** How long the pointer rests on a row's part of the branch column before its card shows. */
const HOVER_MS = 120;
/** The card's border and padding: its first pill sits where the row's first pill is drawn. */
const CARD_EDGE = 5;
/** Between the card's pills, as between the row's. */
const CARD_GAP = 4;

/**
 * Wheel events closer together than this are one gesture (a trackpad's inertia sends them
 * about every 16 ms after the fingers lift).
 */
const WHEEL_GAP_MS = 150;

/** The row whose card is shown. */
type HoverTarget = { index: number; oid: string };

type Hooks = Pick<Props, "onSelect" | "onError" | "onMenu" | "onRefMenu" | "onScrolled" | "onInfo" | "onLeaveTop" | "refs" | "head" | "onGraphWidth" | "onSwitch" | "onRun" | "onRunMenu"> & {
  onLive: (text: string) => void;
  /**
   * The line below the last row, and its row; `null` when the graph is not cut and is
   * not a complete Mine graph with no rows.
   */
  onEnd: (end: { row: number; text: string } | null) => void;
  /** The hover card shows for a row, or hides (`null`). */
  onCard: (card: HoverTarget | null) => void;
};

export function GraphCanvas({
  repoId,
  selectedOid,
  onSelect,
  onError,
  onMenu,
  onRefMenu,
  scrollTop = 0,
  onScrolled,
  onInfo,
  onLeaveTop,
  refs,
  head,
  refsWidth = REFS_DEFAULT,
  onGraphWidth,
  onSwitch,
  run,
  onRun,
  onRunMenu,
  ref,
}: Props) {
  const scrollerRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const spacerRef = useRef<HTMLDivElement>(null);
  const viewRef = useRef<GraphView | null>(null);
  const [live, setLive] = useState("");
  const [end, setEnd] = useState<{ row: number; text: string } | null>(null);
  const [card, setCard] = useState<HoverTarget | null>(null);
  const hooks = useRef<Hooks>({ onSelect, onError, onMenu, onRefMenu, onScrolled, onInfo, onLeaveTop, refs, head, onGraphWidth, onSwitch, onRun, onRunMenu, onLive: setLive, onEnd: setEnd, onCard: setCard });
  hooks.current = { onSelect, onError, onMenu, onRefMenu, onScrolled, onInfo, onLeaveTop, refs, head, onGraphWidth, onSwitch, onRun, onRunMenu, onLive: setLive, onEnd: setEnd, onCard: setCard };
  const selected = useRef(selectedOid);
  selected.current = selectedOid;
  const restoreTop = useRef(scrollTop);
  const refsWidthNow = useRef(refsWidth);
  refsWidthNow.current = refsWidth;

  useEffect(() => {
    const view = new GraphView(repoId, scrollerRef.current!, spacerRef.current!, canvasRef.current!, hooks, restoreTop.current);
    viewRef.current = view;
    view.setRefsWidth(refsWidthNow.current);
    view.select(selected.current);
    return () => {
      view.dispose();
      viewRef.current = null;
      setLive("");
      setEnd(null);
      setCard(null);
    };
  }, [repoId]);

  useEffect(() => {
    viewRef.current?.select(selectedOid);
  }, [selectedOid]);

  // After the selection's: a run the owner drops with a new selection is dropped once.
  useEffect(() => {
    if (run !== undefined) viewRef.current?.setRun(run);
  }, [run]);

  useEffect(() => {
    viewRef.current?.setRefsWidth(refsWidth);
  }, [refsWidth]);

  // On every render: the references may have been read again (the owner renders then).
  // One compare when the current branch is unchanged, one when the references are.
  useEffect(() => {
    viewRef.current?.setCurrent(headBranch(refs?.(), head));
    viewRef.current?.setRefs(refs?.() ?? null);
  });

  useImperativeHandle(
    ref,
    () => ({
      refresh: () => viewRef.current?.refresh(),
      reveal: (oid: string) => viewRef.current?.reveal(oid),
      showRow: (index: number, generation: number) => viewRef.current?.showRow(index, generation),
      focus: () => scrollerRef.current?.focus(),
      setScope: (scope: GraphScope) => viewRef.current?.setScope(scope),
      selectedCommit: () => viewRef.current?.selectedCommit() ?? null,
    }),
    [],
  );

  return (
    <div className="relative min-h-0 min-w-0 flex-1">
      <canvas ref={canvasRef} aria-hidden="true" className="pointer-events-none absolute top-0 left-0" />
      <div
        ref={scrollerRef}
        tabIndex={0}
        role="application"
        aria-roledescription="commit graph"
        aria-label="Commit graph"
        aria-describedby={`graph-selection-${repoId}`}
        // `outline-none` sets Tailwind 4's `--tw-outline-style: none`, which `outline-2` reads:
        // `outline-solid` sets the style back, or the ring would never show.
        className="absolute inset-0 overflow-x-hidden overflow-y-auto outline-none focus-visible:outline-2 focus-visible:outline-solid focus-visible:-outline-offset-2 focus-visible:outline-accent"
        onScroll={() => viewRef.current?.scrolled()}
        // Scrolling by hand (wheel or scrollbar) cancels a pending reveal.
        onWheel={() => viewRef.current?.wheeled()}
        onPointerDown={(e: PointerEvent) => {
          // A secondary or a Control-press is a right click: its menu is all it does.
          if (e.button !== 0 || e.ctrlKey) return;
          viewRef.current?.cancelReveal();
          viewRef.current?.press(e.nativeEvent);
        }}
        onClick={(e: MouseEvent) => viewRef.current?.click(e.clientY, e.detail, e.shiftKey)}
        onDoubleClick={(e: MouseEvent) => viewRef.current?.doubleClick(e.clientX, e.clientY)}
        onContextMenu={(e: MouseEvent) => {
          if (viewRef.current?.menuAt(e.clientX, e.clientY)) e.preventDefault();
        }}
        onKeyDown={(e: KeyboardEvent) => {
          if (e.key === "ContextMenu" || (e.key === "F10" && e.shiftKey)) {
            e.preventDefault();
            viewRef.current?.menuForSelection();
          } else if (viewRef.current?.key(e.key, e.shiftKey)) e.preventDefault();
        }}
      >
        {/* As tall as the rows shown; its height is set by the view, frame by frame. */}
        <div ref={spacerRef} />
        {end && (
          <p
            data-graph-end=""
            style={{ top: `${end.row * ROW_HEIGHT}px`, left: END_LEFT, height: `${ROW_HEIGHT}px`, lineHeight: `${ROW_HEIGHT}px` }}
            className="absolute right-0 truncate pr-3 text-xs text-fg-muted"
          >
            {end.text}
          </p>
        )}
      </div>
      {card && viewRef.current && <HoverCard view={viewRef.current} target={card} repoId={repoId} />}
      <div id={`graph-selection-${repoId}`} aria-live="polite" className="sr-only">
        {live}
      </div>
    </div>
  );
}

/**
 * Every label of a hovered row, in full, one pill per line, over the row: its first pill
 * where the row's first pill is drawn, in the canvas's colours and shapes. Mouse only
 * (`aria-hidden`; the left panel lists every reference). Rendered when it shows and hides,
 * never per pointer move.
 */
function HoverCard({ view, target, repoId }: { view: GraphView; target: HoverTarget; repoId: RepoId }) {
  const ref = useRef<HTMLDivElement>(null);
  const card = view.card(target);
  // A drag hides the card when it starts.
  const dragging = useDrag(repoId) !== null;
  useEffect(() => {
    if (dragging) view.hideCard();
  }, [dragging, view]);
  // Not rendered when its row is gone; the view hides it then.
  const shown = card !== null;
  useEffect(() => {
    const el = ref.current;
    if (el === null) return;
    view.setCardElement(el);
    const leave = (e: globalThis.PointerEvent) => view.leftCard(e);
    el.addEventListener("pointerleave", leave);
    return () => {
      el.removeEventListener("pointerleave", leave);
      view.setCardElement(null);
    };
  }, [view, shown]);
  // A name cut by the section's width carries the whole name as its title.
  useLayoutEffect(() => {
    for (const pill of ref.current?.querySelectorAll<HTMLElement>("[data-label-index]") ?? []) {
      // A pill with marks, or a remote branch's with its icon, cuts its name alone.
      const name = pill.dataset.marked === undefined ? pill : (pill.querySelector<HTMLElement>("[data-pill-name]") ?? pill);
      if (name.scrollWidth > name.clientWidth) pill.title = pill.dataset.name!;
    }
  }, [target]);
  if (card === null) return null;
  const { labels, theme, lane, top, maxHeight } = card;
  return (
    <div
      ref={ref}
      data-hover-card=""
      aria-hidden="true"
      style={{ left: PAD - CARD_EDGE, top, maxWidth: `calc(100% - ${PAD - CARD_EDGE}px)`, maxHeight, font: theme.font, gap: CARD_GAP }}
      className="absolute z-5 flex flex-col items-start overflow-x-hidden overflow-y-auto rounded border border-line bg-raised p-1 shadow-md"
      onPointerDown={(e: PointerEvent) => {
        const pill = (e.target as Element).closest<HTMLElement>("[data-label-index]");
        view.pressCard(e.nativeEvent, target, pill === null ? null : labels[Number(pill.dataset.labelIndex)]);
      }}
      onClick={() => view.chooseCard(target)}
      onDoubleClick={(e: MouseEvent) => {
        const pill = (e.target as Element).closest<HTMLElement>("[data-label-index]");
        if (pill !== null) view.switchCard(target, labels[Number(pill.dataset.labelIndex)].label);
      }}
      // The card is not inside the scroller: a wheel on it scrolls the graph, which hides it.
      onWheel={(e) => view.wheelCard(e.deltaY, e.deltaMode)}
      onContextMenu={(e: MouseEvent) => {
        e.preventDefault();
        const pill = (e.target as Element).closest<HTMLElement>("[data-label-index]");
        view.menuCard(target, pill === null ? null : labels[Number(pill.dataset.labelIndex)].label, e.clientX, e.clientY);
      }}
    >
      {labels.map(({ label, ticked }, i) => {
        const style = PILL_STYLES[ticked ? "Head" : label.kind];
        const fill = style.fill === null ? "transparent" : paintColour(style.fill, theme, lane);
        const name = ticked ? card.tick : view.cardText(label);
        const marks = card.marksOf(label);
        // A remote branch's pill starts with its server's icon, as the canvas draws it.
        const server = !ticked && label.kind === "Remote" ? card.kindOf(label) : null;
        const iconed = marks !== undefined || server !== null;
        return (
          <Fragment key={i}>
            <span
              data-label-index={i}
              data-name={name}
              data-marked={iconed ? "" : undefined}
              style={{
                height: PILL_HEIGHT,
                lineHeight: `${PILL_HEIGHT - 2}px`,
                padding: "0 3px",
                borderRadius: style.radius,
                border: `1px solid ${style.stroke === null ? fill : paintColour(style.stroke, theme, lane)}`,
                background: fill,
                color: paintColour(style.text, theme, lane),
              }}
              className={iconed ? "flex max-w-full shrink-0 items-center" : "block max-w-full shrink-0 truncate"}
            >
              {marks !== undefined ? <CardMarks name={name} marks={marks} /> : server !== null ? <CardServer name={name} kind={server} /> : name}
            </span>
            {marks?.where.map((line, n) => (
              <span
                key={n}
                data-where=""
                style={{ height: PILL_HEIGHT, lineHeight: `${PILL_HEIGHT}px` }}
                className="block max-w-full shrink-0 truncate pl-1 text-xs text-fg-muted"
              >
                {line}
              </span>
            ))}
          </Fragment>
        );
      })}
    </div>
  );
}

/** A card pill's name, cut alone when it must be, then its servers' marks as the canvas draws them. */
function CardMarks({ name, marks }: { name: string; marks: BranchMarks }) {
  const box = { width: MARK_SIZE, height: MARK_SIZE, marginLeft: MARK_GAP };
  return (
    <>
      <span data-pill-name="" className="truncate">
        {name}
      </span>
      {marks.kinds.map((kind, k) => (
        <span key={k} style={box} className="flex shrink-0">
          <HostIcon kind={kind} className="size-full" />
        </span>
      ))}
      {marks.more !== null && (
        <span style={{ marginLeft: MARK_GAP }} className="shrink-0">
          {marks.more}
        </span>
      )}
    </>
  );
}

/** A remote branch's card pill: its server's icon, as the canvas draws it, then its name, cut alone when it must be. */
function CardServer({ name, kind }: { name: string; kind: HostKind }) {
  return (
    <>
      <span style={{ width: MARK_SIZE, height: MARK_SIZE, marginRight: MARK_GAP }} className="flex shrink-0">
        <HostIcon kind={kind} className="size-full" />
      </span>
      <span data-pill-name="" className="truncate">
        {name}
      </span>
    </>
  );
}

/**
 * A question to the core about a run: from `anchor` toward `to`. `extend`: the person moved
 * the far end (a Shift+click, a sweep); `key`: by Shift+Up or Shift+Down (the far end is
 * scrolled into view); `renew`: the graph was read again with the run selected. `epoch` is
 * the view's when asked: an answer to an ask made before the run was last dropped is not taken.
 */
type Ask = {
  anchor: string;
  to: RunTo;
  why: "extend" | "key" | "renew";
  epoch: number;
};

/** Everything that changes per frame lives here, outside React. */
class GraphView {
  private generation = -1;
  private known = 0;
  private complete = false;
  /** The completed walk stopped at the limit with older history left. */
  private truncated = false;
  /**
   * Rows the scroll height keeps after a replacement while the previous generation is
   * still drawn, so a new graph that is still being laid out never shortens the view.
   */
  private held = 0;
  private shownRows = 0;
  /** Rows drawn without their data, ever: the scroll script's `data-blank-rows-total`. */
  private blankTotal = 0;
  private lanes = 1;
  private firstDrawn = false;
  private selectedOid: string | null = null;
  /** The selected commit's row in the current generation; -1 while unknown. */
  private selectedIndex = -1;
  /** The selected commit's row as last found, in any generation; null while unknown. */
  private selectedRow: GraphRow | null = null;
  /** A commit to scroll to once its row is known. */
  private revealOid: string | null = null;
  /** A `graph_index_of` is on its way. */
  private locating = false;
  /** The selected run, anchored at `selectedOid`; null when one commit or none is selected. */
  private run: Run | null = null;
  /** The run's ids, built when the run changes: what a frame tests its rows against. */
  private runSet: Set<string> | null = null;
  /*
   * Which ask counts. `ask`, `sendNext`, `answered`, `apply`, `extendByKey` and `forgetAsks`
   * keep these four true:
   * 1. At most one ask is on its way (`asking`), at most one waits (`nextAsk`) and at most one is
   *    undecided (`undecided`); an undecided ask and a waiting one never both exist (the waiting
   *    one is newer and replaces it).
   * 2. The newest ask made (`newest`) always wins. An answer to any other ask may show progress
   *    (a final run from an older move of a sweep is painted) but is never recorded as
   *    undecided, never sent again, and never replaces what a newer ask's answer gave.
   * 3. A renew is not the person's ask: one made by the person while a renew waits, is on its
   *    way or is undecided replaces it for good (an answer to a renew not newest is not taken),
   *    and `renewing` ends when the person's ask is final.
   * 4. Nothing ends with an ask undecided or a renew pending and nothing on its way, nothing
   *    waiting and no progress event to come: every exit (an answer, a discarded answer, a
   *    failure, a shorter run by key, `forgetAsks`) leaves something that will ask, or nothing.
   *    A waiting ask goes out when the one on its way answers, or, held for a newer graph, once
   *    the view has that graph; if reading that graph's length fails, it goes out only with the
   *    next ask or graph event, and nothing promises one.
   */
  /** A `graph_run` is on its way. */
  private asking = false;
  /** The newest ask made since asks were last forgotten; null when none. */
  private newest: Ask | null = null;
  /** The ask sent when the one on its way has answered; a newer ask replaces it. */
  private nextAsk: Ask | null = null;
  /** An answer came from this newer graph: nothing is asked until the view has it (-1: none). */
  private askAfter = -1;
  /**
   * The ask last answered by a walk not yet complete with fewer than two commits, which decides
   * nothing (its commits may not have rows yet), and the view's graph when it answered: asked
   * again once that graph's walk has gone further or another graph is in place. A newer ask
   * replaces it. Null when none.
   */
  private undecided: { q: Ask; generation: number; known: number } | null = null;
  /** The renew failed and was asked again once: a second failure does not ask again. */
  private renewRetried = false;
  /** Moves on whenever the run is dropped: answers to asks made before are not taken. */
  private askEpoch = 0;
  /** The generation the run's rows are of; -1 when not known. A row number is used only in it. */
  private runGeneration = -1;
  /**
   * The graph was read again with the run held, and no answer in it is taken yet: the run is
   * asked for in it, and asked again while the answer decides nothing (see `undecided`). Until
   * then the run stays held and drawn by its ids, and the owner is told nothing.
   */
  private renewing = false;
  /** The Shift+arrow ask on its way or waiting; null when none. */
  private keyAsk: Ask | null = null;
  /** Shift+arrows pressed while `keyAsk` was on its way, in order (1: Down, -1: Up). */
  private readonly keySteps: (1 | -1)[] = [];
  /** During a sweep: the commit last asked for (the anchor's at first); null otherwise. */
  private sweepOid: string | null = null;
  /** During a sweep: the pointer's y in the window. */
  private sweepY = 0;
  /** The animation frame that scrolls the graph during a sweep near an edge; 0 when none. */
  private edgeFrame = 0;
  /** What the current generation was built with; null scope before the first report. */
  private scope: GraphScope | null = null;
  private limit = 0;
  private email: string | null = null;
  /**
   * The commit to reveal for which the scope was changed to All because the scope left it
   * out: asked once per reveal, and its row found gets the notice.
   */
  private widenedFor: string | null = null;
  /** The generation in place when the scope was changed for `widenedFor`. */
  private widenedAt = -1;
  /** The sentence of a Mine graph with no rows last said through the live region. */
  private said: string | null = null;
  /**
   * The scope just changed with a commit selected, or a row of the graph before, still
   * drawn, was chosen: the view goes to it once its row is found, or to the top when the
   * selection is dropped.
   */
  private scopeMoved = false;
  /**
   * Where the view goes after a scope change, once the new graph's rows there have
   * arrived: until then the old rows stay drawn where they are, never a blank view.
   */
  private jumpTop: number | null = null;
  /**
   * The commit `jumpTop` was worked out for, in the graph then in place; null for a jump to the
   * top. A graph replacing that one has the commit elsewhere: it is found there again.
   */
  private jumpOid: string | null = null;
  /**
   * What the last frame drew: its rows (all of one graph, held as they were drawn), how many,
   * and whether they are the graph before's, kept on screen until the graph in place has
   * its rows there. A press, a click, the card and a key resolve against these, never
   * against a graph the screen does not show. Three fields, so a frame allocates nothing.
   */
  private drawnRow: ((index: number) => GraphRow | undefined) | null = null;
  private drawnCount = 0;
  private drawnStale = false;
  /** When the last wheel event came, and when the gesture it belongs to began (`performance.now()`). */
  private lastWheel = -Infinity;
  private wheelFrom = -Infinity;
  /** When a reveal or a scope change, which a wheel turned by hand cancels, was last asked for. */
  private revealedAt = -Infinity;
  private frame = 0;
  private disposed = false;
  private theme: Theme;
  private readonly text = new TextFitter();
  private readonly cache: RowCache;
  private readonly stops: (() => void)[] = [];
  /** A scroll position to go back to once the graph is that long (a tab shown again). */
  private pendingTop: number | null = null;
  private toldTop = 0;
  /** What the repository's ghost marks; null when there is none. */
  private ghost: GhostMarks | null = null;
  /** The branch column's width. */
  private refsWidth = REFS_DEFAULT;
  /** The current local branch and its pill's text; null when HEAD is not on a branch. */
  private current: CurrentBranch | null = null;
  /** The local branch a drag is over, on its commit; null when there is none. */
  private target: { oid: string; name: string; kind: "Local" | "Remote" } | null = null;
  /** The references the marks were worked out from; undefined before the first. */
  private refsSeen: Refs_Serialize | null | undefined = undefined;
  /** Rows arrived (a page, or a new graph) since the last frame: a drag's target is asked again once they are drawn. */
  private rowsArrived = false;
  /** The line below the rows as last handed to the owner (`onEnd`). */
  private endTold: { row: number; text: string } | null = null;
  /**
   * What the pills carry and which remote labels fold (`pillMarks`), worked out once per
   * references read; null before the first read and with no references.
   */
  private marks: PillMarks | null = null;
  /** The graph column's width as last told to the owner; -1 before the first frame. */
  private graphWidth = -1;
  /** Whether author and date were drawn, as last told to the owner. */
  private meta = true;
  /** The width the scroller's scrollbar takes, as last told to the owner. */
  private scrollbar = 0;
  /**
   * The scroller's box and scroll position as the hover listener reads them: read again on
   * the first move after a resize, a scroll or the pointer entering, never per move.
   */
  private boxStale = true;
  private boxLeft = 0;
  private boxTop = 0;
  private boxScroll = 0;
  private boxHeight = 0;
  /** How far the History section's top is above the scroller's: the card may grow up to it. */
  private boxAbove = 0;
  /** The row and side of the branch column under the pointer, as last seen; -1: none. */
  private hoverIndex = -1;
  private hoverColumn = false;
  /**
   * On a row with nothing hidden: the left and right x of each pill with servers' marks,
   * laid out when the pointer reached the row (empty on any other row), and whether the
   * pointer was last over one of them.
   */
  private readonly hoverSpans: number[] = [];
  private hoverOnMarks = false;
  /** Whether the row under the pointer hid something in the branch column, as last seen. */
  private hoverHidden = false;
  private hoverTimer = 0;
  /** A press on the scroller is held: set by `press`, cleared by a move with no button down. */
  private pressHeld = false;
  /** The row whose card shows; null when none does. */
  private shown: HoverTarget | null = null;
  /** The click series under way began on the card (see `doubleClick`). */
  private seriesOnCard = false;
  private cardElement: HTMLElement | null = null;

  constructor(
    private readonly id: RepoId,
    private readonly scroller: HTMLDivElement,
    private readonly spacer: HTMLDivElement,
    private readonly canvas: HTMLCanvasElement,
    private readonly hooks: { current: Hooks },
    restoreTop = 0,
  ) {
    this.pendingTop = restoreTop > 0 ? restoreTop : null;
    scroller.dataset.blankRowsTotal = "0";
    this.cache = createRowCache(id, (repo, start, end) => commands.graphRows(repo, start, end), {
      onRows: () => {
        this.rowsArrived = true;
        this.schedule();
      },
      onError: (e) => this.report(e),
      // A reply from a newer graph: read its length to follow it.
      onNewerGeneration: () => this.refresh(),
    });
    this.theme = this.readTheme();
    this.stops.push(onGraphProgress(id, (p) => this.apply(p)));
    this.setGhost(currentGhost(id));
    this.stops.push(subscribeGhost(id, (g) => this.setGhost(g)));
    this.stops.push(subscribeDrag(() => this.setTarget()));
    this.stops.push(addDropSurface(id, { hit: (x, y) => this.dropAt(x, y) }));
    const themeWatch = new MutationObserver(() => {
      this.theme = this.readTheme();
      this.text.clear();
      this.schedule();
    });
    themeWatch.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
    this.stops.push(() => themeWatch.disconnect());
    scroller.addEventListener("pointermove", this.hoverMove, { passive: true });
    scroller.addEventListener("pointerenter", this.hoverEnter);
    scroller.addEventListener("pointerleave", this.hoverLeave);
    this.stops.push(() => {
      scroller.removeEventListener("pointermove", this.hoverMove);
      scroller.removeEventListener("pointerenter", this.hoverEnter);
      scroller.removeEventListener("pointerleave", this.hoverLeave);
    });
    if (typeof ResizeObserver !== "undefined") {
      const sizeWatch = new ResizeObserver(() => {
        this.boxStale = true;
        // A card placed from the old box would be in the wrong place.
        this.endHover();
        this.schedule();
      });
      sizeWatch.observe(scroller);
      this.stops.push(() => sizeWatch.disconnect());
    }
    this.watchResolution();
    this.stops.push(() => this.stopResolution());
    this.refresh();
  }

  /** Stops watching the pixel ratio; set while it is watched. */
  private stopResolution = () => {};

  /**
   * Watches the pixel ratio the canvas is drawn at: moved to a display with another, the
   * window draws a frame at the new one (nothing else would until a scroll or a resize) and
   * watches that one. Nothing per frame.
   */
  private watchResolution() {
    if (typeof window.matchMedia !== "function") return;
    const query = window.matchMedia(`(resolution: ${window.devicePixelRatio || 1}dppx)`);
    const changed = () => {
      this.stopResolution();
      if (this.disposed) return;
      this.schedule();
      this.watchResolution();
    };
    query.addEventListener("change", changed);
    this.stopResolution = () => query.removeEventListener("change", changed);
  }

  dispose() {
    this.endHover();
    this.endSweep();
    this.disposed = true;
    cancelAnimationFrame(this.frame);
    this.cache.dispose();
    for (const stop of this.stops) stop();
  }

  setRefsWidth(width: number) {
    if (width === this.refsWidth) return;
    this.refsWidth = width;
    this.endHover();
    this.schedule();
  }

  /** The current branch is `name` (null: none); a change schedules a frame, since it may change no row. */
  setCurrent(name: string | null) {
    if (name === (this.current?.name ?? null)) return;
    this.current = name === null ? null : currentBranch(name);
    this.endHover();
    this.schedule();
  }

  /**
   * The references as last read: what the pills carry and which remote labels fold is worked
   * out here, once per read (one compare otherwise), and a change schedules a frame.
   */
  setRefs(refs: Refs_Serialize | null) {
    if (refs === this.refsSeen) return;
    this.refsSeen = refs;
    if (refs === null && this.marks === null) return;
    // The selected commit, alone, as a screen reader last heard it: said again when its marks
    // change (a push made while it stays selected). One row, once per references read.
    const row = this.run === null && this.selectedRow?.oid === this.selectedOid ? this.selectedRow : null;
    const before = row && this.spoken(row);
    const marks = refs === null ? null : pillMarks(refs);
    // A read that moved no mark (most fetches) changes no pixel: no frame, no hover check.
    if (sameMarks(marks, this.marks)) return;
    this.marks = marks;
    if (row) {
      const after = this.spoken(row);
      if (after !== before) this.hooks.current.onLive(after);
    }
    this.rehover();
    this.schedule();
  }

  private setGhost(ghost: Ghost | null) {
    const marks = ghost === null ? null : ghostMarks(ghost);
    if (marks === null && this.ghost === null) return;
    this.ghost = marks;
    this.schedule();
  }

  /** Follows the drag's target: a change of branch schedules a frame. */
  private setTarget() {
    const d = currentDrag();
    const at = d?.repoId === this.id ? d.over : null;
    const kind = at?.kind === "Branch" ? "Local" : at?.kind === "RemoteBranch" ? "Remote" : null;
    const over = kind !== null && at !== null && at.kind !== "Working" ? at.name : null;
    if (over === (this.target?.name ?? null) && kind === (this.target?.kind ?? null)) return;
    const refs = this.hooks.current.refs?.();
    const oid = over === null ? undefined : kind === "Remote" ? (refs?.remotes.find((r) => r.name === over)?.oid ?? undefined) : refs?.locals.find((b) => b.name === over)?.oid;
    this.target = over === null || kind === null || oid === undefined ? null : { oid, name: over, kind };
    this.schedule();
  }

  refresh() {
    commands.graphLen(this.id).then(
      (len) => this.apply(len),
      (e) => {
        // Asks held for the newer graph are held no longer: one waiting goes out with the next
        // ask or graph event, not here (sent now, it would loop while `graph_len` fails and
        // `graph_run` answers from the newer graph).
        this.askAfter = -1;
        this.report(e);
      },
    );
  }

  setScope(scope: GraphScope, failed?: () => void) {
    this.revealedAt = performance.now();
    // The answer is the graph now in place: a new one in `scope`, or, when something
    // replaced the graph in the same moment, the one before. Either is applied as is.
    commands.graphSetScope(this.id, scope).then(
      (len) => this.apply(len),
      (e) => {
        this.report(e);
        if (!this.disposed) failed?.();
      },
    );
  }

  /** Takes in news of the graph's length, from `graph_len` or a progress event. */
  private apply(len: GraphLength) {
    if (this.disposed || len.generation < this.generation) return;
    const replaced = this.generation >= 0 && len.generation > this.generation;
    // Answers and events about one graph arrive in any order: within a generation the
    // view never goes back to fewer rows, nor from complete to walking.
    if (!replaced && len.generation === this.generation && (len.known < this.known || (this.complete && !len.complete))) return;
    if (replaced) {
      this.rowsArrived = true;
      this.held = Math.max(this.held, this.shownRows);
      // Its rows are other commits: the card of a row of the graph before goes.
      this.endHover();
    }
    const email = len.email ?? null;
    if (replaced && this.scope !== null && len.scope !== this.scope) this.scopeChanged();
    const told = len.scope !== this.scope || len.limit !== this.limit || email !== this.email;
    this.scope = len.scope;
    this.limit = len.limit;
    this.email = email;
    if (told) this.hooks.current.onInfo?.({ scope: len.scope, limit: len.limit, email });
    this.generation = len.generation;
    this.known = len.known;
    this.complete = len.complete;
    this.truncated = len.complete && len.truncated === true;
    const end = this.endText();
    // Handed on only when it changes: news that leaves it as it was renders nothing.
    if (end?.row !== this.endTold?.row || end?.text !== this.endTold?.text) {
      this.endTold = end;
      this.hooks.current.onEnd(end);
    }
    // The sentence of a Mine graph with no rows is said once, when it appears: nothing
    // else in the view would say it.
    const sentence = end && this.known === 0 ? end.text : null;
    if (sentence !== null && sentence !== this.said) this.hooks.current.onLive(sentence);
    this.said = sentence;
    this.cache.setKnown(len.known);
    this.cache.setGeneration(len.generation);
    if (replaced) this.selectedIndex = -1;
    // A jump to the selected commit still waiting for its rows was worked out in the graph
    // before (a graph in another scope already dropped it): the commit is found in this one
    // and the view goes to it then.
    if (replaced && this.jumpTop !== null && this.jumpOid !== null) {
      if (this.jumpOid === this.selectedOid) this.scopeMoved = true;
      this.jumpTop = null;
    }
    // Find the selected commit in this graph, or the one to scroll to, until it is known
    // or the walk completes without it.
    if ((this.selectedOid && this.selectedIndex < 0) || this.revealOid) this.locate();
    // A run held is asked for again in this graph (an extension waiting is asked anyway).
    if (this.askAfter >= 0 && this.generation >= this.askAfter) this.askAfter = -1;
    if (replaced && this.run) this.renewing = true;
    if (replaced) this.renewRetried = false;
    // An answer that decided nothing is asked again once this graph's walk has gone further.
    const u = this.undecided;
    if (u !== null && this.nextAsk === null && !this.asking && (u.generation !== this.generation || u.known !== this.known || this.complete)) {
      this.undecided = null;
      this.nextAsk = u.q;
    }
    this.renewIfIdle();
    this.sendNext();
    this.setShownRows();
    this.schedule();
  }

  /** The line below the rows of the current graph, if it has one. */
  private endText(): { row: number; text: string } | null {
    if (this.complete && this.known === 0 && this.scope === "Mine") {
      return { row: 0, text: this.email === null ? NO_EMAIL : noneMine(this.limit, this.truncated, this.email) };
    }
    return this.truncated ? { row: this.known, text: endLine(this.scope ?? "All", this.limit) } : null;
  }

  /**
   * A graph in another scope replaced the one shown: its rows are other commits, so the
   * position means nothing. The view goes to the selection once found, else to the top.
   */
  private scopeChanged() {
    this.pendingTop = null;
    // A jump an earlier scope change left pending was for rows of another graph.
    this.jumpTop = null;
    this.scopeMoved = this.selectedOid !== null;
    if (!this.scopeMoved) {
      // What the live region said was of the graph before.
      this.hooks.current.onLive("");
      this.jumpWhenLoaded(0);
    }
  }

  /**
   * Sets the scroll height. Done here, not through React, so the height, the scroll
   * position and the rows drawn change in the same frame: a graph that ends above the
   * position lands on its last rows at once.
   */
  private setShownRows() {
    const rows = Math.max(this.known, this.held);
    // The end line takes one more row's height below the rows.
    // The line as last handed on is the current graph's: what it is worked out from changes only
    // where it is handed on, so it is not worked out again here.
    const height = (rows + (this.endTold && !this.held ? 1 : 0)) * ROW_HEIGHT;
    if (rows === this.shownRows && this.spacer.style.height === `${height}px`) return;
    this.shownRows = rows;
    this.spacer.style.height = `${height}px`;
    const max = Math.max(0, height - this.scroller.clientHeight);
    if (this.scroller.scrollTop > max) this.scroller.scrollTop = max;
    if (this.pendingTop !== null && (max >= this.pendingTop || this.complete)) {
      this.scroller.scrollTop = Math.min(this.pendingTop, max);
      this.pendingTop = null;
    }
  }

  /** The selection as the owner holds it. */
  select(oid: string | null) {
    if (oid === this.selectedOid) return;
    // The owner drops a run with another selection; so does the view, at once, with every ask
    // made from the selection before (held or not, a run).
    this.forgetAsks();
    this.holdRun(null, -1);
    if (this.revealOid !== oid) this.revealOid = null;
    this.scopeMoved = false;
    this.selectedOid = oid;
    this.selectedIndex = -1;
    this.selectedRow = null;
    // Nothing selected in a Mine graph with no rows (the selection dropped when the scope
    // changed): its sentence stays said, not cleared before a screen reader reads it.
    this.hooks.current.onLive(oid === null && this.said !== null ? this.said : "");
    this.schedule();
    if (oid) this.locate();
  }

  reveal(oid: string) {
    this.revealedAt = performance.now();
    // A new reveal may change the scope again; the same one still on its way may not.
    if (oid !== this.revealOid) this.widenedFor = null;
    this.revealOid = oid;
    this.locate();
  }

  /**
   * A wheel event on the scroller: scrolling by hand cancels a pending reveal, unless it is the
   * tail of a gesture begun before the reveal was asked for (a trackpad's inertia). Two numbers
   * compared per event, nothing more.
   */
  wheeled() {
    const now = performance.now();
    if (now - this.lastWheel > WHEEL_GAP_MS) this.wheelFrom = now;
    this.lastWheel = now;
    if (this.wheelFrom < this.revealedAt) return;
    this.cancelReveal();
  }

  cancelReveal() {
    this.revealOid = null;
    this.pendingTop = null;
    this.scopeMoved = false;
    this.jumpTop = null;
  }

  showRow(index: number, generation: number) {
    if (this.disposed || generation !== this.generation || index >= this.known) return;
    this.revealOid = null;
    // Scrolls there now; the frame that follows reads only the pages then in view.
    this.revealRow(index);
    this.schedule();
    const row = this.cache.get(index);
    if (row) return this.choose(index, row);
    this.fetchRow(index, (r) => this.choose(index, r));
  }

  /**
   * Asks the core for row `index` of the graph in place, whose page is not in memory, and hands
   * it to `take` when it comes: only while the view is mounted, the answer is of the graph that
   * was in place when asked and that graph is still in place, and `still` says the row is still
   * wanted. The one fetch of a single row; every caller adds its own `still`.
   */
  private fetchRow(index: number, take: (row: GraphRow) => void, still: (row: GraphRow) => boolean = () => true) {
    const generation = this.generation;
    commands.graphRows(this.id, index, index + 1).then(
      (page) => {
        const r = page.rows[0];
        if (!this.disposed && r && page.generation === generation && this.generation === generation && still(r)) take(r);
      },
      (e) => this.report(e),
    );
  }

  /**
   * Asks the core where the selected commit and the commit to reveal are. One question
   * at a time; progress events ask again while the walk has not reached them.
   */
  private locate() {
    if (this.locating || this.disposed || this.generation < 0) return;
    const oid = this.revealOid ?? (this.selectedIndex < 0 ? this.selectedOid : null);
    if (!oid) return;
    this.locating = true;
    // An answer of no row given while the walk ran says nothing once it has ended.
    const walking = !this.complete;
    commands.graphIndexOf(this.id, oid).then(
      ({ generation, index, past_limit, outside_scope, needs_exact }) => {
        this.locating = false;
        if (this.disposed) return;
        if (generation > this.generation) return this.refresh();
        if (generation < this.generation) return this.locate();
        if (index !== null) {
          if (oid === this.revealOid) {
            // The commit to show: select it alone, then scroll to it.
            this.revealOid = null;
            this.dropRun();
            if (oid !== this.selectedOid) {
              this.selectedOid = oid;
              this.hooks.current.onSelect(oid);
            }
            if (this.widenedFor === oid) {
              // Shown in the All graph that replaced the scope: the old rows stay drawn
              // until the new ones at the commit have arrived.
              this.widenedFor = null;
              const top = this.revealTop(index);
              // Already in view where the view is: a jump to the top left pending by
              // the scope change would take it away.
              if (top === null) this.jumpTop = null;
              else this.jumpWhenLoaded(top, oid);
              notifyInfo(SHOWING_ALL, null, this.id);
            } else {
              this.revealRow(index);
            }
          }
          if (oid === this.selectedOid) this.foundAt(index);
        } else if (oid === this.revealOid && outside_scope) {
          // The commit to show has no row because of the scope: the scope changes to All,
          // once for this reveal, and the reveal waits for the All graph. Until then (the
          // core may answer with the graph before, still in this scope) nothing more is
          // asked; a selection the scope leaves out is only dropped, below.
          if (this.widenedFor !== oid) {
            this.widenedFor = oid;
            this.widenedAt = this.generation;
            this.setScope("All", () => this.endWidenedReveal(oid));
          } else if (this.generation > this.widenedAt) {
            // A graph after the one the scope was changed from is complete and still
            // leaves the commit out (another scope was chosen meanwhile): the reveal ends.
            this.endWidenedReveal(oid);
          }
        } else if (needs_exact) {
          // This graph is being replaced by the exact walk, which may hold the commit: the
          // reveal and the selection wait for it (its progress asks again).
        } else if (this.complete && walking) {
          // Asked while the walk ran, answered after the view heard it end: the answer may
          // predate the end. Asked again; the next answer decides.
          return this.locate();
        } else if (this.complete) {
          // The walk is over and the commit is not in this graph. A reference to show
          // changes nothing; the selection, if it was this commit, is gone. A commit the
          // walk reached and did not load because it stopped at its limit is older than
          // the rows loaded: that is said. Any other (a stash, a commit no longer in the
          // history) is not in the history the graph walks, so nothing is said.
          // A commit the scope left out (`outside_scope`) is only so for the commit to
          // reveal, above. N is the limit the graph was built with, not its rows.
          if (past_limit) notifyInfo(olderThanLoaded(this.limit), null, this.id);
          if (oid === this.revealOid) {
            this.revealOid = null;
            this.widenedFor = null;
          } else if (oid === this.selectedOid) {
            if (this.scopeMoved) {
              this.scopeMoved = false;
              this.jumpWhenLoaded(0);
            }
            this.dropRun();
            this.hooks.current.onSelect(null);
          }
        }
        // The other commit may still need finding.
        if (oid !== (this.revealOid ?? (this.selectedIndex < 0 ? this.selectedOid : null))) this.locate();
      },
      (e) => {
        this.locating = false;
        // The view no longer waits for the selection's row after a scope change.
        if (this.scopeMoved) {
          this.scopeMoved = false;
          this.schedule();
        }
        this.report(e);
      },
    );
  }

  /** The selected commit is at `index` in the current generation. */
  private foundAt(index: number) {
    this.landAfterScopeChange(index);
    const row = this.cache.get(index);
    if (row) return this.found(index, row);
    this.selectedIndex = index;
    this.fetchRow(
      index,
      (r) => this.found(index, r),
      (r) => r.oid === this.selectedOid,
    );
  }

  private found(index: number, row: GraphRow) {
    this.landAfterScopeChange(index);
    this.selectedIndex = index;
    this.selectedRow = row;
    // With a run still held (a graph read again keeps it), the run is what is selected.
    if (this.run) this.speakRun();
    else this.hooks.current.onLive(this.spoken(row));
    this.schedule();
  }

  /**
   * What a screen reader hears of a selected row: its summary, then each of its local
   * branches whose pill carries marks (a remote branch on the same commit), `main, on origin`.
   */
  private spoken(row: GraphRow): string {
    if (!rowOnRemote(row, this.marks)) return row.summary;
    const parts = [row.summary];
    for (const label of row.refs) {
      const m = marksOf(label, this.marks);
      if (m !== undefined) parts.push(`${oneLine(label.name)}, ${m.spoken}`);
    }
    return parts.join("; ");
  }

  /** After a scope change, the view goes to the selected commit's row, once found. */
  private landAfterScopeChange(index: number) {
    if (!this.scopeMoved) return;
    this.scopeMoved = false;
    this.jumpWhenLoaded(this.revealTop(index), this.selectedOid);
  }

  /**
   * The scope change made to show `oid` did not happen (the command failed, or the graph
   * that followed still leaves it out): the reveal ends, the selection stays as it was.
   */
  private endWidenedReveal(oid: string) {
    if (this.widenedFor !== oid) return;
    this.widenedFor = null;
    if (this.revealOid === oid) this.revealOid = null;
  }

  /** The selected commit as last found; null while unknown. */
  selectedCommit(): CommitTarget | null {
    const row = this.selectedRow;
    if (!row || row.oid !== this.selectedOid) return null;
    return { oid: row.oid, summary: row.summary, isMerge: row.is_merge };
  }

  /**
   * Selects row `index` alone because the person chose it. `stale`: the row is the graph
   * before's, still drawn; its number means nothing in the graph in place, so the commit is
   * found there, and the view goes to it once found, as after a scope change.
   */
  private choose(index: number, row: GraphRow, stale = false) {
    this.dropRun();
    this.revealOid = null;
    this.jumpTop = null;
    this.selectedOid = row.oid;
    if (stale) {
      this.scopeMoved = true;
      this.selectedIndex = -1;
      this.selectedRow = row;
      this.hooks.current.onLive(this.spoken(row));
      this.schedule();
      this.locate();
    } else {
      this.scopeMoved = false;
      this.found(index, row);
    }
    this.scrollIntoView(index);
    this.hooks.current.onSelect(row.oid);
  }

  /** The row the last frame drew at `index`; undefined for none (not loaded, or past the rows drawn). */
  private drawnAt(index: number): GraphRow | undefined {
    return index >= 0 && index < this.drawnCount ? this.drawnRow?.(index) : undefined;
  }

  /**
   * A click on the scroller selects its row. `detail` is the click's count in its series: a
   * first click (1, or 0 where it is not counted) starts a series on the row. With Shift and
   * a commit selected, the run from it toward that row is asked for instead (on the anchor's
   * own row: the anchor alone).
   */
  click(clientY: number, detail = 0, shift = false) {
    if (detail <= 1) this.seriesOnCard = false;
    // A later click of a series begun on the card: the card may have gone (its row was
    // scrolled into view), and the row now under the pointer is not the one chosen.
    else if (this.seriesOnCard) return;
    const top = this.scroller.getBoundingClientRect().top;
    const index = Math.floor((clientY - top + this.scroller.scrollTop) / ROW_HEIGHT);
    const row = this.drawnAt(index);
    this.scroller.focus();
    if (!row) return;
    if (shift && this.selectedOid !== null) {
      if (row.oid === this.selectedOid) this.dropRun();
      else this.ask({ Row: row.oid }, "extend");
      return;
    }
    this.choose(index, row, this.drawnStale);
  }

  /**
   * A press on the scroller: watched, in case it becomes a drag or a sweep (see the header); a
   * watched press focuses the scroller itself.
   */
  press(e: globalThis.PointerEvent) {
    // A card pending or shown goes: the press is on the row, not on a card.
    this.pressHeld = true;
    this.hideCard();
    if (!plainPress(e)) return;
    const at = this.pointAt(e.clientX, e.clientY);
    if (at) this.pressOn(e, at.index, at.row, at.label);
  }

  /**
   * A plain press on `row` (at `index`), on `label`'s pill or on none: a draggable reference's
   * pill drags it; a selected row drags the selection (the run, or the commit); any other row
   * starts a sweep.
   */
  private pressOn(e: globalThis.PointerEvent, index: number, row: GraphRow, label: RefLabel | null) {
    const target = label && this.refTarget(row, label);
    // A worktree's pill is not dragged: the press is on the row.
    if (target && target.kind !== "Worktree") {
      if (watchPress(this.id, e, this.scroller, () => ({ kind: "Ref", target }))) this.scroller.focus();
      return;
    }
    if (row.oid === this.selectedOid || this.runSet?.has(row.oid)) {
      const run = this.run;
      const source: DragSource = run ? { kind: "Run", run } : { kind: "Commit", commit: { oid: row.oid, summary: row.summary, isMerge: row.is_merge } };
      if (watchPress(this.id, e, this.scroller, () => source)) this.scroller.focus();
      return;
    }
    this.sweep(e, index, row.oid);
    this.scroller.focus();
  }

  /**
   * Watches a press on row `index` (commit `oid`, not selected) that may become a sweep: once
   * it is one, that row is chosen and the run extends to the row under the pointer, asked
   * for when that row changes; near an edge the graph scrolls. Cancelled, the anchor alone
   * stays selected.
   */
  private sweep(e: globalThis.PointerEvent, index: number, oid: string) {
    watchSweep(e, this.scroller, {
      start: () => {
        const row = this.drawnAt(index);
        // The graph drawn was replaced under the press: its row is another commit now.
        if (this.disposed || row?.oid !== oid) return;
        // A card pressed goes, as it goes when a drag starts.
        this.hideCard();
        this.choose(index, row, this.drawnStale);
        this.sweepOid = oid;
        this.sweepY = e.clientY;
      },
      move: (_x, y) => {
        if (this.sweepOid === null) return;
        this.sweepY = y;
        this.sweepTo();
        this.edgeScroll();
      },
      end: (reason) => {
        const swept = this.sweepOid !== null;
        this.endSweep();
        if (swept && reason === "cancel" && !this.disposed) this.dropRun();
      },
    });
  }

  /** During a sweep: the run toward the loaded row under the pointer (at the scroller's edge when past it), when that row changed. */
  private sweepTo() {
    const s = this.scroller;
    const top = s.getBoundingClientRect().top;
    const y = Math.min(Math.max(this.sweepY, top), top + s.clientHeight - 1);
    const index = Math.floor((y - top + s.scrollTop) / ROW_HEIGHT);
    const row = this.drawnAt(index);
    if (!row || row.oid === this.sweepOid) return;
    this.sweepOid = row.oid;
    this.ask({ Row: row.oid }, "extend");
  }

  /** How far the graph scrolls this frame for the sweep's pointer; 0 away from the edges. */
  private edgeStepNow(): number {
    const top = this.scroller.getBoundingClientRect().top;
    return edgeStep(this.sweepY, top, top + this.scroller.clientHeight);
  }

  /** Starts scrolling on animation frames while a sweep's pointer is near an edge. */
  private edgeScroll() {
    if (this.edgeFrame || this.sweepOid === null || this.edgeStepNow() === 0) return;
    this.edgeFrame = requestAnimationFrame(this.edgeTick);
  }

  private readonly edgeTick = () => {
    this.edgeFrame = 0;
    if (this.disposed || this.sweepOid === null) return;
    const step = this.edgeStepNow();
    if (step === 0) return;
    const before = this.scroller.scrollTop;
    this.scroller.scrollTop += step;
    // At the end it cannot scroll past: no frame to draw, no row to ask for.
    if (this.scroller.scrollTop !== before) {
      this.scrolled();
      this.sweepTo();
    }
    this.edgeFrame = requestAnimationFrame(this.edgeTick);
  };

  /** The sweep is over: its frame loop ends with it. */
  private endSweep() {
    this.sweepOid = null;
    if (this.edgeFrame) cancelAnimationFrame(this.edgeFrame);
    this.edgeFrame = 0;
  }

  /** The run as the owner holds it; dropped from outside (a new selection), the asks on their way go with it. */
  setRun(run: Run | null) {
    if (run === this.run) return;
    if (run === null) this.forgetAsks();
    this.holdRun(run, -1);
  }

  /** Holds `run`, whose rows are of graph `generation`. */
  private holdRun(run: Run | null, generation: number) {
    this.runGeneration = run === null ? -1 : generation;
    if (sameRun(run, this.run) && run !== null) {
      // The same commits (rows renewed): the frame's set stays.
      this.run = run;
      return;
    }
    this.run = run;
    this.runSet = run && new Set(idsOf(run));
    this.schedule();
  }

  /** The person's run (rows of graph `generation`): held, drawn, and told to the owner. */
  private takeRun(run: Run | null, generation = this.generation) {
    if (run === this.run) return;
    this.holdRun(run, generation);
    this.hooks.current.onRun?.(run);
  }

  /** No answer to an ask made before is taken, no waiting ask is sent, and no Shift+arrow pressed meanwhile acts. */
  private forgetAsks() {
    this.askEpoch++;
    this.nextAsk = null;
    this.newest = null;
    this.undecided = null;
    this.renewing = false;
    this.keyAsk = null;
    this.keySteps.length = 0;
  }

  /** Back to the anchor alone (or nothing): no answer asked for before is taken. */
  private dropRun() {
    this.forgetAsks();
    this.takeRun(null);
  }

  /** The row of the run's far end in the graph in place; -1 while its rows are of another graph. */
  private farRow(run: Run): number {
    return this.runGeneration === this.generation ? far(run).row : -1;
  }

  /** Says the run in the live region, or the anchor once the run is gone. */
  private speakRun() {
    const run = this.run;
    if (run) this.hooks.current.onLive(run.capped ? `${selectedText(run.commits.length)}. ${CAPPED}` : selectedText(run.commits.length));
    else this.hooks.current.onLive(this.selectedRow && this.selectedRow.oid === this.selectedOid ? this.spoken(this.selectedRow) : "");
  }

  /** Asks the core for the run from the selected commit toward `to`; one ask on its way at a time, the newest waiting. */
  private ask(to: RunTo, why: Ask["why"]): Ask | null {
    const anchor = this.selectedOid;
    if (anchor === null || this.disposed) return null;
    // A Shift+arrow ask still waiting, or undecided, is replaced: the steps pressed after it go with it.
    const waiting = this.nextAsk ?? this.undecided?.q;
    if (waiting !== undefined && waiting === this.keyAsk) {
      this.keyAsk = null;
      this.keySteps.length = 0;
    }
    this.undecided = null;
    const q: Ask = { anchor, to, why, epoch: this.askEpoch };
    this.nextAsk = q;
    this.newest = q;
    this.sendNext();
    return q;
  }

  private sendNext() {
    const q = this.nextAsk;
    if (q === null || this.asking || this.askAfter >= 0 || this.disposed) return;
    this.nextAsk = null;
    this.asking = true;
    commands.graphRun(this.id, q.anchor, q.to).then(
      (answer) => {
        this.asking = false;
        if (this.disposed) return;
        this.renewRetried = false;
        this.answered(q, answer);
        this.sendNext();
      },
      (e) => {
        this.asking = false;
        this.endKeyAsk(q);
        this.report(e);
        // A renew still pending (its own ask failed, or the person's that replaced it did) is
        // asked again once: with the walk complete no progress comes to ask it, and the run
        // would keep rows of another graph. A second failure leaves it to the next graph or
        // progress event.
        if (this.complete && !this.renewRetried && !this.disposed && this.renewIfIdle()) this.renewRetried = true;
        this.sendNext();
      },
    );
  }

  /** Asks for the run held in the graph in place, while one is still to be renewed and nothing else is asked; true when it asked. */
  private renewIfIdle(): boolean {
    if (!this.renewing || !this.run || this.nextAsk !== null || this.undecided !== null || this.asking) return false;
    return this.ask({ Row: far(this.run).oid }, "renew") !== null;
  }

  private answered(q: Ask, answer: GraphRun) {
    if (answer.generation !== this.generation) {
      const newer = answer.generation > this.generation;
      // The view follows the newer graph first: nothing is asked until it has it.
      if (newer) this.askAfter = answer.generation;
      // Rows of another graph: asked again in the view's, if nothing newer was asked.
      if (q.epoch === this.askEpoch && q === this.newest) this.nextAsk = q;
      else {
        this.endKeyAsk(q);
        // Overtaken by a shorter run: a renew pending is asked from the run now held.
        this.renewIfIdle();
      }
      if (newer) this.refresh();
      return;
    }
    if (q.epoch !== this.askEpoch || q.anchor !== this.selectedOid) {
      this.endKeyAsk(q);
      // A renew overtaken (by a shorter run) is asked again from the run now held.
      this.renewIfIdle();
      return;
    }
    const newest = q === this.newest;
    // A renew overtaken by the person's ask: that ask decides the run.
    if (q.why === "renew" && !newest) return;
    const run = runOf(q.anchor, answer);
    // An older ask's answer shows progress only when it is a run: no run, final or not, drops
    // nothing while the newer one waits.
    if (!newest && run === null) return this.endKeyAsk(q);
    if (run === null && !answer.complete) {
      // Fewer than two commits from a walk not yet complete decides nothing: what is held stays.
      // The newest ask goes again as the walk goes on (now, if the view already has it ended).
      if (this.complete) this.nextAsk = q;
      else this.undecided = { q, generation: this.generation, known: this.known };
      return;
    }
    // Final: a run found, whatever the walk (the rows it has are final), or less once it ended.
    this.renewing = false;
    if (q.why === "renew") {
      // The same commits keep the run (its rows renewed); anything else leaves the anchor alone.
      if (run !== null && this.run !== null && sameRun(run, this.run)) return this.takeRun(run);
      this.takeRun(null);
      this.speakRun();
      return;
    }
    this.takeRun(run);
    this.speakRun();
    const end = run ? far(run).row : this.selectedIndex;
    if (q.why === "key" && end >= 0) this.scrollIntoView(end);
    if (q === this.keyAsk) {
      // The steps pressed meanwhile act on the run this answer brought, one after another;
      // with a newer ask made since, they go: replayed, they would replace it.
      this.keyAsk = null;
      if (newest) while (this.keyAsk === null && this.keySteps.length > 0) this.extendByKey(this.keySteps.shift()!);
      else this.keySteps.length = 0;
    }
  }

  /** The Shift+arrow ask `q` will bring nothing: the steps pressed after it go too. */
  private endKeyAsk(q: Ask) {
    if (q !== this.keyAsk) return;
    this.keyAsk = null;
    this.keySteps.length = 0;
  }

  /** Shift+Down (1) or Shift+Up (-1): the far end one commit along the run's line, away from or toward the anchor. */
  private extendByKey(step: 1 | -1) {
    // A step pressed while one is on its way acts on the run that one brings.
    if (this.keyAsk !== null) {
      this.keySteps.push(step);
      return;
    }
    const run = this.run;
    // With no run the far end is the anchor.
    const farAbove = run !== null && run.commits[0].oid !== run.anchor;
    if (run !== null && (step > 0) === farAbove) {
      // Toward the anchor: one fewer, without asking; an extension on its way is overtaken.
      const next = shorter(run);
      this.askEpoch++;
      this.nextAsk = null;
      this.undecided = null;
      // Its rows are the run's: of the same graph, or of none known.
      this.takeRun(next, this.runGeneration);
      this.speakRun();
      const index = next ? this.farRow(next) : this.selectedIndex;
      if (index >= 0) this.scrollIntoView(index);
      // A renew pending, with nothing on its way to ask it again, is asked from the run now held.
      this.renewIfIdle();
      return;
    }
    const end = run ? far(run).oid : this.selectedOid!;
    this.keyAsk = this.ask(step > 0 ? { Older: end } : { Newer: end }, "key");
  }

  /** The scroller scrolled: a frame is drawn, and the hover card goes with the row it was on. */
  scrolled() {
    this.boxStale = true;
    this.endHover();
    this.schedule();
  }

  /** The hover listener: with no button down and no drag, a changed row or side of the column, and nothing else, does work. */
  private readonly hoverMove = (e: globalThis.PointerEvent) => {
    if (e.buttons !== 0 || currentDrag() !== null) return;
    this.pressHeld = false;
    this.hoverAt(e.clientX, e.clientY);
  };

  private readonly hoverEnter = () => {
    this.boxStale = true;
  };

  /** Leaving the scroller for anything but the card ends the hover. */
  private readonly hoverLeave = (e: globalThis.PointerEvent) => {
    const to = e.relatedTarget;
    if (this.cardElement !== null && to instanceof Node && this.cardElement.contains(to)) return;
    this.endHover();
  };

  private hoverAt(clientX: number, clientY: number) {
    if (this.boxStale) this.readBox();
    const index = Math.floor((clientY - this.boxTop + this.boxScroll) / ROW_HEIGHT);
    const x = clientX - this.boxLeft;
    const column = x >= 0 && x < this.refsWidth;
    if (index === this.hoverIndex && column === this.hoverColumn) {
      // The same row: only a row whose card waits for a marked pill compares further, x with
      // its spans (two numbers a pill, a handful at most).
      if (this.hoverSpans.length === 0) return;
      const on = this.overSpans(x);
      if (on === this.hoverOnMarks) return;
      this.hoverOnMarks = on;
      // Onto a marked pill: its card is asked for. Off it: one still pending is dropped; one
      // shown stays, as on any row, until the pointer leaves the row and the card.
      if (on) {
        if (!this.hoverTimer && this.shown === null) this.startCard(index);
      } else if (this.shown === null) this.hideCard();
      return;
    }
    this.hoverIndex = index;
    this.hoverColumn = column;
    this.hoverSpans.length = 0;
    this.hoverOnMarks = false;
    this.hideCard();
    this.hoverHidden = false;
    if (!column) return;
    const row = this.drawnAt(index);
    if (!row || row.refs.length === 0) return;
    this.hoverHidden = hiddenLabels(row, this.refsWidth, this.current, this.text, this.marks);
    if (!this.hoverHidden) {
      // Nothing hidden: the card only for a pill with marks, under the pointer.
      markedSpans(row, this.refsWidth, this.current, this.text, this.marks, this.hoverSpans);
      this.hoverOnMarks = this.overSpans(x);
      if (!this.hoverOnMarks) return;
    }
    this.startCard(index);
  }

  /**
   * The marks changed (a references read): when the row under the pointer now hides
   * something else or has other marked pills, the hover there ends and the next move looks
   * again. Once per references read, for that one row; nothing when the pointer is on none.
   */
  private rehover() {
    if (this.hoverIndex < 0 || !this.hoverColumn) return;
    const row = this.drawnAt(this.hoverIndex);
    const hidden = row !== undefined && row.refs.length > 0 && hiddenLabels(row, this.refsWidth, this.current, this.text, this.marks);
    const spans: number[] = [];
    if (row !== undefined && !hidden) markedSpans(row, this.refsWidth, this.current, this.text, this.marks, spans);
    if (hidden === this.hoverHidden && spans.length === this.hoverSpans.length && spans.every((x, i) => x === this.hoverSpans[i])) return;
    this.endHover();
  }

  /** Whether canvas x is on one of `hoverSpans`. */
  private overSpans(x: number): boolean {
    const spans = this.hoverSpans;
    for (let i = 0; i < spans.length; i += 2) if (x >= spans[i] && x < spans[i + 1]) return true;
    return false;
  }

  /** The card of row `index` shows after `HOVER_MS`. */
  private startCard(index: number) {
    this.hoverTimer = window.setTimeout(() => this.showCard(index), HOVER_MS);
    // From now on a key or a press anywhere cancels it, as they hide a card shown.
    window.addEventListener("keydown", this.hideCard, true);
    window.addEventListener("pointerdown", this.pressOutside, true);
  }

  private readBox() {
    const s = this.scroller;
    const box = s.getBoundingClientRect();
    this.boxLeft = box.left;
    this.boxTop = box.top;
    this.boxScroll = s.scrollTop;
    this.boxHeight = s.clientHeight;
    // The graph's own box sits in the History section (its offset parent).
    this.boxAbove = s.parentElement?.offsetTop ?? 0;
    this.boxStale = false;
  }

  private showCard(index: number) {
    const row = this.drawnAt(index);
    // Never under a held button or a drag: the press's release must land where it began.
    // Nor under the cover (inert since the timer started) or beside an open menu, which has
    // no backdrop: asked here, once per card, never per move.
    if (this.disposed || !row || this.pressHeld || currentDrag() !== null) return this.hideCard();
    if (this.scroller.closest("[inert]") !== null || document.querySelector('[role="menu"]') !== null) return this.hideCard();
    // Shown: its listeners stay, as they hide it.
    this.hoverTimer = 0;
    this.shown = { index, oid: row.oid };
    this.hooks.current.onCard(this.shown);
  }

  /** Hides the card and drops a pending one; the row under the pointer stays as seen. */
  readonly hideCard = () => {
    // Nothing pending and nothing shown: the listeners are not there (every scroll comes here).
    if (!this.hoverTimer && this.shown === null) return;
    if (this.hoverTimer) {
      clearTimeout(this.hoverTimer);
      this.hoverTimer = 0;
    }
    // Listened for while a card is pending or shown.
    window.removeEventListener("keydown", this.hideCard, true);
    window.removeEventListener("pointerdown", this.pressOutside, true);
    if (this.shown === null) return;
    this.shown = null;
    this.hooks.current.onCard(null);
  };

  /** Hides the card and forgets the row under the pointer: the next move looks again. */
  private endHover() {
    this.hoverIndex = -1;
    this.hoverSpans.length = 0;
    this.hideCard();
  }

  private readonly pressOutside = (e: globalThis.PointerEvent) => {
    // A right click opens a menu or nothing; a menu opened from the graph hides the card itself.
    if (e.button !== 0 || e.ctrlKey) return;
    const at = e.target;
    if (this.cardElement !== null && at instanceof Node && this.cardElement.contains(at)) return;
    this.hideCard();
  };

  setCardElement(el: HTMLElement | null) {
    this.cardElement = el;
  }

  /** The pointer left the card: kept only when it is back on the same row's part of the column. */
  leftCard(e: globalThis.PointerEvent) {
    const to = e.relatedTarget;
    if (e.buttons === 0 && to instanceof Node && this.scroller.contains(to)) this.hoverAt(e.clientX, e.clientY);
    else this.endHover();
  }

  /** What the card of `target` shows and where; null when its row is no longer there. */
  card(target: HoverTarget) {
    const row = this.drawnAt(target.index);
    if (!row || row.oid !== target.oid) return null;
    const labels = fullLabels(row, this.current, this.marks);
    const marks = this.marks;
    // A pill with marks is followed by one line per remote it is on.
    let lines = labels.length;
    for (const { label } of labels) lines += marksOf(label, marks)?.where.length ?? 0;
    const height = 2 * CARD_EDGE + lines * PILL_HEIGHT + (lines - 1) * CARD_GAP;
    const rowTop = target.index * ROW_HEIGHT - this.boxScroll;
    let top = rowTop;
    // Past the bottom edge: it grows upward from the row. Either way, never above the History section.
    if (top + height > this.boxHeight) top = rowTop + ROW_HEIGHT - height;
    top = Math.max(top, -this.boxAbove);
    return {
      labels,
      marksOf: (label: RefLabel) => marksOf(label, marks),
      kindOf: (label: RefLabel) => remoteKind(label, marks),
      tick: this.current?.text ?? "",
      theme: this.theme,
      lane: this.theme.lanes[row.color % this.theme.lanes.length],
      top,
      maxHeight: this.boxAbove + this.boxHeight,
    };
  }

  /**
   * A label's text in the card: its name in full; for a worktree, `Worktree at PATH` (`Main
   * worktree at PATH` for the main one) and the branch checked out there.
   */
  cardText(label: RefLabel): string {
    if (label.kind !== "Worktree") return label.name;
    const w = worktreeAt(this.hooks.current.refs?.() ?? null, label.name);
    const branch = w?.branch ?? null;
    return `${w?.is_main ? "Main worktree" : "Worktree"} at ${oneLine(label.name)}${branch === null ? "" : `, on ${oneLine(branch)}`}`;
  }

  /** A press on the card: as a press on that label's pill in the row (`label`), or on the row (null). */
  pressCard(e: globalThis.PointerEvent, target: HoverTarget, label: { label: RefLabel; ticked: boolean } | null) {
    const row = this.drawnAt(target.index);
    if (!row || row.oid !== target.oid || !plainPress(e)) return;
    this.pressOn(e, target.index, row, label?.label ?? null);
  }

  /** A click on the card chooses its row, as a click on the row does. */
  chooseCard(target: HoverTarget) {
    this.seriesOnCard = true;
    const row = this.drawnAt(target.index);
    if (row && row.oid === target.oid) this.choose(target.index, row, this.drawnStale);
  }

  /** A double-click on a card's pill: as on that pill in the row; the card hides when a branch to switch to is handed over. */
  switchCard(target: HoverTarget, label: RefLabel) {
    const row = this.drawnAt(target.index);
    if (row && row.oid === target.oid && this.switchTo(row, label)) this.hideCard();
  }

  /**
   * A double-click on the scroller: a local or a remote branch's pill there is handed over to
   * switch to. Not when its first click was on the card: choosing the card's row may scroll
   * it into view, which hides the card, and the rest of the pair lands on whatever row lies
   * under the card's pill.
   */
  doubleClick(clientX: number, clientY: number) {
    if (this.seriesOnCard) return;
    const at = this.pointAt(clientX, clientY);
    if (at?.label) this.switchTo(at.row, at.label);
  }

  /**
   * Hands `label`'s branch on `row` to the owner to switch to; true when the owner ran
   * something for it (the card hides then), as it answers; when it does not answer: not with no `onSwitch`, nor for the current
   * branch, a remote branch whose local branch is the current one, or a worktree that is this
   * tab's own or whose folder is gone, on which a switch does nothing.
   */
  private switchTo(row: GraphRow, label: RefLabel): boolean {
    const { name, kind } = label;
    const oid = row.oid;
    const onSwitch = this.hooks.current.onSwitch;
    if (!onSwitch) return false;
    // Another worktree's pill opens its tab.
    if (kind === "Worktree") {
      const target = this.refTarget(row, label);
      if (target === null) return false;
      return onSwitch(target) ?? (target.kind === "Worktree" && !target.isCurrent && !target.missing);
    }
    if (kind === "Local") {
      const isHead = name === this.headBranch();
      return onSwitch({ kind, name, oid, isHead }) ?? !isHead;
    }
    if (kind !== "Remote") return false;
    // The local branch a remote branch switches to is the part after the remote's name.
    return onSwitch({ kind, name, oid }) ?? name.slice(name.indexOf("/") + 1) !== this.headBranch();
  }

  /** A wheel turned over the card scrolls the graph by as much (lines are rows). */
  wheelCard(deltaY: number, deltaMode: number) {
    this.cancelReveal();
    this.scroller.scrollTop += deltaMode === 0 ? deltaY : deltaY * ROW_HEIGHT;
  }

  /** A secondary click on the card: `label`'s menu (a pill), or the row's (null), at the pointer. */
  menuCard(target: HoverTarget, label: RefLabel | null, clientX: number, clientY: number) {
    const row = this.drawnAt(target.index);
    if (!row || row.oid !== target.oid) return this.hideCard();
    this.openMenu(target.index, row, label, clientX, clientY);
  }

  /** The row at a window point, its index, and the label drawn there (null: none); null for no loaded row or the scrollbar. */
  private pointAt(clientX: number, clientY: number, box = this.scroller.getBoundingClientRect()): { index: number; row: GraphRow; label: RefLabel | null } | null {
    const at = this.rowAt(clientX, clientY, box);
    return at && { index: at.index, row: at.row, label: labelAt(at.row, at.x, this.refsWidth, this.current, at.ghost, this.text, this.marks) };
  }

  /** The loaded row at a window point, its index, the x in it, and the ghost's pill text it carries; null for no loaded row or the scrollbar. */
  private rowAt(clientX: number, clientY: number, box = this.scroller.getBoundingClientRect()): { index: number; row: GraphRow; x: number; ghost: string | null } | null {
    const s = this.scroller;
    const x = clientX - box.left;
    const width = s.clientWidth;
    if (x >= width - SCROLLBAR) return null;
    const index = Math.floor((clientY - box.top + s.scrollTop) / ROW_HEIGHT);
    const row = this.drawnAt(index);
    if (!row) return null;
    // Laid out as drawn: with the ghost's pill when this row carries it.
    const ghost = this.ghost?.label?.oid === row.oid ? this.ghost.label.text : null;
    return { index, row, x, ghost };
  }

  /**
   * The drop surface: the local or remote branch whose pill is at a window point; nothing
   * outside the branch column's visible box (a row scrolled out of view is not there) or
   * while the graph is inert.
   */
  private dropAt(clientX: number, clientY: number): DropAt | null {
    const s = this.scroller;
    if (inertNow(s)) return null;
    const box = s.getBoundingClientRect();
    if (clientX < box.left || clientX >= box.left + this.refsWidth || clientY < box.top || clientY >= box.top + s.clientHeight) return null;
    const label = this.pointAt(clientX, clientY, box)?.label;
    if (label?.kind === "Remote") return { kind: "RemoteBranch", name: label.name };
    if (!label || label.kind !== "Local") return null;
    return { kind: "Branch", name: label.name, current: label.name === this.headBranch() };
  }

  /** The current local branch, as the owner knows it now. */
  private headBranch(): string | null {
    return headBranch(this.hooks.current.refs?.(), this.hooks.current.head);
  }

  /**
   * The reference a pill on `row` stands for, which it drags and whose menu it opens: a
   * local branch (the current one included), a remote branch, a tag, or another worktree
   * (its menu only: it is not dragged); null for HEAD's, and for a worktree no longer listed.
   */
  private refTarget(row: GraphRow, label: RefLabel): RefTarget | null {
    const { name, kind } = label;
    const oid = row.oid;
    if (kind === "Local") return { kind, name, oid, isHead: name === this.headBranch() };
    if (kind === "Remote" || kind === "Tag") return { kind, name, oid };
    if (kind === "Worktree") {
      const w = worktreeAt(this.hooks.current.refs?.() ?? null, name);
      return w && worktreeTarget(w);
    }
    return null;
  }

  /** A right click at a point: the menu of the pill or the row there (see the header); true when one opened. */
  menuAt(clientX: number, clientY: number): boolean {
    const at = this.rowAt(clientX, clientY);
    if (!at) return false;
    return this.openMenu(at.index, at.row, pillAt(at.row, at.x, this.refsWidth, this.current, at.ghost, this.text, this.marks), clientX, clientY);
  }

  /**
   * Opens the menu of what was right-clicked on `row` (at `index`): a reference's pill, the
   * row itself (null), or nothing (the count, a ghost's pill, HEAD's pill). A row of the run
   * opens the run's menu; with a run selected, any other row is selected first. The card
   * hides when a menu opens; true when one did.
   */
  private openMenu(index: number, row: GraphRow, pill: RefLabel | "count" | "ghost" | null, clientX: number, clientY: number): boolean {
    if (typeof pill === "string") return false;
    const { onMenu, onRefMenu, onRunMenu } = this.hooks.current;
    if (pill === null) {
      const run = this.run;
      if (run && this.runSet?.has(row.oid)) {
        if (!onRunMenu) return false;
        this.hideCard();
        onRunMenu(run, clientX, clientY);
        return true;
      }
      if (!onMenu) return false;
      this.hideCard();
      if (run) this.choose(index, row, this.drawnStale);
      onMenu({ oid: row.oid, summary: row.summary, isMerge: row.is_merge }, clientX, clientY);
      return true;
    }
    const target = this.refTarget(row, pill);
    if (!target || !onRefMenu) return false;
    this.hideCard();
    onRefMenu(target, clientX, clientY);
    return true;
  }

  /** Opens the selected row's menu below it, when it is known; with a run, the run's below its far end. */
  menuForSelection() {
    const run = this.run;
    if (run) {
      const onRunMenu = this.hooks.current.onRunMenu;
      if (!onRunMenu) return;
      // While the run's rows are of an older graph: at the anchor's row, not scrolled to; with
      // neither known, nothing opens (as for one commit whose row is not known).
      const end = this.farRow(run);
      const at = end >= 0 ? end : this.selectedIndex;
      if (at < 0) return;
      if (end >= 0) this.scrollIntoView(at);
      const box = this.scroller.getBoundingClientRect();
      onRunMenu(run, box.left + this.refsWidth + 48, box.top + (at + 1) * ROW_HEIGHT - this.scroller.scrollTop);
      return;
    }
    const index = this.selectedIndex;
    if (index < 0 || !this.hooks.current.onMenu) return;
    const row = this.cache.get(index);
    if (row) return this.menuBelow(index, row);
    // Its page is not in memory (the view was scrolled far from it): the row is asked for, and
    // the menu opens when it comes, unless the graph or the selection changed meanwhile.
    const from = this.selectedOid;
    this.fetchRow(
      index,
      (r) => this.menuBelow(index, r),
      () => this.selectedOid === from && this.selectedIndex === index,
    );
  }

  /** Opens the menu of `row`, the selected commit's at `index`, below it, scrolled into view. */
  private menuBelow(index: number, row: GraphRow) {
    const onMenu = this.hooks.current.onMenu;
    // The row at that number must be the selected commit: the cache may already hold a newer
    // graph the view has not followed yet, where the number is another commit.
    if (!onMenu || row.oid !== this.selectedOid) return;
    this.scrollIntoView(index);
    const box = this.scroller.getBoundingClientRect();
    const y = box.top + (index + 1) * ROW_HEIGHT - this.scroller.scrollTop;
    onMenu({ oid: row.oid, summary: row.summary, isMerge: row.is_merge }, box.left + this.refsWidth + 48, y);
  }

  /** Handles a key (`shift`: with Shift held); true when it was used. */
  key(key: string, shift = false): boolean {
    const s = this.scroller;
    const page = Math.max(ROW_HEIGHT, s.clientHeight - ROW_HEIGHT);
    switch (key) {
      case "Escape":
        // With a run: the anchor alone. With none, the key is not the graph's.
        if (this.run === null) return false;
        this.dropRun();
        this.speakRun();
        return true;
      case "ArrowDown":
      case "ArrowUp": {
        const step = key === "ArrowDown" ? 1 : -1;
        if (shift && this.selectedOid !== null) {
          this.extendByKey(step);
          return true;
        }
        // While the graph before is drawn, the keys move over its rows, as the screen shows them.
        const stale = this.drawnStale;
        const at = stale ? this.drawnIndexOf(this.selectedOid) : this.selectedIndex;
        // Up from the top row, or with nothing selected: to the row above the graph.
        const leave = this.hooks.current.onLeaveTop;
        if (step < 0 && leave && (this.selectedOid === null || at === 0)) {
          leave();
          return true;
        }
        const [first] = visibleRange(s.scrollTop, s.clientHeight, stale ? this.drawnCount : this.known);
        const index = at >= 0 ? at + step : first;
        if (stale) {
          const row = this.drawnAt(index);
          if (row) this.choose(index, row, true);
          return true;
        }
        if (this.truncated && at >= 0 && index === this.known) {
          // Past the last row of a cut graph: its end line, read out and scrolled to.
          this.scrollIntoView(index);
          this.hooks.current.onLive(endLine(this.scope ?? "All", this.limit));
          return true;
        }
        if (index < 0 || index >= this.known) return true;
        const row = this.cache.get(index);
        if (row) this.choose(index, row);
        // Its page is not in memory (the view was scrolled away from the selection): the row is asked for.
        else this.chooseFetched(index);
        return true;
      }
      case " ":
        // Space and Shift+Space scroll the scroller by themselves (not used here), by hand.
        this.cancelReveal();
        return false;
      case "PageDown":
        this.cancelReveal();
        s.scrollTop += page;
        return true;
      case "PageUp":
        this.cancelReveal();
        s.scrollTop -= page;
        return true;
      case "Home":
        this.cancelReveal();
        s.scrollTop = 0;
        return true;
      case "End":
        this.cancelReveal();
        s.scrollTop = s.scrollHeight;
        return true;
      default:
        return false;
    }
  }

  /**
   * The row of commit `oid` among the rows the last frame drew in view; -1 when it is not
   * there. Asked on a key, never per frame: a viewport's rows at most.
   */
  private drawnIndexOf(oid: string | null): number {
    if (oid === null) return -1;
    const s = this.scroller;
    const [first, last] = visibleRange(s.scrollTop, s.clientHeight, this.drawnCount);
    for (let i = first; i < last; i++) if (this.drawnAt(i)?.oid === oid) return i;
    return -1;
  }

  /**
   * Row `index` of the graph in place, whose page is not in memory, is asked for and chosen
   * when it comes: unless the graph was replaced or another commit was selected meanwhile.
   */
  private chooseFetched(index: number) {
    const from = this.selectedOid;
    this.fetchRow(
      index,
      (r) => this.choose(index, r),
      () => this.selectedOid === from,
    );
  }

  private scrollIntoView(index: number) {
    const s = this.scroller;
    const top = index * ROW_HEIGHT;
    if (top < s.scrollTop) s.scrollTop = top;
    else if (top + ROW_HEIGHT > s.scrollTop + s.clientHeight) s.scrollTop = top + ROW_HEIGHT - s.clientHeight;
  }

  /** Scrolls row `index` to the middle unless it is already in view. */
  private revealRow(index: number) {
    this.jumpTop = null;
    const top = this.revealTop(index);
    if (top !== null) this.scroller.scrollTop = top;
  }

  /** Where `revealRow` scrolls to for row `index`; null when it is already in view. */
  private revealTop(index: number): number | null {
    const s = this.scroller;
    const top = index * ROW_HEIGHT;
    if (top >= s.scrollTop && top + ROW_HEIGHT <= s.scrollTop + s.clientHeight) return null;
    return Math.max(0, top - s.clientHeight / 2);
  }

  /** Scrolls to `top` (if not null), worked out for commit `oid` (null: none), in the first frame that has the new rows there. */
  private jumpWhenLoaded(top: number | null, oid: string | null = null) {
    if (top === null) return;
    this.jumpTop = top;
    this.jumpOid = oid;
    this.schedule();
  }

  /**
   * Plans the rows at the pending jump's position and, once the current generation has
   * every one of them, scrolls there. True when the view is now there.
   */
  private landJump(height: number): boolean {
    const top = this.jumpTop!;
    const [first, last] = visibleRange(top, height, this.complete ? this.known : Number.MAX_SAFE_INTEGER);
    this.cache.ensure(Math.max(0, first - 1), last);
    for (let i = first; i < last; i++) if (!this.cache.get(i)) return false;
    this.jumpTop = null;
    this.scroller.scrollTop = top;
    return true;
  }

  /** Asks for a draw in the next animation frame; one at a time. */
  schedule() {
    if (this.frame || this.disposed) return;
    this.frame = requestAnimationFrame(() => {
      this.frame = 0;
      if (!this.disposed) this.draw();
    });
  }

  private draw() {
    const s = this.scroller;
    const width = s.clientWidth;
    const height = s.clientHeight;
    // Read with the sizes, before this frame writes any style: no layout forced.
    const scrollbar = Math.max(0, s.offsetWidth - width);
    const dpr = window.devicePixelRatio || 1;
    const pixelWidth = Math.round(width * dpr);
    const pixelHeight = Math.round(height * dpr);
    if (this.canvas.width !== pixelWidth || this.canvas.height !== pixelHeight) {
      this.canvas.width = pixelWidth;
      this.canvas.height = pixelHeight;
      this.canvas.style.width = `${width}px`;
      this.canvas.style.height = `${height}px`;
    }
    // Kept for when the tab is shown again; not while a restore is still waiting.
    if (this.pendingTop === null && s.scrollTop !== this.toldTop) {
      this.toldTop = s.scrollTop;
      this.hooks.current.onScrolled?.(s.scrollTop);
    }
    const ctx = this.canvas.getContext("2d");
    if (!ctx) return;
    // A jump after a scope change waits for its rows, and before it, a kept selection
    // waits for its row to be found; meanwhile the rows in view (the old graph's) stay
    // drawn where they are, and only a jump's rows are asked for.
    const waiting = (this.jumpTop !== null && !this.landJump(height)) || this.scopeMoved;
    let scrollTop = s.scrollTop;
    let [first, last] = visibleRange(scrollTop, height, this.shownRows);
    if (!waiting) this.cache.ensure(Math.max(0, first - 1), last);
    // The current graph's rows once it has all of them for this range (up to its end if
    // it is complete); until then the previous graph's, if they cover it. Never a mix.
    // While a jump waits, the new graph never counts as covering the old position, even
    // when it ends above it: the old rows stay drawn there.
    const currentLast = () => (this.complete && !waiting ? Math.min(last, this.known) : last);
    let view = this.cache.view(first, last, currentLast());
    // A kept selection waiting for its row, with no rows of the graph before to keep here (the
    // view was scrolled meanwhile): the rows in view are asked for, so the view is not blank
    // for as long as the walk takes. Not while a jump waits: its rows are the ones asked for.
    if (waiting && this.jumpTop === null && !view.stale && !view.covered) this.cache.ensure(Math.max(0, first - 1), last);
    // The old height is kept until the new graph covers the view or is complete; then
    // the view may end above the position, and lands on the new graph's last rows.
    if (this.held && !waiting && (view.covered || this.complete)) {
      // Rows the new graph has in view exist even when its length, as last heard, ends above
      // them: the height keeps them, so the view does not jump. Only while held: no per-frame work.
      this.held = this.complete ? 0 : Math.min(this.held, last);
      if (this.held <= this.known) this.held = 0;
      this.setShownRows();
      scrollTop = s.scrollTop;
      [first, last] = visibleRange(scrollTop, height, this.shownRows);
      this.cache.ensure(Math.max(0, first - 1), last);
      view = this.cache.view(first, last, currentLast());
    }
    const rowCount = view.stale ? this.shownRows : this.known;
    this.drawnRow = view.row;
    this.drawnCount = rowCount;
    this.drawnStale = view.stale;
    const result = drawGraph({
      ctx,
      width,
      height,
      dpr,
      scrollTop,
      rowCount,
      row: view.row,
      selectedOid: this.selectedOid,
      run: this.runSet,
      theme: this.theme,
      lanes: this.lanes,
      now: Date.now() / 1000,
      text: this.text,
      ghost: this.ghost,
      refsWidth: this.refsWidth,
      current: this.current,
      target: this.target,
      marks: this.marks,
    });
    if (result.graphWidth !== this.graphWidth || result.meta !== this.meta || scrollbar !== this.scrollbar) {
      this.graphWidth = result.graphWidth;
      this.meta = result.meta;
      this.scrollbar = scrollbar;
      this.hooks.current.onGraphWidth?.(result.graphWidth, result.meta, scrollbar);
    }
    // New rows now drawn under a still pointer during a drag: the pill there gets its mark
    // (once per arrival, never per frame).
    if (this.rowsArrived) {
      this.rowsArrived = false;
      if (currentDrag()?.repoId === this.id) redoDropTarget(this.id);
    }
    if (result.blank > 0) {
      this.blankTotal += result.blank;
      s.dataset.blankRowsTotal = String(this.blankTotal);
    }
    if (result.lanesUsed > this.lanes) {
      // Make room for the lanes just seen; the graph column only grows.
      this.lanes = result.lanesUsed;
      this.schedule();
    }
    if (this.selectedOid && this.selectedIndex < 0) {
      for (let i = first; i < last; i++) {
        const row = this.cache.get(i);
        if (row?.oid === this.selectedOid) this.found(i, row);
      }
    }
    if (result.drawn > 0 && !this.firstDrawn) {
      this.firstDrawn = true;
      markFirstGraphRows();
    }
    if (this.firstDrawn && this.complete) scrollIfMeasuring(s);
  }

  private readTheme(): Theme {
    return readTheme(document.documentElement, getComputedStyle(this.scroller).fontFamily || "sans-serif");
  }

  private report(e: unknown) {
    if (!this.disposed) this.hooks.current.onError?.(e);
  }
}

/** Whether two sets of pill marks draw, fold and say the same: every map entry, field by field. */
function sameMarks(a: PillMarks | null, b: PillMarks | null): boolean {
  if (a === null || b === null) return a === b;
  return (
    sameMap(a.local, b.local, sameBranchMarks) &&
    sameMap(a.foldsInto, b.foldsInto, sameList) &&
    sameMap(a.kindOf, b.kindOf, (x, y) => x === y)
  );
}

function sameMap<T>(a: ReadonlyMap<string, T>, b: ReadonlyMap<string, T>, same: (x: T, y: T) => boolean): boolean {
  if (a.size !== b.size) return false;
  for (const [key, x] of a) {
    const y = b.get(key);
    if (y === undefined || !same(x, y)) return false;
  }
  return true;
}

function sameList<T>(a: readonly T[], b: readonly T[]): boolean {
  return a.length === b.length && a.every((x, i) => x === b[i]);
}

function sameBranchMarks(a: BranchMarks, b: BranchMarks): boolean {
  return a.more === b.more && a.total === b.total && a.spoken === b.spoken && sameList(a.kinds, b.kinds) && sameList(a.where, b.where);
}
