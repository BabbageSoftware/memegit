/**
 * A list of files with fixed-height rows, of which only those in view (and a margin
 * around them) are in the document: the working changes' unstaged, staged and
 * conflicted lists, a commit's changed files, and the GitHub repository list
 * (`github/RepoList.tsx`). Ten thousand files cost the same few
 * dozen rows as fifty.
 *
 * The list scrolls inside `scroller` (shared by several lists, as in the working
 * changes) or, without one, inside its own box. Rows are `FILE_ROW_HEIGHT` tall unless the
 * caller gives another height (the file history's two-line rows). What is in view is worked out from the
 * list's place in its scroller whenever the scroller scrolls or is resized, and after
 * each render (a list above may have grown); state changes only when the range of rows
 * in view does.
 */
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from "react";

/** Height of one row, in pixels. */
export const FILE_ROW_HEIGHT = 26;
/** Rows kept in the document beyond each edge of the view. */
const OVERSCAN = 12;
/** Assumed view height until the scroller has been measured. */
const DEFAULT_VIEW = 800;

/** The list's props, for items of type `T`. */
type Props<T> = {
  /** The list's accessible name. */
  label: string;
  /** Every row's item, in order; only those in view (and a margin) are drawn. */
  items: readonly T[];
  /** A key unique in the list (a path, say), so a row keeps its element as the list scrolls. */
  itemKey: (item: T) => string;
  /** One row's content. */
  row: (item: T) => ReactNode;
  /** The element that scrolls; the list makes its own when absent. */
  scroller?: RefObject<HTMLElement | null>;
  /** Classes of the list's own scroll box, when it has one. */
  className?: string;
  /** Classes added to every row's `li`. */
  rowClassName?: string;
  /** Height of one row, in pixels; `FILE_ROW_HEIGHT` when absent. */
  rowHeight?: number;
};

/**
 * The list of `items`, its rows drawn by `row`: what a row shows, what it does when chosen and
 * how it shows a file name are the caller's. This component only places the rows.
 */
export function FileList<T>({ label, items, itemKey, row, scroller, className, rowClassName = "", rowHeight = FILE_ROW_HEIGHT }: Props<T>) {
  const list = useRef<HTMLUListElement>(null);
  const own = useRef<HTMLDivElement>(null);
  const [range, setRange] = useState({ first: 0, last: Math.ceil(DEFAULT_VIEW / rowHeight) + OVERSCAN });
  const count = items.length;

  function measure() {
    const el = list.current;
    const box = scroller?.current ?? own.current;
    if (!el || !box) return;
    const top = el.getBoundingClientRect().top - box.getBoundingClientRect().top;
    const view = box.clientHeight || DEFAULT_VIEW;
    const first = Math.max(0, Math.floor(-top / rowHeight) - OVERSCAN);
    const last = Math.max(first, Math.ceil((view - top) / rowHeight) + OVERSCAN);
    setRange((r) => (r.first === first && r.last === last ? r : { first, last }));
  }

  // After every render: a list above this one may have grown or shrunk.
  useLayoutEffect(measure);

  // Passive: a shared scroller (an ancestor) has its ref only after this list's layout effects.
  useEffect(() => {
    const box = scroller?.current ?? own.current;
    if (!box) return;
    const onScroll = () => measure();
    box.addEventListener("scroll", onScroll, { passive: true });
    const resize = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(onScroll);
    resize?.observe(box);
    measure();
    return () => {
      box.removeEventListener("scroll", onScroll);
      resize?.disconnect();
    };
  }, [scroller]);

  const rows: ReactNode[] = [];
  for (let i = range.first; i < Math.min(count, range.last); i++) {
    const item = items[i];
    rows.push(
      <li key={itemKey(item)} style={{ top: i * rowHeight, height: rowHeight }} className={`absolute inset-x-0 ${rowClassName}`}>
        {row(item)}
      </li>,
    );
  }
  const ul = (
    <ul ref={list} aria-label={label} className="relative" style={{ height: count * rowHeight }}>
      {rows}
    </ul>
  );
  if (scroller) return ul;
  return (
    <div ref={own} data-file-scroller="" className={className}>
      {ul}
    </div>
  );
}
