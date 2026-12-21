/**
 * The collapsible panel along the bottom of the window (§7.8). A strip of buttons
 * chooses its member; {@link MEMBERS} is the one list of them.
 *
 * - The diff: a host element the commit details and the working changes put the open
 *   file's diff into (through a portal). It is always mounted while the panel is, so a
 *   diff keeps its place when another member is shown; it takes no room while empty.
 *   A diff appearing in it shows the diff.
 * - The operation log: mounted only while shown, so a hidden log holds nothing.
 *
 * Without `onDiffHost` (no repository open) the diff is not a member, and the panel
 * shows only its strip until another member is chosen.
 */
import { lazy, Suspense, useEffect, useState } from "react";
import { chooseMember, setCollapsed, useBottomPanel, type Member } from "./panelState";

const OpLogPanel = lazy(() => import("../oplog/OpLogPanel").then((m) => ({ default: m.OpLogPanel })));

/** Every member, in the order the strip shows them. */
const MEMBERS: { id: Member; label: string }[] = [
  { id: "diff", label: "Diff" },
  { id: "oplog", label: "Operation log" },
];

type Props = {
  /** Receives the element a diff is put into; absent when there is no diff to show. */
  onDiffHost?: (host: HTMLElement | null) => void;
};

export function BottomPanel({ onDiffHost }: Props) {
  const panel = useBottomPanel();
  const members = MEMBERS.filter((m) => m.id !== "diff" || onDiffHost);
  // The member shown, if any.
  const shown = !panel.collapsed && members.some((m) => m.id === panel.member) ? panel.member : null;
  const [host, setHost] = useState<HTMLElement | null>(null);

  useEffect(() => {
    onDiffHost?.(host);
  }, [host]);

  // A diff put into the host is what the person asked to see.
  useEffect(() => {
    if (!host || typeof MutationObserver === "undefined") return;
    let had = host.childElementCount > 0;
    const watch = new MutationObserver(() => {
      const has = host.childElementCount > 0;
      if (has && !had) chooseMember("diff");
      had = has;
    });
    watch.observe(host, { childList: true });
    return () => watch.disconnect();
  }, [host]);

  const open = !panel.collapsed;
  return (
    <div className="flex shrink-0 flex-col border-t border-border bg-bg">
      <div className="flex h-6 shrink-0 items-stretch gap-1 bg-surface px-2 text-xs">
        {members.map((m) => (
          <button
            key={m.id}
            aria-pressed={shown === m.id}
            className={`px-2 ${shown === m.id ? "text-fg" : "text-fg-muted hover:text-fg"}`}
            onClick={() => chooseMember(m.id)}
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
      {onDiffHost && (
        <div ref={setHost} hidden={shown !== "diff"} className="h-[38vh] min-h-32 empty:hidden" />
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
