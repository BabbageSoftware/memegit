/**
 * The line above the details of a commit the graph has not loaded, picked from a search of
 * the whole history: it says the commit is older than the commits the graph shows, and
 * offers Load the graph up to this commit. That raises the tab's commit limit for this
 * session just enough to load it (`graph_load_to`; the saved setting does not change), then
 * hands the commit to `onLoaded`, which selects it in the graph once the graph holds it. A
 * commit older than the largest limit allowed (the app's, given with its answer) is never
 * loaded, nor one no longer in the history the graph shows (its branch deleted since the
 * search): the line says which, and the details stay. A load that fails (a commit missing
 * from the repository on the way) is told as any failed command is. The load runs as an
 * operation; leaving the commit ends it (`op_cancel`). `limit` is the graph's limit now (the
 * workspace hands the tab's current one). A graph of another scope than the one the commit was
 * found in closes the line (`onScopeChanged`): its sentence is about that scope's history.
 */
import { useEffect, useRef, useState } from "react";
import { commands, type GraphScope, type RepoId } from "../../ipc/bindings";
import { onGraphProgress } from "../../ipc/events";
import { toCoreError } from "../../ipc/errors";
import { notifyError } from "../oplog/Notice";
import { commitCount } from "./limitText";

/** The button that loads the graph up to the commit. */
export const LOAD_UP_TO = "Load the graph up to this commit";

/** What the line says about a commit older than the `limit` commits the graph shows. */
export function olderThanShown(limit: number): string {
  return `This commit is older than the ${commitCount(limit)} commits the graph shows.`;
}

/** What the line says when the commit is older than `most`, the largest limit allowed (the app's, from its answer). */
export function tooOld(most: number): string {
  return `This commit is older than the ${commitCount(most)} commits the graph can load at most, so it is shown here only.`;
}

/** What the line says when the commit is no longer in the history the graph walks. */
export const NOT_IN_HISTORY = "This commit is no longer in the history the graph shows, so it is shown here only.";

/** What the workspace hands the line. */
type Props = {
  /** The tab whose graph would load the commit. */
  repoId: RepoId;
  /** The commit's full id. */
  oid: string;
  /** The commit limit of the graph now (the workspace hands the tab's current one). */
  limit: number;
  /** The scope the commit was found in. */
  scope: GraphScope;
  /**
   * The graph is of another scope now: the line, about the history of `scope`, would no
   * longer be true, so the owner closes it.
   */
  onScopeChanged: () => void;
  /** The graph now loads the commit: select it there. */
  onLoaded: (oid: string) => void;
};

/** Where the load stands. */
type Stage = "idle" | "loading" | { tooOld: number } | "gone";

/** The line and its button (see the file's header). */
export function OlderCommit({ repoId, oid, limit, scope, onScopeChanged, onLoaded }: Props) {
  const [stage, setStage] = useState<Stage>("idle");
  const op = useRef<string | null>(null);
  const loaded = useRef(onLoaded);
  loaded.current = onLoaded;
  const changed = useRef(onScopeChanged);
  changed.current = onScopeChanged;

  useEffect(() => onGraphProgress(repoId, (p) => p.scope !== scope && changed.current()), [repoId, scope]);

  useEffect(() => {
    setStage("idle");
    return () => {
      if (op.current !== null) void commands.opCancel(op.current).catch(() => {});
      op.current = null;
    };
  }, [repoId, oid]);

  function load() {
    const opId = crypto.randomUUID();
    op.current = opId;
    setStage("loading");
    commands.graphLoadTo(repoId, oid, opId).then(
      (answer) => {
        if (op.current !== opId) return;
        op.current = null;
        if (answer.outcome === "TooOld") return setStage({ tooOld: answer.most });
        if (answer.outcome === "NotInHistory") return setStage("gone");
        setStage("idle");
        loaded.current(oid);
      },
      (e) => {
        if (op.current !== opId) return;
        op.current = null;
        setStage("idle");
        const err = toCoreError(e);
        if (err.kind !== "Cancelled") notifyError(err);
      },
    );
  }

  return (
    <div className="flex shrink-0 flex-col gap-1 border-b border-line px-3 py-2 text-xs text-fg-muted" aria-busy={stage === "loading" || undefined}>
      <p aria-live="polite">{typeof stage === "object" ? tooOld(stage.tooOld) : stage === "gone" ? NOT_IN_HISTORY : olderThanShown(limit)}</p>
      {(stage === "idle" || stage === "loading") && (
        <button
          type="button"
          disabled={stage === "loading"}
          className="self-start rounded border border-border px-2 py-0.5 text-fg hover:bg-raised disabled:text-fg-muted"
          onClick={load}
        >
          {stage === "loading" ? "Loading the graph…" : LOAD_UP_TO}
        </button>
      )}
    </div>
  );
}
