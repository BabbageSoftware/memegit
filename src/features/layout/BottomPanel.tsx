/**
 * The collapsible panel along the bottom of the window. A strip of buttons
 * chooses its member; {@link MEMBERS} is the one list of them. Choosing the member
 * already shown collapses the panel; choosing any member expands it. Until a member is
 * chosen in a tab (or a log link followed), the panel shows only its strip, without the
 * collapse toggle (which would switch between two identical states). A chosen
 * file's diff is not here: it opens in the centre, over the History section (`Workspace`).
 *
 * - The terminal: the tab's `TerminalPanel`, mounted only while shown. Its xterm.js
 *   instance, session and scrollback live outside it (see `terminal/XtermHost.tsx` and
 *   `terminal/sessions.ts`) and go on processing and acknowledging output while it is
 *   hidden; a hidden screen is never fitted, so it is never resized to nothing. While any
 *   layer is open above the window (`layers.ts`), the terminal is inert with the rest
 *   of the page: its input takes no key.
 * - The operation log: the timeline of this tab's repository (with none, the commands
 *   of no step); mounted only while shown, so a hidden log holds nothing.
 *
 * Without `repoId` (no repository open) only the log is a member.
 */
import { lazy, Suspense } from "react";
import type { RepoId } from "../../ipc/bindings";
import { TerminalPanel } from "../terminal/TerminalPanel";
import { chooseMember, memberOf, setCollapsed, useBottomPanel, type Member } from "./panelState";

/** The operation log, in a chunk of its own, loaded when first shown. */
const OpLogPanel = lazy(() => import("../oplog/OpLogPanel").then((m) => ({ default: m.OpLogPanel })));

/** Every member, in the order the strip shows them; the first needs a repository. */
export const MEMBERS: { id: Member; label: string; perRepo: boolean }[] = [
  { id: "terminal", label: "Terminal", perRepo: true },
  { id: "oplog", label: "Operation log", perRepo: false },
];

/** The panel's props. */
type Props = {
  /** The tab whose panel this is; absent when no repository is open. */
  repoId?: RepoId;
};

/**
 * The strip of members (and, once one is chosen, the collapse toggle) and the member shown:
 * the terminal of `repoId`, or the operation log (of `repoId`, or with none, the log of no
 * step). Rendered by the workspace (without `repoId` once its repository is gone) and, with
 * no tab active, by the app.
 */
export function BottomPanel({ repoId }: Props) {
  const panel = useBottomPanel();
  const tab = repoId ?? null;
  const members = MEMBERS.filter((m) => !m.perRepo || repoId !== undefined);
  const member = memberOf(panel, tab);
  // Whether the tab has a member chosen; the member shown, if any.
  const chosen = members.some((m) => m.id === member);
  const shown = !panel.collapsed && chosen ? member : null;

  const open = !panel.collapsed;
  return (
    <div className="flex shrink-0 flex-col bg-bg">
      <div className="flex h-6 shrink-0 items-stretch gap-1 border-t border-line bg-surface px-2 text-xs">
        {members.map((m) => (
          <button
            key={m.id}
            aria-pressed={shown === m.id}
            // The terminal takes focus when shown from here (see `XtermHost`).
            data-terminal-toggle={m.id === "terminal" ? "" : undefined}
            // The chosen member: fg text over a 2 px accent line; the others muted.
            className={`border-b-2 px-2 ${shown === m.id ? "border-accent text-fg" : "border-transparent text-fg-muted hover:text-fg"}`}
            onClick={() => (shown === m.id ? setCollapsed(true) : chooseMember(m.id, tab))}
          >
            {m.label}
          </button>
        ))}
        {/* With no member chosen, collapsed and expanded look the same: no toggle. */}
        {chosen && (
          <button
            aria-label={open ? "Collapse the bottom panel" : "Expand the bottom panel"}
            aria-expanded={open}
            className="ml-auto px-2 text-fg-muted hover:text-fg"
            onClick={() => setCollapsed(open)}
          >
            {open ? "▾" : "▴"}
          </button>
        )}
      </div>
      {repoId !== undefined && shown === "terminal" && (
        <div className="flex h-[38vh] min-h-32 flex-col">
          <TerminalPanel repoId={repoId} />
        </div>
      )}
      {shown === "oplog" && (
        <div className="h-[38vh] min-h-32">
          <Suspense fallback={null}>
            <OpLogPanel repoId={repoId ?? null} />
          </Suspense>
        </div>
      )}
    </div>
  );
}
