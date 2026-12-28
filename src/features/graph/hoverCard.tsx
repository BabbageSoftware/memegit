/**
 * The graph's hover card: `Hover`, the graph's one listener for pointer movement with no
 * button down, and `HoverCard`, which shows every label of a row in full over it.
 *
 * Per pointer move `Hover` does arithmetic on the scroller's box, read again only after a
 * resize, a scroll or the pointer entering, and, beyond clearing the held-press flag,
 * touches state only when the row or the side of the branch column under the pointer changes
 * (or, on a row whose card waits for a marked pill, when the pointer crosses one). When its
 * timer fires, a card is not shown under a held button, during a drag, under the inert cover
 * or beside an open menu; a card already shown stays while a press on it is held, until the
 * press becomes a drag or a sweep. Names are rendered as text, never as markup.
 */
import { Fragment, useEffect, useLayoutEffect, useRef, type MouseEvent, type PointerEvent, type ReactNode } from "react";
import type { GraphRow, RefLabel, RepoId } from "../../ipc/bindings";
import { currentDrag, useDrag } from "../drag/drag";
import { HostIcon } from "../icons/HostIcon";
import { LocalIcon } from "../icons/icons";
import { fullLabels, hiddenLabels, markedSpans, PAD, paintColour, PILL_HEIGHT, PILL_STYLES, ROW_HEIGHT, type CurrentBranch, type TextFitter, type Theme } from "./draw";
import { MARK_GAP, MARK_SIZE, marksOf, remoteKind, type BranchMarks, type PillMarks } from "./remoteMarks";
import { secondaryPress } from "../menu/contextGuard";

/** How long the pointer rests on a row's part of the branch column before its card shows. */
const HOVER_MS = 120;
/** The card's border and padding: its first pill sits where the row's first pill is drawn. */
const CARD_EDGE = 5;
/** Between the card's pills, as between the row's. */
const CARD_GAP = 4;

/** The row whose card is shown. */
export type HoverTarget = { index: number; oid: string };

/** What `Hover` reads of the graph's view (`GraphView`): on pointer events, its card timer, card renders and a references read (`rehover`), never while either is built. */
type HoverView = {
  readonly refsWidth: number;
  readonly current: CurrentBranch | null;
  readonly text: TextFitter;
  readonly marks: PillMarks | null;
  readonly theme: Theme;
  readonly disposed: boolean;
  drawnAt(index: number): GraphRow | undefined;
};

/** What the card asks of the graph's view: its layout, and a press, click, double-click, wheel or right click on it, handled as on the row. */
type CardView = Pick<Hover, "card" | "hideCard" | "setCardElement" | "leftCard"> & {
  cardText(label: RefLabel): string;
  pressCard(e: globalThis.PointerEvent, target: HoverTarget, label: { label: RefLabel; ticked: boolean } | null): void;
  chooseCard(target: HoverTarget): void;
  switchCard(target: HoverTarget, label: RefLabel): void;
  wheelCard(deltaY: number, deltaMode: number): void;
  menuCard(target: HoverTarget, label: RefLabel | null, clientX: number, clientY: number): void;
};

/**
 * The hover state of one graph's scroller: which row and side of the branch column the
 * pointer is on, the card pending or shown, and the listeners that hide it. Built by the
 * view's constructor before anything can reach it; it keeps the view and reads it lazily.
 */
export class Hover {
  /**
   * The scroller's box and scroll position as the hover listener reads them: read again on
   * the first move after a resize, a scroll or the pointer entering, never per move.
   */
  boxStale = true;
  /** The scroller's left edge in the window, as last read. */
  private boxLeft = 0;
  /** The scroller's top edge in the window, as last read. */
  private boxTop = 0;
  /** The scroller's scroll position, as last read. */
  private boxScroll = 0;
  /** The scroller's visible height, as last read. */
  private boxHeight = 0;
  /** How far the History section's top is above the scroller's: the card may grow up to it. */
  private boxAbove = 0;
  /** The row and side of the branch column under the pointer, as last seen; -1: none. */
  private hoverIndex = -1;
  /** Whether the pointer was last in the branch column (with `hoverIndex`). */
  private hoverColumn = false;
  /**
   * On a row with nothing hidden: the left and right x of each pill with servers' marks,
   * laid out when the pointer reached the row (empty on any other row), and whether the
   * pointer was last over one of them.
   */
  private readonly hoverSpans: number[] = [];
  /** Whether the pointer was last over one of `hoverSpans`. */
  private hoverOnMarks = false;
  /** Whether the row under the pointer hid something in the branch column, as last seen. */
  private hoverHidden = false;
  /** The timer that shows a pending card after `HOVER_MS`; 0 when none is pending. */
  private hoverTimer = 0;
  /** A press on the scroller is held: set by `press`, cleared by a move with no button down. */
  pressHeld = false;
  /** The row whose card shows; null when none does. */
  private shown: HoverTarget | null = null;
  /** The card's element while it is rendered: the pointer moving onto it keeps the hover. */
  private cardElement: HTMLElement | null = null;

  /** Keeps `view`, `scroller` and `hooks` only; nothing is read or listened to until the view adds the listeners. */
  constructor(
    private readonly view: HoverView,
    private readonly scroller: HTMLDivElement,
    private readonly hooks: { current: { onCard: (card: HoverTarget | null) => void } },
  ) {}

  /** The hover listener: with no button down and no drag, it clears the held-press flag; beyond that only a changed row or side of the column does work. */
  readonly hoverMove = (e: globalThis.PointerEvent) => {
    if (e.buttons !== 0 || currentDrag() !== null) return;
    this.pressHeld = false;
    this.hoverAt(e.clientX, e.clientY);
  };

  /** The pointer entered the scroller: the box is read again on the next move. */
  readonly hoverEnter = () => {
    this.boxStale = true;
  };

  /** Leaving the scroller for anything but the card ends the hover. */
  readonly hoverLeave = (e: globalThis.PointerEvent) => {
    const to = e.relatedTarget;
    if (this.cardElement !== null && to instanceof Node && this.cardElement.contains(to)) return;
    this.endHover();
  };

  /** The pointer at a window point: a new row or side ends the hover there and starts the card's timer when the row hides something (or the pointer is on a marked pill). */
  private hoverAt(clientX: number, clientY: number) {
    if (this.boxStale) this.readBox();
    const index = Math.floor((clientY - this.boxTop + this.boxScroll) / ROW_HEIGHT);
    const x = clientX - this.boxLeft;
    const column = x >= 0 && x < this.view.refsWidth;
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
    const row = this.view.drawnAt(index);
    if (!row || row.refs.length === 0) return;
    this.hoverHidden = hiddenLabels(row, this.view.refsWidth, this.view.current, this.view.text, this.view.marks);
    if (!this.hoverHidden) {
      // Nothing hidden: the card only for a pill with marks, under the pointer.
      markedSpans(row, this.view.refsWidth, this.view.current, this.view.text, this.view.marks, this.hoverSpans);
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
  rehover() {
    if (this.hoverIndex < 0 || !this.hoverColumn) return;
    const row = this.view.drawnAt(this.hoverIndex);
    const hidden = row !== undefined && row.refs.length > 0 && hiddenLabels(row, this.view.refsWidth, this.view.current, this.view.text, this.view.marks);
    const spans: number[] = [];
    if (row !== undefined && !hidden) markedSpans(row, this.view.refsWidth, this.view.current, this.view.text, this.view.marks, spans);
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

  /** Reads the scroller's box, scroll position and the room above it, once after it went stale. */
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

  /** The timer fired: the card of row `index` shows, unless the row is gone or a press, a drag, the cover or a menu forbids it (checked here, once per card). */
  private showCard(index: number) {
    const row = this.view.drawnAt(index);
    // Never under a held button or a drag: the press's release must land where it began.
    // Nor under the cover (inert since the timer started) or beside an open menu, which has
    // no backdrop: asked here, once per card, never per move.
    if (this.view.disposed || !row || this.pressHeld || currentDrag() !== null) return this.hideCard();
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
  endHover() {
    this.hoverIndex = -1;
    this.hoverSpans.length = 0;
    this.hideCard();
  }

  /** While a card is pending or shown: a primary press outside the card hides it. */
  private readonly pressOutside = (e: globalThis.PointerEvent) => {
    // A right click opens a menu or nothing; a menu opened from the graph hides the card itself.
    if (secondaryPress(e)) return;
    const at = e.target;
    if (this.cardElement !== null && at instanceof Node && this.cardElement.contains(at)) return;
    this.hideCard();
  };

  /** The card's element, rendered or gone (null). */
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
    const row = this.view.drawnAt(target.index);
    if (!row || row.oid !== target.oid) return null;
    const labels = fullLabels(row, this.view.current, this.view.marks);
    const marks = this.view.marks;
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
      tick: this.view.current?.text ?? "",
      theme: this.view.theme,
      lane: this.view.theme.lanes[row.color % this.view.theme.lanes.length],
      top,
      maxHeight: this.boxAbove + this.boxHeight,
    };
  }
}

/**
 * Every label of a hovered row, in full, one pill per line, over the row: its first pill
 * where the row's first pill is drawn, in the canvas's colours and shapes. Mouse only
 * (`aria-hidden`; the left panel lists every reference). Rendered when it shows and hides,
 * never per pointer move.
 *
 * `view`: the graph's view, which lays the card out and handles what is done on it; `target`:
 * the row whose card it is; `repoId`: the tab, whose drag hides the card when it starts.
 */
export function HoverCard({ view, target, repoId }: { view: CardView; target: HoverTarget; repoId: RepoId }) {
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
        // A local branch's pill starts with the local mark, a remote branch's with its server's icon, as the canvas draws them.
        const lead = label.kind === "Local" ? <LocalIcon className="size-full" /> : label.kind === "Remote" ? <HostIcon kind={card.kindOf(label)} className="size-full" /> : null;
        const iconed = marks !== undefined || lead !== null;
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
              {iconed ? <CardIcons name={name} lead={lead} marks={marks} /> : name}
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

/**
 * A card pill with icons, as the canvas draws it: the icon it starts with (`lead`: a local
 * branch's local mark, a remote branch's server's icon), its name, cut alone when it must be,
 * then its servers' marks (`marks`, a local branch's on the same commit as a counterpart).
 */
function CardIcons({ name, lead, marks }: { name: string; lead: ReactNode; marks: BranchMarks | undefined }) {
  const box = { width: MARK_SIZE, height: MARK_SIZE, marginLeft: MARK_GAP };
  return (
    <>
      {lead !== null && (
        <span style={{ width: MARK_SIZE, height: MARK_SIZE, marginRight: MARK_GAP }} className="flex shrink-0">
          {lead}
        </span>
      )}
      <span data-pill-name="" className="truncate">
        {name}
      </span>
      {marks?.kinds.map((kind, k) => (
        <span key={k} style={box} className="flex shrink-0">
          <HostIcon kind={kind} className="size-full" />
        </span>
      ))}
      {marks !== undefined && marks.more !== null && (
        <span style={{ marginLeft: MARK_GAP }} className="shrink-0">
          {marks.more}
        </span>
      )}
    </>
  );
}
