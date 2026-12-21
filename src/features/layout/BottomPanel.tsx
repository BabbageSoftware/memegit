/**
 * The collapsible panel along the bottom of the window (§7.8). A strip of buttons
 * chooses its member; {@link MEMBERS} is the one list of them. Choosing the member
 * already shown collapses the panel; choosing any member expands it.
 *
 * - The diff: a host element the commit details and the working changes put the open
 *   file's diff into (through a portal). It is always mounted while the panel is, so a
 *   diff keeps its place when another member is shown; it takes no room while empty.
 *   Only the person's choosing a file (`chooseMember("diff", repoId)` in the commit
 *   details and the working changes) switches to it; a diff re-rendered by a refresh
 *   never does.
 * - The terminal: the tab's `TerminalPanel`, mounted only while shown. Its xterm.js
 *   instance, session and scrollback live outside it (see `terminal/XtermHost.tsx` and
 *   `terminal/sessions.ts`) and go on processing and acknowledging output while it is
 *   hidden; a hidden screen is never fitted, so it is never resized to nothing. While a
 *   dialog, a confirmation, a credential prompt or its notice is shown above, the
 *   terminal is inert: its input takes no key.
 * - The operation log: mounted only while shown, so a hidden log holds nothing.
 *
 * Without `repoId` (no repository open) only the log is a member, and the panel shows
 * only its strip until it is chosen.
 */
import { lazy, Suspense, useEffect, useState, useSyncExternalStore } from "react";
import type { RepoId } from "../../ipc/bindings";
import { confirmQueue, subscribeConfirm } from "../confirm/confirm";
import { promptShown, subscribePrompts } from "../remotes/PromptDialog";
import { useSettingsOpen } from "../settings/settingsOpen";
import { TerminalPanel } from "../terminal/TerminalPanel";
import { chooseMember, memberOf, setCollapsed, useBottomPanel, type Member } from "./panelState";

const OpLogPanel = lazy(() => import("../oplog/OpLogPanel").then((m) => ({ default: m.OpLogPanel })));

/** Every member, in the order the strip shows them; the first two need a repository. */
const MEMBERS: { id: Member; label: string; perRepo: boolean }[] = [
  { id: "diff", label: "Diff", perRepo: true },
  { id: "terminal", label: "Terminal", perRepo: true },
  { id: "oplog", label: "Operation log", perRepo: false },
];

type Props = {
  /** The tab whose panel this is; absent when no repository is open. */
  repoId?: RepoId;
  /** Receives the element a diff is put into. */
  onDiffHost?: (host: HTMLElement | null) => void;
};

export function BottomPanel({ repoId, onDiffHost }: Props) {
  const panel = useBottomPanel();
  const tab = repoId ?? null;
  const members = MEMBERS.filter((m) => !m.perRepo || repoId !== undefined);
  const member = memberOf(panel, tab);
  // The member shown, if any.
  const shown = !panel.collapsed && members.some((m) => m.id === member) ? member : null;
  const [host, setHost] = useState<HTMLElement | null>(null);
  const covered = useCovered();

  useEffect(() => {
    onDiffHost?.(host);
  }, [host]);

  const open = !panel.collapsed;
  return (
    <div className="flex shrink-0 flex-col border-t border-border bg-bg">
      <div className="flex h-6 shrink-0 items-stretch gap-1 bg-surface px-2 text-xs">
        {members.map((m) => (
          <button
            key={m.id}
            aria-pressed={shown === m.id}
            // The terminal takes focus when shown from here (see `XtermHost`).
            data-terminal-toggle={m.id === "terminal" ? "" : undefined}
            className={`px-2 ${shown === m.id ? "text-fg" : "text-fg-muted hover:text-fg"}`}
            onClick={() => (shown === m.id ? setCollapsed(true) : chooseMember(m.id, tab))}
          >
            {m.label}
          </button>
        ))}
        <button
          aria-label={open ? "Collapse the bottom panel" : "Expand the bottom panel"}
          aria-expanded={open}
          className="ml-auto px-2 text-fg-muted hover:text-fg"
          onClick={() => setCollapsed(open)}
        >
          {open ? "▾" : "▴"}
        </button>
      </div>
      {repoId !== undefined && (
        <div ref={setHost} hidden={shown !== "diff"} className="h-[38vh] min-h-32 empty:hidden" />
      )}
      {repoId !== undefined && shown === "terminal" && (
        <div inert={covered} aria-hidden={covered || undefined} className="flex h-[38vh] min-h-32 flex-col">
          <TerminalPanel repoId={repoId} />
        </div>
      )}
      {shown === "oplog" && (
        <div className="h-[38vh] min-h-32">
          <Suspense fallback={null}>
            <OpLogPanel />
          </Suspense>
        </div>
      )}
    </div>
  );
}

/** Whether a layer above the window (settings, a confirmation, a prompt) is shown. */
function useCovered(): boolean {
  const prompt = useSyncExternalStore(subscribePrompts, promptShown);
  const confirming = useSyncExternalStore(subscribeConfirm, () => confirmQueue().open !== null);
  const settings = useSettingsOpen();
  return prompt || confirming || settings;
}
