import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { commands, type CoreError, type HeadState, type RepoId, type RepoInfo, type SessionState } from "./ipc/bindings";
import { toCoreError } from "./ipc/errors";
import { onRepoChanged } from "./ipc/events";
import { TabBar } from "./features/tabs/TabBar";
import { Workspace } from "./features/layout/Workspace";
import { ConfirmDialog } from "./features/confirm/ConfirmDialog";
import { checkStartupNotices, forgetNotices, notifyError, Notices } from "./features/oplog/Notice";
import { oneLine, visibleText } from "./features/oplog/text";
import { forgetCommitDraft } from "./features/changes/CommitBox";
import { BottomPanel } from "./features/layout/BottomPanel";
import { forgetPanel } from "./features/layout/panelState";
import { forgetView } from "./features/layout/viewState";
import { confirm } from "./features/confirm/confirm";
import { discardAll, draftPaths } from "./features/conflicts/drafts";
import { writeInFlight } from "./features/layout/writeGate";
import { CloneDialog, type CloneRequest } from "./features/remotes/CloneDialog";
import { cancelRepoOps, remoteOps } from "./features/remotes/ops";
import { ProgressToast } from "./features/remotes/ProgressToast";
import { PromptLayer } from "./features/remotes/PromptDialog";
import { closeTerminal, terminalRunning } from "./features/terminal/sessions";
import { useProvideApp } from "./features/actions/context";

const SettingsDialog = lazy(() => import("./features/settings/SettingsDialog"));

type Startup = { state: "checking" } | { state: "ready" } | { state: "failed"; error: CoreError };

export default function App() {
  const [startup, setStartup] = useState<Startup>({ state: "checking" });
  const [version, setVersion] = useState<string | null>(null);
  const [tabs, setTabs] = useState<RepoInfo[]>([]);
  const [activeId, setActiveId] = useState<RepoId | null>(null);
  const [recent, setRecent] = useState<string[]>([]);
  const [notices, setNotices] = useState<string[]>([]);
  // The clone dialog: closed, or open with what it starts from.
  const [cloning, setCloning] = useState<CloneRequest | null>(null);
  const [settings, setSettings] = useState(false);

  const report = (e: unknown) => notifyError(toCoreError(e));

  function checkStartup() {
    setStartup({ state: "checking" });
    commands.startupCheck().then(
      () => {
        setStartup({ state: "ready" });
        refresh();
        checkStartupNotices();
      },
      (e) => setStartup({ state: "failed", error: toCoreError(e) }),
    );
  }

  useEffect(() => {
    commands.appVersion().then(setVersion, report);
    checkStartup();
  }, []);

  // The `seq` of the session answer shown. Answers can arrive out of order (the core
  // answers session reads concurrently); one older than this is dropped, so a late read
  // can never take away a tab a newer one showed.
  const appliedSeq = useRef(-1);

  /** The core owns tabs, the active tab and the recent list: show exactly what it returns. */
  function applySession(s: SessionState) {
    // The first answer of a run reports dropped tabs and the core's notices. They are
    // shown from whichever answer carries them, even one too old for its tabs (two
    // reads can overlap at launch), kept across later reads, and each said once.
    const added = [...s.dropped.map((p) => `${p} is no longer a repository, so its tab was removed.`), ...(s.notices ?? [])];
    if (added.length > 0) setNotices((list) => [...list, ...added.filter((n) => !list.includes(n))]);
    if (typeof s.seq === "number") {
      if (s.seq < appliedSeq.current) return;
      appliedSeq.current = s.seq;
    }
    setTabs(s.tabs);
    setActiveId(s.tabs[s.active]?.id ?? null);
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
  }, [tabs]);

  /** Re-reads the session after any command that changes it. */
  function refresh(): Promise<void> {
    return commands.sessionRestore().then(applySession, report);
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
    commands.repoInitDialog().then(refreshIfOpened, report);
  }

  function startClone() {
    setCloning({ address: "", dest: null });
  }

  function openRecent(index: number) {
    commands.repoOpenRecent(index).then(refresh, report);
  }

  function activate(id: RepoId) {
    commands.tabActivate(id).then(refresh, report);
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

  // The header shows the active tab's HEAD. When its references change, HEAD is read
  // again with the read-only references list; only the newest answer is used, and only
  // for the tab it was asked for.
  const [headNow, setHeadNow] = useState<{ id: RepoId; head: HeadState } | null>(null);
  const headRequest = useRef(0);
  useEffect(() => {
    headRequest.current++;
    setHeadNow(null);
    if (activeId === null) return;
    const id = activeId;
    return onRepoChanged(id, (scopes) => {
      if (!scopes.includes("Refs")) return;
      const asked = ++headRequest.current;
      commands.refsList(id).then(
        (refs) => asked === headRequest.current && setHeadNow({ id, head: refs.head }),
        (e) => asked === headRequest.current && report(e),
      );
    });
  }, [activeId]);

  if (startup.state === "failed") {
    const { kind, message, detail } = startup.error;
    // Only a Git problem is said to be one; the core's message says the rest, once.
    const heading =
      kind === "GitTooOld" ? "memegit needs Git 2.35 or newer"
      : kind === "GitMissing" ? "memegit cannot find Git"
      : "memegit could not start";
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
      />
      <Messages notices={notices} onDismissNotice={(i) => setNotices((l) => l.filter((_, j) => j !== i))} />
      <Notices />
      <ConfirmDialog />
      <PromptLayer />
      <ProgressToast />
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
      {active ? (
        <main className="flex min-h-0 flex-1 flex-col">
          <header className="flex h-8 shrink-0 items-center gap-2 border-b border-border px-3 text-sm">
            <h1 className="min-w-0 shrink truncate font-semibold" title={active.name}>
              {active.name}
            </h1>
            <p className="min-w-0 flex-1 truncate text-fg-muted">{describeHead(headNow?.id === active.id ? headNow.head : active.head)}</p>
          </header>
          <Workspace key={active.id} repoId={active.id} name={active.name} onError={report} />
        </main>
      ) : (
        <main className="flex min-h-0 flex-1 flex-col items-center justify-center gap-1">
          <h1 className="text-2xl font-semibold">memegit</h1>
          {version && <p className="text-sm text-fg-muted">{version}</p>}
          {startup.state === "ready" && recent.length > 0 && (
            <ul aria-label="Recent repositories" className="mt-4 flex flex-col items-center gap-1 text-sm">
              {recent.map((path, i) => (
                <li key={path}>
                  <button
                    className="text-accent hover:underline"
                    onClick={() => openRecent(i)}
                  >
                    {path}
                  </button>
                </li>
              ))}
            </ul>
          )}
        </main>
      )}
      {!active && <BottomPanel />}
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
    losses.push(remote ? `“${what}” is cancelled` : `“${what}” has not finished; its result will not be shown`);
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
}

function describeHead(head: HeadState | null | undefined): string {
  if (!head) return "unavailable";
  if ("Branch" in head && head.Branch !== undefined) return head.Branch;
  if ("Unborn" in head && head.Unborn !== undefined) return `${head.Unborn} (no commits yet)`;
  return `detached at ${head.Detached.slice(0, 7)}`;
}

type MessagesProps = {
  notices: string[];
  onDismissNotice: (index: number) => void;
};

/** Informational notices, each dismissible. Failures go to `notifyError`. */
function Messages({ notices, onDismissNotice }: MessagesProps) {
  if (notices.length === 0) return null;
  return (
    <ul role="status" className="border-b border-border bg-surface px-3 py-1 text-sm">
      {notices.map((text, i) => (
        <li key={i} className="flex justify-between gap-2">
          <span>{text}</span>
          <button aria-label="Dismiss" onClick={() => onDismissNotice(i)}>
            ×
          </button>
        </li>
      ))}
    </ul>
  );
}
