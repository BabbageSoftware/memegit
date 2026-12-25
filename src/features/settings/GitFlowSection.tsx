/**
 * The rows of the settings' `Git flow` section, for the active tab's repository: the git
 * flow form (`flow/FlowForm`, shared with the `Set up git flow` dialog) on that repository's
 * workbench, so its writes go through the repository's one write gate.
 *
 * Mounted once per repository (keyed by its id): when the active tab changes or closes,
 * the form for the repository left unmounts and starts no further write. It is drawn again
 * on each of the repository's references reads, and after a save it starts again from the
 * first read that follows, so it shows what the repository now has; a field changed since
 * the save is left as typed.
 */
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { WorkspaceContext } from "../actions/context";
import { FlowForm } from "../flow/FlowForm";

/**
 * The git flow form for `workspace`'s repository; started again after a save once a
 * references read shows it (see the file's comment).
 */
export function GitFlowSection({ workspace }: { workspace: WorkspaceContext }) {
  const bench = workspace.bench;
  const box = useRef<HTMLDivElement>(null);
  const [, setReads] = useState(0);
  // Each start of the form from the repository's settings.
  const [round, setRound] = useState(0);
  // Saved, and the read that shows it not here yet.
  const saved = useRef(false);

  useEffect(() => {
    const watch = bench.watch(() => {
      setReads((n) => n + 1);
      if (saved.current) {
        saved.current = false;
        setRound((r) => r + 1);
      }
      return true;
    });
    return watch.stop;
  }, [bench]);

  // Started again with the focus in the form it replaced: the focus goes to its first field.
  useLayoutEffect(() => {
    if (round === 0) return;
    const active = document.activeElement;
    if (active === null || active === document.body || !active.isConnected) box.current?.querySelector<HTMLElement>("select, input")?.focus();
  }, [round]);

  return (
    <div ref={box}>
      <FlowForm
        key={round}
        bench={bench}
        layout="section"
        // A save with a field changed while it was sent does not start the form again: the change stays.
        onSaved={(edited) => (saved.current = !edited)}
        onEdit={() => (saved.current = false)}
      />
    </div>
  );
}
