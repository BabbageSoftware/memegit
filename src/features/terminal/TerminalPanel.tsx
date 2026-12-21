/**
 * The terminal in the workspace's bottom panel (§7.8), and the control that shows it in
 * place of the diff. The panel loads xterm.js and starts the tab's shell the first time
 * it is shown, never before; hiding it keeps the session. When the shell exits the panel
 * says so and offers a new session; it never restarts one by itself.
 */
import { Suspense, useEffect, useMemo, useRef, useState } from "react";
import type { RepoId } from "../../ipc/bindings";
import { notifyError } from "../oplog/Notice";
import {
  resizeTerminal,
  restartTerminal,
  sendInput,
  setTerminalShown,
  terminalReady,
  useTerminalShown,
  useTerminalStatus,
} from "./sessions";
import type { TerminalIo } from "./XtermHost";
import { LazyXtermHost, loadedXterm, loadXterm } from "./xtermChunk";

export { useTerminalShown };

type Props = { repoId: RepoId };

export function TerminalPanel({ repoId }: Props) {
  const status = useTerminalStatus(repoId);
  const [code, setCode] = useState<"loading" | "ready" | "failed">(loadedXterm() ? "ready" : "loading");
  const panel = useRef<HTMLElement>(null);

  useEffect(() => {
    if (code !== "loading") return;
    let current = true;
    loadXterm().then(
      () => current && setCode("ready"),
      (e) => {
        notifyError({ kind: "Internal", message: "The terminal could not be loaded.", detail: String(e) });
        if (current) setCode("failed");
      },
    );
    return () => {
      current = false;
    };
  }, [code]);

  const io = useMemo<TerminalIo>(
    () => ({
      ready: (cols, rows, sink) => terminalReady(repoId, cols, rows, sink),
      input: (bytes) => sendInput(repoId, bytes),
      resize: (cols, rows) => resizeTerminal(repoId, cols, rows),
      leave: () => panel.current?.focus(),
    }),
    [repoId],
  );

  const ended = status === "exited" || status === "failed";
  return (
    <section
      ref={panel}
      tabIndex={-1}
      aria-label="Terminal"
      className="flex h-2/5 min-h-32 shrink-0 flex-col border-t border-border bg-bg outline-none"
    >
      <header className="flex h-6 shrink-0 items-center gap-3 border-b border-border px-3 text-xs text-fg-muted">
        {status === "exited" && <span role="status">The shell has exited.</span>}
        {status === "failed" && <span role="status">The terminal did not start.</span>}
        {ended && (
          <button className="text-accent hover:underline" onClick={() => restartTerminal(repoId)}>
            Start a new session
          </button>
        )}
        <span className="ml-auto">⌘ Esc leaves the terminal</span>
      </header>
      {code === "ready" && (
        <Suspense fallback={null}>
          <LazyXtermHost repoId={repoId} io={io} />
        </Suspense>
      )}
      {code === "failed" && (
        <p className="p-3 text-xs text-fg-muted">The terminal could not be loaded. Show the panel again to retry.</p>
      )}
    </section>
  );
}

/** The bottom panel's toggle: the terminal, or the diff. */
export function TerminalToggle({ repoId }: Props) {
  const shown = useTerminalShown(repoId);
  return (
    <div className="flex h-6 shrink-0 items-center border-t border-border bg-surface px-2 text-xs">
      <button
        data-terminal-toggle=""
        aria-pressed={shown}
        className={`rounded px-2 ${shown ? "text-fg" : "text-fg-muted hover:text-fg"}`}
        onClick={() => setTerminalShown(repoId, !shown)}
      >
        Terminal
      </button>
    </div>
  );
}
