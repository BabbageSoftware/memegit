/**
 * What actions need from the app and from the active workspace, published while they
 * are mounted, so something mounted by the app (the palette) can act on the workspace
 * shown. The app provides its context on every render (published when its tabs, active
 * tab or recent list change); the workspace provides one
 * object per repository while its main view is shown, and its unmount withdraws only
 * that object, never one a newer workspace provided meanwhile.
 */
import { useEffect, useLayoutEffect, useRef, useSyncExternalStore } from "react";
import type { RepoId, RepoInfo, Status } from "../../ipc/bindings";
import type { GraphHandle, GraphInfo } from "../graph/GraphCanvas";
import type { Run } from "../graph/run";
import type { CommitTarget, Workbench } from "../refs/actions";

export type WorkspaceContext = {
  bench: Workbench;
  name: string;
  /** The status as last read; null before the first read. */
  status: () => Status | null;
  /** The selected commit as the graph last found it; null when none or not yet known. */
  selected: () => CommitTarget | null;
  /**
   * The selected commit's id, found by the graph or not; null when none. Optional in the
   * type only so stand-in contexts in tests need not have it; the workspace's always does.
   */
  selectedOid?: () => string | null;
  /**
   * The selected run, anchored at the selected commit; null when one commit or none is
   * selected. Optional in the type only so stand-in contexts in tests need not have it; the
   * workspace's always does.
   */
  run?: () => Run | null;
  graph: () => GraphHandle | null;
  /**
   * The scope, limit and e-mail of the graph in place, as it last reported them; null
   * before it has. Optional in the type only so stand-in contexts in tests need not have
   * it; the workspace's always does.
   */
  graphInfo?: () => GraphInfo | null;
  showFileDiff: (side: "Unstaged" | "Staged", path: string) => void;
  focusCommitBox: () => void;
  /** Asks the commit box to turn Amend on (never off) and moves focus to the message. */
  toggleAmend: () => void;
  focusCommitSearch: () => void;
  backToWorkingChanges: () => void;
  cancelRunning: () => void;
  /**
   * Asks the core what creating a pull request offers now and opens it (the dialog, with
   * `target` preset in Into, or the sign-in). Optional in the type only so stand-in
   * contexts in tests need not have it; the workspace's always does.
   */
  openCreatePull?: (target?: string) => void;
};

export type AppContext = {
  tabs: RepoInfo[];
  activeId: RepoId | null;
  recent: string[];
  openRepo: () => void;
  initRepo: () => void;
  cloneRepo: () => void;
  openSettings: () => void;
  activateTab: (id: RepoId) => void;
  closeTab: (id: RepoId) => void;
  openRecent: (index: number) => void;
};

type Snapshot = { app: AppContext | null; workspace: WorkspaceContext | null };

let snapshot: Snapshot = { app: null, workspace: null };
const listeners = new Set<() => void>();

function set(next: Partial<Snapshot>) {
  snapshot = { ...snapshot, ...next };
  for (const l of [...listeners]) l();
}

export function subscribeContext(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

export function appContext(): AppContext | null {
  return snapshot.app;
}

export function workspaceContext(): WorkspaceContext | null {
  return snapshot.workspace;
}

/** Which provider published the app's context held: its actions read that provider's newest. */
let appFrom: { current: AppContext } | null = null;

/**
 * The app's context, provided on every render of the app; published again only when its
 * tabs, active tab or recent list change. Its actions call the newest ones the app rendered
 * with, so a context published earlier never acts on stale state.
 */
export function useProvideApp(ctx: AppContext): void {
  const newest = useRef(ctx);
  useLayoutEffect(() => {
    newest.current = ctx;
    const held = snapshot.app;
    if (held && appFrom === newest && held.tabs === ctx.tabs && held.activeId === ctx.activeId && held.recent === ctx.recent) return;
    appFrom = newest;
    const now = () => newest.current;
    set({
      app: {
        tabs: ctx.tabs,
        activeId: ctx.activeId,
        recent: ctx.recent,
        openRepo: () => now().openRepo(),
        initRepo: () => now().initRepo(),
        cloneRepo: () => now().cloneRepo(),
        openSettings: () => now().openSettings(),
        activateTab: (id) => now().activateTab(id),
        closeTab: (id) => now().closeTab(id),
        openRecent: (index) => now().openRecent(index),
      },
    });
  });
  useEffect(
    () => () => {
      if (snapshot.app !== null) set({ app: null });
    },
    [],
  );
}

/** The workspace's context while it is mounted and `ctx` is not null. */
export function useProvideWorkspace(ctx: WorkspaceContext | null): void {
  useEffect(() => {
    if (!ctx) return;
    set({ workspace: ctx });
    return () => {
      if (snapshot.workspace === ctx) set({ workspace: null });
    };
  }, [ctx]);
}

/** Both contexts, re-rendering when either changes. */
export function useActionContext(): Snapshot {
  return useSyncExternalStore(subscribeContext, () => snapshot);
}
