/**
 * One open repository's window (§7.8): references on the left, the commit graph in the
 * centre, on the right the selected commit's details or, when no commit is selected,
 * the working changes (also chosen with the working row pinned above the graph), and
 * along the bottom the collapsible panel (`BottomPanel`) with the terminal or the
 * operation log. A file chosen on the right opens its diff in the centre, on a layer over
 * the whole History section; the graph stays mounted at its size under it, inert, and is
 * as it was when the diff closes. `Search commits` closes an open diff first. The side
 * panes are resizable; the graph has its scope chips and
 * search box above it, then its heading line, whose divider resizes the graph's branch
 * column. That width is set on the History section as `--mg-refs-col`; the graph sets the
 * graph column's width there as `--mg-graph-col` itself, with no render. Above them: the toolbar, the banner of a stopped merge, rebase,
 * cherry-pick or revert, and, while a write of this repository runs, a line saying what
 * is running, with Cancel (every write can be cancelled).
 *
 * What it shows (the selected commit, the graph's scroll position, the pane widths, the
 * search and the open diff) is kept per tab in `viewState.ts`, so switching tabs and
 * back finds it as it was; only the shown tab's workspace is mounted.
 *
 * The graph may select a run of commits anchored at the selected commit (`graph/run.ts`):
 * the workspace holds it beside the selection, shows its list (`RunDetails`) in place of
 * the commit's details, and drops it when another commit (or none) is selected. A run is not
 * kept with the tab: the tab shown again has its anchor alone selected.
 *
 * The workspace hosts the reference and commit menus and the dialogs they open, each
 * mounted only while open. A menu or dialog keeps the subject it was opened on; it is
 * withdrawn when a references read shows that subject gone (the branch deleted or
 * renamed, the stash list changed), and with everything else when the repository goes.
 *
 * The pull request dialog and the GitHub sign-in it may need instead are loaded when first
 * opened (`pulls/entry.ts` decides which).
 *
 * The finish dialog asked for by a stopped finish's notice (`flow/finish.ts`) opens here when
 * this repository's view is shown.
 *
 * The repository's priority branches are read once the repository is known to be there and
 * again on every references read (a save in any tab of the repository sends a references
 * change); the app forgets them when the tab closes. The left panel orders its branches by them.
 *
 * A branch, tag or commit dragged from the list or the graph onto the working row opens
 * the drop menu there (`drag/`); the drag itself renders only the row and its chip.
 *
 * The working row is in the layout only while it has something to say (`useWorkingRow`):
 * files, an operation in progress, a drag that offers it, or no commit selected; held as it
 * was while a menu is open. While it is not, Up from the graph's first row stays in the
 * graph, and the sentence of an action about to be chosen is shown in the graph's heading
 * line. The menu of the commit HEAD points at offers `Amend last commit…`. A selected commit
 * the graph drops (no longer in the history) gives way to HEAD's commit on a clean, idle
 * tree, else to none; HEAD's commit itself is kept until the references read says HEAD moved.
 */
import { lazy, Suspense, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type PointerEvent } from "react";
import { flushSync } from "react-dom";
import { commands, type HeadState, type Refs_Serialize, type RepoId } from "../../ipc/bindings";
import { onRepoChanged, onRepoGone } from "../../ipc/events";
import { onScrollMeasured, runDiffScript } from "../../measure/measure";
import { backAction, backOffered } from "../actions/appActions";
import { useProvideWorkspace, type WorkspaceContext } from "../actions/context";
import { switchOnDoubleClick } from "../actions/refActions";
import { cancelAction } from "../actions/repoActions";
import { askChanges, dropChanges, dropShowAsks } from "../changes/requests";
import { currentStatus } from "../changes/statusStore";
import { ChangesPanel } from "../changes/ChangesPanel";
import { CommitDetails } from "../commit/CommitDetails";
import { RunDetails } from "../commit/RunDetails";
import { closeOnEscape, DiffBar, type CentreShown } from "../diff/DiffBar";
import { ConflictBanner } from "../conflicts/ConflictBanner";
import { discardAll } from "../conflicts/drafts";
import { CommitMenu } from "../graph/CommitMenu";
import { RunMenu } from "../graph/RunMenu";
import { GraphCanvas, type GraphHandle, type GraphInfo } from "../graph/GraphCanvas";
import { GraphHeader } from "../graph/GraphHeader";
import type { Run } from "../graph/run";
import { ScopeChips } from "../graph/ScopeChips";
import { SearchBox } from "../graph/SearchBox";
import { DragChip } from "../drag/DragChip";
import { dragRefsRead, useDropTarget, type DragSource, type DropAt } from "../drag/drag";
import { DropMenu } from "../drag/DropMenu";
import { loadPriority, usePriority } from "../priority/priority";
import { PriorityDialog } from "../priority/PriorityDialog";
import { openCreatePull } from "../pulls/entry";
import { RebaseDialog } from "../rebase/RebaseDialog";
import { PreviewLine, WorkingRow } from "../working/WorkingRow";
import { useWorkingRow, type DropPick } from "../working/useWorkingRow";
import { headOid, type CommitTarget, type DialogRequest, type Watch, type Workbench } from "../refs/actions";
import { BranchDialog } from "../refs/BranchDialog";
import { RefMenu, type RefTarget } from "../refs/RefMenu";
import { Menu } from "../menu/Menu";
import { oneLine } from "../oplog/text";
import { busyText, toMenuItem } from "../actions/types";
import { publishAction } from "../github/githubActions";
import type { SectionHeading, SectionName } from "../refs/RefsPanel";
import { RefsPanel, type RefsHandle } from "../refs/RefsPanel";
import { RemoteFieldDialog } from "../remotes/RemoteFieldDialog";
import { RemoveRemoteDialog } from "../remotes/RemoveRemoteDialog";
import { NewWorktreeDialog } from "../worktrees/NewWorktreeDialog";
import { flowOf, ready } from "../flow/flow";
import { onFinishRequest } from "../flow/finish";
import { FlowFinishDialog } from "../flow/FlowFinishDialog";
import { FlowStartDialog } from "../flow/FlowStartDialog";
import { RemoveWorktreeDialog } from "../worktrees/RemoveWorktreeDialog";
import { StashDialog, Toolbar, ToolbarShell } from "../remotes/Toolbar";
import { BottomPanel } from "./BottomPanel";
import { saveView, viewOf } from "./viewState";
import { cancelOp, useRepoOpCancel } from "../remotes/ops";
import { cancelWrite, useRunningWrite } from "./writeGate";

// Loaded when first opened: neither is part of the first paint.
const CreatePullDialog = lazy(() => import("../pulls/CreatePullDialog"));
const PushDialog = lazy(() => import("../remotes/PushDialog").then((m) => ({ default: m.PushDialog })));
const UpstreamDialog = lazy(() => import("../remotes/UpstreamDialog").then((m) => ({ default: m.UpstreamDialog })));
const DeleteRemoteBranchDialog = lazy(() => import("../remotes/DeleteRemoteBranchDialog").then((m) => ({ default: m.DeleteRemoteBranchDialog })));
const PublishDialog = lazy(() => import("../github/NewRepositoryDialog").then((m) => ({ default: m.PublishDialog })));
const ForkDialog = lazy(() => import("../github/ForkDialog"));
const FlowSetupDialog = lazy(() => import("../flow/FlowSetupDialog").then((m) => ({ default: m.FlowSetupDialog })));
const AddRemoteDialog = lazy(() => import("../remotes/AddRemoteDialog"));

type OpenMenu =
  | { kind: "Ref"; target: RefTarget; x: number; y: number }
  | { kind: "Commit"; commit: CommitTarget; x: number; y: number }
  | { kind: "Run"; run: Run; x: number; y: number }
  | { kind: "Drop"; source: DragSource; at: DropAt; x: number; y: number }
  /** The REMOTE heading's menu: `Publish to GitHub…`. */
  | { kind: "RemoteHeading"; x: number; y: number };

/** Whether reference `target` is still in `refs` as it was. */
function stillThere(target: RefTarget, refs: Refs_Serialize): boolean {
  switch (target.kind) {
    case "Local":
      return refs.locals.some((b) => b.name === target.name);
    case "Remote":
      return refs.remotes.some((r) => r.name === target.name);
    case "RemoteRepo":
      return refs.remote_names.includes(target.name);
    case "Tag":
      return refs.tags.some((t) => t.name === target.name);
    case "Stash":
      return refs.stashes[target.index]?.oid === target.oid;
    case "Worktree":
      return refs.worktrees.some((w) => w.path === target.path);
  }
}

const MIN_PANE = 140;
const MAX_PANE = 560;

type Props = {
  repoId: RepoId;
  /** The repository's name, as its tab shows it; names its fetch, pull and push. */
  name?: string;
  /** HEAD as the tab knows it, for the toolbar until the references arrive. */
  head?: HeadState | null;
  onError: (e: unknown) => void;
  /** Each references read, as it is taken: the app's header and status bar show it, reading nothing of their own. */
  onRefs?: (refs: Refs_Serialize) => void;
};

export function Workspace({ repoId, name = "this repository", head = null, onError, onRefs }: Props) {
  // As this tab was left; a new tab starts from the defaults.
  const [initial] = useState(() => viewOf(repoId));
  const [selectedOid, setSelected] = useState<string | null>(initial.selectedOid);
  // The run the graph selected, anchored at the selected commit; not kept with the tab.
  const [run, setRun] = useState<Run | null>(null);
  const runNow = useRef(run);
  runNow.current = run;
  const [left, setLeftWidth] = useState(initial.left);
  const [right, setRightWidth] = useState(initial.right);
  // HEAD's commit the graph dropped while the references last read still named it HEAD: kept
  // selected, and decided again when the references are next read (any other selection
  // change forgets it).
  const keptDrop = useRef<string | null>(null);
  // A references change was told and its read has not answered yet: `refsNow` may name the
  // HEAD before it. A commit the graph drops meanwhile is kept, as HEAD's is, for that read.
  const refsBehind = useRef(false);
  // The commit the app chose when the graph dropped the selection, and when, while still
  // selected by nobody else (`useWorkingRow`'s `dropPick`): a status of the same change
  // (within `DROP_STATUS_MS`) that has files takes it back.
  const dropPick = useRef<DropPick | null>(null);
  /** The graph dropped the selection: HEAD's commit on a clean, idle tree, else none; marked as the app's choice. */
  const dropTo = (head: string | null) => {
    const pick = row.afterDrop(head);
    setSelectedOid(pick);
    dropPick.current = pick === null ? null : { oid: pick, at: Date.now() };
  };
  /** Selects one commit (or none); a run that commit does not anchor goes. */
  const setSelectedOid = (oid: string | null) => {
    keptDrop.current = null;
    dropPick.current = null;
    // A palette ask not yet taken by the working changes never fires later (`requests.ts`).
    if (oid !== null) dropShowAsks(repoId);
    saveView(repoId, { selectedOid: oid });
    setSelected(oid);
    if (runNow.current !== null && runNow.current.anchor !== oid) {
      runNow.current = null;
      setRun(null);
    }
  };
  const takeRun = (next: Run | null) => {
    runNow.current = next;
    setRun(next);
  };
  const setLeft = (width: number) => {
    saveView(repoId, { left: width });
    setLeftWidth(width);
  };
  const setRight = (width: number) => {
    saveView(repoId, { right: width });
    setRightWidth(width);
  };
  const [refsCol, setRefsColWidth] = useState(initial.refsCol);
  const setRefsCol = (width: number) => {
    saveView(repoId, { refsCol: width });
    setRefsColWidth(width);
  };
  // The History section: the graph writes its graph column's width on it, the width its
  // scrollbar takes, and whether it draws author and date (`data-meta="off"` when not), for
  // the heading line, with no render.
  const historyRef = useRef<HTMLElement>(null);
  const showGraphWidth = (width: number, meta: boolean, scrollbar: number) => {
    const el = historyRef.current;
    if (!el) return;
    el.style.setProperty("--mg-graph-col", `${width}px`);
    el.style.setProperty("--mg-scrollbar", `${scrollbar}px`);
    if (meta) el.removeAttribute("data-meta");
    else el.setAttribute("data-meta", "off");
  };
  // Refresh entry points for the "repository changed" event of a later task.
  const refs = useRef<RefsHandle>(null);
  const graph = useRef<GraphHandle>(null);
  // The scope, limit and e-mail of the graph in place, as the graph reports them.
  const [graphInfo, setGraphInfo] = useState<GraphInfo | null>(null);
  const graphInfoNow = useRef(graphInfo);
  graphInfoNow.current = graphInfo;
  // Whether the folder is gone, as the core says: asked on every mount, since the
  // `RepoGone` event comes only once and this view is remounted on each tab switch.
  // Nothing else is asked for until the answer is in.
  const [gone, setGone] = useState<boolean | null>(null);
  // The question whether the folder is gone failed; Retry asks again.
  const [goneUnknown, setGoneUnknown] = useState(false);
  const [goneAsk, setGoneAsk] = useState(0);
  // The layer over the History section that the commit details and the working changes
  // put a diff (or the conflict editor) into; shown only while one is there, and the graph
  // under it inert. The panel on the right says what the centre shows (`CentreShown`),
  // with how to close it. A tab left with a file open is covered from its first paint:
  // `waiting` holds the remembered path, shown in a first bar with `Loading diff…` and
  // `Close diff` until the panel has read; closing it there gives up the restore.
  const [diffHost, setDiffHost] = useState<HTMLElement | null>(null);
  const hostNow = useRef(diffHost);
  hostNow.current = diffHost;
  const [cover, setCover] = useState<{ waiting: string | null } | null>(() => {
    const path = initial.selectedOid !== null ? (initial.commitFile?.oid === initial.selectedOid ? initial.commitFile.path : null) : (initial.changesFile?.path ?? null);
    return path !== null ? { waiting: path } : null;
  });
  const diffOpen = cover !== null;
  const closeDiff = useRef<(() => void) | null>(null);
  // The graph, its bars and the working row: what the cover makes inert.
  const covered = useRef<HTMLDivElement>(null);
  // Focus was under the cover when it came: it goes into the diff once the cover is shown,
  // rather than being lost to the page.
  const focusIntoDiff = useRef(false);
  const onDiffOpen = useCallback((shown: CentreShown) => {
    closeDiff.current = shown?.close ?? null;
    focusIntoDiff.current = shown !== null && shown.waiting === null && (covered.current?.contains(document.activeElement) ?? false);
    setCover(shown ? { waiting: shown.waiting } : null);
  }, []);
  /** Closes what the cover shows; while waiting, gives up the restore. */
  const closeCover = () => {
    const close = closeDiff.current;
    if (close) close();
    else setCover(null);
  };
  useLayoutEffect(() => {
    if (cover === null || cover.waiting !== null || !focusIntoDiff.current) return;
    focusIntoDiff.current = false;
    // The diff's region, or the conflict editor's: the one thing the panels put in the host.
    (hostNow.current?.firstElementChild as HTMLElement | null)?.focus();
  }, [cover]);
  const [refsShown, setRefsShown] = useState<Refs_Serialize | null>(null);
  // The head line: the newest read given to the app (`onRefs`), else the tab's own head.
  const headShown = onRefs && refsShown ? refsShown.head : head;
  const [menu, setMenu] = useState<OpenMenu | null>(null);
  const [dialog, setDialog] = useState<DialogRequest | null>(null);
  const priority = usePriority(repoId);
  // The REMOTE heading's menu (right-click, the context-menu key): `Publish to GitHub…`.
  const headings = useMemo<Partial<Record<SectionName, SectionHeading>>>(
    () => ({ Remote: { onMenu: (x, y) => setMenu({ kind: "RemoteHeading", x, y }) } }),
    [],
  );
  const write = useRunningWrite(repoId);
  const running = write?.label ?? null;
  // A fetch, pull or push is also in the progress toast; Cancel there and here is one.
  const remote = useRepoOpCancel(repoId);
  const tracked = write !== null && remote?.opId === write.opId ? remote : null;
  const cancelling = (write?.cancelling ?? false) || (tracked?.cancelling ?? false);
  function cancelRunning() {
    if (tracked) cancelOp(tracked.opId);
    else if (write) cancelWrite(repoId, onError, write.opId);
  }
  const cancelNow = useRef(cancelRunning);
  cancelNow.current = cancelRunning;
  const nameNow = useRef(name);
  nameNow.current = name;
  const selectedNow = useRef(selectedOid);
  selectedNow.current = selectedOid;
  const searchInput = useRef<HTMLInputElement>(null);
  const workingRow = useRef<HTMLButtonElement>(null);
  const refsNow = useRef<Refs_Serialize | null>(null);
  // Subjects of open confirmations, menus and dialogs, asked on every references read.
  const watches = useRef(new Set<{ still: (r: Refs_Serialize) => boolean; ctrl: AbortController }>());
  const lifetime = useRef(new AbortController());

  const bench = useMemo<Workbench>(
    () => ({
      repoId,
      refs: () => refsNow.current,
      watch(still): Watch {
        const ctrl = new AbortController();
        const entry = { still, ctrl };
        if (lifetime.current.signal.aborted) ctrl.abort();
        else watches.current.add(entry);
        return { signal: ctrl.signal, stop: () => watches.current.delete(entry) };
      },
      openDialog: (request) => {
        if (!lifetime.current.signal.aborted) setDialog(request);
      },
    }),
    [repoId],
  );

  // What the palette acts on in this workspace: one object per repository, its functions
  // reading what is current when called.
  const context = useMemo<WorkspaceContext>(() => {
    const selectNone = () => {
      keptDrop.current = null;
      dropPick.current = null;
      saveView(repoId, { selectedOid: null });
      setSelected(null);
      runNow.current = null;
      setRun(null);
    };
    return {
      bench,
      get name() {
        return nameNow.current;
      },
      status: () => currentStatus(repoId),
      selected: () => graph.current?.selectedCommit?.() ?? null,
      selectedOid: () => selectedNow.current,
      run: () => runNow.current,
      graph: () => graph.current,
      graphInfo: () => graphInfoNow.current,
      showFileDiff: (side, path) => {
        selectNone();
        askChanges(repoId, { kind: "showFile", side, path });
      },
      focusCommitBox: () => {
        selectNone();
        askChanges(repoId, { kind: "focusMessage" });
      },
      toggleAmend: () => {
        selectNone();
        askChanges(repoId, { kind: "amend" });
      },
      // The search acts on the graph: an open diff closes first, so the search is no longer inert.
      focusCommitSearch: () => {
        const close = closeDiff.current;
        closeDiff.current = null;
        flushSync(() => {
          close?.();
          setCover(null);
        });
        searchInput.current?.focus();
      },
      backToWorkingChanges: selectNone,
      cancelRunning: () => cancelNow.current(),
      openCreatePull: (target) => openCreatePull(bench, target),
    };
  }, [repoId]);
  // Provided only while the repository's own view is shown, not while checking or gone.
  useProvideWorkspace(gone === false ? context : null);
  // Requests held for the working changes go with the context: a later mount of the
  // panel, after a tab switch or with the repository gone, never receives them.
  useEffect(() => {
    if (gone !== false) return;
    return () => dropChanges(repoId);
  }, [gone, repoId]);
  // The priority branches: read once the repository's own view is shown. The list is kept
  // while the tab is open (shown at once when the workspace mounts again) and forgotten
  // when the tab closes.
  useEffect(() => {
    if (gone === false) void loadPriority(repoId);
  }, [gone, repoId]);
  // The finish dialog asked for from a notice (a finish that stopped), here or in another
  // tab: opened while the repository's own view is shown; one kept until then.
  useEffect(() => {
    if (gone !== false) return;
    return onFinishRequest(repoId, (branch) => bench.openDialog({ kind: "FlowFinish", branch }));
  }, [gone, repoId, bench]);

  useEffect(() => {
    const life = new AbortController();
    lifetime.current = life;
    const open = watches.current;
    return () => {
      life.abort();
      for (const w of open) w.ctrl.abort();
      open.clear();
      refsNow.current = null;
      refsBehind.current = false;
    };
  }, [repoId]);

  /** A references read: menus, dialogs and confirmations whose subject went are withdrawn. */
  function takeRefs(r: Refs_Serialize) {
    refsNow.current = r;
    refsBehind.current = false;
    setRefsShown(r);
    onRefs?.(r);
    // A drag under way is decided again on this read (`drag.ts`).
    dragRefsRead(repoId, r);
    // The graph dropped HEAD's commit before this read: if HEAD has moved, the drop stands.
    const kept = keptDrop.current;
    if (kept !== null && kept === selectedNow.current && kept !== headOid(r)) dropTo(headOid(r));
    // A change of the priority list (here or in another tab) comes as a references change.
    void loadPriority(repoId);
    for (const w of watches.current) {
      if (w.still(r)) continue;
      w.ctrl.abort();
      watches.current.delete(w);
    }
    setMenu((m) => {
      const target = m?.kind === "Ref" ? m.target : m?.kind === "Drop" && m.source.kind === "Ref" ? m.source.target : null;
      // A drop on a branch goes with that branch too.
      const onto = m?.kind === "Drop" && m.at.kind === "Branch" ? m.at.name : null;
      const ontoRemote = m?.kind === "Drop" && m.at.kind === "RemoteBranch" ? m.at.name : null;
      return (target !== null && !stillThere(target, r)) ||
        (onto !== null && !r.locals.some((b) => b.name === onto)) ||
        (ontoRemote !== null && !r.remotes.some((b) => b.name === ontoRemote))
        ? null
        : m;
    });
    setDialog((d) => (d?.kind === "RenameBranch" && !r.locals.some((b) => b.name === d.name) ? null : d));
    // A worktree to remove that is no longer listed (removed elsewhere): its dialog goes.
    setDialog((d) => (d?.kind === "RemoveWorktree" && !r.worktrees.some((w) => w.path === d.path) ? null : d));
    // A remote to rename, readdress, remove or fork that is no longer listed (renamed or removed elsewhere): its dialog goes.
    setDialog((d) => ((d?.kind === "RenameRemote" || d?.kind === "RemoteAddress" || d?.kind === "RemoveRemote") && !r.remote_names.includes(d.name) ? null : d));
    setDialog((d) => (d?.kind === "ForkGithub" && !r.remote_names.includes(d.remote) ? null : d));
    // A push or an upstream whose branch is gone: its dialog goes. A remote branch to delete
    // that is gone or has moved since it was asked about: its dialog goes.
    const unbornHead = "Unborn" in r.head && r.head.Unborn !== undefined ? r.head.Unborn : null;
    setDialog((d) => (d?.kind === "Push" && d.local !== unbornHead && !r.locals.some((b) => b.name === d.local) ? null : d));
    setDialog((d) => (d?.kind === "SetUpstream" && !r.locals.some((b) => b.name === d.branch) ? null : d));
    setDialog((d) => (d?.kind === "DeleteRemoteBranch" && r.remotes.find((b) => b.name === `${d.remote}/${d.name}`)?.oid !== d.oid ? null : d));
    // A start once git flow is no longer set up (changed elsewhere): its dialog goes.
    setDialog((d) => (d?.kind === "FlowStart" && !ready(flowOf(r)) ? null : d));
    // A finish whose branch is gone (finished, deleted or renamed elsewhere): its dialog goes.
    setDialog((d) => (d?.kind === "FlowFinish" && !r.locals.some((b) => b.name === d.branch) ? null : d));
  }

  // Whether the folder is gone is asked at once, so the panes never wait on the listener.
  // An answer "not gone" to a question sent before `RepoGone` was listened for is asked
  // once more when it is: a `RepoGone` sent in between is not missed. The second question
  // is off the paint path (the panes show on the first answer).
  const goneListening = useRef<{ id: RepoId; ready: Promise<void>; resolve: () => void; done: boolean } | null>(null);
  const goneListeningFor = (id: RepoId) => {
    if (goneListening.current?.id !== id) {
      let resolve!: () => void;
      const ready = new Promise<void>((r) => (resolve = r));
      const entry = { id, ready, done: false, resolve: () => {} };
      entry.resolve = () => {
        entry.done = true;
        resolve();
      };
      goneListening.current = entry;
    }
    return goneListening.current;
  };

  useEffect(() => {
    let current = true;
    setGoneUnknown(false);
    const listening = goneListeningFor(repoId);
    const ask = () =>
      commands.repoGone(repoId).then(
        (g) => {
          if (current) setGone((was) => was || g);
          return g;
        },
        (e) => {
          if (current) {
            setGoneUnknown(true);
            onError(e);
          }
          return null;
        },
      );
    const early = !listening.done;
    const first = ask();
    if (early) {
      Promise.all([first, listening.ready]).then(([g]) => {
        if (current && g === false) void ask();
      });
    }
    return () => {
      current = false;
    };
  }, [repoId, goneAsk]);

  useEffect(() => {
    // The graph follows reference changes by itself: the core replaces it and its
    // progress events carry the new generation.
    const stops = [
      onRepoChanged(repoId, (scopes) => {
        if (scopes.includes("Refs")) {
          refsBehind.current = true;
          refs.current?.refresh();
        }
      }),
      onRepoGone(repoId, () => {
        setGone(true);
        discardAll(repoId);
        // Nothing asked about this repository can be answered now.
        lifetime.current.abort();
        for (const w of watches.current) w.ctrl.abort();
        watches.current.clear();
        setMenu(null);
        setDialog(null);
      }, goneListeningFor(repoId).resolve),
    ];
    return () => stops.forEach((stop) => stop());
  }, [repoId]);

  useDropTarget(repoId, bench, workingRow, (source, at, x, y) => setMenu({ kind: "Drop", source, at, x, y }));

  // Whether the working row is in the layout: held while any menu here is open.
  const row = useWorkingRow({ repoId, active: gone === false, selectedOid, menuOpen: menu !== null, refs: refsShown, select: setSelectedOid, dropPick, onError });
  const rowShown = row.shown;

  // Measurement mode only: after the scripted scroll, time the 2,000-line diff.
  useEffect(
    () =>
      onScrollMeasured(() => {
        runDiffScript(repoId, jump).then(undefined, (e) => console.error("diff script failed", e));
      }),
    [repoId],
  );

  /**
   * A reference was chosen: the graph selects its commit and scrolls to it once it
   * finds it, and changes nothing if the commit is not in the graph (with a notice when
   * the commit is older than the commits the graph loaded).
   */
  function jump(oid: string) {
    graph.current?.reveal(oid);
  }

  if (gone === null && goneUnknown) {
    return (
      <>
        <ToolbarShell name={name} head={headShown} />
        <div className="flex min-h-0 flex-1 flex-col items-center justify-center gap-2 p-8 text-sm text-fg-muted">
          <p>memegit could not check whether this repository is still available.</p>
          <button className="rounded border border-border px-3 py-1 text-fg hover:bg-surface" onClick={() => setGoneAsk((n) => n + 1)}>
            Retry
          </button>
        </div>
      </>
    );
  }
  if (gone === null) {
    return (
      <>
        <ToolbarShell name={name} head={headShown} />
        <div className="min-h-0 flex-1" />
      </>
    );
  }
  if (gone) {
    // The panes are gone with their requests; the tab can still be closed.
    return (
      <div className="flex min-h-0 flex-1 flex-col">
        <ToolbarShell name={name} head={headShown} />
        <div className="flex min-h-0 flex-1 flex-col items-center justify-center gap-1 p-8 text-center text-sm text-fg-muted">
          <p role="status">This repository is no longer available.</p>
          <p>Its folder was moved or deleted. Close this tab; if the folder is somewhere else now, open it from there.</p>
        </div>
        <BottomPanel />
      </div>
    );
  }

  // A write's label may hold a name from the repository: shown, named and spoken on one line.
  const runningShown = running === null ? null : oneLine(running);
  const cancel = runningShown ? cancelAction(runningShown, cancelling, cancelRunning) : null;
  const back = backAction(() => setSelectedOid(null));
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <Toolbar bench={bench} refs={refsShown} name={name} head={headShown} />
      <ConflictBanner repoId={repoId} />
      {cancel && (
        <div className="relative flex shrink-0 items-center gap-2 overflow-hidden border-b border-line bg-surface px-3 py-0.5 text-xs text-fg-muted">
          <div role="status" className="min-w-0 flex-1 truncate">
            {runningShown}…
          </div>
          <button
            type="button"
            aria-label={cancel.label}
            className="shrink-0 rounded border border-border px-2 text-fg hover:bg-raised disabled:opacity-50"
            disabled={cancel.disabled !== null}
            onClick={() => cancel.run()}
          >
            {cancel.disabled ?? cancel.short}
          </button>
          <span aria-hidden="true" className="mg-working" />
        </div>
      )}
      <div className="flex min-h-0 flex-1">
        <aside style={{ width: left }} className="shrink-0 bg-surface">
          <RefsPanel
            ref={refs}
            repoId={repoId}
            onJump={jump}
            onError={onError}
            onRefs={takeRefs}
            onMenu={(target, x, y) => setMenu({ kind: "Ref", target, x, y })}
            onAddRemote={() => setDialog({ kind: "AddRemote" })}
            onAddWorktree={() => setDialog({ kind: "NewWorktree" })}
            onSwitch={(target) => switchOnDoubleClick(bench, target)}
            priority={priority}
            headings={headings}
            pulls={{ bench, name }}
          />
        </aside>
        <Resizer label="Resize references" value={left} onChange={setLeft} />
        <section
          ref={historyRef}
          aria-label="History"
          style={{ "--mg-refs-col": `${refsCol}px` } as CSSProperties}
          className="relative isolate flex min-w-0 flex-1 flex-col"
        >
          {/* The graph and its bars: under an open diff, laid out as ever and inert. */}
          <div ref={covered} inert={diffOpen} className="flex min-h-0 flex-1 flex-col">
            <SearchBox
              repoId={repoId}
              graph={graph}
              inputRef={searchInput}
              before={<ScopeChips info={graphInfo} onChoose={(scope) => graph.current?.setScope(scope)} />}
            />
            <GraphHeader refsWidth={refsCol} onRefsWidth={setRefsCol} preview={rowShown ? null : <PreviewLine repoId={repoId} />} />
            <WorkingRow
              ref={workingRow}
              repoId={repoId}
              shown={rowShown}
              selected={selectedOid === null}
              onChoose={() => setSelectedOid(null)}
              onDown={() => graph.current?.focus()}
            />
            <GraphCanvas
              ref={graph}
              repoId={repoId}
              selectedOid={selectedOid}
              onSelect={(oid) => {
                if (oid !== null) return setSelectedOid(oid);
                // The graph drops a selection it has no row for. HEAD's commit, as the
                // references last read say, stays selected all the same, its details shown
                // (spec, Part 4); the next references read decides again. Any other goes for
                // HEAD's commit on a clean, idle tree, else none (`afterDrop`). While a
                // references read is still out, HEAD may have moved: any dropped commit is
                // kept for that read, so the HEAD before it is never selected for a moment.
                const head = headOid(refsNow.current);
                if (selectedNow.current !== null && (selectedNow.current === head || refsBehind.current)) {
                  keptDrop.current = selectedNow.current;
                  return;
                }
                dropTo(head);
              }}
              run={run}
              onRun={takeRun}
              onRunMenu={(r, x, y) => setMenu({ kind: "Run", run: r, x, y })}
              scrollTop={initial.scrollTop}
              onScrolled={(top) => saveView(repoId, { scrollTop: top })}
              onInfo={setGraphInfo}
              onError={onError}
              onMenu={(commit, x, y) => setMenu({ kind: "Commit", commit, x, y })}
              onRefMenu={(target, x, y) => setMenu({ kind: "Ref", target, x, y })}
              onSwitch={(target) => switchOnDoubleClick(bench, target)}
              refs={bench.refs}
              head={headShown}
              refsWidth={refsCol}
              onGraphWidth={showGraphWidth}
              onLeaveTop={
                rowShown
                  ? () => {
                      setSelectedOid(null);
                      workingRow.current?.focus();
                    }
                  : undefined
              }
            />
          </div>
          {/* Filled by the commit details or the working changes. */}
          <div hidden={!diffOpen} className="absolute inset-0 z-10 flex flex-col bg-bg">
            {cover?.waiting != null && (
              <section
                aria-label="Diff"
                tabIndex={-1}
                className="flex min-h-0 flex-1 flex-col outline-none"
                onKeyDown={(e) => closeOnEscape(e, closeCover)}
              >
                <DiffBar path={cover.waiting} sentence="Loading diff…" onClose={closeCover} />
              </section>
            )}
            <div ref={setDiffHost} className="flex min-h-0 flex-1 flex-col empty:hidden" />
          </div>
        </section>
        <Resizer label="Resize details" value={right} onChange={setRight} invert />
        <aside
          aria-label={selectedOid ? "Commit details" : "Working changes"}
          style={{ width: right }}
          className="flex shrink-0 flex-col bg-surface"
        >
          {backOffered(selectedOid) ? (
            <>
              <button
                className="shrink-0 border-b border-line px-3 py-1 text-left text-xs text-fg-muted hover:bg-raised hover:text-fg"
                onClick={() => back.run()}
              >
                {back.short ?? back.label}
              </button>
              <div className="min-h-0 flex-1">
                {run !== null ? (
                  <RunDetails run={run} />
                ) : (
                  <CommitDetails repoId={repoId} oid={selectedOid} onError={onError} diffHost={diffHost} onDiffOpen={onDiffOpen} />
                )}
              </div>
            </>
          ) : (
            <ChangesPanel repoId={repoId} diffHost={diffHost} onDiffOpen={onDiffOpen} head={refsShown?.head ?? head} />
          )}
        </aside>
      </div>
      <BottomPanel repoId={repoId} />
      {menu?.kind === "Ref" && <RefMenu bench={bench} target={menu.target} x={menu.x} y={menu.y} onClose={() => setMenu(null)} />}
      {menu?.kind === "Commit" && (
        <CommitMenu bench={bench} commit={menu.commit} x={menu.x} y={menu.y} onClose={() => setMenu(null)} onAmend={context.toggleAmend} />
      )}
      {menu?.kind === "Run" && <RunMenu bench={bench} run={menu.run} x={menu.x} y={menu.y} onClose={() => setMenu(null)} />}
      {menu?.kind === "Drop" && (
        <DropMenu bench={bench} source={menu.source} at={menu.at} x={menu.x} y={menu.y} onClose={() => setMenu(null)} />
      )}
      {menu?.kind === "RemoteHeading" && (
        <Menu label="Remote" x={menu.x} y={menu.y} items={[toMenuItem(publishAction(bench, busyText(running)))]} onClose={() => setMenu(null)} />
      )}
      <DragChip repoId={repoId} />
      {(dialog?.kind === "CreateBranch" || dialog?.kind === "RenameBranch") && (
        <BranchDialog bench={bench} request={dialog} onClose={() => setDialog(null)} />
      )}
      {dialog?.kind === "Stash" && <StashDialog bench={bench} onClose={() => setDialog(null)} />}
      {dialog?.kind === "AddRemote" && (
        <Suspense fallback={null}>
          <AddRemoteDialog
            bench={bench}
            taken={refsShown?.remote_names ?? []}
            onClose={() => setDialog(null)}
            onFork={(remote) => bench.openDialog({ kind: "ForkGithub", remote })}
          />
        </Suspense>
      )}
      {dialog?.kind === "NewWorktree" && <NewWorktreeDialog bench={bench} branch={dialog.branch} onClose={() => setDialog(null)} />}
      {dialog?.kind === "RemoveWorktree" && <RemoveWorktreeDialog bench={bench} path={dialog.path} from={dialog.from} branch={dialog.branch} onClose={() => setDialog(null)} />}
      {(dialog?.kind === "RenameRemote" || dialog?.kind === "RemoteAddress") && (
        <RemoteFieldDialog key={`${dialog.kind}:${dialog.name}`} bench={bench} name={dialog.name} what={dialog.kind === "RenameRemote" ? "Rename" : "Address"} onClose={() => setDialog(null)} />
      )}
      {dialog?.kind === "RemoveRemote" && <RemoveRemoteDialog key={dialog.name} bench={bench} name={dialog.name} onClose={() => setDialog(null)} />}
      {dialog?.kind === "Push" && (
        <Suspense fallback={null}>
          <PushDialog key={dialog.local} bench={bench} branch={dialog.branch} local={dialog.local} label={dialog.label} onClose={() => setDialog(null)} />
        </Suspense>
      )}
      {dialog?.kind === "SetUpstream" && (
        <Suspense fallback={null}>
          <UpstreamDialog key={dialog.branch} bench={bench} branch={dialog.branch} onClose={() => setDialog(null)} />
        </Suspense>
      )}
      {dialog?.kind === "DeleteRemoteBranch" && (
        <Suspense fallback={null}>
          <DeleteRemoteBranchDialog key={`${dialog.remote}/${dialog.name}`} bench={bench} remote={dialog.remote} name={dialog.name} oid={dialog.oid} onClose={() => setDialog(null)} />
        </Suspense>
      )}
      {dialog?.kind === "PriorityBranches" && <PriorityDialog repoId={repoId} locals={refsShown?.locals ?? []} onClose={() => setDialog(null)} />}
      {dialog?.kind === "FlowSetup" && (
        <Suspense fallback={null}>
          <FlowSetupDialog bench={bench} onClose={() => setDialog(null)} />
        </Suspense>
      )}
      {dialog?.kind === "FlowStart" && <FlowStartDialog key={dialog.flow} bench={bench} flow={dialog.flow} onClose={() => setDialog(null)} />}
      {dialog?.kind === "FlowFinish" && <FlowFinishDialog key={dialog.branch} bench={bench} branch={dialog.branch} refs={refsShown} onClose={() => setDialog(null)} />}
      {dialog?.kind === "RebaseInteractive" && <RebaseDialog bench={bench} from={dialog.from} ontoName={dialog.ontoName} preset={dialog.preset} onClose={() => setDialog(null)} />}
      {dialog?.kind === "CreatePull" && (
        <Suspense fallback={null}>
          <CreatePullDialog bench={bench} prepare={dialog.prepare} target={dialog.target} onClose={() => setDialog(null)} />
        </Suspense>
      )}
      {dialog?.kind === "PublishGithub" && (
        <Suspense fallback={null}>
          <PublishDialog bench={bench} name={name} onClose={() => setDialog(null)} />
        </Suspense>
      )}
      {dialog?.kind === "ForkGithub" && (
        <Suspense fallback={null}>
          <ForkDialog key={dialog.remote} bench={bench} remote={dialog.remote} onClose={() => setDialog(null)} />
        </Suspense>
      )}
    </div>
  );
}

type ResizerProps = {
  label: string;
  value: number;
  onChange: (width: number) => void;
  /** The pane is on the right: dragging left widens it. */
  invert?: boolean;
};

/**
 * A draggable divider between panes, a 1 px line with a 5 px grab area (its padding,
 * over the panes beside it), all 5 px of it filled with the accent while it has the
 * keyboard's focus; Left and Right arrows also move it.
 */
function Resizer({ label, value, onChange, invert }: ResizerProps) {
  const drag = useRef<{ x: number; width: number } | null>(null);
  const set = (width: number) => onChange(Math.min(MAX_PANE, Math.max(MIN_PANE, Math.round(width))));
  const sign = invert ? -1 : 1;
  return (
    <div
      role="separator"
      aria-orientation="vertical"
      aria-label={label}
      aria-valuenow={value}
      aria-valuemin={MIN_PANE}
      aria-valuemax={MAX_PANE}
      tabIndex={0}
      className="relative z-10 -mx-0.5 w-[5px] shrink-0 cursor-col-resize bg-line bg-clip-content px-0.5 outline-none hover:bg-accent focus-visible:bg-accent focus-visible:bg-clip-border"
      onPointerDown={(e: PointerEvent<HTMLDivElement>) => {
        // A right click (a Control-click included) resizes nothing.
        if (e.button !== 0 || e.ctrlKey) return;
        e.currentTarget.setPointerCapture(e.pointerId);
        drag.current = { x: e.clientX, width: value };
      }}
      onPointerMove={(e) => {
        if (drag.current) set(drag.current.width + sign * (e.clientX - drag.current.x));
      }}
      onPointerUp={() => (drag.current = null)}
      onPointerCancel={() => (drag.current = null)}
      onKeyDown={(e) => {
        if (e.key === "ArrowLeft") set(value - sign * 16);
        else if (e.key === "ArrowRight") set(value + sign * 16);
        else return;
        e.preventDefault();
      }}
    />
  );
}
