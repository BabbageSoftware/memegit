/**
 * The app's window. On mount it asks the core for its version and runs the startup check;
 * until a failed check, it draws the tab bar, the app-wide layers (notifications, inbox,
 * confirmation, credential prompt, sign-in, progress, palette, undo), the active tab's
 * `Workspace` (keyed by its id, so only that one is mounted) or, with no tab active, the
 * welcome page and its own bottom panel, and the status bar. A failed check shows only the
 * failure screen, with Retry.
 *
 * The tabs, the active tab and the recent list are the core's: the app shows its session
 * answers, dropping one older than the last applied. When a tab leaves the session, what the
 * interface keeps for it is dropped (`forgetTab`).
 *
 * Lazy: the settings screen (`React.lazy`, loaded when first opened) and the `New repository`
 * and clone dialogs (`lazyDialog`). The shortcuts (palette, undo) and the guards (right
 * button, text selection) are installed once on mount and removed on unmount.
 *
 * Repository text: the failure screen's message and detail go through `visibleText`, the
 * close confirmation's name and losses, the welcome page's recent paths and a dropped tab's
 * path in its notice through `oneLine`. The notices the core sends ready-made (`notices` of a
 * session answer) are shown as the core wrote them, through the card's `visibleText`.
 */
import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { commands, type CoreError, type RepoId, type RepoInfo, type SessionState } from "./ipc/bindings";
import { toCoreError } from "./ipc/errors";
import { TabBar } from "./features/tabs/TabBar";
import { Workspace } from "./features/layout/Workspace";
import { ConfirmDialog } from "./features/confirm/ConfirmDialog";
import { checkStartupNotices, forgetNotices, notifyError, notifyInfo } from "./features/oplog/Notice";
import { startUpdates } from "./features/updates/updates";
import { oneLine, visibleText } from "./features/oplog/text";
import { forgetCommitDraft } from "./features/changes/CommitBox";
import { BottomPanel } from "./features/layout/BottomPanel";
import { forgetPanel } from "./features/layout/panelState";
import { forgetView } from "./features/layout/viewState";
import { confirm } from "./features/confirm/confirm";
import { discardAll, draftPaths } from "./features/conflicts/drafts";
import { writeInFlight } from "./features/layout/writeGate";
import type { CloneRequest } from "./features/remotes/CloneDialog";
import { cancelRepoOps, remoteOps } from "./features/remotes/ops";
import { forgetFetchState } from "./features/remotes/autoFetch";
import { dropPulls } from "./features/pulls/store";
import { PromptLayer } from "./features/remotes/prompts";
import { closeTerminal, terminalRunning } from "./features/terminal/sessions";
import { ActiveStatusBar } from "./features/status/StatusBar";
import { forgetActiveRefs, takeActiveRefs } from "./features/status/activeRefs";
import { useProvideApp } from "./features/actions/context";
import { installContextGuard } from "./features/menu/contextGuard";
import { installBrowserKeyGuard } from "./platform";
import { installSelectionGuard } from "./features/selection/guard";
import { Palette } from "./features/palette/Palette";
import { installPaletteShortcut } from "./features/palette/shortcut";
import { openPalette } from "./features/palette/store";
import { installUndoShortcut } from "./features/undo/shortcut";
import { UndoLayer } from "./features/undo/undoRequests";
import { forgetSteps } from "./features/steps/store";
import { forgetPriority } from "./features/priority/priority";
import { forgetFolds } from "./features/refs/folds";
import { finishRunning, forgetFinish } from "./features/flow/finish";
import { Inbox } from "./features/notify/Inbox";
import { setActiveRepo, setRepoNames } from "./features/notify/store";
import { Toasts } from "./features/notify/Toasts";
import { SignInLayer } from "./features/github/SignInLayer";
import { lazyDialog } from "./features/layout/lazyDialog";

/** The settings screen, in its own chunk, loaded when first opened. */
const SettingsDialog = lazy(() => import("./features/settings/SettingsDialog"));
// Each in its own chunk, loaded in the background after the first frame (`lazyDialog.tsx`).
const NewRepositoryDialog = lazyDialog(() => import("./features/github/NewRepositoryDialog").then((m) => m.default));
/** The clone dialog, loaded the same way. */
const CloneDialog = lazyDialog(() => import("./features/remotes/CloneDialog").then((m) => m.CloneDialog));

/** The startup check: running, passed, or failed with the core's error. */
type Startup = { state: "checking" } | { state: "ready" } | { state: "failed"; error: CoreError };

/** The whole window; see the file's comment. */
export default function App() {
  const [startup, setStartup] = useState<Startup>({ state: "checking" });
  const [version, setVersion] = useState<string | null>(null);
  const [tabs, setTabs] = useState<RepoInfo[]>([]);
  const [activeId, setActiveId] = useState<RepoId | null>(null);
  const [recent, setRecent] = useState<string[]>([]);
  // The clone dialog: closed, or open with what it starts from.
  const [cloning, setCloning] = useState<CloneRequest | null>(null);
  const [settings, setSettings] = useState(false);
  // The `New repository` dialog (`Local only` or `On GitHub`).
  const [creating, setCreating] = useState(false);

  const report = (e: unknown) => notifyError(toCoreError(e));

  function checkStartup() {
    setStartup({ state: "checking" });
    commands.startupCheck().then(
      () => {
        setStartup({ state: "ready" });
        refresh();
        checkStartupNotices();
        startUpdates();
      },
      (e) => setStartup({ state: "failed", error: toCoreError(e) }),
    );
  }

  useEffect(() => {
    commands.appVersion().then(setVersion, report);
    checkStartup();
  }, []);

  useEffect(() => installPaletteShortcut(), []);
  const activeRef = useRef(activeId);
  activeRef.current = activeId;
  // Information about a repository's view shows its card only while its tab is active.
  useEffect(() => setActiveRepo(activeId), [activeId]);
  useEffect(() => installUndoShortcut(() => activeRef.current), []);
  useEffect(() => installContextGuard(), []);
  useEffect(() => installSelectionGuard(), []);
  // On Windows only: the web engine's reload, print, find and inspect keys do nothing.
  useEffect(() => installBrowserKeyGuard(), []);
  // The references read the status bar shows goes with the app.
  useEffect(() => forgetActiveRefs, []);

  // The `seq` of the session answer shown. Answers can arrive out of order (the core
  // answers session reads concurrently); one older than this is dropped, so a late read
  // can never take away a tab a newer one showed.
  const appliedSeq = useRef(-1);
  // The session's notices already told (as information), so each is said once.
  const said = useRef(new Set<string>());

  // Tab switches the core has taken, counted: a session read begun before the newest one
  // answers with the active tab as it was then, so it does not take the active tab back.
  const activations = useRef(0);
  // The session read after tab switches: one at a time, and one more once it ends when a
  // switch came meanwhile, so a burst of switches costs two reads, not one each.
  const afterSwitch = useRef({ running: false, again: false });

  /**
   * The core owns tabs, the active tab and the recent list: show exactly what it returns.
   * `keepActive`: a tab switch came after this read began; the active tab shown stays (the
   * core holds it), unless the answer no longer lists it.
   */
  function applySession(s: SessionState, keepActive = false) {
    // The first answer of a run reports dropped tabs and the core's notices. They are
    // shown from whichever answer carries them, even one too old for its tabs (two
    // reads can overlap at launch), kept across later reads, and each said once: a dropped
    // tab known by its path as the core gave it (two paths can look the same once cleaned),
    // a core notice by its text. The key's first character tells the two apart.
    const added = [
      ...s.dropped.map((p) => ({ key: `d${p}`, text: `${oneLine(p)} is no longer a repository, so its tab was removed.` })),
      ...(s.notices ?? []).map((n) => ({ key: `n${n}`, text: n })),
    ];
    for (const { key, text } of added) {
      if (said.current.has(key)) continue;
      said.current.add(key);
      notifyInfo(text);
    }
    if (typeof s.seq === "number") {
      if (s.seq < appliedSeq.current) return;
      appliedSeq.current = s.seq;
    }
    setTabs(s.tabs);
    const given = s.tabs[s.active]?.id ?? null;
    setActiveId((shown) => (keepActive && s.tabs.some((t) => t.id === shown) ? shown : given));
    setRecent(s.recent);
  }

  // Every tab that left the session (closed, dropped, or replaced under a new id when
  // its gone folder was opened again) is forgotten, once its view is gone: forgetting
  // while it is shown would open its conflict editor afresh, asking the closed
  // repository for its file.
  const shownTabs = useRef<RepoId[]>([]);
  useEffect(() => {
    const now = tabs.map((t) => t.id);
    for (const id of shownTabs.current) if (!now.includes(id)) forgetTab(id);
    shownTabs.current = now;
    // A notification about a repository names it.
    setRepoNames(new Map(tabs.map((t) => [t.id, t.name])));
  }, [tabs]);

  /** Re-reads the session after any command that changes it. */
  function refresh(): Promise<void> {
    const from = activations.current;
    return commands.sessionRestore().then((s) => applySession(s, activations.current !== from), report);
  }

  /** The session read after a tab switch, which finds a tab whose folder is gone; one at a time. */
  function refreshAfterSwitch() {
    const r = afterSwitch.current;
    if (r.running) {
      r.again = true;
      return;
    }
    r.running = true;
    void refresh().then(() => {
      r.running = false;
      if (!r.again) return;
      r.again = false;
      refreshAfterSwitch();
    });
  }

  const refreshIfOpened = (info: unknown) => {
    if (info) refresh();
  };

  useProvideApp({
    tabs,
    activeId,
    recent,
    openRepo,
    initRepo,
    cloneRepo: startClone,
    openSettings: () => setSettings(true),
    activateTab: activate,
    closeTab: close,
    openRecent,
  });

  function openRepo() {
    commands.repoOpenDialog().then(refreshIfOpened, report);
  }

  function initRepo() {
    setCreating(true);
  }

  /** `Local only`: the core's folder dialog and `git init`, as before. */
  function initLocal() {
    commands.repoInitDialog().then(refreshIfOpened, report);
  }

  function startClone() {
    setCloning({ address: "", dest: null });
  }

  function openRecent(index: number) {
    commands.repoOpenRecent(index).then(refresh, report);
  }

  /** The core takes tab `id` as the active one: it is shown at once, and the session read after. */
  function activate(id: RepoId) {
    commands.tabActivate(id).then(() => {
      activations.current++;
      setActiveId(id);
      refreshAfterSwitch();
    }, report);
  }

  /**
   * Closes tab `id`. When that would lose something (unsaved conflict-editor edits, a
   * shell that has not exited, a write still running), it asks first and names each.
   */
  function close(id: RepoId) {
    const name = oneLine(tabs.find((t) => t.id === id)?.name ?? "this repository");
    const losses = closingLosses(id);
    if (losses.length === 0) return closeNow(id);
    const leaves = new AbortController();
    closeAsks.set(id, leaves);
    confirm({
      title: `Close ${name}?`,
      body: `Closing this tab loses:\n\n${losses.map((l) => `• ${l}`).join("\n")}`,
      action: "Close tab",
      danger: true,
      signal: leaves.signal,
    }).then((yes) => {
      if (closeAsks.get(id) === leaves) closeAsks.delete(id);
      if (yes) closeNow(id);
    });
  }

  function closeNow(id: RepoId) {
    // A fetch, pull or push still running for the tab is cancelled: nothing would show it.
    cancelRepoOps(id);
    // The terminal goes once the core has closed the tab; what else is kept for the tab
    // is forgotten once the session no longer lists it.
    commands.repoClose(id).then(() => {
      closeTerminal(id);
      return refresh();
    }, report);
  }


  if (startup.state === "failed") {
    const { kind, message, detail } = startup.error;
    // Only a Git problem is said to be one; the core's message says the rest, once.
    const heading =
      kind === "GitTooOld" ? "GitPerseus needs Git 2.35 or newer"
      : kind === "GitMissing" ? "GitPerseus cannot find Git"
      : "GitPerseus could not start";
    return (
      <main className="flex h-screen flex-col items-center justify-center gap-2 bg-bg p-8 text-center text-fg">
        <h1 className="text-xl font-semibold">{heading}</h1>
        <p className="max-w-xl text-sm break-words text-fg-muted">{visibleText(message)}</p>
        {detail && detail !== message && (
          <p className="max-h-40 max-w-xl overflow-y-auto text-xs break-words whitespace-pre-wrap text-fg-muted">{visibleText(detail)}</p>
        )}
        {(kind === "GitTooOld" || kind === "GitMissing") && (
          <p className="max-w-xl text-sm">Install or update Git, then choose Retry.</p>
        )}
        <button className="mt-2 rounded border border-border px-3 py-1 text-sm hover:bg-surface" onClick={checkStartup}>
          Retry
        </button>
      </main>
    );
  }

  const active = tabs.find((t) => t.id === activeId) ?? null;
  return (
    <div className="flex h-screen flex-col bg-bg text-fg">
      <TabBar
        tabs={tabs}
        activeId={activeId}
        onActivate={activate}
        onClose={close}
        onOpen={openRepo}
        onInit={initRepo}
        onClone={startClone}
        onSettings={() => setSettings(true)}
        onPalette={openPalette}
      />
      <Toasts />
      <Inbox />
      <ConfirmDialog />
      <PromptLayer />
      <SignInLayer />
      <Palette />
      <UndoLayer activeId={activeId} />
      {cloning && (
        <CloneDialog
          // A retry opens a fresh dialog with what the failed clone was asked for.
          key={`${cloning.address}\u0000${cloning.dest ?? ""}`}
          initial={cloning}
          onClose={() => setCloning(null)}
          onCloned={() => refresh()}
          onRetry={setCloning}
        />
      )}
      {settings && (
        <Suspense fallback={null}>
          <SettingsDialog onClose={() => setSettings(false)} />
        </Suspense>
      )}
      {creating && <NewRepositoryDialog onClose={() => setCreating(false)} onLocal={initLocal} onCreated={() => refresh()} />}
      {active ? (
        <main className="flex min-h-0 flex-1 flex-col">
          <Workspace
            key={active.id}
            repoId={active.id}
            name={active.name}
            head={active.head}
            onError={report}
            onRefs={(refs) => takeActiveRefs(active.id, refs)}
          />
        </main>
      ) : (
        <main className="flex min-h-0 flex-1 flex-col items-center justify-center gap-1">
          <h1 className="text-2xl font-semibold">GitPerseus</h1>
          {version && <p className="text-sm text-fg-muted">{version}</p>}
          {startup.state === "ready" && recent.length > 0 && (
            <ul aria-label="Recent repositories" className="mt-4 flex flex-col items-center gap-1 text-sm">
              {recent.map((path, i) => (
                <li key={path}>
                  <button
                    className="text-accent hover:underline"
                    onClick={() => openRecent(i)}
                  >
                    {oneLine(path)}
                  </button>
                </li>
              ))}
            </ul>
          )}
        </main>
      )}
      {!active && <BottomPanel />}
      <ActiveStatusBar repoId={active?.id ?? null} head={active ? active.head : null} />
    </div>
  );
}

/** Open "close this tab?" confirmations, withdrawn when the tab leaves another way. */
const closeAsks = new Map<RepoId, AbortController>();

/** What closing tab `id` now would lose, in words; empty when nothing. */
function closingLosses(id: RepoId): string[] {
  const losses: string[] = [];
  const drafts = draftPaths(id);
  if (drafts.length > 0) losses.push(`unsaved edits in the conflict editor: ${drafts.map(oneLine).join(", ")}`);
  if (terminalRunning(id)) losses.push("the terminal's shell, and any program running in it, is ended");
  const running = writeInFlight(id);
  if (running !== null) {
    const remote = remoteOps().some((o) => o.repoId === id && o.ended === null);
    const what = oneLine(running);
    const line = remote ? `“${what}” is cancelled` : `“${what}” has not finished; its result will not be shown`;
    // A finish takes no further step once its tab is gone.
    losses.push(finishRunning(id) ? `${line}. The finish stops there.` : line);
  }
  return losses;
}

/** Drops what the interface keeps for tab `id`, which has left the session. */
function forgetTab(id: RepoId) {
  closeAsks.get(id)?.abort();
  closeAsks.delete(id);
  closeTerminal(id);
  forgetPanel(id);
  forgetView(id);
  cancelRepoOps(id);
  discardAll(id);
  forgetCommitDraft(id);
  forgetNotices(id);
  forgetSteps(id);
  forgetPriority(id);
  forgetFinish(id);
  forgetFetchState(id);
  dropPulls(id);
  forgetFolds(id, new Set());
}
