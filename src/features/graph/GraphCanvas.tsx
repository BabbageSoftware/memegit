/**
 * The commit graph: one canvas the size of the viewport, redrawn in an animation frame
 * whenever the scroll position, the rows or the theme change, over a scroll element
 * whose content is only an empty block as tall as the history. Rows are identified by
 * index while scrolling and by commit id for selection.
 */
import { useEffect, useImperativeHandle, useRef, useState, type KeyboardEvent, type MouseEvent, type Ref } from "react";
import { commands, type GraphLength, type GraphRow, type RepoId } from "../../ipc/bindings";
import { onGraphProgress } from "../../ipc/events";
import { markFirstGraphRows, scrollIfMeasuring } from "../../measure/measure";
import { drawGraph, readTheme, ROW_HEIGHT, TextFitter, type Theme, visibleRange } from "./draw";
import { createRowCache, type RowCache } from "./rowCache";

/** What other parts of the interface can ask of the graph. */
export type GraphHandle = {
  /** Re-reads the graph's length and generation; a replaced graph is fetched afresh. */
  refresh(): void;
  /**
   * Scrolls to commit `oid`, now or when the walk reaches it; does nothing if the walk
   * completes without it.
   */
  reveal(oid: string): void;
};

type Props = {
  repoId: RepoId;
  selectedOid: string | null;
  /** A row was chosen, or the selected commit no longer exists (`null`). */
  onSelect: (oid: string | null) => void;
  onError?: (e: unknown) => void;
  ref?: Ref<GraphHandle>;
};

type Hooks = Pick<Props, "onSelect" | "onError"> & {
  onKnown: (known: number) => void;
  onLive: (text: string) => void;
};

export function GraphCanvas({ repoId, selectedOid, onSelect, onError, ref }: Props) {
  const scrollerRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const viewRef = useRef<GraphView | null>(null);
  const [known, setKnown] = useState(0);
  const [live, setLive] = useState("");
  const hooks = useRef<Hooks>({ onSelect, onError, onKnown: setKnown, onLive: setLive });
  hooks.current = { onSelect, onError, onKnown: setKnown, onLive: setLive };
  const selected = useRef(selectedOid);
  selected.current = selectedOid;

  useEffect(() => {
    const view = new GraphView(repoId, scrollerRef.current!, canvasRef.current!, hooks);
    viewRef.current = view;
    view.select(selected.current);
    return () => {
      view.dispose();
      viewRef.current = null;
      setKnown(0);
      setLive("");
    };
  }, [repoId]);

  useEffect(() => {
    viewRef.current?.select(selectedOid);
  }, [selectedOid]);

  useImperativeHandle(
    ref,
    () => ({
      refresh: () => viewRef.current?.refresh(),
      reveal: (oid: string) => viewRef.current?.reveal(oid),
    }),
    [],
  );

  return (
    <div className="relative min-h-0 min-w-0 flex-1">
      <canvas ref={canvasRef} aria-hidden="true" className="pointer-events-none absolute top-0 left-0" />
      <div
        ref={scrollerRef}
        tabIndex={0}
        aria-label="Commit graph"
        aria-describedby={`graph-selection-${repoId}`}
        className="absolute inset-0 overflow-x-hidden overflow-y-auto outline-none focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent"
        onScroll={() => viewRef.current?.schedule()}
        onClick={(e: MouseEvent) => viewRef.current?.click(e.clientY)}
        onKeyDown={(e: KeyboardEvent) => {
          if (viewRef.current?.key(e.key)) e.preventDefault();
        }}
      >
        <div style={{ height: known * ROW_HEIGHT }} />
      </div>
      <div id={`graph-selection-${repoId}`} aria-live="polite" className="sr-only">
        {live}
      </div>
    </div>
  );
}

/** Everything that changes per frame lives here, outside React. */
class GraphView {
  private generation = -1;
  private known = 0;
  private complete = false;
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
  /** A commit to scroll to once its row is known. */
  private revealOid: string | null = null;
  /** A `graph_index_of` is on its way. */
  private locating = false;
  private frame = 0;
  private disposed = false;
  private theme: Theme;
  private readonly text = new TextFitter();
  private readonly cache: RowCache;
  private readonly stops: (() => void)[] = [];

  constructor(
    private readonly id: RepoId,
    private readonly scroller: HTMLDivElement,
    private readonly canvas: HTMLCanvasElement,
    private readonly hooks: { current: Hooks },
  ) {
    scroller.dataset.blankRowsTotal = "0";
    this.cache = createRowCache(id, (repo, start, end) => commands.graphRows(repo, start, end), {
      onRows: () => this.schedule(),
      onError: (e) => this.report(e),
      // A reply from a newer graph: read its length to follow it.
      onNewerGeneration: () => this.refresh(),
    });
    this.theme = this.readTheme();
    this.stops.push(onGraphProgress(id, (p) => this.apply(p)));
    const themeWatch = new MutationObserver(() => {
      this.theme = this.readTheme();
      this.text.clear();
      this.schedule();
    });
    themeWatch.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
    this.stops.push(() => themeWatch.disconnect());
    if (typeof ResizeObserver !== "undefined") {
      const sizeWatch = new ResizeObserver(() => this.schedule());
      sizeWatch.observe(scroller);
      this.stops.push(() => sizeWatch.disconnect());
    }
    this.refresh();
  }

  dispose() {
    this.disposed = true;
    cancelAnimationFrame(this.frame);
    this.cache.dispose();
    for (const stop of this.stops) stop();
  }

  refresh() {
    commands.graphLen(this.id).then(
      (len) => this.apply(len),
      (e) => this.report(e),
    );
  }

  /** Takes in news of the graph's length, from `graph_len` or a progress event. */
  private apply(len: GraphLength) {
    if (this.disposed || len.generation < this.generation) return;
    const replaced = this.generation >= 0 && len.generation > this.generation;
    if (!replaced && len.generation === this.generation && len.known < this.known) return;
    if (replaced) this.held = Math.max(this.held, this.shownRows);
    this.generation = len.generation;
    this.known = len.known;
    this.complete = len.complete;
    this.cache.setKnown(len.known);
    this.cache.setGeneration(len.generation);
    if (replaced) this.selectedIndex = -1;
    // Find the selected commit in this graph, or the one to scroll to, until it is known
    // or the walk completes without it.
    if ((this.selectedOid && this.selectedIndex < 0) || this.revealOid) this.locate();
    this.setShownRows();
    this.schedule();
  }

  private setShownRows() {
    const rows = Math.max(this.known, this.held);
    if (rows !== this.shownRows) {
      this.shownRows = rows;
      this.hooks.current.onKnown(rows);
    }
  }

  /** The selection as the owner holds it. */
  select(oid: string | null) {
    if (oid === this.selectedOid) return;
    this.selectedOid = oid;
    this.selectedIndex = -1;
    this.hooks.current.onLive("");
    this.schedule();
    if (oid) this.locate();
  }

  reveal(oid: string) {
    this.revealOid = oid;
    this.locate();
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
    commands.graphIndexOf(this.id, oid).then(
      ({ generation, index }) => {
        this.locating = false;
        if (this.disposed) return;
        if (generation > this.generation) return this.refresh();
        if (generation < this.generation) return this.locate();
        if (index !== null) {
          if (oid === this.selectedOid) this.foundAt(index);
          if (oid === this.revealOid) {
            this.revealOid = null;
            this.revealRow(index);
          }
        } else if (this.complete) {
          // The walk is over and the commit is not in this graph.
          if (oid === this.revealOid) this.revealOid = null;
          if (oid === this.selectedOid) this.hooks.current.onSelect(null);
        }
        // The other commit may still need finding.
        if (oid !== (this.revealOid ?? (this.selectedIndex < 0 ? this.selectedOid : null))) this.locate();
      },
      (e) => {
        this.locating = false;
        this.report(e);
      },
    );
  }

  /** The selected commit is at `index` in the current generation. */
  private foundAt(index: number) {
    const row = this.cache.get(index);
    if (row) return this.found(index, row);
    this.selectedIndex = index;
    const generation = this.generation;
    commands.graphRows(this.id, index, index + 1).then(
      (page) => {
        const r = page.rows[0];
        if (!this.disposed && page.generation === generation && r?.oid === this.selectedOid) this.found(index, r);
      },
      (e) => this.report(e),
    );
  }

  private found(index: number, row: GraphRow) {
    this.selectedIndex = index;
    this.hooks.current.onLive(row.summary);
    this.schedule();
  }

  /** Selects row `index` because the person chose it. */
  private choose(index: number, row: GraphRow) {
    this.selectedOid = row.oid;
    this.found(index, row);
    this.scrollIntoView(index);
    this.hooks.current.onSelect(row.oid);
  }

  click(clientY: number) {
    const top = this.scroller.getBoundingClientRect().top;
    const index = Math.floor((clientY - top + this.scroller.scrollTop) / ROW_HEIGHT);
    const row = index < this.known ? this.cache.get(index) : undefined;
    this.scroller.focus();
    if (row) this.choose(index, row);
  }

  /** Handles a key; true when it was used. */
  key(key: string): boolean {
    const s = this.scroller;
    const page = Math.max(ROW_HEIGHT, s.clientHeight - ROW_HEIGHT);
    switch (key) {
      case "ArrowDown":
      case "ArrowUp": {
        const step = key === "ArrowDown" ? 1 : -1;
        const [first] = visibleRange(s.scrollTop, s.clientHeight, this.known);
        const index = this.selectedIndex >= 0 ? this.selectedIndex + step : first;
        const row = index >= 0 && index < this.known ? this.cache.get(index) : undefined;
        if (row) this.choose(index, row);
        return true;
      }
      case "PageDown":
        s.scrollTop += page;
        return true;
      case "PageUp":
        s.scrollTop -= page;
        return true;
      case "Home":
        s.scrollTop = 0;
        return true;
      case "End":
        s.scrollTop = s.scrollHeight;
        return true;
      default:
        return false;
    }
  }

  private scrollIntoView(index: number) {
    const s = this.scroller;
    const top = index * ROW_HEIGHT;
    if (top < s.scrollTop) s.scrollTop = top;
    else if (top + ROW_HEIGHT > s.scrollTop + s.clientHeight) s.scrollTop = top + ROW_HEIGHT - s.clientHeight;
  }

  /** Scrolls row `index` to the middle unless it is already in view. */
  private revealRow(index: number) {
    const s = this.scroller;
    const top = index * ROW_HEIGHT;
    if (top >= s.scrollTop && top + ROW_HEIGHT <= s.scrollTop + s.clientHeight) return;
    s.scrollTop = Math.max(0, top - s.clientHeight / 2);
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
    const dpr = window.devicePixelRatio || 1;
    const pixelWidth = Math.round(width * dpr);
    const pixelHeight = Math.round(height * dpr);
    if (this.canvas.width !== pixelWidth || this.canvas.height !== pixelHeight) {
      this.canvas.width = pixelWidth;
      this.canvas.height = pixelHeight;
      this.canvas.style.width = `${width}px`;
      this.canvas.style.height = `${height}px`;
    }
    const ctx = this.canvas.getContext("2d");
    if (!ctx) return;
    const scrollTop = s.scrollTop;
    const [first, last] = visibleRange(scrollTop, height, this.shownRows);
    this.cache.ensure(Math.max(0, first - 1), last);
    // The current graph's rows once it has all of them for this range (up to its end if
    // it is complete); until then the previous graph's, if they cover it. Never a mix.
    const view = this.cache.view(first, last, this.complete ? Math.min(last, this.known) : last);
    if (!view.stale && this.held) {
      this.held = 0;
      this.setShownRows();
    }
    const result = drawGraph({
      ctx,
      width,
      height,
      dpr,
      scrollTop,
      rowCount: view.stale ? this.shownRows : this.known,
      row: view.row,
      selectedOid: this.selectedOid,
      theme: this.theme,
      lanes: this.lanes,
      now: Date.now() / 1000,
      text: this.text,
    });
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
