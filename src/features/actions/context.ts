/**
 * What actions need from the app and from the active workspace, published while they
 * are mounted, so something mounted by the app (the palette) can act on the workspace
 * shown. The app provides its context on every render; the workspace provides one
 * object per repository while its main view is shown, and its unmount withdraws only
 * that object, never one a newer workspace provided meanwhile.
 */
import { useEffect, useLayoutEffect, useSyncExternalStore } from "react";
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

/** The app's context, provided on every render of the app. */
export function useProvideApp(ctx: AppContext): void {
  useLayoutEffect(() => {
    set({ app: ctx });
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
