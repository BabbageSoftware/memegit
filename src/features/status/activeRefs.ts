/**
 * The active tab's references, the read the status bar shows (and the toolbar's head line
 * until the workspace's own read arrives): read when the active tab changes and again on
 * each change to its references. Only the newest answer is kept, and only for the tab it
 * was asked for.
 */
import { useEffect, useRef, useState } from "react";
import { commands, type Refs_Serialize, type RepoId } from "../../ipc/bindings";
import { onRepoChanged } from "../../ipc/events";

export function useActiveRefs(
  activeId: RepoId | null,
  report: (e: unknown) => void,
): { id: RepoId; refs: Refs_Serialize } | null {
  const [now, setNow] = useState<{ id: RepoId; refs: Refs_Serialize } | null>(null);
  const request = useRef(0);
  // The latest `report`, so a new function each render does not read again.
  const reportNow = useRef(report);
  reportNow.current = report;
  useEffect(() => {
    request.current++;
    setNow(null);
    if (activeId === null) return;
    const id = activeId;
    const read = () => {
      const asked = ++request.current;
      commands.refsList(id).then(
        (refs) => asked === request.current && setNow({ id, refs }),
        (e) => asked === request.current && reportNow.current(e),
      );
    };
    read();
    const stop = onRepoChanged(id, (scopes) => {
      if (scopes.includes("Refs")) read();
    });
    return () => {
      // An answer still on its way is for a tab no longer asked about.
      request.current++;
      stop();
    };
  }, [activeId]);
  return now;
}
