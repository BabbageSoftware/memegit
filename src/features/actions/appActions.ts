/**
 * The app's actions: opening, creating and cloning a repository, Settings and closing
 * a tab (the tab bar's buttons), and the view's: the bottom panel's members, collapsing
 * or expanding it, commit search and going back to the working changes.
 */
import type { RepoId } from "../../ipc/bindings";
import { MEMBERS } from "../layout/BottomPanel";
import { bottomPanelState, chooseMember, setCollapsed } from "../layout/panelState";
import type { WorkspaceContext } from "./context";
import type { Action } from "./types";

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

/** Closes tab `id`, named `name`, as its × does. */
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
    ...(backOffered(ws.selectedOid ? ws.selectedOid() : (ws.selected()?.oid ?? null)) ? [backAction(ws.backToWorkingChanges)] : []),
  ];
}
