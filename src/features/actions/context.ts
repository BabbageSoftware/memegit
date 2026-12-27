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

/**
 * What the palette may do in the workspace shown. Its functions read what is current when
 * called (the workspace's own refs), so one object serves the workspace's whole mount.
 */
export type WorkspaceContext = {
  /** The repository's workbench: its id, its references as last read, its dialogs. */
  bench: Workbench;
  /** The tab's name, read when asked (a getter in the workspace's context); shown as repository text. */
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
  /** The graph in place (to set its scope); null while it is not mounted. */
  graph: () => GraphHandle | null;
  /**
   * The scope, limit and e-mail of the graph in place, as it last reported them; null
   * before it has. Optional in the type only so stand-in contexts in tests need not have
   * it; the workspace's always does.
   */
  graphInfo?: () => GraphInfo | null;
  /** Leaves any selected commit and asks the working changes to show `path`'s diff on `side`. */
  showFileDiff: (side: "Unstaged" | "Staged", path: string) => void;
  /** Leaves any selected commit and asks the commit box to take focus. */
  focusCommitBox: () => void;
  /** Asks the commit box to turn Amend on (never off) and moves focus to the message. */
  toggleAmend: () => void;
  /** Closes an open diff, then focuses the commit search box. */
  focusCommitSearch: () => void;
  /** Clears the selected commit or run, so the working changes are shown. */
  backToWorkingChanges: () => void;
  /** Cancel of the running write, as the workspace's band offers it (a fetch, pull or push through its operation). */
  cancelRunning: () => void;
  /**
   * Asks the core what creating a pull request offers now and opens it (the dialog, with
   * `target` preset in Into, or the sign-in). Optional in the type only so stand-in
   * contexts in tests need not have it; the workspace's always does.
   */
  openCreatePull?: (target?: string) => void;
  /**
   * The file the diff in the centre shows, and the commit it is of (null: the working tree
   * or the index); null when no diff is shown. Optional in the type only so stand-in
   * contexts in tests need not have it; the workspace's always does.
   */
  openFile?: () => { path: string; from: string | null } | null;
  /** Opens `path`'s history as of commit `from` (null: HEAD) in the centre. Optional as `openFile`. */
  openFileHistory?: (path: string, from: string | null) => void;
  /** Turns blame on or off for the repository's diffs. Optional as `openFile`. */
  toggleBlame?: () => void;
};

/** What the app offers the palette, with or without a workspace shown. */
export type AppContext = {
  /** The open tabs, as the core's session last answered. */
  tabs: RepoInfo[];
  /** The active tab; null when none. */
  activeId: RepoId | null;
  /** The recent repositories' paths, in the core's order. */
  recent: string[];
  /** Asks the core's folder dialog for a repository to open. */
  openRepo: () => void;
  /** Opens the `New repository` dialog. */
  initRepo: () => void;
  /** Opens the clone dialog. */
  cloneRepo: () => void;
  /** Opens Settings. */
  openSettings: () => void;
  /** Makes tab `id` the active one. */
  activateTab: (id: RepoId) => void;
  /** Closes tab `id`, asking first when it would lose something. */
  closeTab: (id: RepoId) => void;
  /** Opens the recent repository at `index`. */
  openRecent: (index: number) => void;
};

/** Both contexts as published; replaced whole on each change, so a reader compares by identity. */
type Snapshot = { app: AppContext | null; workspace: WorkspaceContext | null };

/** The contexts published now. */
let snapshot: Snapshot = { app: null, workspace: null };
/** Who follows the contexts: the palette's store, the settings screen, `useActionContext`. */
const listeners = new Set<() => void>();

/** Publishes `next` over the snapshot and tells every follower. */
function set(next: Partial<Snapshot>) {
  snapshot = { ...snapshot, ...next };
  for (const l of [...listeners]) l();
}

/** Follows both contexts; returns the function that stops. */
export function subscribeContext(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** The app's context as published now; null before the app publishes it and after it unmounts. */
export function appContext(): AppContext | null {
  return snapshot.app;
}

/** The shown workspace's context; null while none provides one. */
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
