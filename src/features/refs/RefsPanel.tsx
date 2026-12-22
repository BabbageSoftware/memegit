/**
 * The references sidebar: local branches (HEAD marked, with ahead and behind counts),
 * remote branches, tags and stashes, exactly as `refs_list` returns them. Names come
 * from the repository and are rendered only as text.
 *
 * A reference's menu opens with a right click, the context-menu key or Shift+F10; the
 * owner is handed the reference as it is now, and shows the menu.
 *
 * A branch that is not the current one, a remote branch and a tag that names a commit can
 * be dragged (`drag/drag.ts`): a press on its line is watched, and the list's own element,
 * which outlives the lines (they leave the document as the list scrolls), holds the
 * pointer while dragging. What is dragged is the reference as it was when pressed. Such a
 * press cancels its `mousedown`'s default, so no text selection scrolls the list.
 */
import {
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
  type ReactNode,
  type Ref,
} from "react";
import { commands, type RepoId, type Refs_Serialize } from "../../ipc/bindings";
import { watchPress } from "../drag/drag";
import type { RefTarget } from "./RefMenu";

/** Height of one line of the panel; only the lines in view are in the document. */
const LINE_HEIGHT = 22;
/** Lines kept in the document beyond each edge of the view. */
const OVERSCAN = 12;
/** Assumed view height until the panel has been measured. */
const DEFAULT_VIEW = 800;

const SECTIONS = ["Local", "Remote", "Tags", "Stashes"] as const;
type SectionName = (typeof SECTIONS)[number];

/** One line's content, made only when the line is in view. */
type Line = () => ReactNode;

/** Opens the menu of `target` at a point in the window. */
type OpenMenu = (target: RefTarget, x: number, y: number) => void;

/** The press handler of a line that drags `target`. */
type Press = (target: RefTarget) => (e: PointerEvent) => void;

/** What other parts of the interface can ask of the panel. */
export type RefsHandle = {
  /** Reads the references again. */
  refresh(): void;
};

type Props = {
  repoId: RepoId;
  /** A reference was chosen: show its commit. */
  onJump: (oid: string) => void;
  onError?: (e: unknown) => void;
  /** Every references read, as shown. */
  onRefs?: (refs: Refs_Serialize) => void;
  /** A reference's menu was asked for. */
  onMenu?: OpenMenu;
  ref?: Ref<RefsHandle>;
};

export function RefsPanel({ repoId, onJump, onError, onRefs, onMenu, ref }: Props) {
  const [refs, setRefs] = useState<Refs_Serialize | null>(null);
  const latest = useRef(0);
  const report = useRef(onError);
  report.current = onError;
  const told = useRef(onRefs);
  told.current = onRefs;
  const scroller = useRef<HTMLElement>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [view, setView] = useState(DEFAULT_VIEW);
  const [closed, setClosed] = useState<ReadonlySet<SectionName>>(new Set());

  function refresh() {
    // Only the newest read is shown: an older reply arriving late is dropped.
    const asked = ++latest.current;
    commands.refsList(repoId).then(
      (r) => {
        if (asked !== latest.current) return;
        setRefs(r);
        told.current?.(r);
      },
      (e) => report.current?.(e),
    );
  }

  useEffect(() => {
    setRefs(null);
    refresh();
    return () => {
      latest.current++;
    };
  }, [repoId]);

  useImperativeHandle(ref, () => ({ refresh }));

  useEffect(() => {
    const el = scroller.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    const watch = new ResizeObserver(() => setView(el.clientHeight || DEFAULT_VIEW));
    watch.observe(el);
    return () => watch.disconnect();
  }, []);

  const press: Press = (target) => (e) => {
    const list = scroller.current;
    if (list) watchPress(repoId, e.nativeEvent, list, () => ({ kind: "Ref", target }));
  };
  const sections = refs ? lines(refs, onJump, press, onMenu) : null;
  const first = Math.max(0, Math.floor(scrollTop / LINE_HEIGHT) - OVERSCAN);
  const last = Math.ceil((scrollTop + view) / LINE_HEIGHT) + OVERSCAN;
  let at = 0;
  const groups: ReactNode[] = [];
  for (const name of SECTIONS) {
    const items = sections?.[name] ?? [];
    const open = !closed.has(name);
    const top = at;
    at += 1 + (open ? items.length : 0);
    if (!sections || at <= first || top >= last) continue;
    const shown: ReactNode[] = [];
    if (top >= first) {
      shown.push(
        <button
          key="header"
          aria-expanded={open}
          style={{ top: top * LINE_HEIGHT, height: LINE_HEIGHT }}
          className="absolute inset-x-0 flex items-center gap-1 px-3 text-left text-xs font-semibold tracking-wider text-fg-muted uppercase"
          onClick={() =>
            setClosed((c) => {
              const next = new Set(c);
              if (open) next.add(name);
              else next.delete(name);
              return next;
            })
          }
        >
          <span aria-hidden="true">{open ? "▾" : "▸"}</span>
          {name} <span className="font-normal tabular-nums">{items.length}</span>
        </button>,
      );
    }
    if (open) {
      const from = Math.max(0, first - top - 1);
      const to = Math.min(items.length, last - top - 1);
      for (let i = from; i < to; i++) {
        shown.push(
          <div key={i} style={{ top: (top + 1 + i) * LINE_HEIGHT, height: LINE_HEIGHT }} className="absolute inset-x-0">
            {items[i]()}
          </div>,
        );
      }
    }
    groups.push(
      <div key={name} role="group" aria-label={`${name} (${items.length})`}>
        {shown}
      </div>,
    );
  }

  return (
    <nav
      ref={scroller}
      aria-label="References"
      className="h-full overflow-y-auto text-sm select-none"
      onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)}
    >
      <div className="relative" style={{ height: at * LINE_HEIGHT }}>
        {groups}
      </div>
    </nav>
  );
}

/** Every line of every section, each drawn on demand. */
function lines(refs: Refs_Serialize, onJump: (oid: string) => void, press: Press, onMenu?: OpenMenu): Record<SectionName, Line[]> {
  const menu = (target: RefTarget) => (onMenu ? (x: number, y: number) => onMenu(target, x, y) : undefined);
  const head = refs.head;
  const local: Line[] = [];
  if ("Detached" in head && head.Detached !== undefined) {
    const oid = head.Detached;
    local.push(() => (
      <Item current onClick={() => onJump(oid)}>
        <span className="truncate">detached at {oid.slice(0, 7)}</span>
        <HeadMark />
      </Item>
    ));
  }
  if ("Unborn" in head && head.Unborn !== undefined) {
    const name = head.Unborn;
    local.push(() => (
      <Item current>
        <span className="truncate">{name}</span>
        <span className="shrink-0 text-xs text-fg-muted">no commits</span>
        <HeadMark />
      </Item>
    ));
  }
  for (const b of refs.locals) {
    const target: RefTarget = { kind: "Local", name: b.name, oid: b.oid, isHead: b.is_head };
    local.push(() => (
      <Item
        current={b.is_head}
        onClick={() => onJump(b.oid)}
        onPress={b.is_head ? undefined : press(target)}
        onMenu={menu(target)}
        menuLabel={`Actions for ${b.name}`}
        title={b.upstream ?? undefined}
      >
        <span className="truncate">{b.name}</span>
        {(b.ahead > 0 || b.behind > 0) && (
          <span
            className="shrink-0 text-xs text-fg-muted tabular-nums"
            title={`${b.ahead} ahead of and ${b.behind} behind ${b.upstream ?? "its upstream"}`}
          >
            {b.ahead > 0 && `↑${b.ahead}`}
            {b.ahead > 0 && b.behind > 0 && " "}
            {b.behind > 0 && `↓${b.behind}`}
          </span>
        )}
        {b.is_head && <HeadMark />}
      </Item>
    ));
  }
  return {
    Local: local,
    // A tag on something other than a commit has no commit to show.
    Remote: refs.remotes.map((r) => () => (
      <Item
        onClick={r.oid ? () => onJump(r.oid!) : undefined}
        onPress={r.oid ? press({ kind: "Remote", name: r.name, oid: r.oid }) : undefined}
        onMenu={r.oid ? menu({ kind: "Remote", name: r.name, oid: r.oid }) : undefined}
        menuLabel={`Actions for ${r.name}`}
      >
        <span className="truncate">{r.name}</span>
      </Item>
    )),
    Tags: refs.tags.map((t) => () => (
      <Item
        onClick={t.oid ? () => onJump(t.oid!) : undefined}
        onPress={t.oid ? press({ kind: "Tag", name: t.name, oid: t.oid }) : undefined}
        onMenu={t.oid ? menu({ kind: "Tag", name: t.name, oid: t.oid }) : undefined}
        menuLabel={`Actions for ${t.name}`}
      >
        <span className="truncate">{t.name}</span>
      </Item>
    )),
    Stashes: refs.stashes.map((st) => () => (
      <Item
        onClick={() => onJump(st.oid)}
        onMenu={menu({ kind: "Stash", index: st.index, oid: st.oid, message: st.message })}
        menuLabel={`Actions for stash ${st.index}`}
        title={st.message}
      >
        <span className="shrink-0 text-fg-muted tabular-nums">{st.index}</span>
        <span className="truncate">{st.message}</span>
      </Item>
    )),
  };
}

type ItemProps = {
  current?: boolean;
  onClick?: () => void;
  /** A press on the line, which may become a drag of it. */
  onPress?: (e: PointerEvent) => void;
  /** Opens the line's menu at a point. */
  onMenu?: (x: number, y: number) => void;
  /** What the line's menu button is called: "Actions for main". */
  menuLabel?: string;
  title?: string;
  children: ReactNode;
};

/**
 * One line; a button when choosing it does something. A line with a menu also has a
 * visible button that opens it (as a right-click or the context-menu key on the line do).
 */
function Item({ current, onClick, onPress, onMenu, menuLabel, title, children }: ItemProps) {
  if (onClick && onMenu && menuLabel) {
    return (
      <div className="group flex h-full w-full min-w-0 items-stretch hover:bg-bg">
        <Item current={current} onClick={onClick} onPress={onPress} onMenu={onMenu} title={title}>
          {children}
        </Item>
        <button
          aria-label={menuLabel}
          aria-haspopup="menu"
          title={menuLabel}
          className="shrink-0 px-2 text-fg-muted hover:text-fg focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent"
          onClick={(e: MouseEvent) => {
            const box = e.currentTarget.getBoundingClientRect();
            onMenu(box.left, box.bottom);
          }}
        >
          ⋯
        </button>
      </div>
    );
  }
  const className = `flex h-full w-full min-w-0 items-center gap-2 pr-3 pl-6 text-left text-fg ${
    current ? "font-semibold" : ""
  }`;
  return onClick ? (
    <button
      className={`${className} hover:bg-bg`}
      aria-current={current ? "true" : undefined}
      title={title}
      onClick={onClick}
      onPointerDown={onPress}
      onContextMenu={
        onMenu &&
        ((e: MouseEvent) => {
          e.preventDefault();
          e.currentTarget instanceof HTMLElement && e.currentTarget.focus();
          onMenu(e.clientX, e.clientY);
        })
      }
      onKeyDown={
        onMenu &&
        ((e: KeyboardEvent<HTMLButtonElement>) => {
          if (e.key !== "ContextMenu" && !(e.key === "F10" && e.shiftKey)) return;
          e.preventDefault();
          const box = e.currentTarget.getBoundingClientRect();
          onMenu(box.left + 24, box.bottom);
        })
      }
    >
      {children}
    </button>
  ) : (
    <div className={className} aria-current={current ? "true" : undefined} title={title}>
      {children}
    </div>
  );
}

function HeadMark() {
  return (
    <span className="ml-auto shrink-0 rounded-sm bg-accent px-1 text-[10px] leading-4 font-semibold text-bg">HEAD</span>
  );
}

