/**
 * One open repository's window (§7.8): references on the left, the commit graph in the
 * centre, on the right the selected commit's details or, when no commit is selected,
 * the working changes, and the chosen file's diff in a panel along the bottom while one
 * is open. The side panes are resizable.
 */
import { useEffect, useRef, useState, type PointerEvent } from "react";
import { commands, type RepoId } from "../../ipc/bindings";
import { onRepoChanged, onRepoGone } from "../../ipc/events";
import { onScrollMeasured, runDiffScript } from "../../measure/measure";
import { ChangesPanel } from "../changes/ChangesPanel";
import { CommitDetails } from "../commit/CommitDetails";
import { GraphCanvas, type GraphHandle } from "../graph/GraphCanvas";
import { RefsPanel, type RefsHandle } from "../refs/RefsPanel";

const MIN_PANE = 140;
const MAX_PANE = 560;

type Props = {
  repoId: RepoId;
  onError: (e: unknown) => void;
};

export function Workspace({ repoId, onError }: Props) {
  const [selectedOid, setSelectedOid] = useState<string | null>(null);
  const [left, setLeft] = useState(220);
  const [right, setRight] = useState(320);
  // Refresh entry points for the "repository changed" event of a later task.
  const refs = useRef<RefsHandle>(null);
  const graph = useRef<GraphHandle>(null);
  // Whether the folder is gone, as the core says: asked on every mount, since the
  // `RepoGone` event comes only once and this view is remounted on each tab switch.
  // Nothing else is asked for until the answer is in.
  const [gone, setGone] = useState<boolean | null>(null);
  // The bottom panel the commit details put the diff in; hidden while it is empty.
  const [diffHost, setDiffHost] = useState<HTMLElement | null>(null);

  useEffect(() => {
    let current = true;
    commands.repoGone(repoId).then(
      (g) => current && setGone((was) => was || g),
      (e) => current && onError(e),
    );
    return () => {
      current = false;
    };
  }, [repoId]);

  useEffect(() => {
    // The graph follows reference changes by itself: the core replaces it and its
    // progress events carry the new generation.
    const stops = [
      onRepoChanged(repoId, (scopes) => {
        if (scopes.includes("Refs")) refs.current?.refresh();
      }),
      onRepoGone(repoId, () => setGone(true)),
    ];
    return () => stops.forEach((stop) => stop());
  }, [repoId]);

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
   * finds it, and changes nothing if the commit is not in the graph.
   */
  function jump(oid: string) {
    graph.current?.reveal(oid);
  }

  if (gone === null) return <div className="min-h-0 flex-1" />;
  if (gone) {
    // The panes are gone with their requests; the tab can still be closed.
    return (
      <div role="status" className="flex min-h-0 flex-1 items-center justify-center p-8 text-sm text-fg-muted">
        This repository is no longer available.
      </div>
    );
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      <div className="flex min-h-0 flex-1">
        <aside style={{ width: left }} className="shrink-0 bg-surface">
          <RefsPanel ref={refs} repoId={repoId} onJump={jump} onError={onError} />
        </aside>
        <Resizer label="Resize references" value={left} onChange={setLeft} />
        <section aria-label="History" className="flex min-w-0 flex-1 flex-col">
          <GraphCanvas
            ref={graph}
            repoId={repoId}
            selectedOid={selectedOid}
            onSelect={setSelectedOid}
            onError={onError}
          />
        </section>
        <Resizer label="Resize details" value={right} onChange={setRight} invert />
        <aside
          aria-label={selectedOid ? "Commit details" : "Working changes"}
          style={{ width: right }}
          className="flex shrink-0 flex-col bg-surface"
        >
          {selectedOid ? (
            <>
              <button
                className="shrink-0 border-b border-border px-3 py-1 text-left text-xs text-fg-muted hover:bg-bg hover:text-fg"
                onClick={() => setSelectedOid(null)}
              >
                ← Working changes
              </button>
              <div className="min-h-0 flex-1">
                <CommitDetails repoId={repoId} oid={selectedOid} onError={onError} diffHost={diffHost} />
              </div>
            </>
          ) : (
            <ChangesPanel repoId={repoId} diffHost={diffHost} />
          )}
        </aside>
      </div>
      {/* The diff panel: filled by the commit details while a diff is open. */}
      <div ref={setDiffHost} className="h-2/5 min-h-32 shrink-0 border-t border-border bg-bg empty:hidden" />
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

/** A draggable divider between panes; Left and Right arrows also move it. */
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
      className="w-1 shrink-0 cursor-col-resize border-x border-transparent bg-border outline-none hover:bg-accent focus-visible:bg-accent"
      onPointerDown={(e: PointerEvent<HTMLDivElement>) => {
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
