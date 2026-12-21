import { useEffect, useState } from "react";
import { commands, type CoreError, type HeadState, type RepoId, type RepoInfo, type SessionState } from "./ipc/bindings";
import { toCoreError } from "./ipc/errors";
import { TabBar } from "./features/tabs/TabBar";
import { Workspace } from "./features/layout/Workspace";

type Startup = { state: "checking" } | { state: "ready" } | { state: "failed"; error: CoreError };

export default function App() {
  const [startup, setStartup] = useState<Startup>({ state: "checking" });
  const [version, setVersion] = useState<string | null>(null);
  const [tabs, setTabs] = useState<RepoInfo[]>([]);
  const [activeId, setActiveId] = useState<RepoId | null>(null);
  const [recent, setRecent] = useState<string[]>([]);
  const [notices, setNotices] = useState<string[]>([]);
  const [errors, setErrors] = useState<CoreError[]>([]);

  const report = (e: unknown) => setErrors((list) => [...list, toCoreError(e)]);

  useEffect(() => {
    commands.appVersion().then(setVersion, report);
    commands.startupCheck().then(
      () => {
        setStartup({ state: "ready" });
        refresh();
      },
      (e) => setStartup({ state: "failed", error: toCoreError(e) }),
    );
  }, []);

  /** The core owns tabs, the active tab and the recent list: show exactly what it returns. */
  function applySession(s: SessionState) {
    setTabs(s.tabs);
    setActiveId(s.tabs[s.active]?.id ?? null);
    setRecent(s.recent);
    // Only the first read reports dropped tabs; keep its notices across later reads.
    const added = s.dropped.map((p) => `${p} is no longer a repository, so its tab was removed.`);
    setNotices((list) => [...list, ...added.filter((n) => !list.includes(n))]);
  }

  /** Re-reads the session after any command that changes it. */
  function refresh() {
    commands.sessionRestore().then(applySession, report);
  }

  const refreshIfOpened = (info: unknown) => {
    if (info) refresh();
  };

  function activate(id: RepoId) {
    commands.tabActivate(id).then(refresh, report);
  }

  function close(id: RepoId) {
    commands.repoClose(id).then(refresh, report);
  }

  if (startup.state === "failed") {
    return (
      <main className="flex h-screen flex-col items-center justify-center gap-2 bg-bg p-8 text-center text-fg">
        <h1 className="text-xl font-semibold">memegit needs Git 2.35 or newer.</h1>
        <p className="text-sm text-fg-muted">{startup.error.message}</p>
        {startup.error.detail && <p className="text-xs text-fg-muted">{startup.error.detail}</p>}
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
        onOpen={() => commands.repoOpenDialog().then(refreshIfOpened, report)}
        onInit={() => commands.repoInitDialog().then(refreshIfOpened, report)}
      />
      <Messages
        notices={notices}
        errors={errors}
        onDismissNotice={(i) => setNotices((l) => l.filter((_, j) => j !== i))}
        onDismissError={(i) => setErrors((l) => l.filter((_, j) => j !== i))}
      />
      {active ? (
        <main className="flex min-h-0 flex-1 flex-col">
          <header className="flex h-8 shrink-0 items-center gap-2 border-b border-border px-3 text-sm">
            <h1 className="font-semibold">{active.name}</h1>
            <p className="text-fg-muted">{describeHead(active.head)}</p>
          </header>
          <Workspace key={active.id} repoId={active.id} onError={report} />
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
                    onClick={() => commands.repoOpenRecent(i).then(refresh, report)}
                  >
                    {path}
                  </button>
                </li>
              ))}
            </ul>
          )}
        </main>
      )}
    </div>
  );
}

function describeHead(head: HeadState): string {
  if ("Branch" in head && head.Branch !== undefined) return head.Branch;
  if ("Unborn" in head && head.Unborn !== undefined) return `${head.Unborn} (no commits yet)`;
  return `detached at ${head.Detached.slice(0, 7)}`;
}

type MessagesProps = {
  notices: string[];
  errors: CoreError[];
  onDismissNotice: (index: number) => void;
  onDismissError: (index: number) => void;
};

/** Notices (informational) and errors (a command failed), each dismissible. */
function Messages({ notices, errors, onDismissNotice, onDismissError }: MessagesProps) {
  if (notices.length === 0 && errors.length === 0) return null;
  return (
    <div className="flex flex-col gap-px border-b border-border text-sm">
      {notices.length > 0 && (
        <ul role="status" className="bg-surface px-3 py-1">
          {notices.map((text, i) => (
            <li key={i} className="flex justify-between gap-2">
              <span>{text}</span>
              <button aria-label="Dismiss" onClick={() => onDismissNotice(i)}>
                ×
              </button>
            </li>
          ))}
        </ul>
      )}
      {errors.length > 0 && (
        <ul role="alert" className="bg-surface px-3 py-1 text-accent">
          {errors.map((e, i) => (
            <li key={i} className="flex justify-between gap-2">
              <span>
                {e.message}
                {e.detail && <span className="ml-2 text-fg-muted">{e.detail}</span>}
              </span>
              <button aria-label="Dismiss" onClick={() => onDismissError(i)}>
                ×
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
