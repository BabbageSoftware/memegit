/**
 * The repository toolbar: the repository and HEAD, then Undo, Fetch, Pull (with its menu's
 * arrow) and Push, then
 * Branch (a new branch at HEAD), Git flow (a menu: set up, start, finish, settings), Stash (save
 * every change, untracked files included, with an optional message) and Pop (the newest
 * stash), then Terminal; at the far right end the GitHub profile button
 * (`github/ProfileButton`). Its dialogs are mounted
 * only while open. Every button but Terminal waits while another write of the
 * repository runs, a fetch, pull or push included (see `ops.ts`); that run's progress
 * and Cancel are in the progress display.
 *
 * A push the remote rejects because its branch has commits this one does not
 * (`PushRejected`) is always told in a notice naming the repository and the branch,
 * whichever tab is shown and whether or not this toolbar is still mounted. Force is
 * offered as a button on that notice ("Force push…"); while the refused repository's tab is
 * the one shown, its question also opens at once, by itself (not while another write of the
 * repository runs). Pressed or opened, it reads the references and the push target afresh
 * and asks through a confirmation that names `--force-with-lease` and leases on the
 * remote-tracking commit shown in it, then, after a yes, through a last one saying the app
 * cannot undo a push; only a yes to both sends it. Each confirmation is withdrawn when the
 * repository goes away, or HEAD, the branch or the remote-tracking branch moves while it is
 * open (a references read of its own, not the workspace's). A forced push that fails is
 * never offered again as is.
 */
import { useState, useSyncExternalStore, type ComponentType, type MouseEvent, type ReactNode } from "react";
import { commands, type HeadState, type Refs_Serialize } from "../../ipc/bindings";
import { pullMenuEntries, toolbarActions } from "../actions/repoActions";
import { toMenuItem, type Action } from "../actions/types";
import { undoAction } from "../actions/undoAction";
import {
  BranchIcon,
  ChevronDownIcon,
  ChevronRightIcon,
  FetchIcon,
  FlowIcon,
  PopIcon,
  PullIcon,
  PushIcon,
  StashIcon,
  TerminalIcon,
  UndoIcon,
} from "../icons/icons";
import { flowMenuEntries } from "../flow/flowActions";
import { ProfileButton } from "../github/ProfileButton";
import { chooseMember } from "../layout/panelState";
import { MENU_TOGGLE, Menu } from "../menu/Menu";
import { write, type Workbench } from "../refs/actions";
import { NameDialog } from "../refs/BranchDialog";
import { PullChips } from "../pulls/PullChips";
import { useBusyTitle } from "../refs/RefMenu";
import { describeHead } from "../status/head";
import { usePullMode } from "../settings/pullMode";
import { stepsOf, subscribeSteps } from "../steps/store";
import { useFetchState, withLastFetched } from "./autoFetch";

/** What the workspace gives its toolbar. */
type Props = {
  /** The repository's workbench: the actions' and dialogs' host. */
  bench: Workbench;
  /** The workspace's references read; null before the first. */
  refs: Refs_Serialize | null;
  /** The repository's name, as its tab shows it. */
  name: string;
  /** HEAD as the tab knows it, shown until the references arrive. */
  head: HeadState | null | undefined;
};

/** The small word over each name and under each icon. */
const caption = "text-[11px] leading-none text-fg-muted";
/** The bar's box, shared with `ToolbarShell`. */
const bar = "flex h-12 shrink-0 items-center gap-1 border-b border-line bg-raised px-3";
/** A toolbar button: an icon over its caption. */
const button =
  "flex min-w-12 flex-col items-center justify-center gap-1 rounded px-1.5 py-1 text-fg-muted hover:bg-surface hover:text-fg disabled:opacity-50 disabled:hover:bg-transparent disabled:hover:text-fg-muted";

/**
 * The one bar under the tabs: the repository's name (the page's `h1`) and HEAD (its `p`)
 * at the left, then the buttons, each an icon over its caption. Undo follows the steps
 * the palette's Undo follows, held by the steps store, so it asks the core for nothing of
 * its own: the list is read and kept current by whoever follows it (`useSteps`, today the
 * status bar); until then Undo shows `Undo…`, and the dialog reads the plan when opened.
 * The head line follows the workspace's references read, so it may lead or lag the
 * status bar by one read. Terminal shows the bottom panel's terminal; it is not a write and never waits.
 * Fetch's tip ends with `Last fetched HH:MM` once the repository has been fetched in this
 * run, by hand or automatically (`autoFetch.ts`).
 * Git flow opens its menu under the button, held here; it closes on a choice, Escape, a
 * press elsewhere or a second press of the button, and the button has the focus again.
 * Pull runs the saved pull; the arrow beside it (`Pull options`) opens, the same way, its
 * menu: `Fetch all` and the three pulls, the saved one marked `(default)`.
 */
export function Toolbar({ bench, refs, name, head }: Props) {
  const repoId = bench.repoId;
  const busy = useBusyTitle(repoId);
  const steps = useSyncExternalStore(subscribeSteps, () => stepsOf(repoId));
  const undo = undoAction(repoId, steps, busy);
  const [fetchAction, pull, push, branch, stash, pop] = toolbarActions(bench, refs, name, busy);
  const lastFetched = useFetchState(repoId).lastFetchedMs;
  const [flowMenu, setFlowMenu] = useState<{ x: number; y: number } | null>(null);
  const [pullMenu, setPullMenu] = useState<{ x: number; y: number } | null>(null);
  const saved = usePullMode();
  const fetch = fetchAction.title ? { ...fetchAction, title: withLastFetched(fetchAction.title, lastFetched) } : fetchAction;
  const terminal: Action = {
    kind: "run",
    id: "panel.terminal",
    label: "Terminal",
    title: "Show the terminal",
    disabled: null,
    preview: null,
    run: () => chooseMember("terminal", repoId),
  };
  const draw = (a: Action, Icon: ComponentType<{ className?: string }>, text = a.short ?? a.label) => (
    <button className={button} disabled={a.disabled !== null} title={a.disabled ?? a.title ?? a.label} onClick={() => a.run()}>
      <Icon className="shrink-0" />
      <span className="text-[11px] leading-none">{text}</span>
    </button>
  );
  /** Opens a menu under the button pressed, or closes it on a second press. */
  const toggleMenu = (open: { x: number; y: number } | null, set: (at: { x: number; y: number } | null) => void) => (e: MouseEvent<HTMLButtonElement>) => {
    if (open !== null) {
      set(null);
      return;
    }
    // Focused first, so the menu gives the focus back to it (a click alone does not focus a button in WebKit).
    e.currentTarget.focus();
    const box = e.currentTarget.getBoundingClientRect();
    set({ x: box.left, y: box.bottom });
  };
  const openFlowMenu = toggleMenu(flowMenu, setFlowMenu);
  const openPullMenu = toggleMenu(pullMenu, setPullMenu);
  const divider = <span aria-hidden="true" className="mx-1 h-6 w-px shrink-0 bg-line" />;
  return (
    <div role="toolbar" aria-label="Repository" className={bar}>
      <RepoHeader name={name} head={refs ? refs.head : head} chips={<PullChips repoId={repoId} refs={refs} />} />
      <div className="flex shrink-0 items-center gap-0.5">
        {draw(undo, UndoIcon, "Undo")}
        {draw(fetch, FetchIcon)}
        {draw(pull, PullIcon)}
        <button
          className="flex h-9 w-4 items-center justify-center rounded text-fg-muted hover:bg-surface hover:text-fg disabled:opacity-50 disabled:hover:bg-transparent disabled:hover:text-fg-muted"
          aria-label="Pull options"
          aria-haspopup="menu"
          {...{ [MENU_TOGGLE]: "" }}
          aria-expanded={pullMenu !== null}
          disabled={busy !== null}
          title={busy ?? "Pull options"}
          onClick={openPullMenu}
        >
          <ChevronDownIcon className="size-3 shrink-0" />
        </button>
        {draw(push, PushIcon)}
        {divider}
        {draw(branch, BranchIcon)}
        <button
          className={button}
          aria-haspopup="menu"
          {...{ [MENU_TOGGLE]: "" }}
          aria-expanded={flowMenu !== null}
          disabled={busy !== null}
          title={busy ?? "Git flow"}
          onClick={openFlowMenu}
        >
          <FlowIcon className="shrink-0" />
          <span className="text-[11px] leading-none">Git flow</span>
        </button>
        {draw(stash, StashIcon)}
        {draw(pop, PopIcon)}
        {divider}
        {draw(terminal, TerminalIcon)}
      </div>
      <div className="flex-1 basis-0" />
      <ProfileButton />
      {pullMenu && (
        <Menu label="Pull options" x={pullMenu.x} y={pullMenu.y} items={pullMenuEntries(bench, refs, name, busy, saved).map(toMenuItem)} onClose={() => setPullMenu(null)} />
      )}
      {flowMenu && (
        <Menu label="Git flow" x={flowMenu.x} y={flowMenu.y} items={flowMenuEntries(bench, busy).map((e) => (e === "separator" ? e : toMenuItem(e)))} onClose={() => setFlowMenu(null)} />
      )}
    </div>
  );
}

/**
 * The repository's name (the page's `h1`) and HEAD in words (its `p`), under their
 * captions; `chips` (the current branch's pull requests) straight after HEAD.
 */
export function RepoHeader({ name, head, chips }: { name: string; head: HeadState | null | undefined; chips?: ReactNode }) {
  return (
    <header className="flex min-w-0 flex-1 basis-0 items-end gap-2">
      <div className="flex min-w-0 shrink flex-col gap-0.5">
        <span className={caption}>repository</span>
        <h1 className="min-w-0 truncate text-sm font-semibold" title={name}>
          {name}
        </h1>
      </div>
      {/* As tall as a name's line, at the bottom: the chevron stands on the names' line, not the blocks' centre. */}
      <span className="flex h-5 shrink-0 items-center">
        <ChevronRightIcon className="text-fg-muted" />
      </span>
      <div className="flex min-w-0 flex-1 flex-col gap-0.5">
        <span className={caption}>branch</span>
        <div className="flex min-w-0 items-center gap-1.5">
          <p className="min-w-0 truncate text-sm">{describeHead(head)}</p>
          {chips}
        </div>
      </div>
    </header>
  );
}

/**
 * The toolbar's bar with the name and head line only, for the workspace's states before
 * its panes (checking, check failed, gone): nothing to press, so no `toolbar` role.
 */
export function ToolbarShell({ name, head }: { name: string; head: HeadState | null | undefined }) {
  return (
    <div className={bar}>
      <RepoHeader name={name} head={head} />
    </div>
  );
}

/** What the stash dialog is opened with: the repository's workbench and how to close it. */
type StashDialogProps = { bench: Workbench; onClose: () => void };

/** What the stash takes besides staged and unstaged changes (the core runs `git stash push --include-untracked`). */
export const STASH_INCLUDES = "Untracked files are stashed too. Ignored files are not.";

/** Asks for the stash's optional message, then stashes. */
export function StashDialog({ bench, onClose }: StashDialogProps) {
  const busy = useBusyTitle(bench.repoId);
  return (
    <NameDialog
      title="Stash all changes"
      label="Message (optional)"
      action="Stash"
      optional
      note={STASH_INCLUDES}
      busy={busy}
      onClose={onClose}
      onSubmit={(message) =>
        write(bench, "Stashing changes", (opId) => commands.stashSave(bench.repoId, message === "" ? null : message, opId)).then((r) => r?.ok === true)
      }
    />
  );
}
