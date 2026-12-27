/**
 * The line above the details of a commit the graph has not loaded, picked from a search of
 * the whole history: it says the commit is older than the commits the graph shows, and
 * offers Load the graph up to this commit. That raises the tab's commit limit for this
 * session just enough to load it (`graph_load_to`; the saved setting does not change), then
 * hands the commit to `onLoaded`, which selects it in the graph once the graph holds it. A
 * commit older than the largest limit allowed is never loaded: the line says so and the
 * details stay. The load runs as an operation; leaving the commit ends it (`op_cancel`).
 */
import { useEffect, useRef, useState } from "react";
import { commands, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { notifyError } from "../oplog/Notice";
import { commitCount } from "./limitText";

/** The largest commit limit the settings allow: the graph never loads more. */
export const MOST_COMMITS = 100_000;

/** The button that loads the graph up to the commit. */
export const LOAD_UP_TO = "Load the graph up to this commit";

/** What the line says about a commit older than the `limit` commits the graph shows. */
export function olderThanShown(limit: number): string {
  return `This commit is older than the ${commitCount(limit)} commits the graph shows.`;
}

/** What the line says when the commit is older than the largest limit allowed. */
export const TOO_OLD = `This commit is older than the ${commitCount(MOST_COMMITS)} commits the graph can load at most, so it is shown here only.`;

/** What the workspace hands the line. */
type Props = {
  /** The tab whose graph would load the commit. */
  repoId: RepoId;
  /** The commit's full id. */
  oid: string;
  /** The commit limit the graph was built with when the commit was picked. */
  limit: number;
  /** The graph now loads the commit: select it there. */
  onLoaded: (oid: string) => void;
};

/** Where the load stands. */
type Stage = "idle" | "loading" | "tooOld";

/** The line and its button (see the file's header). */
export function OlderCommit({ repoId, oid, limit, onLoaded }: Props) {
  const [stage, setStage] = useState<Stage>("idle");
  const op = useRef<string | null>(null);
  const loaded = useRef(onLoaded);
  loaded.current = onLoaded;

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
        if (answer.too_old) return setStage("tooOld");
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
      <p aria-live="polite">{stage === "tooOld" ? TOO_OLD : olderThanShown(limit)}</p>
      {stage !== "tooOld" && (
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
