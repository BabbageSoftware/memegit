/**
 * The references sidebar: local branches (HEAD marked, with ahead and behind counts),
 * remote branches, tags and stashes, exactly as `refs_list` returns them. Names come
 * from the repository and are rendered only as text.
 *
 * A reference's menu opens with a right click, the context-menu key or Shift+F10; the
 * owner is handed the reference as it is now, and shows the menu. A double-click on a local
 * or a remote branch's line hands the owner that branch to switch to; each click of the
 * pair still jumps.
 *
 * Under REMOTE each configured remote has a line (its name; `active` on the active remote,
 * the one Fetch, Pull and Push work with; `no branches yet` when it has none), followed by
 * its branches. A remote's line has a menu and a double-click (both handed to the owner),
 * no click, and is neither dragged nor dropped on. A remote branch that belongs to no
 * configured remote comes after the last remote.
 *
 * A local branch (the current one included), a remote branch and a tag that names a commit
 * can be dragged (`drag/drag.ts`): a press on its line is watched, and the list's own
 * element, which outlives the lines (they leave the document as the list scrolls), holds
 * the pointer while dragging. What is dragged is the reference as it was when pressed. Such
 * a press cancels its `mousedown`'s default, so no text selection scrolls the list.
 *
 * During a drag the list is one of the repository's drop surfaces: a local branch's line
 * takes the drop, found by arithmetic from the point through the same layout the lines are
 * drawn with (`layout`: folds and filter included); headings, the other sections and
 * HEAD's own line do not. The line the drag is over is marked.
 *
 * Under LOCAL the priority branches that exist come first, in the list's order, each with
 * its number (its place among them, so also its lane in the graph); the other branches
 * follow by name. The branches are put in that order once, where the panel takes the
 * references it draws, so the lines, the drop hit test, the current branch's line and the
 * drag mark all count in the same order. HEAD's own line stays first.
 *
 * Under WORKTREES each worktree of the repository has a line: the main one first, then the
 * linked ones by folder name (the core's order). It shows the folder's name and the branch
 * checked out there (the short commit id when there is none), with chips: `main worktree`
 * on the main one, `here` on the worktree this tab shows, `locked`, and `missing` when its
 * folder is gone; its tip is the full path (the main one's adds that it cannot be removed).
 * Like a remote's line it has a menu and a double-click (opens it in a tab), no click, and
 * is neither dragged nor dropped on. A local branch checked out in another
 * worktree has a worktree mark, and its tip says where.
 *
 * A filter field above the list keeps the lines whose name (a stash's message) contains
 * its text, letter case ignored (a remote's line also when one of its branches is kept; a
 * worktree's by its folder's name or its branch's);
 * the kept lists are made once per change of the text or the references, never per line
 * drawn. While the field has text every section starts
 * open, and its headings fold their sections; emptying it brings back the folds of before.
 */
import {
  useEffect,
  useImperativeHandle,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
  type ReactNode,
  type Ref,
} from "react";
import { commands, type RepoId, type Refs_Serialize } from "../../ipc/bindings";
import { addDropSurface, useDrag, watchPress, type DropAt } from "../drag/drag";
import { BAR_FIELD, BAR_FIELD_CLASS, FIRST_BAR } from "../layout/bars";
import { HostIcon } from "../icons/HostIcon";
import { ChevronDownIcon, ChevronRightIcon, LocalIcon, PlusIcon, RemoteIcon, StashesIcon, TagIcon, WorktreeIcon } from "../icons/icons";
import { oneLine, visibleText } from "../oplog/text";
import { hostOf, serverName } from "../remotes/host";
import { byPriority, ranked } from "../priority/priority";
import { checkedOutAt, worktreeTarget } from "../worktrees/worktrees";
import type { RefTarget } from "./RefMenu";
import { remoteOf } from "./remoteOf";

/** Height of one line of the panel; only the lines in view are in the document. */
const LINE_HEIGHT = 26;
/** Lines kept in the document beyond each edge of the view. */
const OVERSCAN = 12;
/** Assumed view height until the panel has been measured. */
const DEFAULT_VIEW = 800;

const SECTIONS = ["Local", "Remote", "Tags", "Stashes", "Worktrees"] as const;
type SectionName = (typeof SECTIONS)[number];
const ICONS: Record<SectionName, (props: { className?: string }) => ReactNode> = {
  Local: LocalIcon,
  Remote: RemoteIcon,
  Tags: TagIcon,
  Stashes: StashesIcon,
  Worktrees: WorktreeIcon,
};

/** One line's content, made only when the line is in view. */
type Line = () => ReactNode;

/** The mark of the line a drag is over. */
const DROP_MARK = "outline-2 -outline-offset-2 outline-accent bg-(--mg-selection)";

/**
 * The current branch's line, at rest: an accent tint and a 2 px accent bar on its left edge.
 * The bar is a positioned pseudo-element, so it is drawn inside the line (nothing moves),
 * over a hovered line's background, and lets presses through to the line.
 */
const CURRENT_TINT = "bg-accent/15";
const CURRENT_BAR = "before:pointer-events-none before:absolute before:inset-y-0 before:left-0 before:w-0.5 before:bg-accent";

/** No priority branches. */
const NO_PRIORITY: readonly string[] = [];

/**
 * The slot at the start of a local line that holds a priority branch's number: fixed
 * width, so the names line up. On the current branch's tint its text is fg: fg-muted
 * would not keep 4.5:1.
 */
const slotClass = (current: boolean) => `w-4 shrink-0 text-right text-xs tabular-nums ${current ? "text-fg" : "text-fg-muted"}`;

/** A section as laid out: its heading's line, whether it is open, and how many lines it has. */
type Placed = { name: SectionName; top: number; open: boolean; count: number };

/** Where each section is, in order, and the lines in all: each heading takes a line, an open section its lines too. */
function layout(sections: Record<SectionName, Line[]> | null, folded: ReadonlySet<SectionName>): { placed: Placed[]; total: number } {
  let at = 0;
  const placed: Placed[] = [];
  for (const name of SECTIONS) {
    const count = sections?.[name].length ?? 0;
    const open = !folded.has(name);
    placed.push({ name, top: at, open, count });
    at += 1 + (open ? count : 0);
  }
  return { placed, total: at };
}

/** How many lines of the Local section come before its branches: HEAD's own (detached or unborn), or none. */
const headLines = (sections: Record<SectionName, Line[]>, refs: Refs_Serialize) => sections.Local.length - refs.locals.length;

/** Opens the menu of `target` at a point in the window. */
type OpenMenu = (target: RefTarget, x: number, y: number) => void;

/** A branch's line was double-clicked: switch to `target` if possible; a remote's: make it active if possible. */
type OnSwitch = (target: RefTarget) => void;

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
  /** The `Remote` heading's plus was pressed: add a remote. */
  onAddRemote: () => void;
  /** The `Worktrees` heading's plus was pressed: a new worktree. */
  onAddWorktree?: () => void;
  /** A local or a remote branch's line, a remote's own line, or a worktree's line was double-clicked. */
  onSwitch?: OnSwitch;
  /** The repository's priority branches, most significant first; none when absent. */
  priority?: readonly string[];
  ref?: Ref<RefsHandle>;
};

export function RefsPanel({ repoId, onJump, onError, onRefs, onMenu, onAddRemote, onAddWorktree, onSwitch, priority = NO_PRIORITY, ref }: Props) {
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
  const [text, setText] = useState("");
  /** The sections folded while the field has text; those of before stay in `closed`. */
  const [closedFiltered, setClosedFiltered] = useState<ReadonlySet<SectionName>>(new Set());
  // The references as drawn: the local branches in priority order, here and nowhere else.
  const ordered = useMemo(() => (refs ? { ...refs, locals: byPriority(refs.locals, priority) } : null), [refs, priority]);
  // Each priority branch's number, by its place among those that exist (the filter changes none).
  const numbers = useMemo(() => new Map(refs ? ranked(priority, refs.locals).map((n, i) => [n, i + 1] as const) : []), [refs, priority]);
  const kept = useMemo(() => (ordered && text ? keep(ordered, text) : ordered), [ordered, text]);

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

  // The local branch a drag is over: its line is marked.
  const drag = useDrag(repoId);
  const dropOn = drag?.over?.kind === "Branch" ? drag.over.name : null;

  const press: Press = (target) => (e) => {
    const list = scroller.current;
    if (list) watchPress(repoId, e.nativeEvent, list, () => ({ kind: "Ref", target }));
  };
  /** Sets the field's text; new text starts with every section open, and the list at its top. */
  function filter(next: string) {
    if (next === text) return;
    if (!text) setClosedFiltered(new Set());
    setText(next);
    if (scroller.current) scroller.current.scrollTop = 0;
    setScrollTop(0);
  }
  const folded = text ? closedFiltered : closed;
  const setFolded = text ? setClosedFiltered : setClosed;
  const sections = kept ? lines(kept, numbers, onJump, press, onMenu, onSwitch) : null;
  const { placed, total } = layout(sections, folded);
  // What the drop surface reads: the lines as drawn now.
  const drawn = useRef({ kept, sections, placed });
  drawn.current = { kept, sections, placed };
  useEffect(
    () =>
      addDropSurface(repoId, {
        hit: (x: number, y: number): DropAt | null => {
          const nav = scroller.current;
          const { kept, sections, placed } = drawn.current;
          if (!nav || !kept || !sections || nav.closest("[inert]") !== null) return null;
          const box = nav.getBoundingClientRect();
          if (x < box.left || x >= box.right || y < box.top || y >= box.bottom) return null;
          const local = placed[0];
          const i = Math.floor((y - box.top + nav.scrollTop) / LINE_HEIGHT) - local.top - 1;
          if (!local.open || i < 0 || i >= local.count) return null;
          const b = kept.locals[i - headLines(sections, kept)];
          return b ? { kind: "Branch", name: b.name, current: b.is_head } : null;
        },
      }),
    [repoId],
  );
  const first = Math.max(0, Math.floor(scrollTop / LINE_HEIGHT) - OVERSCAN);
  const last = Math.ceil((scrollTop + view) / LINE_HEIGHT) + OVERSCAN;
  const groups: ReactNode[] = [];
  for (const { name, top, open } of placed) {
    const items = sections?.[name] ?? [];
    // A remote's own line is a line of the section (`layout` places it), but not a remote
    // branch: the heading's count stays the branches'.
    const count = name === "Remote" ? (kept?.remotes.length ?? 0) : items.length;
    const end = top + 1 + (open ? items.length : 0);
    if (!sections || end <= first || top >= last) continue;
    const shown: ReactNode[] = [];
    if (top >= first) {
      const Icon = ICONS[name];
      const Chevron = open ? ChevronDownIcon : ChevronRightIcon;
      // The fold button spans the row; the plus sits over the column before the count,
      // as a sibling (a button holds no button), so it neither folds nor renames the heading.
      shown.push(
        <div
          key="header"
          style={{ top: top * LINE_HEIGHT, height: LINE_HEIGHT }}
          className="absolute inset-x-0 grid grid-cols-[minmax(0,1fr)_auto_auto] border-b border-line bg-raised"
        >
          <button
            aria-expanded={open}
            className="col-span-full row-start-1 grid grid-cols-subgrid items-center px-3 text-left text-xs font-semibold tracking-wider text-fg-muted uppercase"
            onClick={() =>
              setFolded((c) => {
                const next = new Set(c);
                if (open) next.add(name);
                else next.delete(name);
                return next;
              })
            }
          >
            <span className="flex min-w-0 items-center gap-1.5">
              <Chevron className="size-3 shrink-0" />
              <Icon className="size-3.5 shrink-0" />
              {name}
            </span>{" "}
            <span className="col-start-3 ml-auto font-normal text-accent tabular-nums">{count}</span>
          </button>
          {name === "Remote" && (
            <button
              aria-label="Add remote"
              title="Add remote"
              className="col-start-2 row-start-1 flex items-center px-1.5 text-fg-muted hover:text-fg focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent"
              onClick={onAddRemote}
            >
              <PlusIcon className="size-3.5" />
            </button>
          )}
          {name === "Worktrees" && onAddWorktree && (
            <button
              aria-label="New worktree…"
              title="New worktree…"
              className="col-start-2 row-start-1 flex items-center px-1.5 text-fg-muted hover:text-fg focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent"
              onClick={onAddWorktree}
            >
              <PlusIcon className="size-3.5" />
            </button>
          )}
        </div>,
      );
    }
    if (open) {
      const from = Math.max(0, first - top - 1);
      const to = Math.min(items.length, last - top - 1);
      // The branch the drag is over, by its line in this section.
      const found = name === "Local" && dropOn !== null && kept ? kept.locals.findIndex((b) => b.name === dropOn) : -1;
      const mark = found < 0 ? -1 : found + headLines(sections, kept!);
      // The current branch's line; with HEAD detached or unborn no branch is current.
      const head = name === "Local" && kept ? kept.locals.findIndex((b) => b.is_head) : -1;
      const current = head < 0 ? -1 : head + headLines(sections, kept!);
      for (let i = from; i < to; i++) {
        // Over the current branch's line the drop mark's background takes the tint's place.
        const look = `${i === mark ? DROP_MARK : i === current ? CURRENT_TINT : ""} ${i === current ? CURRENT_BAR : ""}`;
        shown.push(
          <div key={i} style={{ top: (top + 1 + i) * LINE_HEIGHT, height: LINE_HEIGHT }} className={`absolute inset-x-0 ${look}`}>
            {items[i]()}
          </div>,
        );
      }
    }
    groups.push(
      <div key={name} role="group" aria-label={`${name} (${count})`}>
        {shown}
      </div>,
    );
  }

  const nothing = text !== "" && !!sections && SECTIONS.every((name) => sections[name].length === 0);
  return (
    <div className="flex h-full flex-col">
      <div style={{ height: FIRST_BAR }} className="flex shrink-0 items-center border-b border-line bg-surface px-2">
        <input
          type="search"
          aria-label="Filter references"
          placeholder="Filter"
          value={text}
          spellCheck={false}
          autoComplete="off"
          style={{ height: BAR_FIELD }}
          className={`w-full ${BAR_FIELD_CLASS}`}
          onChange={(e) => filter(e.currentTarget.value)}
          onKeyDown={(e) => {
            if (e.key !== "Escape" || !text) return;
            e.preventDefault();
            filter("");
          }}
        />
      </div>
      <nav
        ref={scroller}
        aria-label="References"
        className="min-h-0 flex-1 overflow-y-auto text-sm select-none"
        onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)}
      >
        <div className="relative" style={{ height: total * LINE_HEIGHT }}>
          {groups}
        </div>
        {nothing && <p className="px-3 py-2 text-fg-muted">No reference matches.</p>}
      </nav>
      {/* Always in the document, so a change of its text is said; empty while something is kept. */}
      <span aria-live="polite" className="sr-only">
        {nothing ? "No reference matches." : ""}
      </span>
    </div>
  );
}

/** The references whose name (a stash's message) contains `text`, letter case ignored. */
function keep(refs: Refs_Serialize, text: string): Refs_Serialize {
  const want = text.toLowerCase();
  const has = (s: string) => s.toLowerCase().includes(want);
  const head = refs.head;
  const remotes = refs.remotes.filter((r) => has(r.name));
  const owners = new Set(remotes.map((r) => remoteOf(r.name, refs.remote_names)));
  return {
    ...refs,
    // HEAD's own line (detached or unborn) is kept by the words it shows; one not kept
    // becomes a branch HEAD, which has no line of its own (`lines` draws none for it).
    head:
      ("Detached" in head && head.Detached !== undefined && !has(`detached at ${head.Detached.slice(0, 7)}`)) ||
      ("Unborn" in head && head.Unborn !== undefined && !has(head.Unborn))
        ? { Branch: "" }
        : head,
    locals: refs.locals.filter((b) => has(b.name)),
    remotes,
    // A remote's line is kept by its name, or by a branch of its that is kept. A remote whose
    // name is kept keeps all its branches too (the name starts each of them).
    remote_names: refs.remote_names.filter((n) => has(n) || owners.has(n)),
    tags: refs.tags.filter((t) => has(t.name)),
    stashes: refs.stashes.filter((st) => has(st.message)),
    worktrees: refs.worktrees.filter((w) => has(w.name) || (w.branch !== null && has(w.branch))),
  };
}

/**
 * Every line of every section, each drawn on demand. `numbers` holds each priority
 * branch's number; when it holds any, every local line starts with the number's slot,
 * empty on a line that has none.
 */
function lines(
  refs: Refs_Serialize,
  numbers: ReadonlyMap<string, number>,
  onJump: (oid: string) => void,
  press: Press,
  onMenu?: OpenMenu,
  onSwitch?: OnSwitch,
): Record<SectionName, Line[]> {
  const menu = (target: RefTarget) => (onMenu ? (x: number, y: number) => onMenu(target, x, y) : undefined);
  const switchTo = (target: RefTarget) => (onSwitch ? () => onSwitch(target) : undefined);
  const slot = (n: number | undefined, current: boolean) =>
    numbers.size === 0 ? null : n === undefined ? (
      <span aria-hidden="true" className={slotClass(current)} />
    ) : (
      <span aria-label={`Priority ${n}`} className={slotClass(current)}>
        {n}
      </span>
    );
  const head = refs.head;
  const local: Line[] = [];
  if ("Detached" in head && head.Detached !== undefined) {
    const oid = head.Detached;
    local.push(() => (
      <Item current onClick={() => onJump(oid)}>
        {slot(undefined, true)}
        <span className="truncate">detached at {oid.slice(0, 7)}</span>
        <HeadMark />
      </Item>
    ));
  }
  if ("Unborn" in head && head.Unborn !== undefined) {
    const name = head.Unborn;
    local.push(() => (
      <Item current>
        {slot(undefined, true)}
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
        onDoubleClick={switchTo(target)}
        onPress={press(target)}
        onMenu={menu(target)}
        menuLabel={`Actions for ${b.name}`}
        title={[b.upstream, b.worktree == null ? null : checkedOutAt(b.worktree)].filter((t) => t != null).join("\n") || undefined}
      >
        {slot(numbers.get(b.name), b.is_head)}
        <span className="truncate">{b.name}</span>
        {b.worktree != null && <WorktreeMark />}
        {(b.ahead > 0 || b.behind > 0) && (
          <span
            // On the current branch's tint secondary text is fg: fg-muted would not keep 4.5:1.
            className={`shrink-0 text-xs tabular-nums ${b.is_head ? "text-fg" : "text-fg-muted"}`}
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
    Remote: remoteLines(refs, onJump, press, menu, switchTo),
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
    Worktrees: refs.worktrees.map((w) => {
      const target = worktreeTarget(w);
      const chips = [w.is_main && "main worktree", w.is_current && "here", w.locked && "locked", w.missing && "missing"].filter((c): c is string => c !== false);
      const tip = w.is_main ? `${visibleText(w.path)}\nThe main worktree cannot be removed.` : visibleText(w.path);
      return () => (
        <Item onDoubleClick={switchTo(target)} onMenu={menu(target)} menuLabel={`Actions for worktree ${oneLine(w.name)}`} title={tip}>
          <span className="truncate">{oneLine(w.name)}</span>
          <span className="truncate text-xs text-fg-muted">{w.branch === null ? (w.head?.slice(0, 7) ?? "") : oneLine(w.branch)}</span>
          {chips.map((c, i) => (
            <Chip key={c} text={c} first={i === 0} />
          ))}
        </Item>
      );
    }),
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

/**
 * Each configured remote's line, its server's icon first (`HostIcon`, from its address), in
 * the order given, followed by its branches (a branch belongs to the longest remote name it
 * starts with, followed by `/`), in name order; then
 * the branches of no configured remote. A remote's line says `active` on the active remote
 * and `no branches yet` when none of its branches is listed (with a filter too: a remote
 * kept by its name keeps all its branches).
 */
function remoteLines(
  refs: Refs_Serialize,
  onJump: (oid: string) => void,
  press: Press,
  menu: (target: RefTarget) => ((x: number, y: number) => void) | undefined,
  switchTo: (target: RefTarget) => (() => void) | undefined,
): Line[] {
  const names = refs.remote_names;
  const of = new Map<string, Refs_Serialize["remotes"]>(names.map((n) => [n, []]));
  const stray: Refs_Serialize["remotes"] = [];
  for (const r of refs.remotes) {
    const owner = remoteOf(r.name, names);
    (owner === null ? stray : of.get(owner)!).push(r);
  }
  const branchLine = (r: Refs_Serialize["remotes"][number], nested: boolean) => () => (
    // A tag on something other than a commit has no commit to show.
    <Item
      nested={nested}
      onClick={r.oid ? () => onJump(r.oid!) : undefined}
      onDoubleClick={r.oid ? switchTo({ kind: "Remote", name: r.name, oid: r.oid }) : undefined}
      onPress={r.oid ? press({ kind: "Remote", name: r.name, oid: r.oid }) : undefined}
      onMenu={r.oid ? menu({ kind: "Remote", name: r.name, oid: r.oid }) : undefined}
      menuLabel={`Actions for ${r.name}`}
    >
      <span className="truncate">{r.name}</span>
    </Item>
  );
  const out: Line[] = [];
  for (const name of names) {
    const branches = of.get(name)!;
    const target: RefTarget = { kind: "RemoteRepo", name };
    const active = refs.active_remote === name;
    // Where it points, as the core gives it: with any user, password or token cut out.
    const address = refs.remote_addresses?.find((a) => a.name === name)?.address;
    // Its server, read from that address only: its icon, and its name for a screen reader.
    const server = hostOf(address);
    const said = serverName(server);
    out.push(() => (
      <Item onDoubleClick={switchTo(target)} onMenu={menu(target)} menuLabel={`Actions for remote ${oneLine(name)}`} title={address ? visibleText(address) : undefined}>
        <HostIcon kind={server.kind} className="size-3.5 shrink-0" />
        <span className="truncate">{oneLine(name)}</span>
        {said !== null && <span className="sr-only">, on {said}</span>}
        {branches.length === 0 && <span className="shrink-0 text-xs text-fg-muted">no branches yet</span>}
        {active && <ActiveMark />}
      </Item>
    ));
    for (const r of branches) out.push(branchLine(r, true));
  }
  for (const r of stray) out.push(branchLine(r, false));
  return out;
}

type ItemProps = {
  current?: boolean;
  /** A remote branch under its remote's line: indented one step more. */
  nested?: boolean;
  onClick?: () => void;
  /** A double-click on the line (each of its clicks is a click too). */
  onDoubleClick?: () => void;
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
 * visible button that opens it (as the context-menu key on the line does); a right-click
 * anywhere on such a line, that button included, opens it at the pointer.
 */
function Item({ current, nested, onClick, onDoubleClick, onPress, onMenu, menuLabel, title, children }: ItemProps) {
  if (onMenu && menuLabel) {
    return (
      <div className="group flex h-full w-full min-w-0 items-stretch hover:bg-raised">
        <Item current={current} nested={nested} onClick={onClick} onDoubleClick={onDoubleClick} onPress={onPress} onMenu={onMenu} title={title}>
          {children}
        </Item>
        <button
          aria-label={menuLabel}
          aria-haspopup="menu"
          title={menuLabel}
          className={`shrink-0 px-2 ${current ? "text-fg" : "text-fg-muted"} hover:text-fg focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent`}
          onClick={(e: MouseEvent) => {
            const box = e.currentTarget.getBoundingClientRect();
            onMenu(box.left, box.bottom);
          }}
          onContextMenu={menuAtPointer(onMenu)}
        >
          ⋯
        </button>
      </div>
    );
  }
  const className = `flex h-full w-full min-w-0 items-center gap-2 pr-3 ${nested ? "pl-9" : "pl-6"} text-left text-fg ${
    current ? "font-semibold" : ""
  }`;
  return onClick ? (
    <button
      className={`${className} hover:bg-raised`}
      aria-current={current ? "true" : undefined}
      title={title}
      onClick={onClick}
      onDoubleClick={onDoubleClick}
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
    <div
      className={className}
      aria-current={current ? "true" : undefined}
      title={title}
      onDoubleClick={onDoubleClick}
      onContextMenu={onMenu && menuAtPointer(onMenu)}
    >
      {children}
    </div>
  );
}

/** A right-click's handler: the line's menu at the pointer, in place of the browser's. */
function menuAtPointer(onMenu: (x: number, y: number) => void) {
  return (e: MouseEvent) => {
    e.preventDefault();
    onMenu(e.clientX, e.clientY);
  };
}

function HeadMark() {
  return (
    <span className="ml-auto shrink-0 rounded-sm bg-accent px-1 text-[10px] leading-4 font-semibold text-bg">HEAD</span>
  );
}

/**
 * The active remote's mark: the HEAD chip's shape, drawn as an accent ring round accent
 * text, so it does not read as HEAD. Accent text on the panel (surface) and on a hovered
 * line (raised) keeps at least 4.5:1 in both themes.
 */
function ActiveMark() {
  return (
    <span className="ml-auto shrink-0 rounded-sm px-1 text-[10px] leading-4 font-semibold text-accent ring-1 ring-accent ring-inset">active</span>
  );
}

/** A worktree's chip (`main worktree`, `here`, `locked`, `missing`): the active remote's ring, in muted text; the first one is pushed to the line's end. */
function Chip({ text, first }: { text: string; first: boolean }) {
  return (
    <span className={`${first ? "ml-auto" : ""} shrink-0 rounded-sm px-1 text-[10px] leading-4 font-semibold text-fg-muted ring-1 ring-border ring-inset`}>
      {text}
    </span>
  );
}

/** The mark of a local branch checked out in another worktree; its line's tip says where. */
function WorktreeMark() {
  return (
    <span className="flex shrink-0 items-center text-fg-muted">
      <WorktreeIcon className="size-3" />
      <span className="sr-only">checked out in another worktree</span>
    </span>
  );
}

