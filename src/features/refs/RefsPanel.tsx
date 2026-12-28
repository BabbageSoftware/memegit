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
 * Under REMOTE each configured remote has a line (a fold arrow; its name; `active` on the
 * active remote, the default where a branch has no upstream; then the number of its branches,
 * or `no branches yet` with no arrow and no number when it has none), followed by its
 * branches, each shown without the remote's name (`main`, its tip the full name). The arrow,
 * and Left / Right on the line, fold and open it. A remote's line has a menu and a
 * double-click (both handed to the owner), no click, and is neither dragged nor dropped
 * on. A remote branch that belongs to no configured remote comes after the last remote,
 * flat, with its full name. A remote GitPerseus's GitHub sign-in cannot reach (an access
 * finding the core holds after a failed run, `github/access.ts`) shows a warning mark after
 * its name, its tip the finding's headline; its menu offers the finding's button.
 *
 * Under LOCAL and under each remote, branches that share a prefix group into folders
 * (`tree.ts`): a folder's line is a button named `NAME, folder, N branches` that folds by
 * click, Enter, Space, Left and Right, and has no menu, no drag and no drop; a branch inside
 * shows the part after the folder's prefix and its tip starts with the full name. The folds
 * (`folds.ts`) are the repository's for as long as the app runs, and one whose folder is
 * gone is forgotten. A folded folder holding the current branch carries its highlight.
 * The lines of every section are built once per change of the references, the filter or a
 * fold, and drawing, the section heights, the drop hit test, the current branch's line and
 * the drag mark all read that one list: a folder's line is one line, a branch inside a
 * folded folder is none.
 *
 * A local branch (the current one included), a remote branch and a tag that names a commit
 * can be dragged (`drag/drag.ts`): a press on its line is watched, and the list's own
 * element, which outlives the lines (they leave the document as the list scrolls), holds
 * the pointer while dragging. What is dragged is the reference as it was when pressed. Such
 * a press cancels its `mousedown`'s default, so no text selection scrolls the list.
 *
 * During a drag the list is one of the repository's drop surfaces: a local branch's line
 * and a remote branch's line take the drop, found by arithmetic from the point through the
 * same layout the lines are drawn with (`layout`: folds and filter included); headings, a
 * remote's own line, the other sections and HEAD's own line do not. The line the drag is
 * over is marked.
 *
 * Under LOCAL the priority branches that exist come first, in the list's order (a pattern
 * on the list stands for the branches it matches, `expand` in `priority.ts`), each with
 * its number (its place among them, so also its lane in the graph), flat and outside every
 * folder; the other branches follow by name, in their folders. The branches are put in
 * that order once, where the panel takes the references it draws, so the lines, the drop
 * hit test, the current branch's line and the drag mark all count in the same order.
 * HEAD's own line stays first.
 *
 * Under WORKTREES each worktree of the repository has a line: the main one first, then the
 * linked ones by folder name (the core's order). It shows the folder's name and the branch
 * checked out there (the short commit id when there is none), with chips `locked`, and
 * `missing` when its folder is gone. The main one starts with a home icon, a linked one with
 * the worktree icon; for a screen reader the main one's name ends `, main worktree`. The
 * worktree this tab shows is highlighted as the current branch is under LOCAL, and its name
 * ends `, shown in this window`. The name gets the room first: the branch takes only what is
 * left. Its tip is the full path through `oneLine` (the main one's adds a line saying that it
 * cannot be removed).
 * Like a remote's line it has a menu and a double-click (opens it in a tab), no click, and
 * is neither dragged nor dropped on. A local branch checked out in another
 * worktree has a worktree mark, and its tip says where.
 *
 * A filter field above the list keeps the lines whose name (a stash's message) contains
 * its text, letter case ignored (a remote's line also when one of its branches is kept; a
 * worktree's by its folder's name or its branch's);
 * the kept lists are made once per change of the text or the references, never per line
 * drawn. While the field has text every section and every remote starts open, the lists are
 * flat with full names (a remote's branches still without the remote's name), and the
 * headings and remotes' arrows fold; emptying it brings back the folds and folders of before.
 */
import {
  useEffect,
  useImperativeHandle,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
  type ReactNode,
  type Ref,
} from "react";
import { commands, type AccessNote, type RepoId, type Refs_Serialize } from "../../ipc/bindings";
import { addDropSurface, inertNow, redoDropTarget, useDrag, watchPress, type DropAt } from "../drag/drag";
import { BAR_FIELD, BAR_FIELD_CLASS, FIRST_BAR } from "../layout/bars";
import { HostIcon } from "../icons/HostIcon";
import { ChevronDownIcon, ChevronRightIcon, HomeIcon, LocalIcon, PlusIcon, PullRequestIcon, RemoteIcon, StashesIcon, TagIcon, WarningMarkIcon, WorktreeIcon } from "../icons/icons";
import { useAccessMarks } from "../github/access";
import { accessHeadline, accessTip } from "../github/sentences";
import { oneLine, visibleText } from "../oplog/text";
import { hostOf, serverName } from "../remotes/host";
import { isUnborn } from "../status/head";
import { byPriority, ranked } from "../priority/priority";
import { openConnect } from "../github/connect";
import { openCreatePull } from "../pulls/entry";
import { followHome, startList, useHeldList, type ListShown } from "../pulls/listStore";
import type { PullsHost, PullsOverlay } from "../pulls/PullsSection";
import { CREATE_ENTRY } from "../pulls/pullText";
import { checkedOutAt, worktreeTarget } from "../worktrees/worktrees";
import { forgetFolds, foldsOf, toggleFold, useFolds } from "./folds";
import type { RefTarget } from "./RefMenu";
import { remoteOf } from "./remoteOf";
import { loadedPulls, loadPulls } from "./pullsChunk";
import { pullsHome } from "./pullsHome";
import { folderExists, foldersOf, foldKey, type FoldKey, type TreeLine } from "./tree";

/** Height of one line of the panel; only the lines in view are in the document. */
const LINE_HEIGHT = 26;
/** Lines kept in the document beyond each edge of the view. */
const OVERSCAN = 12;
/** Assumed view height until the panel has been measured. */
const DEFAULT_VIEW = 800;

/** The pull requests' section (`PULL REQUESTS`): shown only for a repository on GitHub. */
const PULLS = "Pull requests";
/** The panel's sections, in the order they are laid out. */
const SECTIONS = ["Local", "Remote", PULLS, "Tags", "Stashes", "Worktrees"] as const;
/** One of the panel's sections. */
export type SectionName = (typeof SECTIONS)[number];

/**
 * What a section's heading may carry beyond its fold button, plus and count: a control
 * shown in the column before the count (beside the fold button, never in it), and a menu
 * opened by a right-click on the heading, the context-menu key or Shift+F10 on it.
 */
export type SectionHeading = {
  /** Shown in the heading before the count, beside the fold button. */
  control?: ReactNode;
  /** Opens the heading's menu at a point in the window. */
  onMenu?: (x: number, y: number) => void;
};
/** Each section's icon in its heading. */
const ICONS: Record<SectionName, (props: { className?: string }) => ReactNode> = {
  Local: LocalIcon,
  Remote: RemoteIcon,
  [PULLS]: PullRequestIcon,
  Tags: TagIcon,
  Stashes: StashesIcon,
  Worktrees: WorktreeIcon,
};

/**
 * One line: its content, made only when the line is in view, and under LOCAL the place in
 * the drawn list of local branches of the branch it is (none for HEAD's own line and a folder).
 */
type Line = { draw: () => ReactNode; local?: number; remote?: string };

/** Every section's lines, under LOCAL where the current branch is drawn and each branch's line, and the worktree this window shows. */
type Built = {
  sections: Record<SectionName, Line[]>;
  /** The Local line that stands for the current branch (its own, or the folded folder holding it); -1 for none. */
  current: number;
  /** Each local branch that has a line, by name: its line under LOCAL. */
  localLine: ReadonlyMap<string, number>;
  /** How many lines HEAD has of its own under LOCAL (detached or unborn): 0 or 1. */
  heads: number;
  /** The Worktrees line of the worktree this window shows; -1 for none. */
  currentWorktree: number;
};

/** One step of a folder's depth, added to the section's indent. */
const INDENT_STEP = 12;

/** A section's indent, in px: every line's `pl-6`. */
const SECTION_INDENT = 24;
/** The server's icon on a remote's line, in px: its `size-3.5`. */
const REMOTE_ICON = 14;
/** The gap between a line's parts, in px: every line's `gap-2`. */
const LINE_GAP = 8;
/**
 * Where a line under a remote's line (a branch, a folder) starts: under the remote's name,
 * past the remote line's indent, its server's icon and the gap after the icon.
 */
const UNDER_REMOTE_NAME = SECTION_INDENT + REMOTE_ICON + LINE_GAP;

/** The mark of the line a drag is over. */
const DROP_MARK = "outline-2 -outline-offset-2 outline-accent bg-(--mg-selection)";

/**
 * The current branch's line, at rest: an accent tint and a 2 px accent bar on its left edge.
 * The bar is a positioned pseudo-element, so it is drawn inside the line (nothing moves),
 * over a hovered line's background, and lets presses through to the line.
 */
const CURRENT_TINT = "bg-accent/15";
/** The current branch's 2 px accent bar (see `CURRENT_TINT`). */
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

/**
 * Where each section is, in order, and the lines in all: each heading takes a line, an open
 * section its lines too; a section in `absent` takes none (not even its heading).
 */
function layout(sections: Record<SectionName, Line[]> | null, folded: ReadonlySet<SectionName>, absent: ReadonlySet<SectionName>): { placed: Placed[]; total: number } {
  let at = 0;
  const placed: Placed[] = [];
  for (const name of SECTIONS) {
    if (absent.has(name)) continue;
    const count = sections?.[name].length ?? 0;
    const open = !folded.has(name);
    placed.push({ name, top: at, open, count });
    at += 1 + (open ? count : 0);
  }
  return { placed, total: at };
}

/** Opens the menu of `target` at a point in the window. */
type OpenMenu = (target: RefTarget, x: number, y: number) => void;

/** A branch's line was double-clicked: switch to `target` if possible; a remote's: make it active if possible. */
type OnSwitch = (target: RefTarget) => void;

/** The press handler of a line that drags `target`. */
type Press = (target: RefTarget) => (e: PointerEvent) => void;

/** What the lines hand on, read when they are used: the owner's newest handlers. */
type Acts = {
  onJump: (oid: string) => void;
  press: Press;
  /** Present only when the owner takes menus (else the lines have no menu button). */
  menu?: (target: RefTarget) => (x: number, y: number) => void;
  /** Present only when the owner takes double-clicks. */
  switchTo?: (target: RefTarget) => () => void;
  /** Folds or opens `key` (while the field has text, in this panel's own folds). */
  fold: (key: FoldKey) => void;
};

/** What other parts of the interface can ask of the panel. */
export type RefsHandle = {
  /** Reads the references again. */
  refresh(): void;
};

/** What the workspace hands the panel of one tab. */
type Props = {
  /** The tab whose references are shown. */
  repoId: RepoId;
  /** A reference was chosen: show its commit. */
  onJump: (oid: string) => void;
  /** Reading the references failed. */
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
  /** The repository's priority list (names and patterns), most significant first; none when absent. */
  priority?: readonly string[];
  /** A section's heading's control and menu; a section not named has neither. */
  headings?: Partial<Record<SectionName, SectionHeading>>;
  /** What the pull requests' section acts with; without it the section is never shown. */
  pulls?: PullsHost;
  /** Receives the handle other parts of the interface ask the panel through. */
  ref?: Ref<RefsHandle>;
};

/**
 * The references sidebar of tab `repoId` (see the file's header): the filter field, then a
 * virtual list of the sections' lines, only those in view in the document. Only the newest
 * `refs_list` answer is shown; every one shown is handed to `onRefs`.
 */
export function RefsPanel({ repoId, onJump, onError, onRefs, onMenu, onAddRemote, onAddWorktree, onSwitch, priority = NO_PRIORITY, headings, pulls, ref }: Props) {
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
  // The folded folders and remotes, the repository's (they outlive the panel); while the
  // field has text the remotes' folds are this panel's own, from all open.
  const folds = useFolds(repoId);
  const [foldsFiltered, setFoldsFiltered] = useState<ReadonlySet<FoldKey>>(new Set());
  // The references as drawn: the local branches in priority order, here and nowhere else.
  // The branches the list stands for, once per references read or list change: a pattern
  // is matched here and nowhere else in the panel.
  const prioritised = useMemo(() => (refs ? ranked(priority, refs.locals) : NO_PRIORITY), [refs, priority]);
  const ordered = useMemo(() => (refs ? { ...refs, locals: byPriority(refs.locals, prioritised) } : null), [refs, prioritised]);
  // Each priority branch's number, by its place among those that exist (the filter changes none).
  const numbers = useMemo(() => new Map(prioritised.map((n, i) => [n, i + 1] as const)), [prioritised]);
  const kept = useMemo(() => (ordered && text ? keep(ordered, text) : ordered), [ordered, text]);
  // The remote branches by remote, once per references read (and per filter text): the
  // lines and the folds kept both read it.
  const groupedAll = useMemo(() => (ordered ? byRemote(ordered) : null), [ordered]);
  const grouped = useMemo(() => (kept === ordered ? groupedAll : kept ? byRemote(kept) : null), [kept, ordered, groupedAll]);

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
  const dropOnRemote = drag?.over?.kind === "RemoteBranch" ? drag.over.name : null;

  const press: Press = (target) => (e) => {
    const list = scroller.current;
    // A watched press cancels its default, focus included: the line takes the focus itself, as the graph's scroller does.
    if (list && watchPress(repoId, e.nativeEvent, list, () => ({ kind: "Ref", target })) && e.currentTarget instanceof HTMLElement) e.currentTarget.focus({ preventScroll: true });
  };
  /** Sets the field's text; new text starts with every section open, and the list at its top. */
  function filter(next: string) {
    if (next === text) return;
    if (!text) {
      setClosedFiltered(new Set());
      setFoldsFiltered(new Set());
    }
    setText(next);
    if (scroller.current) scroller.current.scrollTop = 0;
    setScrollTop(0);
  }
  const folded = text ? closedFiltered : closed;
  const setFolded = text ? setClosedFiltered : setClosed;
  // The lines read the owner's handlers when used, so they need not be built again when
  // only a handler changed.
  const acts = useRef<Acts>(null!);
  acts.current = {
    onJump,
    press,
    menu: onMenu ? (target) => (x, y) => onMenu(target, x, y) : undefined,
    switchTo: onSwitch ? (target) => () => onSwitch(target) : undefined,
    fold: (key) =>
      text
        ? setFoldsFiltered((c) => {
            const next = new Set(c);
            if (!next.delete(key)) next.add(key);
            return next;
          })
        : toggleFold(repoId, key),
  };
  const hasMenu = !!onMenu;
  const hasSwitch = !!onSwitch;
  const filtered = text !== "";
  // The sections no fold changes, built apart: a fold rebuilds LOCAL's and REMOTE's lines only.
  const rest = useMemo(() => (kept ? restLines(kept, acts, hasMenu, hasSwitch) : null), [kept, hasMenu, hasSwitch]);
  // The remotes GitPerseus's GitHub sign-in cannot reach, as the core found after a failed run.
  const marks = useAccessMarks(repoId);
  const built = useMemo(
    () => (kept && grouped && rest ? lines(kept, grouped, rest, numbers, filtered ? foldsFiltered : folds, filtered, acts, hasMenu, hasSwitch, marks) : null),
    [kept, grouped, rest, numbers, filtered, foldsFiltered, folds, hasMenu, hasSwitch, marks],
  );
  // The pull requests' section: where its list lives, and whether it is shown at all.
  const held = useHeldList(repoId);
  // Once per references read, not on each render (a scroll step renders).
  const hasHost = pulls !== undefined;
  const home = useMemo(() => (hasHost ? pullsHome(refs) : null), [hasHost, refs]);
  // The section's code, loaded the first time it has a home (`pullsChunk.ts`): not at launch.
  const [part, setPart] = useState(loadedPulls);
  useEffect(() => {
    if (home === null || part !== null) return;
    let current = true;
    loadPulls().then(
      (m) => current && setPart(m),
      // Told by `loadPulls`, once per failed load; the next home tries again.
      () => {},
    );
    return () => {
      current = false;
    };
  }, [home, part]);
  // The list is asked for without waiting for the code; the section shows once both are in.
  const pullsWanted = home !== null && held.shown.kind !== "hidden";
  const pullsShown = pullsWanted && part !== null;
  const [overlay, setOverlay] = useState<PullsOverlay | null>(null);
  const pullActs = useRef<PullActs>(null!);
  pullActs.current = {
    onJump,
    open: (o) => setOverlay(o),
    checkOut: (n) => pulls && part?.checkOut(pulls.bench, n),
    connect: () => openConnect(),
    more: () => part?.openList(repoId),
  };
  const pullItems = useMemo(() => (part ? pullLines(part, held.shown, text, pullActs) : []), [part, held.shown, text]);
  const sections = useMemo(() => (built ? { ...built.sections, [PULLS]: pullItems } : null), [built, pullItems]);
  const absent = pullsShown ? NO_SECTIONS : WITHOUT_PULLS;
  const { placed, total } = layout(sections, folded, absent);
  const pullsOpen = pullsWanted && !folded.has(PULLS);
  // The section's home is told before it asks: a new home asks again, the first does not.
  const hasPulls = pulls !== undefined;
  const known = refs !== null;
  useEffect(() => {
    if (hasPulls && known) followHome(repoId, home);
  }, [repoId, home, hasPulls, known]);
  // Shown for the first time, unfolded, in a repository on GitHub: the list is asked for.
  useEffect(() => {
    if (pullsOpen) startList(repoId);
  }, [repoId, pullsOpen]);
  // A menu or the merge dialog of the section goes with the repository, and with the section.
  useEffect(() => () => setOverlay(null), [repoId]);
  useEffect(() => {
    if (!pullsShown) setOverlay(null);
  }, [pullsShown]);
  // A remembered fold whose folder (or remote) is gone is forgotten, once per references read.
  useEffect(() => {
    if (ordered && groupedAll && foldsOf(repoId).size > 0) forgetFolds(repoId, stillThere(ordered, groupedAll, numbers, foldsOf(repoId)));
  }, [ordered, groupedAll, numbers, repoId]);
  // What the drop surface reads: the lines as drawn now.
  const drawn = useRef({ kept, sections, placed });
  drawn.current = { kept, sections, placed };
  // The lines moved under a still pointer (a fold from the keyboard): a drag's target is asked
  // again before paint, so no frame shows the old mark.
  useLayoutEffect(() => redoDropTarget(repoId), [repoId, sections, folded]);
  useEffect(
    () =>
      addDropSurface(repoId, {
        hit: (x: number, y: number): DropAt | null => {
          const nav = scroller.current;
          const { kept, sections, placed } = drawn.current;
          if (!nav || !kept || !sections || inertNow(nav)) return null;
          const box = nav.getBoundingClientRect();
          if (x < box.left || x >= box.right || y < box.top || y >= box.bottom) return null;
          const row = Math.floor((y - box.top + nav.scrollTop) / LINE_HEIGHT);
          const remote = placed[1];
          const r = row - remote.top - 1;
          if (remote.open && r >= 0 && r < remote.count) {
            const name = sections.Remote[r].remote;
            return name === undefined ? null : { kind: "RemoteBranch", name };
          }
          const local = placed[0];
          const i = row - local.top - 1;
          if (!local.open || i < 0 || i >= local.count) return null;
          const at = sections.Local[i].local;
          const b = at === undefined ? undefined : kept.locals[at];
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
    // branch: the heading's count stays the branches'. Under LOCAL a folder's line is not a
    // branch either: the count stays HEAD's own line and the branches.
    const count =
      name === "Remote" ? (kept?.remotes.length ?? 0)
      : name === "Local" && built ? built.heads + kept!.locals.length
      : name === PULLS ? (part?.pullsCount(held.shown) ?? 0)
      : items.length;
    const end = top + 1 + (open ? items.length : 0);
    if (!sections || end <= first || top >= last) continue;
    const shown: ReactNode[] = [];
    if (top >= first) {
      const Icon = ICONS[name];
      const Chevron = open ? ChevronDownIcon : ChevronRightIcon;
      const heading: SectionHeading | undefined =
        name === PULLS && part ?
          {
            control: <part.FilterControl filter={held.filter} open={overlay?.kind === "Filter"} onOpen={(x, y) => setOverlay({ kind: "Filter", x, y })} />,
            onMenu: (x, y) => setOverlay({ kind: "Heading", x, y }),
          }
        : headings?.[name];
      const headingMenu = heading?.onMenu;
      // The fold button spans the row; the plus sits over the column before the count (a
      // heading's control, when it has one, over a column of its own between them), as a
      // sibling (a button holds no button), so it neither folds nor renames the heading. The
      // row is a size container: below 288 px wide the control shows only while the pointer
      // is over the row, the focus is inside it or its menu is open, so the name fits whole.
      shown.push(
        <div
          key="header"
          style={{ top: top * LINE_HEIGHT, height: LINE_HEIGHT }}
          className={`group absolute inset-x-0 grid @container ${heading?.control ? "grid-cols-[minmax(0,1fr)_auto_auto_auto]" : "grid-cols-[minmax(0,1fr)_auto_auto]"} border-b border-line bg-raised`}
        >
          <button
            aria-expanded={open}
            className="col-span-full row-start-1 grid grid-cols-subgrid items-center px-3 text-left text-xs font-semibold tracking-wider text-fg-muted uppercase"
            onContextMenu={headingMenu && menuAtPointer(headingMenu)}
            onKeyDown={
              headingMenu &&
              ((e: KeyboardEvent<HTMLButtonElement>) => {
                if (e.key !== "ContextMenu" && !(e.key === "F10" && e.shiftKey)) return;
                e.preventDefault();
                const box = e.currentTarget.getBoundingClientRect();
                headingMenu(box.left + 24, box.bottom);
              })
            }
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
              {/* `truncate` spelled out: tests find a section's lines by their `span.truncate`. */}
              <span className="overflow-hidden text-ellipsis whitespace-nowrap" title={name}>
                {name}
              </span>
            </span>{" "}
            <span className={`${heading?.control ? "col-start-4" : "col-start-3"} ml-auto font-normal text-accent tabular-nums`}>{count}</span>
          </button>
          {heading?.control && (
            <div
              className={`col-start-3 row-start-1 flex items-center ${overlay?.kind === "Filter" ? "" : "@max-[288px]:hidden @max-[288px]:group-hover:flex @max-[288px]:group-focus-within:flex"}`}
            >
              {heading.control}
            </div>
          )}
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
          {name === PULLS && pulls && (
            <button
              aria-label={CREATE_ENTRY}
              title={CREATE_ENTRY}
              className="col-start-2 row-start-1 flex items-center px-1.5 text-fg-muted hover:text-fg focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent"
              onClick={() => openCreatePull(pulls.bench)}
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
      const mark =
        name === "Local" && dropOn !== null ? (built!.localLine.get(dropOn) ?? -1)
        : name === "Remote" && dropOnRemote !== null ? items.findIndex((l) => l.remote === dropOnRemote)
        : -1;
      // The current branch's line (or the folded folder holding it); with HEAD detached or
      // unborn no branch is current. Under WORKTREES, the worktree this window shows.
      const current = name === "Local" ? built!.current : name === "Worktrees" ? built!.currentWorktree : -1;
      for (let i = from; i < to; i++) {
        // Over the current branch's line the drop mark's background takes the tint's place.
        const look = `${i === mark ? DROP_MARK : i === current ? CURRENT_TINT : ""} ${i === current ? CURRENT_BAR : ""}`;
        shown.push(
          <div key={i} style={{ top: (top + 1 + i) * LINE_HEIGHT, height: LINE_HEIGHT }} className={`absolute inset-x-0 ${look}`}>
            {items[i].draw()}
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

  const nothing = text !== "" && !!sections && SECTIONS.every((name) => sections[name].length === 0 || absent.has(name));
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
      {pulls && pullsShown && part && (
        <part.PullsLayer
          host={pulls}
          overlay={overlay}
          onClose={(o) => setOverlay((now) => (now === o ? null : now))}
          onMerge={(o) => setOverlay(o)}
        />
      )}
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
      (isUnborn(head) && !has(head.Unborn))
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

/** The non-priority local branches' names and each configured remote's branches' names without the remote's: what folders are made of. */
function folderLists(refs: Refs_Serialize, { of }: Grouped, numbers: ReadonlyMap<string, number>): { local: string[]; remote: Map<string, string[]> } {
  const remote = new Map<string, string[]>();
  for (const [name, branches] of of) remote.set(name, branches.map((r) => r.name.slice(name.length + 1)));
  return { local: refs.locals.filter((b) => !numbers.has(b.name)).map((b) => b.name), remote };
}

/** The folds of `folded` whose folder (or remote, for a remote's own line) is still there. */
function stillThere(refs: Refs_Serialize, grouped: Grouped, numbers: ReadonlyMap<string, number>, folded: ReadonlySet<FoldKey>): Set<FoldKey> {
  const lists = folderLists(refs, grouped, numbers);
  const keep = new Set<FoldKey>();
  for (const key of folded) {
    const [section, remote, prefix] = key.split("\n");
    const names = section === "Local" ? lists.local : lists.remote.get(remote);
    if (names === undefined) continue;
    if (prefix === "" ? section === "Remote" : folderExists(names, prefix)) keep.add(key);
  }
  return keep;
}

/** The remote branches by remote (`byRemote`). */
type Grouped = { of: Map<string, Refs_Serialize["remotes"]>; stray: Refs_Serialize["remotes"] };

/** Each configured remote's branches (a branch belongs to the longest remote name it starts with, followed by `/`), and those of none. */
function byRemote(refs: Refs_Serialize): Grouped {
  const names = refs.remote_names;
  const of = new Map<string, Refs_Serialize["remotes"]>(names.map((n) => [n, []]));
  const stray: Refs_Serialize["remotes"] = [];
  for (const r of refs.remotes) {
    const owner = remoteOf(r.name, names);
    (owner === null ? stray : of.get(owner)!).push(r);
  }
  return { of, stray };
}

/** The folder lines of `names` (or, while the field has text, each one flat with its name). */
function treeOf(names: readonly string[], section: "Local" | "Remote", remote: string | null, folded: ReadonlySet<FoldKey>, current: string | null, flat: boolean): TreeLine[] {
  return flat ? names.map((n, index) => ({ kind: "branch", depth: 0, short: n, full: n, index })) : foldersOf(names, section, remote, folded, current);
}

/**
 * Every line of every section, each drawn on demand. `numbers` holds each priority
 * branch's number; when it holds any, every local line starts with the number's slot,
 * empty on a line that has none. `folded` holds the folded folders and remotes; `flat`:
 * the field has text, and the lists have no folders. `marks`: the remotes with an access
 * finding, each line marked.
 */
function lines(
  refs: Refs_Serialize,
  grouped: Grouped,
  rest: Rest,
  numbers: ReadonlyMap<string, number>,
  folded: ReadonlySet<FoldKey>,
  flat: boolean,
  acts: { current: Acts },
  hasMenu: boolean,
  hasSwitch: boolean,
  marks: readonly AccessNote[],
): Built {
  const { onJump, press, menu, switchTo, fold } = handlers(acts, hasMenu, hasSwitch);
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
  const localLine = new Map<string, number>();
  let current = -1;
  if ("Detached" in head && head.Detached !== undefined) {
    const oid = head.Detached;
    local.push({
      draw: () => (
        <Item current onClick={() => onJump(oid)}>
          {slot(undefined, true)}
          <span className="truncate">detached at {oid.slice(0, 7)}</span>
          <HeadMark />
        </Item>
      ),
    });
  }
  if (isUnborn(head)) {
    const name = oneLine(head.Unborn);
    local.push({
      draw: () => (
        <Item current>
          {slot(undefined, true)}
          <span className="truncate">{name}</span>
          <span className="shrink-0 text-xs text-fg-muted">no commits</span>
          <HeadMark />
        </Item>
      ),
    });
  }
  /** The line of local branch `at` (its place in `refs.locals`), showing `short` at `depth`. */
  const branchLine = (at: number, depth: number, short: string) => {
    const b = refs.locals[at];
    const target: RefTarget = { kind: "Local", name: b.name, oid: b.oid, isHead: b.is_head };
    // Inside a folder the line shows part of the name: its tip starts with the whole.
    const tip = [short === b.name ? null : oneLine(b.name), b.upstream == null ? null : oneLine(b.upstream), b.worktree == null ? null : checkedOutAt(b.worktree)].filter((t) => t != null).join("\n");
    if (b.is_head) current = local.length;
    localLine.set(b.name, local.length);
    local.push({
      local: at,
      draw: () => (
        <Item
          current={b.is_head}
          depth={depth}
          onClick={() => onJump(b.oid)}
          onDoubleClick={switchTo(target)}
          onPress={press(target)}
          onMenu={menu(target)}
          menuLabel={`Actions for ${oneLine(b.name)}`}
          title={tip || undefined}
        >
          {slot(numbers.get(b.name), b.is_head)}
          <span className="truncate">{oneLine(short)}</span>
          {b.worktree != null && <WorktreeMark />}
          {(b.ahead > 0 || b.behind > 0) && (
            <span
              // On the current branch's tint secondary text is fg: fg-muted would not keep 4.5:1.
              className={`shrink-0 text-xs tabular-nums ${b.is_head ? "text-fg" : "text-fg-muted"}`}
              title={`${b.ahead} ahead of and ${b.behind} behind ${b.upstream == null ? "its upstream" : oneLine(b.upstream)}`}
            >
              {b.ahead > 0 && `↑${b.ahead}`}
              {b.ahead > 0 && b.behind > 0 && " "}
              {b.behind > 0 && `↓${b.behind}`}
            </span>
          )}
          {b.is_head && <HeadMark />}
        </Item>
      ),
    });
  };
  // The priority branches lead the list (`byPriority`): flat, outside every folder.
  const heads = local.length;
  let ranked = 0;
  for (; ranked < refs.locals.length && numbers.has(refs.locals[ranked].name); ranked++) branchLine(ranked, 0, refs.locals[ranked].name);
  const unranked = refs.locals.slice(ranked);
  const headName = unranked.find((b) => b.is_head)?.name ?? null;
  const restNames = unranked.map((b) => b.name);
  for (const t of treeOf(restNames, "Local", null, folded, headName, flat)) {
    if (t.kind === "branch") branchLine(ranked + t.index, t.depth, t.short);
    else if (t.kind === "folder") {
      if (t.holdsCurrent) current = local.length;
      local.push({ draw: () => <FolderLine line={t} nested={false} slot={slot(undefined, t.holdsCurrent)} onFold={() => fold(t.key)} /> });
    }
  }
  return {
    current,
    localLine,
    heads,
    currentWorktree: rest.currentWorktree,
    sections: {
      Local: local,
      Remote: remoteLines(refs, grouped, folded, flat, onJump, press, menu, switchTo, fold, marks),
      // Drawn from the pull requests' own list, not from the references (`pullLines`).
      [PULLS]: [],
      Tags: rest.Tags,
      Worktrees: rest.Worktrees,
      Stashes: rest.Stashes,
    },
  };
}

/** The lines of the sections no fold changes, and the Worktrees line of the worktree this window shows. */
type Rest = { Tags: Line[]; Worktrees: Line[]; Stashes: Line[]; currentWorktree: number };

/** What the lines hand on, each reading the owner's newest handler when used. */
function handlers(acts: { current: Acts }, hasMenu: boolean, hasSwitch: boolean) {
  return {
    onJump: (oid: string) => acts.current.onJump(oid),
    press: ((target) => (e) => acts.current.press(target)(e)) as Press,
    menu: (target: RefTarget) => (hasMenu ? (x: number, y: number) => acts.current.menu?.(target)(x, y) : undefined),
    switchTo: (target: RefTarget) => (hasSwitch ? () => acts.current.switchTo?.(target)() : undefined),
    fold: (key: FoldKey) => acts.current.fold(key),
  };
}

/** The Tags, Worktrees and Stashes lines: built once per change of the references or the filter, never per fold. */
function restLines(refs: Refs_Serialize, acts: { current: Acts }, hasMenu: boolean, hasSwitch: boolean): Rest {
  const { onJump, press, menu, switchTo } = handlers(acts, hasMenu, hasSwitch);
  return {
    currentWorktree: refs.worktrees.findIndex((w) => w.is_current),
    Tags: refs.tags.map((t) => ({
      draw: () => (
        <Item
          onClick={t.oid ? () => onJump(t.oid!) : undefined}
          onPress={t.oid ? press({ kind: "Tag", name: t.name, oid: t.oid }) : undefined}
          onMenu={t.oid ? menu({ kind: "Tag", name: t.name, oid: t.oid }) : undefined}
          menuLabel={`Actions for ${oneLine(t.name)}`}
        >
          <span className="truncate">{oneLine(t.name)}</span>
        </Item>
      ),
    })),
    Worktrees: refs.worktrees.map((w) => {
      const target = worktreeTarget(w);
      const chips = [w.locked && "locked", w.missing && "missing"].filter((c): c is string => c !== false);
      const tip = w.is_main ? `${oneLine(w.path)}\nThe main worktree cannot be removed.` : oneLine(w.path);
      const Mark = w.is_main ? HomeIcon : WorktreeIcon;
      // What the icon and the highlight show, said for a screen reader.
      const endings = `${w.is_main ? ", main worktree" : ""}${w.is_current ? ", shown in this window" : ""}`;
      return {
        draw: () => (
          <Item
            current={w.is_current}
            onDoubleClick={switchTo(target)}
            onMenu={menu(target)}
            menuLabel={`Actions for worktree ${oneLine(w.name)}`}
            title={tip}
          >
            <Mark className="size-3.5 shrink-0" />
            {/* The name keeps its width and is cut only when the branch has nothing left to give. */}
            <span className="min-w-0 truncate">
              {oneLine(w.name)}
              {endings !== "" && <span className="sr-only">{endings}</span>}
            </span>
            {/* The branch starts from nothing and takes only the room left over. On the current
                line's tint secondary text is fg: fg-muted would not keep 4.5:1. */}
            <span className={`min-w-0 flex-1 truncate text-xs ${w.is_current ? "text-fg" : "text-fg-muted"}`}>
              {w.branch === null ? (w.head?.slice(0, 7) ?? "") : oneLine(w.branch)}
            </span>
            {chips.map((c) => (
              <Chip key={c} text={c} current={w.is_current} />
            ))}
          </Item>
        ),
      };
    }),
    Stashes: refs.stashes.map((st) => ({
      draw: () => (
        <Item
          onClick={() => onJump(st.oid)}
          onMenu={menu({ kind: "Stash", index: st.index, oid: st.oid, message: st.message })}
          menuLabel={`Actions for stash ${st.index}`}
          title={oneLine(st.message)}
        >
          <span className="shrink-0 text-fg-muted tabular-nums">{st.index}</span>
          <span className="truncate">{oneLine(st.message)}</span>
        </Item>
      ),
    })),
  };
}

/**
 * Each configured remote's line, its fold arrow and its server's icon first (`HostIcon`,
 * from its address), in the order given, followed while it is open by its branches (each
 * without the remote's name, in folders), in name order; then the branches of no configured
 * remote, flat, full name. A remote's line says `active` on the active remote, then how many
 * branches it has, or `no branches yet` (no arrow, no number) when none of its branches is
 * listed (with a filter too: a remote kept by its name keeps all its branches). A remote with
 * an access finding in `marks` shows the warning mark after its name, its tip the finding's
 * headline and where to act (its menu's item).
 */
function remoteLines(
  refs: Refs_Serialize,
  { of, stray }: Grouped,
  folded: ReadonlySet<FoldKey>,
  flat: boolean,
  onJump: (oid: string) => void,
  press: Press,
  menu: (target: RefTarget) => ((x: number, y: number) => void) | undefined,
  switchTo: (target: RefTarget) => (() => void) | undefined,
  fold: (key: FoldKey) => void,
  marks: readonly AccessNote[],
): Line[] {
  const branchLine = (r: Refs_Serialize["remotes"][number], nested: boolean, depth: number, short: string): Line => ({
    remote: r.name,
    draw: () => (
      // A tag on something other than a commit has no commit to show.
      <Item
        nested={nested}
        depth={depth}
        onClick={r.oid ? () => onJump(r.oid!) : undefined}
        onDoubleClick={r.oid ? switchTo({ kind: "Remote", name: r.name, oid: r.oid }) : undefined}
        onPress={r.oid ? press({ kind: "Remote", name: r.name, oid: r.oid }) : undefined}
        onMenu={r.oid ? menu({ kind: "Remote", name: r.name, oid: r.oid }) : undefined}
        menuLabel={`Actions for ${oneLine(r.name)}`}
        title={nested ? oneLine(r.name) : undefined}
      >
        <span className="truncate">{oneLine(short)}</span>
      </Item>
    ),
  });
  const out: Line[] = [];
  for (const name of refs.remote_names) {
    const branches = of.get(name)!;
    const target: RefTarget = { kind: "RemoteRepo", name };
    const active = refs.active_remote === name;
    // Where it points, as the core gives it: with any user, password or token cut out.
    const address = refs.remote_addresses?.find((a) => a.name === name)?.address;
    // Its server, read from that address only: its icon, and its name for a screen reader.
    const server = hostOf(address);
    const said = serverName(server);
    const mark = marks.find((m) => m.remote === name);
    const key = foldKey("Remote", name, "");
    const open = !folded.has(key);
    const count = branches.length;
    const Chevron = open ? ChevronDownIcon : ChevronRightIcon;
    // Left folds the line and Right opens it, from its arrow or its menu's button.
    const keys = count === 0 ? undefined : (e: KeyboardEvent) => {
      if ((e.key === "ArrowLeft" && open) || (e.key === "ArrowRight" && !open)) {
        e.preventDefault();
        fold(key);
      }
    };
    out.push({
      draw: () => (
        <Item onDoubleClick={switchTo(target)} onMenu={menu(target)} onKeys={keys} menuLabel={`Actions for remote ${oneLine(name)}`} title={address ? visibleText(address) : undefined}>
          {count > 0 && (
            <button
              aria-label={`Branches of ${oneLine(name)}`}
              aria-expanded={open}
              // In the line's indent, from its edge: the glyph in the column of the folders'
              // arrows, the icon and the name where they were.
              className="-mr-1 -ml-6 flex w-5 shrink-0 items-center justify-center self-stretch text-fg-muted hover:text-fg focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent"
              onClick={() => fold(key)}
              onDoubleClick={(e) => e.stopPropagation()}
            >
              <Chevron className="size-3" />
            </button>
          )}
          <HostIcon kind={server.kind} className="size-3.5 shrink-0" />
          <span className="truncate">{oneLine(name)}</span>
          {said !== null && <span className="sr-only">, on {said}</span>}
          {mark && (
            <span data-testid="access-mark" className="flex shrink-0 items-center text-danger" title={accessTip(mark)}>
              <WarningMarkIcon className="size-3.5" />
              <span className="sr-only">, {accessHeadline(mark)}</span>
            </span>
          )}
          {count === 0 && <span className="shrink-0 text-xs text-fg-muted">no branches yet</span>}
          {active && <ActiveMark />}
          {count > 0 && <span className={`${active ? "" : "ml-auto"} shrink-0 text-xs text-fg-muted tabular-nums`}>{count}<span className="sr-only">{count === 1 ? " branch" : " branches"}</span></span>}
        </Item>
      ),
    });
    if (!open) continue;
    const short = branches.map((r) => r.name.slice(name.length + 1));
    for (const t of treeOf(short, "Remote", name, folded, null, flat)) {
      if (t.kind === "branch") out.push(branchLine(branches[t.index], true, t.depth, t.short));
      else if (t.kind === "folder") out.push({ draw: () => <FolderLine line={t} nested slot={null} onFold={() => fold(t.key)} /> });
    }
  }
  for (const r of stray) out.push(branchLine(r, false, 0, r.name));
  return out;
}

/** The pull requests' section code, once loaded. */
type PullsPart = NonNullable<ReturnType<typeof loadedPulls>>;

/** What the pull requests' lines hand on, read when they are used: the newest handlers. */
type PullActs = {
  onJump: (oid: string) => void;
  open: (o: PullsOverlay) => void;
  checkOut: (n: number) => void;
  connect: () => void;
  more: () => void;
};

/** No section left out of the layout: the pull requests' section shows. */
const NO_SECTIONS: ReadonlySet<SectionName> = new Set();
/** The layout without the pull requests' section: used whenever that section is not shown (`pullsShown`). */
const WITHOUT_PULLS: ReadonlySet<SectionName> = new Set([PULLS]);

/**
 * The pull requests' lines, each drawn on demand: the one `Connect to GitHub to see pull
 * requests` line when not connected; else a line per pull request (kept by the filter's
 * `text`, when it has any), and `More on GitHub…` last when GitHub has more. A line's click
 * selects its head commit (the panel's jump, which does nothing for a commit the graph does
 * not have), its double-click checks it out; its menu is the section's. Nothing here calls
 * the core.
 */
function pullLines(part: PullsPart, shown: ListShown, text: string, acts: { current: PullActs }): Line[] {
  const { CONNECT_LINE, DRAFT_CHIP, MORE_LINE, numberOf, pullKept, pullTip, StateMark } = part;
  if (shown.kind === "connect") {
    return [
      {
        draw: () => (
          <Item onClick={() => acts.current.connect()}>
            <span className="truncate text-accent">{CONNECT_LINE}</span>
          </Item>
        ),
      },
    ];
  }
  if (shown.kind !== "listed") return [];
  const { items, more, methods } = shown.list;
  const out: Line[] = (text === "" ? items : items.filter((i) => pullKept(i, text))).map((item) => ({
    draw: () => (
      <Item
        onClick={() => acts.current.onJump(item.head_oid)}
        onDoubleClick={() => acts.current.checkOut(item.number)}
        onMenu={(x, y) => acts.current.open({ kind: "Line", item, methods, x, y })}
        menuLabel={`Actions for ${numberOf(item.number)}`}
        title={pullTip(item)}
      >
        {/* The spaces between the parts are not drawn (a flex line drops them) but keep the spoken name's words apart. */}
        <StateMark state={item.state} />{" "}
        <span className="shrink-0 text-fg-muted tabular-nums">{numberOf(item.number)}</span>{" "}
        <span className="min-w-0 flex-1 truncate">{oneLine(item.title)}</span>
        {item.author !== null && <> <span className="max-w-[40%] shrink-0 truncate text-xs text-fg-muted">{oneLine(item.author)}</span></>}
        {item.draft && <> <Chip text={DRAFT_CHIP} current={false} /></>}
      </Item>
    ),
  }));
  if (more) {
    out.push({
      draw: () => (
        <Item onClick={() => acts.current.more()}>
          <span className="truncate text-accent">{MORE_LINE}</span>
        </Item>
      ),
    });
  }
  return out;
}

/**
 * A folder's line: a button named `NAME, folder, N branches` (and `, holds the current
 * branch` when it is folded holding it) that folds and opens by click, Enter, Space, Left
 * and Right. Its arrow hangs in the indent, so its name lines up with the lines beside it.
 * No menu, no double-click, no drag, no drop.
 */
function FolderLine({ line, nested, slot, onFold }: { line: Extract<TreeLine, { kind: "folder" }>; nested: boolean; slot: ReactNode; onFold: () => void }) {
  const Chevron = line.open ? ChevronDownIcon : ChevronRightIcon;
  const name = oneLine(line.name);
  return (
    <button
      aria-expanded={line.open}
      aria-label={`${name}, folder, ${line.count} branches${line.holdsCurrent ? ", holds the current branch" : ""}`}
      style={indent(nested, line.depth)}
      className={`flex h-full w-full min-w-0 items-center gap-2 pr-3 ${nested ? "" : "pl-6"} text-left text-fg hover:bg-raised ${line.holdsCurrent ? "font-semibold" : ""}`}
      onClick={onFold}
      onKeyDown={(e) => {
        if ((e.key === "ArrowLeft" && line.open) || (e.key === "ArrowRight" && !line.open)) {
          e.preventDefault();
          onFold();
        }
      }}
    >
      {slot}
      <Chevron className={`-ml-5 size-3 shrink-0 ${line.holdsCurrent ? "text-fg" : "text-fg-muted"}`} />
      <span className="truncate">{name}</span>
      <span className={`ml-auto shrink-0 text-xs tabular-nums ${line.holdsCurrent ? "text-fg" : "text-fg-muted"}`}>{line.count}</span>
    </button>
  );
}

/**
 * A line's own indent at folder `depth`: one step per level on top of the section's (none at
 * depth 0: the class's); under a remote's line, on top of `UNDER_REMOTE_NAME`, at every depth.
 */
function indent(nested: boolean, depth: number) {
  if (nested) return { paddingLeft: UNDER_REMOTE_NAME + INDENT_STEP * depth };
  return depth === 0 ? undefined : { paddingLeft: SECTION_INDENT + INDENT_STEP * depth };
}

/** What a line (`Item`) is given. */
type ItemProps = {
  /** The line stands for the current branch (or the worktree this window shows): bold, `aria-current`. */
  current?: boolean;
  /** A remote branch under its remote's line: starts under the remote's name. */
  nested?: boolean;
  /** How deep in folders the line is: one step of indent each. */
  depth?: number;
  /** Keys pressed on the line or its menu's button. */
  onKeys?: (e: KeyboardEvent) => void;
  /** Choosing the line; with it the line is a button. */
  onClick?: () => void;
  /** A double-click on the line (each of its clicks is a click too). */
  onDoubleClick?: () => void;
  /** A press on the line, which may become a drag of it. */
  onPress?: (e: PointerEvent) => void;
  /** Opens the line's menu at a point. */
  onMenu?: (x: number, y: number) => void;
  /** What the line's menu button is called: "Actions for main". */
  menuLabel?: string;
  /** The line's tip. */
  title?: string;
  /** The line's content. */
  children: ReactNode;
};

/**
 * One line; a button when choosing it does something. A line with a menu also has a
 * visible button that opens it (as the context-menu key on the line does); a right-click
 * anywhere on such a line, that button included, opens it at the pointer.
 */
function Item({ current, nested, depth = 0, onKeys, onClick, onDoubleClick, onPress, onMenu, menuLabel, title, children }: ItemProps) {
  if (onMenu && menuLabel) {
    return (
      <div className="group flex h-full w-full min-w-0 items-stretch hover:bg-raised" onKeyDown={onKeys}>
        <Item current={current} nested={nested} depth={depth} onClick={onClick} onDoubleClick={onDoubleClick} onPress={onPress} onMenu={onMenu} title={title}>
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
  const className = `flex h-full w-full min-w-0 items-center gap-2 pr-3 ${nested ? "" : "pl-6"} text-left text-fg ${
    current ? "font-semibold" : ""
  }`;
  return onClick ? (
    <button
      className={`${className} hover:bg-raised`}
      style={indent(nested ?? false, depth)}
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
      style={indent(nested ?? false, depth)}
      aria-current={current ? "true" : undefined}
      title={title}
      onDoubleClick={onDoubleClick}
      onContextMenu={onMenu && menuAtPointer(onMenu)}
      onKeyDown={onKeys}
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

/** The `HEAD` chip at the end of the current branch's line, and of HEAD's own line when detached or unborn. */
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

/**
 * A worktree's chip (`locked`, `missing`): the active remote's ring, in muted text (fg on the
 * current line's tint, where fg-muted would not keep 4.5:1). The branch before it takes the
 * room left over, so the chips sit at the line's end.
 */
function Chip({ text, current }: { text: string; current: boolean }) {
  return (
    <span className={`shrink-0 rounded-sm px-1 text-[10px] leading-4 font-semibold ${current ? "text-fg" : "text-fg-muted"} ring-1 ring-border ring-inset`}>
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

