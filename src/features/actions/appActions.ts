/**
 * The app's actions: opening, creating and cloning a repository, Settings and closing
 * a tab (the tab bar's buttons), showing the notifications (the bell), and the view's: the bottom panel's members, collapsing
 * or expanding it, commit search, the open file's history and blame, the graph's scope and going
 * back to the working changes.
 */
import type { RepoId } from "../../ipc/bindings";
import { NO_EMAIL, SCOPES } from "../graph/limitText";
import { MEMBERS } from "../layout/BottomPanel";
import { bottomPanelState, chooseMember, setCollapsed } from "../layout/panelState";
import { openInbox } from "../notify/Inbox";
import type { WorkspaceContext } from "./context";
import type { Action } from "./types";

/** What the tab bar's buttons run: the app's own functions; Settings only where the caller offers it. */
type Fns = { openRepo: () => void; initRepo: () => void; cloneRepo: () => void; openSettings?: () => void };

/** Open, New and Clone, then Settings when it is offered: the tab bar's buttons. */
export function tabBarActions(fns: Fns): Action[] {
  const run = (id: string, label: string, short: string, fn: () => void, preview: Action["preview"] = null): Action => ({
    kind: "run",
    id,
    label,
    short,
    disabled: null,
    preview,
    run: fn,
  });
  return [
    run("repo.open", "Open a repository…", "Open…", fns.openRepo),
    run("repo.new", "New repository…", "New…", fns.initRepo),
    run("repo.clone", "Clone a repository…", "Clone…", fns.cloneRepo, "Clone"),
    ...(fns.openSettings ? [{ ...run("app.settings", "Settings", "⚙", fns.openSettings), title: "Settings" }] : []),
  ];
}

/** Opens the inbox, as the bell does. */
export function notificationsAction(): Action {
  return { kind: "run", id: "notifications.show", label: "Show notifications", disabled: null, preview: null, run: openInbox };
}

/**
 * Closes tab `id`, named `name`, as its × does (`closeTab` asks first when closing would lose
 * something). The label holds `name` as it is: the palette shows it through `oneLine`, and so
 * does the tab bar's × in its `aria-label` and tooltip.
 */
export function closeTabAction(id: RepoId, name: string, closeTab: (id: RepoId) => void): Action {
  return { kind: "run", id: "repo.close", label: `Close ${name}`, disabled: null, preview: null, run: () => closeTab(id) };
}

/**
 * Whether "Back to working changes" is offered: whenever a commit is selected, whether
 * or not the graph has found its row. The workspace's button and the palette both ask.
 */
export function backOffered(selectedOid: string | null): selectedOid is string {
  return selectedOid !== null;
}

/** Back to the working changes from a selected commit. */
export function backAction(back: () => void): Action {
  return {
    kind: "run",
    id: "view.back",
    label: "Back to working changes",
    short: "← Working changes",
    disabled: null,
    preview: null,
    run: back,
  };
}

/**
 * Showing the graph in each scope, in the chips' order: disabled for the scope shown, for
 * Mine when Git has no `user.email`, and for all three before the graph has reported.
 */
function scopeActions(ws: WorkspaceContext): Action[] {
  const info = ws.graphInfo?.() ?? null;
  return SCOPES.map(({ scope, action }) => ({
    kind: "run",
    ...action,
    disabled:
      info === null
        ? "The history is still loading."
        : info.scope === scope
          ? "Already shown."
          : scope === "Mine" && info.email === null
            ? NO_EMAIL
            : null,
    preview: null,
    run: () => ws.graph()?.setScope(scope),
  }));
}

/**
 * `File history: <file>` and `Blame: <file>` for the file the diff in the centre shows (its
 * path shown through `oneLine` by the palette); none when no diff is shown.
 */
function fileActions(ws: WorkspaceContext): Action[] {
  const file = ws.openFile?.() ?? null;
  if (file === null) return [];
  const view = (id: string, label: string, run: () => void): Action => ({ kind: "run", id, label, disabled: null, preview: null, run });
  return [
    ...(ws.openFileHistory ? [view("view.fileHistory", `File history: ${file.path}`, () => ws.openFileHistory?.(file.path, file.from))] : []),
    ...(ws.toggleBlame ? [view("view.blame", `Blame: ${file.path}`, () => ws.toggleBlame?.())] : []),
  ];
}

/** The view's actions in workspace `ws`. */
export function viewActions(ws: WorkspaceContext): Action[] {
  const tab = ws.bench.repoId;
  const view = (id: string, label: string, run: () => void): Action => ({ kind: "run", id, label, disabled: null, preview: null, run });
  const collapsed = bottomPanelState().collapsed;
  return [
    ...MEMBERS.map((m) => view(`view.${m.id}`, `Show ${m.label.toLowerCase()}`, () => chooseMember(m.id, tab))),
    collapsed
      ? view("view.expand", "Expand the bottom panel", () => setCollapsed(false))
      : view("view.collapse", "Collapse the bottom panel", () => setCollapsed(true)),
    view("view.search", "Search commits", ws.focusCommitSearch),
    ...scopeActions(ws),
    ...fileActions(ws),
    ...(backOffered(ws.selectedOid ? ws.selectedOid() : (ws.selected()?.oid ?? null)) ? [backAction(ws.backToWorkingChanges)] : []),
  ];
}
