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
 * scrollbar's column or below the last row nothing opens. A secondary press, and on macOS
 * a Control-press, starts no drag, hides no card and cancels no reveal; on Windows and
 * Linux a Control-press is a modified press, which drags and sweeps nothing either.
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
 * taken: when it is still the newest ask, it is asked again in the view's graph (for a newer
 * graph, once the view has it). A run taken is drawn (its ids
 * made into a set once, which each frame tests its rows against) and said in the live
 * region (`3 commits selected`, and when the run stopped at its most commits, that too).
 * When the graph is read again with a run selected, the run is asked again from the anchor
 * to its far end: the same commits keep it, anything else leaves the anchor alone.
 *
 * During a drag the graph is one of the repository's drop surfaces: a local or a remote
 * branch's pill under the pointer, in the branch column's visible box, found by the layout
 * that draws it, takes the drop (`dropAt`); nothing else in
 * the graph does, and nothing at all while the graph is inert under an open diff. The
 * view follows the drag's target outside React, as it follows the ghost: a change of
 * target schedules one frame, which rings that pill on its commit's row.
 *
 * Hovering a row's part of the branch column for 120 ms, when that row hides something
 * there (a name cut, a `+N`), shows a card over the row with every label in full
 * (`HoverCard`). It is the one listener for pointer movement with no button down: it does
 * arithmetic on a box read on resize and scroll, and, beyond clearing the press it tracks,
 * touches state only when the row or the side of the column under the pointer changes. On
 * a row where nothing is hidden, the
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
import { useEffect, useImperativeHandle, useRef, useState, type KeyboardEvent, type MouseEvent, type PointerEvent, type Ref } from "react";
import { commands, type GraphLength, type GraphRow, type GraphScope, type HeadState, type RefLabel, type Refs_Serialize, type RepoId } from "../../ipc/bindings";
import { onGraphProgress } from "../../ipc/events";
import { markFirstGraphRows, scrollIfMeasuring } from "../../measure/measure";
import { addDropSurface, currentDrag, inertNow, redoDropTarget, subscribeDrag, watchPress, type DragSource, type DropAt } from "../drag/drag";
import { currentGhost, subscribeGhost, type Ghost } from "../ghost/ghostStore";
import { ghostMarks, type GhostMarks } from "../ghost/ghostText";
import { notifyInfo } from "../oplog/Notice";
import type { CommitTarget } from "../refs/actions";
import type { RefTarget } from "../refs/target";
import { oneLine } from "../oplog/text";
import { worktreeAt, worktreeTarget } from "../worktrees/worktrees";
import {
  BAR_WIDTH,
  currentBranch,
  drawGraph,
  GRAPH_MIN,
  labelAt,
  PAD,
  pillAt,
  readTheme,
  REFS_DEFAULT,
  ROW_HEIGHT,
  TextFitter,
  type CurrentBranch,
  type Theme,
  visibleRange,
} from "./draw";
import { Hover, HoverCard, type HoverTarget } from "./hoverCard";
import { endLine, NO_EMAIL, noneMine, olderThanLoaded, SHOWING_ALL } from "./limitText";
import { marksOf, pillMarks, rowOnRemote, sameMarks, type PillMarks } from "./remoteMarks";
import { createRowCache, type RowCache } from "./rowCache";
import type { Run } from "./run";
import { RunAsks } from "./runAsks";
import { edgeStep, watchSweep } from "./sweep";
import { secondaryPress } from "../menu/contextGuard";

/**
 * What the graph in place was built with, as the core reports it: its scope, its commit
 * limit, and `user.email` when it started (`null` when Git has none).
 */
export type GraphInfo = { scope: GraphScope; limit: number; email: string | null };

/** What other parts of the interface can ask of the graph. */
export type GraphHandle = {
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

/** What the owner (the workspace) hands the graph of one tab. */
type Props = {
  /** The tab whose graph this is; a new id builds a new view (`GraphView`) from scratch. */
  repoId: RepoId;
  /** The selected commit as the owner holds it; null when none is. Found by id, never by row. */
  selectedOid: string | null;
  /** A row was chosen, or the selected commit no longer exists (`null`). */
  onSelect: (oid: string | null) => void;
  /** A question to the core failed; never called once the view is disposed. */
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
  /** Receives the handle other parts of the interface ask the graph through. */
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

/**
 * Wheel events closer together than this are one gesture (a trackpad's inertia sends them
 * about every 16 ms after the fingers lift).
 */
const WHEEL_GAP_MS = 150;

/**
 * The owner's callbacks and the component's own setters, as the view reaches them: through
 * one ref replaced on every render, so a new callback costs the view nothing and starts no
 * effect.
 */
type Hooks = Pick<Props, "onSelect" | "onError" | "onMenu" | "onRefMenu" | "onScrolled" | "onInfo" | "onLeaveTop" | "refs" | "head" | "onGraphWidth" | "onSwitch" | "onRun" | "onRunMenu"> & {
  /** Says `text` in the graph's live region (empty: says nothing). */
  onLive: (text: string) => void;
  /**
   * The line below the last row, and its row; `null` when the graph is not cut and is
   * not a complete Mine graph with no rows.
   */
  onEnd: (end: { row: number; text: string } | null) => void;
  /** The hover card shows for a row, or hides (`null`). */
  onCard: (card: HoverTarget | null) => void;
};

/**
 * The commit graph of tab `repoId` (see the file's header): the canvas, the scroller over it
 * with its spacer, the end line, the hover card and the live region. A `GraphView` is built
 * per repository id and does the work outside React; this component hands it the props as
 * they change (the selection, the run, the branch column's width, and on every render the
 * current branch and the references, one compare each when unchanged) and renders only the
 * end line, the card and the live region's text.
 */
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
          // A secondary press, or on macOS a Control-press, is a right click: its menu is all it does.
          if (secondaryPress(e)) return;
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
 * Everything that changes per frame lives here, outside React.
 *
 * Fields marked `protected` implement what `RunAsks` declares abstract; fields left public
 * (`disposed`, `theme`, `text`, `refsWidth`, `current`, `marks`) are what `Hover` reads
 * through its `HoverView`.
 */
class GraphView extends RunAsks {
  /** The generation of the graph in place, as last heard from the core; -1 before the first answer. */
  protected generation = -1;
  /** Rows of the graph in place that are final (`0..known`), as last heard. */
  protected known = 0;
  /** Whether the walk of the graph in place has ended, as last heard. */
  protected complete = false;
  /** The completed walk stopped at the limit with older history left. */
  private truncated = false;
  /**
   * Rows the scroll height keeps after a replacement while the previous generation is
   * still drawn, so a new graph that is still being laid out never shortens the view.
   */
  private held = 0;
  /** The rows the spacer's height was last set for (`setShownRows`): `known` or `held`, the larger. */
  private shownRows = 0;
  /** Rows drawn without their data, ever: the scroll script's `data-blank-rows-total`. */
  private blankTotal = 0;
  /** The lanes the graph column makes room for: the most any frame has drawn; it only grows. */
  private lanes = 1;
  /** A frame has drawn rows with their data (`markFirstGraphRows` is told once). */
  private firstDrawn = false;
  /** The selected commit; null when none: the owner's, or one the view chose and told the owner (`onSelect`). */
  protected selectedOid: string | null = null;
  /** The selected commit's row in the current generation; -1 while unknown. */
  protected selectedIndex = -1;
  /** The selected commit's row as last found, in any generation; null while unknown. */
  protected selectedRow: GraphRow | null = null;
  /** A commit to scroll to once its row is known. */
  private revealOid: string | null = null;
  /** A `graph_index_of` is on its way. */
  private locating = false;
  /** During a sweep: the commit last asked for (the anchor's at first); null otherwise. */
  private sweepOid: string | null = null;
  /** During a sweep: the pointer's y in the window. */
  private sweepY = 0;
  /** The animation frame that scrolls the graph during a sweep near an edge; 0 when none. */
  private edgeFrame = 0;
  /** What the current generation was built with; null scope before the first report. */
  private scope: GraphScope | null = null;
  /** The commit limit the current generation was built with. */
  private limit = 0;
  /** That limit is the tab's, raised for this session above the one in Settings. */
  private raised = false;
  /** The `user.email` the current generation was built with; null when Git has none. */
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
  /** The row count the last frame drew with (`known`, or `shownRows` while the graph before's rows are drawn): an index at or past it has no row (see `drawnRow`). */
  private drawnCount = 0;
  /** The last frame drew the graph before's rows (see `drawnRow`). */
  private drawnStale = false;
  /** When the last wheel event came, and when the gesture it belongs to began (`performance.now()`). */
  private lastWheel = -Infinity;
  /** When the wheel gesture under way began (see `lastWheel`). */
  private wheelFrom = -Infinity;
  /** When a reveal or a scope change, which a wheel turned by hand cancels, was last asked for. */
  private revealedAt = -Infinity;
  /** The animation frame asked for by `schedule`; 0 when none is pending. */
  private frame = 0;
  /** Set by `dispose`: an answer, timer or frame that comes later draws nothing, asks the core nothing and tells the owner nothing. */
  disposed = false;
  /** The theme's colours and font, read at construction and again when `data-theme` changes; never per frame. */
  theme: Theme;
  /**
   * Measured widths and fitted texts, kept across frames; cleared when the theme changes (and by
   * the fitter itself past its size limits or when the font changes).
   */
  readonly text = new TextFitter();
  /** The pages of rows in memory (`rowCache.ts`): the only way a frame gets rows. */
  private readonly cache: RowCache;
  /** What `dispose` calls: every listener, observer and subscription the constructor set up. */
  private readonly stops: (() => void)[] = [];
  /** A scroll position to go back to once the graph is that long (a tab shown again). */
  private pendingTop: number | null = null;
  /** The scroll position last handed to `onScrolled`: told only when it changes. */
  private toldTop = 0;
  /** What the repository's ghost marks; null when there is none. */
  private ghost: GhostMarks | null = null;
  /** The branch column's width. */
  refsWidth = REFS_DEFAULT;
  /** The current local branch and its pill's text; null when HEAD is not on a branch. */
  current: CurrentBranch | null = null;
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
  marks: PillMarks | null = null;
  /** The graph column's width as last told to the owner; -1 before the first frame. */
  private graphWidth = -1;
  /** Whether author and date were drawn, as last told to the owner. */
  private meta = true;
  /** The width the scroller's scrollbar takes, as last told to the owner. */
  private scrollbar = 0;
  /** The hover card's pointer listener and state; built first in the constructor. */
  private readonly hover: Hover;
  /** The click series under way began on the card (see `doubleClick`). */
  private seriesOnCard = false;

  /**
   * Builds the view of tab `id` over the component's elements and starts reading the graph's
   * length. The order is relied on: `RunAsks`'s fields are set inside `super()`, before any
   * field of this class exists, so `RunAsks` has no constructor and none of its members runs
   * while the view is built. `hover` is made first, since the listeners added below and every
   * later method reach it; `Hover` only keeps `this` and reads the view's fields only after
   * the constructor returns (on pointer events, its card timer, card renders and a references
   * read through `rehover`). Nothing here draws: the first frame comes in an animation
   * frame and every answer from the core after the constructor returns, when `theme` and
   * `cache` are set.
   */
  constructor(
    protected readonly id: RepoId,
    private readonly scroller: HTMLDivElement,
    private readonly spacer: HTMLDivElement,
    private readonly canvas: HTMLCanvasElement,
    protected readonly hooks: { current: Hooks },
    restoreTop = 0,
  ) {
    super();
    this.hover = new Hover(this, scroller, hooks);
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
    scroller.addEventListener("pointermove", this.hover.hoverMove, { passive: true });
    scroller.addEventListener("pointerenter", this.hover.hoverEnter);
    scroller.addEventListener("pointerleave", this.hover.hoverLeave);
    this.stops.push(() => {
      scroller.removeEventListener("pointermove", this.hover.hoverMove);
      scroller.removeEventListener("pointerenter", this.hover.hoverEnter);
      scroller.removeEventListener("pointerleave", this.hover.hoverLeave);
    });
    if (typeof ResizeObserver !== "undefined") {
      const sizeWatch = new ResizeObserver(() => {
        this.hover.boxStale = true;
        // A card placed from the old box would be in the wrong place.
        this.hover.endHover();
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

  /** The component unmounts or the tab's id changes: the hover, a sweep, the pending frame, the row cache and every listener end. */
  dispose() {
    this.hover.endHover();
    this.endSweep();
    this.disposed = true;
    cancelAnimationFrame(this.frame);
    this.cache.dispose();
    for (const stop of this.stops) stop();
  }

  /** The branch column's width changed: a frame is drawn at it, and a card laid out at the old width goes. */
  setRefsWidth(width: number) {
    if (width === this.refsWidth) return;
    this.refsWidth = width;
    this.hover.endHover();
    this.schedule();
  }

  /** The current branch is `name` (null: none); a change schedules a frame, since it may change no row. */
  setCurrent(name: string | null) {
    if (name === (this.current?.name ?? null)) return;
    this.current = name === null ? null : currentBranch(name);
    this.hover.endHover();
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
    this.hover.rehover();
    this.schedule();
  }

  /** Follows the repository's ghost: its marks are worked out here, once per ghost, never per frame; a change schedules a frame. */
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

  /** Asks the core for the graph's length (`graph_len`) and takes the answer as news (`apply`). */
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

  /**
   * Asks the core to rebuild the graph in `scope` and takes the graph it answers with;
   * `failed` runs when the command fails while the view is mounted. A wheel gesture begun
   * after this cancels the view's move, as it cancels a reveal.
   */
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
      this.hover.endHover();
    }
    const email = len.email ?? null;
    if (replaced && this.scope !== null && len.scope !== this.scope) this.scopeChanged();
    const told = len.scope !== this.scope || len.limit !== this.limit || email !== this.email;
    this.scope = len.scope;
    this.limit = len.limit;
    this.raised = !!len.raised;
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
    return this.truncated ? { row: this.known, text: endLine(this.scope ?? "All", this.limit, this.raised) } : null;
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

  /** Selects commit `oid` and scrolls to it once its row is found (see `GraphHandle.reveal`). */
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

  /** Scrolling or choosing by hand: a pending reveal, a restore and a move after a scope change are dropped. */
  cancelReveal() {
    this.revealOid = null;
    this.pendingTop = null;
    this.scopeMoved = false;
    this.jumpTop = null;
  }

  /** Selects row `index` of graph `generation` (a search match), only while that graph is in place, and scrolls it into view. */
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
   * wanted. The one fetch of a single row. `foundAt`, `menuForSelection` and `chooseFetched`
   * pass their own `still`; `showRow` passes none, so only the checks on the view and the graph
   * apply to it.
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

  /** The selected commit's row is `row`, at `index` in the current generation: kept, said in the live region and drawn. */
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
   * branches whose pill carries marks (a remote branch on the same commit), `main, on origin`;
   * the summary and the names through `oneLine`.
   */
  protected spoken(row: GraphRow): string {
    if (!rowOnRemote(row, this.marks)) return oneLine(row.summary);
    const parts = [oneLine(row.summary)];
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
  drawnAt(index: number): GraphRow | undefined {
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
    this.hover.pressHeld = true;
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

  /**
   * One animation frame of a sweep near an edge: scrolls a step and asks again for the row
   * under the pointer. At the end of the list it scrolls nothing and asks nothing, but asks for
   * the next frame all the same, reading the scroller's box each frame. It stops when the
   * pointer leaves the edges (a step of 0) or the sweep ends (`endSweep`).
   */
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

  /** The scroller scrolled: a frame is drawn, and the hover card goes with the row it was on. */
  scrolled() {
    this.hover.boxStale = true;
    this.hover.endHover();
    this.schedule();
  }

  /** Hides the hover card, or drops one pending. */
  hideCard() {
    this.hover.hideCard();
  }

  /** The card's element, rendered or gone (null): a pointer leaving the scroller for it keeps the hover. */
  setCardElement(el: HTMLElement | null) {
    this.hover.setCardElement(el);
  }

  /** The pointer left the card: `Hover.leftCard` keeps it only when the pointer is back on the same row's part of the column. */
  leftCard(e: globalThis.PointerEvent) {
    this.hover.leftCard(e);
  }

  /** What the card of `target` shows and where (`Hover.card`); null when the last frame no longer drew its row. */
  card(target: HoverTarget) {
    return this.hover.card(target);
  }

  /**
   * A label's text in the card, through `oneLine`: its name in full; for a worktree, `Worktree
   * at PATH` (`Main worktree at PATH` for the main one) and the branch checked out there.
   */
  cardText(label: RefLabel): string {
    if (label.kind !== "Worktree") return oneLine(label.name);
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
          this.hooks.current.onLive(endLine(this.scope ?? "All", this.limit, this.raised));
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

  /** Scrolls the least that brings row `index` wholly into view; nothing when it is already. */
  protected scrollIntoView(index: number) {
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

  /**
   * Draws one frame: sizes the canvas, plans and reads the rows in view from the cache, keeps
   * the graph before's rows drawn while the graph in place does not cover the view, and draws
   * (`drawGraph`). In the usual frame the scroller's sizes and scroll position are read before
   * any style is written, so no layout is forced. Two frames read the scroll position after a
   * write: one that resizes the canvas (its style's width and height), and one that lets go of
   * the held height (`setShownRows` may write the spacer's height). What changed since the last
   * frame (the graph column's width, the lanes, the rows drawn) is handed on only when it
   * changed. The core is asked for rows only through the cache (`ensure`, also from
   * `landJump`): a planned page missing or short, while a slot is free. Once per arrival of
   * rows during a drag in this tab's repository (the pointer anywhere), the drop target is
   * asked again (`redoDropTarget`); when that changes whether the target takes the ghost,
   * `showGhost` asks the core for a forecast. The measurement calls are always compiled in:
   * the first frame with rows calls `markFirstGraphRows`, which sends its mark once per app
   * run (after the next paint); each frame once the graph is complete calls
   * `scrollIfMeasuring`, which asks for the measurement config once per app run and, only
   * with `--measure --scroll`, runs the scroll script. Nothing else here asks the core.
   */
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

  /** The theme's colours from the document's CSS variables, with the scroller's font. */
  private readTheme(): Theme {
    return readTheme(document.documentElement, getComputedStyle(this.scroller).fontFamily || "sans-serif");
  }

  /** Hands an error to the owner, unless the view is disposed. */
  protected report(e: unknown) {
    if (!this.disposed) this.hooks.current.onError?.(e);
  }
}
