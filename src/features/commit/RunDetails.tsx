/**
 * The selected run, in place of one commit's details: how many commits, and one line for
 * each, newest first (the id's first 7 characters, the summary, the author and the date, as
 * the commit's details show them). No diff and no files. Ids and summaries can be copied.
 * Everything comes from the run as the graph answered it; nothing more is read. The summary
 * and the author go through `oneLine`.
 */
import { useId } from "react";
import { CAPPED, selectedText, type Run } from "../graph/run";
import { oneLine } from "../oplog/text";
import { formatTime } from "./CommitDetails";

/** The details of `run`: its heading (with the cap's sentence when it stopped there) and one line per commit. */
export function RunDetails({ run }: { run: Run }) {
  const heading = useId();
  return (
    <section aria-labelledby={heading} className="flex h-full min-h-0 flex-col">
      <header className="flex shrink-0 flex-col gap-1 border-b border-line bg-raised p-3">
        <h2 id={heading} className="font-semibold text-fg">
          {selectedText(run.commits.length)}
        </h2>
        {run.capped && <p className="text-xs text-fg-muted">{CAPPED}</p>}
      </header>
      <ul className="min-h-0 flex-1 overflow-y-auto">
        {run.commits.map((c) => (
          <li key={c.oid} className="flex flex-col gap-0.5 border-b border-line px-3 py-1.5 text-xs">
            <p className="flex min-w-0 gap-2">
              <span className="shrink-0 select-text font-mono text-fg-muted">{c.oid.slice(0, 7)}</span>
              <span className="min-w-0 select-text truncate text-fg">{oneLine(c.summary)}</span>
            </p>
            <p className="truncate text-fg-muted">
              {oneLine(c.author)} · {formatTime(c.time)}
            </p>
          </li>
        ))}
      </ul>
    </section>
  );
}
