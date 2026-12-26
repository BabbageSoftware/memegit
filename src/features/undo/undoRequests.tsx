/**
 * The undo dialog's listener, in the launch chunk: Cmd+Z, the operation log's Undo button
 * and the palette open the dialog through `requestUndo`; a request for a repository that is
 * not the active one opens nothing, and a second one while a plan is being read or the dialog
 * is open does nothing. A request while a write of the repository runs opens nothing and asks
 * nothing: one information notice says which write to wait for (`notifyBusy`), as for every
 * route with no control to disable (the palette's Undo and the log's Undo button are
 * disabled meanwhile). It reads the plan (`undo_plan`) and shows the dialog (`UndoDialog.tsx`,
 * its own chunk in the app: see `UndoLayer`).
 *
 * The dialog belongs to the repository it showed: when the active repository changes it
 * closes, and a plan that answers after the change is not shown.
 */
import { useEffect, useRef, useState, type ComponentType } from "react";
import { commands, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { notifyBusy } from "../layout/gatedWrite";
import { lazyDialog } from "../layout/lazyDialog";
import { writeInFlight } from "../layout/writeGate";
import { notifyError } from "../oplog/Notice";
import { onUndoRequest, type UndoPlan } from "../steps/store";

/**
 * What the dialog is shown with: `id`, the repository; `plan`, the core's plan; `onClose`,
 * closes it; `onReplan`, shows a fresh plan in its place (a new dialog).
 */
export type UndoViewProps = { id: RepoId; plan: UndoPlan; onClose: () => void; onReplan: (plan: UndoPlan) => void };

/** The plan shown, with its repository. */
type Shown = { id: RepoId; plan: UndoPlan };

/**
 * Listens for undo requests while mounted and shows `View` for the plan the core reads.
 * `activeId` is the active tab's repository (requests for any other open nothing); `View`
 * is the dialog drawn. The plan read writes nothing; a failed read is a notice.
 */
export function UndoRequests({ activeId, View }: { activeId: RepoId | null; View: ComponentType<UndoViewProps> }) {
  const [shown, setShown] = useState<Shown | null>(null);
  const active = useRef(activeId);
  active.current = activeId;
  const open = useRef(shown);
  open.current = shown;
  // The number of the plan read whose answer may still open the dialog; null when none.
  const asking = useRef<number | null>(null);
  const reads = useRef(0);

  useEffect(
    () =>
      onUndoRequest((id) => {
        if (id !== active.current || asking.current !== null || open.current !== null) return;
        // An undo is a write: while another runs it is not offered, and nothing is queued.
        if (writeInFlight(id) !== null) return notifyBusy(id);
        const n = ++reads.current;
        asking.current = n;
        commands.undoPlan(id).then(
          (plan) => {
            if (asking.current !== n) return;
            asking.current = null;
            if (active.current !== id) return;
            const next = { id, plan };
            open.current = next;
            setShown(next);
          },
          (e) => {
            if (asking.current === n) asking.current = null;
            notifyError(toCoreError(e));
          },
        );
      }),
    [],
  );

  // Another repository is active: what was shown or asked for is not its.
  useEffect(() => {
    asking.current = null;
    open.current = null;
    setShown(null);
  }, [activeId]);

  if (!shown) return null;
  const close = () =>
    setShown((now) => {
      if (now !== shown) return now;
      open.current = null;
      return null;
    });
  // A fresh plan in place of the shown one: a new dialog for it.
  const replan = (plan: UndoPlan) =>
    setShown((now) => {
      if (now !== shown) return now;
      reads.current++;
      const next = { id: shown.id, plan };
      open.current = next;
      return next;
    });
  return <View key={reads.current} id={shown.id} plan={shown.plan} onClose={close} onReplan={replan} />;
}

/** The dialog's view, loaded on first use (`lazyDialog.tsx`). */
const LazyUndoView = lazyDialog(() => import("./UndoDialog").then((m) => m.UndoView));

/** The app's undo dialog: the listener here, the view in its own chunk. */
export function UndoLayer({ activeId }: { activeId: RepoId | null }) {
  return <UndoRequests activeId={activeId} View={LazyUndoView} />;
}
