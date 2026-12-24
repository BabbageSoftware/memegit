/**
 * The `PULL REQUESTS` section of the left panel (design Part 4): its words, the pieces
 * of its lines, its heading's `Mine` / `All` chooser, its menus and what they run. The
 * lines themselves are lines of the panel's one list (`RefsPanel`'s `lines` and `layout`),
 * drawn there with the panel's own line; what is held comes from `listStore.ts`.
 *
 * Shown under REMOTE when the remote pull requests belong to (the current branch's
 * upstream's remote, else the active remote: Part 1) has a GitHub address, unless the core
 * says otherwise. Not connected: the one line `Connect to GitHub to see pull requests`,
 * which opens the Connect dialog. A line: the state mark with its spoken name, `#N`, the
 * title (through `oneLine`, cut with an ellipsis), the author's login and `draft`; its
 * tip the title and `HEAD into BASE`. `More on GitHub…` last when GitHub has more.
 *
 * Building a line, a menu or the chooser calls nothing in the core: each command runs
 * only when its entry is chosen. A title is shown in the list, its tip and the merge
 * dialog only: never in a notification, a log call or a spoken live region.
 */
import { lazy, Suspense, type ReactNode } from "react";
import { commands, type MergeMethod, type PrFilter, type PullItem_Serialize as PullItem, type PullState, type Refs_Serialize, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { copyText } from "../clipboard/copy";
import { ChevronDownIcon, PullBlockedIcon, PullReadyIcon, PullWaitingIcon } from "../icons/icons";
import { useWriteInFlight } from "../layout/writeGate";
import { busyText } from "../actions/types";
import { Menu, MENU_TOGGLE, type MenuItem } from "../menu/Menu";
import { notifyError } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { write, type Workbench } from "../refs/actions";
import { remoteOf } from "../refs/remoteOf";
import { hostOf } from "../remotes/host";
import { chooseFilter, refreshList, type ListShown } from "./listStore";

// Loaded when first opened, as the other dialogs the panel opens: not part of the first paint.
const MergePullDialog = lazy(() => import("./MergePullDialog"));

// Exact words (design, "Exact words" and Part 4).
export const CONNECT_LINE = "Connect to GitHub to see pull requests";
export const MORE_LINE = "More on GitHub…";
export const MINE = "Mine";
export const ALL = "All";
export const CHECK_OUT = "Check out";
export const OPEN_ON_GITHUB = "Open on GitHub";
export const MERGE_ENTRY = "Merge…";
export const COPY_NUMBER = "Copy number";
export const REFRESH = "Refresh";
export const DRAFT_CHIP = "draft";

/** `#128` */
export const numberOf = (n: number) => `#${n}`;

/** The tip of a line: the title on one line, then `HEAD into BASE` (the head alone when the base is not kept). */
export function pullTip(item: PullItem): string {
  const where = item.base === null ? oneLine(item.head) : `${oneLine(item.head)} into ${oneLine(item.base)}`;
  return `${oneLine(item.title)}\n${where}`;
}

/** Whether a line is kept by the panel's filter `text` (letter case ignored): by its number, title or author. */
export function pullKept(item: PullItem, text: string): boolean {
  const want = text.toLowerCase();
  return [numberOf(item.number), item.title, item.author ?? ""].some((s) => s.toLowerCase().includes(want));
}

/**
 * The remote pull requests belong to, as the references say: the current branch's
 * upstream's remote (when it is a listed remote), else the active remote; as `NAME\nADDRESS`
 * when that address is on GitHub, else null. A change of it is a change of the list's home.
 */
export function pullsHome(refs: Refs_Serialize | null): string | null {
  if (refs === null) return null;
  const head = refs.head;
  const branch = "Branch" in head && head.Branch !== undefined ? head.Branch : null;
  const local = branch === null ? undefined : refs.locals.find((b) => b.name === branch);
  const up = local?.upstream_remote ?? null;
  const upRemote = up !== null && up !== "." && refs.remote_names.includes(up) && local?.upstream && remoteOf(local.upstream, refs.remote_names) === up ? up : null;
  const remote = upRemote ?? refs.active_remote ?? null;
  if (remote === null) return null;
  const address = refs.remote_addresses?.find((a) => a.name === remote)?.address;
  return hostOf(address).kind === "github" ? `${remote}\n${address}` : null;
}

const MARKS: Record<PullState, { Icon: (p: { className?: string }) => ReactNode; spoken: string; colour: string }> = {
  Ready: { Icon: PullReadyIcon, spoken: "ready", colour: "text-ok" },
  Waiting: { Icon: PullWaitingIcon, spoken: "waiting", colour: "text-warn" },
  Blocked: { Icon: PullBlockedIcon, spoken: "blocked", colour: "text-danger" },
};

/** A pull request's state mark: its own shape and colour, and its spoken name. */
export function StateMark({ state }: { state: PullState }) {
  const { Icon, spoken, colour } = MARKS[state];
  return (
    <span className={`flex shrink-0 items-center ${colour}`}>
      <Icon className="size-3.5" />
      <span className="sr-only">{spoken}</span>
    </span>
  );
}

/** What the section's menus and dialog act with: the panel's owner's. */
export type PullsHost = {
  bench: Workbench;
  /** The repository's name, as its tab shows it: names the fetch after a merge. */
  name: string;
};

/** A menu or the merge dialog of the section, open. */
export type PullsOverlay =
  | { kind: "Line"; item: PullItem; methods: MergeMethod[]; x: number; y: number }
  | { kind: "Heading"; x: number; y: number }
  | { kind: "Filter"; x: number; y: number }
  | { kind: "Merge"; item: PullItem; methods: MergeMethod[] };

/** Checks pull request `n` out (the core decides how), as the repository's one write. */
export function checkOut(bench: Workbench, n: number): void {
  void write(bench, `Checking out ${numberOf(n)}`, (opId) => commands.prCheckout(bench.repoId, n, opId));
}

/** Opens pull request `n` on GitHub; the core builds the address. */
function openOnGithub(repoId: RepoId, n: number): void {
  commands.prOpen(repoId, n).then(
    () => {},
    (e) => notifyError(toCoreError(e)),
  );
}

/** Opens the repository's pull requests page on GitHub (`More on GitHub…`). */
export function openList(repoId: RepoId): void {
  commands.prOpenList(repoId).then(
    () => {},
    (e) => notifyError(toCoreError(e)),
  );
}

/** A line's menu: `Check out`, `Open on GitHub`, `Merge…`, `Copy number`. No call to the core. */
export function lineMenu(bench: Workbench, item: PullItem, busy: string | null, onMerge: () => void): MenuItem[] {
  return [
    { label: CHECK_OUT, onSelect: () => checkOut(bench, item.number), disabled: busy !== null, title: busy ?? undefined },
    { label: OPEN_ON_GITHUB, onSelect: () => openOnGithub(bench.repoId, item.number) },
    { label: MERGE_ENTRY, onSelect: onMerge },
    { label: COPY_NUMBER, onSelect: () => void copyText(numberOf(item.number)) },
  ];
}

/** The heading's chooser: `Mine ▾` or `All ▾`, opening a menu of the two. */
export function FilterControl({ filter, onOpen }: { filter: PrFilter; onOpen: (x: number, y: number) => void }) {
  return (
    <button
      type="button"
      aria-haspopup="menu"
      aria-label={`Pull requests shown: ${filter === "Mine" ? MINE : ALL}`}
      {...{ [MENU_TOGGLE]: "" }}
      className="flex items-center gap-0.5 px-1.5 text-xs text-fg-muted hover:text-fg focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-accent"
      onClick={(e) => {
        const box = e.currentTarget.getBoundingClientRect();
        onOpen(box.left, box.bottom);
      }}
    >
      {filter === "Mine" ? MINE : ALL}
      <ChevronDownIcon className="size-3" />
    </button>
  );
}

/** The count the heading shows: the pull requests listed. */
export function pullsCount(shown: ListShown): number {
  return shown.kind === "listed" ? shown.list.items.length : 0;
}

/** The open menu or merge dialog of the section, if any. */
export function PullsLayer({ host, overlay, onClose, onMerge }: { host: PullsHost; overlay: PullsOverlay | null; onClose: (o: PullsOverlay) => void; onMerge: (o: PullsOverlay & { kind: "Merge" }) => void }) {
  const busy = busyText(useWriteInFlight(host.bench.repoId));
  const repoId = host.bench.repoId;
  if (overlay === null) return null;
  // A menu closing after its entry opened the merge dialog leaves the dialog open.
  const close = () => onClose(overlay);
  switch (overlay.kind) {
    case "Line":
      return (
        <Menu
          label={numberOf(overlay.item.number)}
          x={overlay.x}
          y={overlay.y}
          items={lineMenu(host.bench, overlay.item, busy, () => onMerge({ kind: "Merge", item: overlay.item, methods: overlay.methods }))}
          onClose={close}
        />
      );
    case "Heading":
      return <Menu label="Pull requests" x={overlay.x} y={overlay.y} items={[{ label: REFRESH, onSelect: () => refreshList(repoId) }]} onClose={close} />;
    case "Filter":
      return (
        <Menu
          label="Pull requests shown"
          x={overlay.x}
          y={overlay.y}
          items={(["Mine", "All"] as const).map((f) => ({ label: f === "Mine" ? MINE : ALL, onSelect: () => chooseFilter(repoId, f) }))}
          onClose={close}
        />
      );
    case "Merge":
      return (
        <Suspense fallback={null}>
          <MergePullDialog host={host} item={overlay.item} methods={overlay.methods} onClose={close} />
        </Suspense>
      );
  }
}
