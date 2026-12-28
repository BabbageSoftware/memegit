/**
 * One open repository's window: references on the left, the commit graph in the
 * centre, on the right the selected commit's details or, when no commit is selected,
 * the working changes (also chosen with the working row pinned above the graph), and
 * along the bottom the collapsible panel (`BottomPanel`) with the terminal or the
 * operation log. A file chosen on the right opens its diff in the centre, on a layer over
 * the whole History section; the graph stays mounted at its size under it, inert, and is
 * as it was when the diff closes. A file's history (`history/FileHistory.tsx`), asked for
 * from a file's menu, a diff's bar, blame or the palette, opens on the same layer in place of
 * a diff; `Show in graph` there closes it and selects the commit in the graph, as a reference
 * chosen in the list does. `Search commits` closes an open diff first. The side
 * panes are resizable; the graph has its scope chips and
 * search box above it, then its heading line, whose divider resizes the graph's branch
 * column. That width is set on the History section as `--mg-refs-col`; the graph sets the
 * graph column's width there as `--mg-graph-col` itself, with no render. Above them: the toolbar and the banner of a stopped merge, rebase,
 * cherry-pick or revert. What is running, with its Cancel, is the status bar's (its running
 * indicator, `status/RunningIndicator.tsx`); the palette's Cancel of the running write is
 * the same call (`cancelRunning` in `remotes/ops.ts`).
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
 * The pull request dialog, or instead the GitHub sign-in it may need, is asked for from
 * here (`pulls/entry.ts` decides which). The dialog is a lazy dialog shown here
 * (`lazyDialog.tsx`, loaded in the background); the sign-in is shown by the app's
 * `SignInLayer`, its dialog loaded when first shown.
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
 *
 * A match of the search of the whole history that the graph has not loaded is shown on the
 * right in place of the selection (`older`): its details under the line that says it is older
 * than the graph shows and offers to load the graph up to it (`graph/OlderCommit.tsx`). Any
 * selection, Back included, puts the selection's own panel back; loading the graph up to the
 * commit selects it in the graph once the graph holds it.
 */
import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type PointerEvent } from "react";
import { flushSync } from "react-dom";
import { commands, type GraphScope, type HeadState, type Refs_Serialize, type RepoId } from "../../ipc/bindings";
import { onRepoChanged, onRepoGone } from "../../ipc/events";
import { onScrollMeasured, runDiffScript } from "../../measure/measure";
import { backAction, backOffered } from "../actions/appActions";
import { useProvideWorkspace, type WorkspaceContext } from "../actions/context";
import { switchOnDoubleClick } from "../actions/refActions";
import { askChanges, dropChanges, dropShowAsks } from "../changes/requests";
import { currentStatus } from "../changes/statusStore";
import { ChangesPanel } from "../changes/ChangesPanel";
import { CommitDetails } from "../commit/CommitDetails";
import { RunDetails } from "../commit/RunDetails";
import { closeOnEscape, DiffBar, type CentreShown, type OpenFile } from "../diff/DiffBar";
import { toggleBlame } from "../diff/blameStore";
import { FileHistory } from "../history/FileHistory";
import { ConflictBanner } from "../conflicts/ConflictBanner";
import { discardAll } from "../conflicts/drafts";
import { CommitMenu } from "../graph/CommitMenu";
import { RunMenu } from "../graph/RunMenu";
import { GraphCanvas, type GraphHandle, type GraphInfo } from "../graph/GraphCanvas";
import { GraphHeader } from "../graph/GraphHeader";
import type { Run } from "../graph/run";
import { ScopeChips } from "../graph/ScopeChips";
import { OlderCommit } from "../graph/OlderCommit";
import { SearchBox } from "../graph/SearchBox";
import { DragChip } from "../drag/DragChip";
import { dragRefsRead, useDropTarget } from "../drag/drag";
import { DropMenu } from "../drag/DropMenu";
import { loadPriority, usePriority } from "../priority/priority";
import { openCreatePull } from "../pulls/entry";
import { PreviewLine, WorkingRow } from "../working/WorkingRow";
import { useWorkingRow, type DropPick } from "../working/useWorkingRow";
import { headOid, type DialogRequest, type Watch, type Workbench } from "../refs/actions";
import { RefMenu } from "../refs/RefMenu";
import { Menu } from "../menu/Menu";
import { toMenuItem } from "../actions/types";
import { useBusyTitle } from "../actions/busyTitle";
import { publishAction } from "../github/githubActions";
import { RefsPanel, type RefsHandle, type SectionHeading, type SectionName } from "../refs/RefsPanel";
import { onFinishRequest } from "../flow/finish";
import { Toolbar, ToolbarShell } from "../remotes/Toolbar";
import { BottomPanel } from "./BottomPanel";
import { reachable } from "./layers";
import { saveView, viewOf } from "./viewState";
import { cancelRunning } from "../remotes/ops";
import { withdrawn, WorkspaceDialogs, type OpenMenu } from "./WorkspaceDialogs";
import { secondaryPress } from "../menu/contextGuard";

/** The narrowest the references and details panes may be made, in CSS pixels. */
const MIN_PANE = 140;
/** The widest the references and details panes may be made, in CSS pixels. */
const MAX_PANE = 560;

/** What the app gives the workspace of its shown tab. */
type Props = {
  /** The repository the workspace shows. */
  repoId: RepoId;
  /** The repository's name, as its tab shows it; names its fetch, pull and push. */
  name?: string;
  /** HEAD as the tab knows it, for the toolbar until the references arrive. */
  head?: HeadState | null;
  /** Shows an error the workspace does not show itself (a failed read, a failed Cancel). */
  onError: (e: unknown) => void;
  /** Each references read, as it is taken: the app's header and status bar show it, reading nothing of their own. */
  onRefs?: (refs: Refs_Serialize) => void;
};

/**
 * The workspace of `repoId`, as the file's opening comment describes. It calls one command
 * itself, `repo_gone` (whether the folder is still there); its menus, dialogs and panels
 * write through the repository's write gate. When a diff or the conflict
 * editor covers the History section while focus was under it, focus moves into what covers
 * it; when the conflict editor's code is still on its way, focus moves into it when it
 * arrives, unless the person has put focus on something live meanwhile.
 */
export function Workspace({ repoId, name = "this repository", head = null, onError, onRefs }: Props) {
  // As this tab was left; a new tab starts from the defaults.
  const [initial] = useState(() => viewOf(repoId));
  const [selectedOid, setSelected] = useState<string | null>(initial.selectedOid);
  // A commit the graph has not loaded, picked from a search of the whole history, with the
  // commit limit the graph had then and the scope it was found in: its details are shown
  // until anything is selected or the graph's scope changes.
  const [older, setOlder] = useState<{ oid: string; limit: number; scope: GraphScope } | null>(null);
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
    setOlder(null);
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
  // The file history shown on the layer, in place of a diff; null when none.
  const [history, setHistory] = useState<OpenFile | null>(null);
  const diffOpen = cover !== null || history !== null;
  const closeDiff = useRef<(() => void) | null>(null);
  // Reads the file the diff on the layer shows, as the panel gave it: the palette's open file.
  const openFile = useRef<(() => OpenFile | null) | null>(null);
  // The graph, its bars and the working row: what the cover makes inert.
  const covered = useRef<HTMLDivElement>(null);
  // Focus was under the cover when it came: it goes into the diff once the cover is shown,
  // rather than being lost to the page.
  const focusIntoDiff = useRef(false);
  const onDiffOpen = useCallback((shown: CentreShown) => {
    closeDiff.current = shown?.close ?? null;
    openFile.current = shown?.file ?? null;
    // A diff opened from a panel takes the layer from a file history.
    if (shown !== null) setHistory(null);
    focusIntoDiff.current = shown !== null && shown.waiting === null && (covered.current?.contains(document.activeElement) ?? false);
    setCover(shown ? { waiting: shown.waiting } : null);
  }, []);
  /** Closes what the cover shows; while waiting, gives up the restore. */
  const closeCover = () => {
    const close = closeDiff.current;
    if (close) close();
    else setCover(null);
  };
  /** Opens `path`'s history as of commit `from` (null: HEAD) on the layer, closing a diff shown there. */
  const openHistory = useCallback((path: string, from: string | null) => {
    const close = closeDiff.current;
    closeDiff.current = null;
    openFile.current = null;
    focusIntoHistory.current = true;
    flushSync(() => {
      close?.();
      setCover(null);
      setHistory({ path, from });
    });
  }, []);
  // A file history just opened takes the focus.
  const focusIntoHistory = useRef(false);
  useLayoutEffect(() => {
    if (history === null || !focusIntoHistory.current) return;
    focusIntoHistory.current = false;
    historyLayer.current?.querySelector<HTMLElement>('[aria-label="File history"]')?.focus();
  }, [history]);
  const historyLayer = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (cover === null || cover.waiting !== null || !focusIntoDiff.current) return;
    focusIntoDiff.current = false;
    // The diff's region, or the conflict editor's: the one thing the panels put in the host.
    const host = hostNow.current;
    const first = host?.firstElementChild as HTMLElement | null | undefined;
    if (!host || first) {
      first?.focus();
      return;
    }
    // Nothing in the host yet: the conflict editor's code is still on its way (its own
    // chunk). It takes the focus when it arrives, unless the person has put the focus on
    // something live meanwhile.
    const arrival = new MutationObserver(() => {
      const el = host.firstElementChild as HTMLElement | null;
      if (!el) return;
      arrival.disconnect();
      const active = document.activeElement;
      if (!(active instanceof HTMLElement) || active === document.body || !reachable(active) || host.contains(active)) el.focus();
    });
    arrival.observe(host, { childList: true });
    return () => arrival.disconnect();
  }, [cover]);
  const [refsShown, setRefsShown] = useState<Refs_Serialize | null>(null);
  // The head line: the newest read given to the app (`onRefs`), else the tab's own head.
  const headShown = onRefs && refsShown ? refsShown.head : head;
  // Each read is given to the app once this view shows it: the status bar's render, in the
  // sync lane, then lands before the paint that shows the read here, never before it.
  const onRefsNow = useRef(onRefs);
  onRefsNow.current = onRefs;
  useLayoutEffect(() => {
    if (refsShown !== null) onRefsNow.current?.(refsShown);
  }, [refsShown]);
  // The menu and the dialog open, in one state: a references read withdraws both in one update.
  const [{ menu, dialog }, setOpen] = useState<{ menu: OpenMenu | null; dialog: DialogRequest | null }>({ menu: null, dialog: null });
  const { setMenu, setDialog, closeDialog } = useMemo(
    () => ({
      setMenu: (m: OpenMenu | null) => setOpen((o) => (o.menu === m ? o : { ...o, menu: m })),
      setDialog: (d: DialogRequest | null) => setOpen((o) => (o.dialog === d ? o : { ...o, dialog: d })),
      closeDialog: () => setOpen((o) => (o.dialog === null ? o : { ...o, dialog: null })),
    }),
    [],
  );
  const priority = usePriority(repoId);
  // The REMOTE heading's menu (right-click, the context-menu key): `Publish to GitHub…`.
  const headings = useMemo<Partial<Record<SectionName, SectionHeading>>>(
    () => ({ Remote: { onMenu: (x, y) => setMenu({ kind: "RemoteHeading", x, y }) } }),
    [],
  );
  const onErrorNow = useRef(onError);
  onErrorNow.current = onError;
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
          setHistory(null);
        });
        searchInput.current?.focus();
      },
      backToWorkingChanges: selectNone,
      cancelRunning: () => cancelRunning(repoId, onErrorNow.current),
      openCreatePull: (target) => openCreatePull(bench, target),
      openFile: () => openFile.current?.() ?? null,
      openFileHistory: (path, from) => openHistoryNow.current(path, from),
      toggleBlame: () => toggleBlame(repoId),
    };
  }, [repoId]);
  const openHistoryNow = useRef(openHistory);
  openHistoryNow.current = openHistory;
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
    setOpen((o) => {
      const next = withdrawn(o.menu, o.dialog, r);
      return next.menu === o.menu && next.dialog === o.dialog ? o : next;
    });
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

  /** `Show in graph`, `Show commit`: closes what covers the graph and selects commit `oid` there, as `jump` does. */
  function showInGraph(oid: string) {
    const close = closeDiff.current;
    closeDiff.current = null;
    flushSync(() => {
      close?.();
      setCover(null);
      setHistory(null);
    });
    jump(oid);
  }

  if (gone === null && goneUnknown) {
    return (
      <>
        <ToolbarShell name={name} head={headShown} />
        <div className="flex min-h-0 flex-1 flex-col items-center justify-center gap-2 p-8 text-sm text-fg-muted">
          <p>GitPerseus could not check whether this repository is still available.</p>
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

  const back = backAction(() => setSelectedOid(null));
  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <Toolbar bench={bench} refs={refsShown} name={name} head={headShown} />
      <ConflictBanner repoId={repoId} />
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
              onOlder={(oid, limit, scope) => setOlder({ oid, limit, scope })}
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
          {/* Filled by the commit details or the working changes, or the file history. */}
          <div ref={historyLayer} hidden={!diffOpen} className="absolute inset-0 z-10 flex flex-col bg-bg">
            {history !== null && (
              <FileHistory
                key={`${history.path}\u0000${history.from ?? ""}`}
                repoId={repoId}
                path={history.path}
                from={history.from}
                onClose={() => setHistory(null)}
                onShowInGraph={showInGraph}
                onError={onError}
              />
            )}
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
          aria-label={selectedOid || older ? "Commit details" : "Working changes"}
          style={{ width: right }}
          className="flex shrink-0 flex-col bg-surface"
        >
          {older !== null ? (
            <>
              <button
                className="shrink-0 border-b border-line px-3 py-1 text-left text-xs text-fg-muted hover:bg-raised hover:text-fg"
                onClick={() => back.run()}
              >
                {back.short ?? back.label}
              </button>
              <OlderCommit
                repoId={repoId}
                oid={older.oid}
                limit={graphInfo?.limit ?? older.limit}
                scope={older.scope}
                onScopeChanged={() => setOlder(null)}
                onLoaded={(oid) => graph.current?.reveal(oid)}
              />
              <div className="min-h-0 flex-1">
                <CommitDetails repoId={repoId} oid={older.oid} onError={onError} diffHost={diffHost} onDiffOpen={onDiffOpen} />
              </div>
            </>
          ) : backOffered(selectedOid) ? (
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
                  <CommitDetails
                    repoId={repoId}
                    oid={selectedOid}
                    onError={onError}
                    diffHost={diffHost}
                    onDiffOpen={onDiffOpen}
                    onFileHistory={openHistory}
                    onShowCommit={showInGraph}
                  />
                )}
              </div>
            </>
          ) : (
            <ChangesPanel
              repoId={repoId}
              diffHost={diffHost}
              onDiffOpen={onDiffOpen}
              head={refsShown?.head ?? head}
              onFileHistory={openHistory}
              onShowCommit={showInGraph}
              headCommit={headOid(refsShown)}
            />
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
      {menu?.kind === "RemoteHeading" && <RemoteHeadingMenu bench={bench} x={menu.x} y={menu.y} onClose={() => setMenu(null)} />}
      <DragChip repoId={repoId} />
      <WorkspaceDialogs bench={bench} repoId={repoId} name={name} dialog={dialog} refs={refsShown} onClose={closeDialog} />
    </div>
  );
}

/**
 * The REMOTE heading's menu at (`x`, `y`): `Publish to GitHub…`, disabled with the write gate's
 * reason while a write of the repository runs (followed here, not by the workspace).
 */
function RemoteHeadingMenu({ bench, x, y, onClose }: { bench: Workbench; x: number; y: number; onClose: () => void }) {
  const busy = useBusyTitle(bench.repoId);
  return <Menu label="Remote" x={x} y={y} items={[toMenuItem(publishAction(bench, busy))]} onClose={onClose} />;
}

/** A divider's name, the width of the pane it resizes, and where a new width goes. */
type ResizerProps = {
  /** The divider's accessible name. */
  label: string;
  /** The pane's width now, in CSS pixels. */
  value: number;
  /** Told each new width, held between `MIN_PANE` and `MAX_PANE`. */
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
        // A right click (on macOS a Control-click included) resizes nothing.
        if (secondaryPress(e)) return;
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
