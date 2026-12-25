/**
 * The active tab's references, the read the status bar shows (and the toolbar's head line
 * until the workspace's own read arrives). Nothing is read here: the workspace reads them
 * when its tab is shown and on each change to them, and gives each read it takes
 * (`take`), so one read serves the workspace, the header and the status bar. A read for a
 * tab that is no longer the active one is not kept.
 */
import { useCallback, useState } from "react";
import type { Refs_Serialize, RepoId } from "../../ipc/bindings";

export type ActiveRefs = { id: RepoId; refs: Refs_Serialize };

export function useActiveRefs(activeId: RepoId | null): { refs: ActiveRefs | null; take: (id: RepoId, refs: Refs_Serialize) => void } {
  const [now, setNow] = useState<ActiveRefs | null>(null);
  const take = useCallback((id: RepoId, refs: Refs_Serialize) => setNow({ id, refs }), []);
  return { refs: now !== null && now.id === activeId ? now : null, take };
}
