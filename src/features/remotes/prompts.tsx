/**
 * The credential prompts' listener and the pending prompts, in the launch chunk: Git and SSH
 * ask through the core at any time, so the app listens from launch (`PromptRequested`,
 * `PromptWithdrawn`, and on mount `prompt_current`), while the dialog itself
 * (`PromptDialog.tsx`, where the rules of the prompts are told) is its own chunk, loaded on
 * first use (`PromptLayer` here). Should its code not load, the prompt is refused, as a
 * closed dialog refuses it, and the failure is told once.
 */
import { useEffect, useSyncExternalStore, type ComponentType } from "react";
import { commands, events, type PromptRequest } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { lazyDialog } from "../layout/lazyDialog";
import { notifyError } from "../oplog/Notice";

// ---- the pending prompts, outside React so the confirmation dialog can see them ----

/** The prompts the layer holds. Never an answer: only the core's requests. */
type Layer = {
  /** Waiting for an answer, oldest first; the first is shown unless `notice` is. */
  pending: PromptRequest[];
  /** A shown prompt that was withdrawn, kept as a notice until the person closes it. */
  notice: PromptRequest | null;
};

/** The pending prompts and the notice now, replaced whole on each change. */
let layer: Layer = { pending: [], notice: null };
/** Ids answered or withdrawn: never shown again, whatever arrives late. */
const finished = new Set<number>();
/** Prompts whose answer is on its way to the core, each with its request; see `answer`. */
const sending = new Map<number, PromptRequest>();
/** The renders following the layer (`subscribePrompts`). */
const listeners = new Set<() => void>();
/** Empties the input of the prompt shown, by id; registered by its dialog. */
export const clearers = new Map<number, () => void>();

/** Holds `next` and tells the listeners. */
function publish(next: Layer) {
  layer = next;
  for (const l of [...listeners]) l();
}

/** Queues `request` by prompt id, unless it was answered or withdrawn or is queued already. */
function add(request: PromptRequest) {
  if (finished.has(request.prompt_id) || layer.pending.some((p) => p.prompt_id === request.prompt_id)) return;
  publish({ ...layer, pending: [...layer.pending, request].sort((a, b) => a.prompt_id - b.prompt_id) });
}

/** The prompt was answered (by the person): it leaves the queue. */
function finish(promptId: number) {
  finished.add(promptId);
  clearers.get(promptId)?.();
  if (layer.pending.some((p) => p.prompt_id === promptId)) {
    publish({ ...layer, pending: layer.pending.filter((p) => p.prompt_id !== promptId) });
  }
}

/** The core no longer wants prompt `promptId`; shown, it becomes the notice. */
function withdraw(promptId: number) {
  sending.delete(promptId);
  if (finished.has(promptId)) return;
  const shown = layer.notice === null && layer.pending[0]?.prompt_id === promptId ? layer.pending[0] : null;
  finished.add(promptId);
  // Emptied before anything else, the field then removed with the dialog's form.
  clearers.get(promptId)?.();
  const pending = layer.pending.filter((p) => p.prompt_id !== promptId);
  if (pending.length !== layer.pending.length || shown) publish({ pending, notice: shown ?? layer.notice });
}

/** The person closed the withdrawn prompt's notice: the next prompt, if any, is shown. */
export function closeNotice() {
  if (layer.notice) publish({ ...layer, notice: null });
}

/** Follows the pending prompts; returns the unsubscriber. */
export function subscribePrompts(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** Tests only. */
export function resetPromptsForTests(): void {
  finished.clear();
  sending.clear();
  clearers.clear();
  publish({ pending: [], notice: null });
}

/**
 * Sends `answer` (null: refuse) to prompt `promptId`, once. When the core did not take it
 * (the call failed) and still lists the prompt as waiting, not withdrawn meanwhile, the
 * prompt is shown again with a new, empty field: the answer itself is not kept.
 */
export function answer(request: PromptRequest, value: string | null) {
  const promptId = request.prompt_id;
  if (finished.has(promptId)) return;
  finish(promptId);
  sending.set(promptId, request);
  commands.promptAnswer(promptId, value).then(
    () => sending.delete(promptId),
    (e) => {
      notifyError(toCoreError(e));
      commands.promptCurrent().then(
        (list) => {
          const again = sending.get(promptId);
          sending.delete(promptId);
          if (again === undefined || !list.some((p) => p.prompt_id === promptId)) return;
          finished.delete(promptId);
          add(again);
        },
        (e2) => {
          sending.delete(promptId);
          notifyError(toCoreError(e2));
        },
      );
    },
  );
}


/** What the prompt dialog is shown with; `onClose` is for a view that cannot show it. */
export type PromptViewProps = { request: PromptRequest; waiting: number; withdrawn?: boolean; onClose: () => void };

/** Listens for prompts while mounted and shows the oldest pending one, or a notice, with `View`. */
export function PromptRequests({ View }: { View: ComponentType<PromptViewProps> }) {
  const shown = useSyncExternalStore(subscribePrompts, () => layer);

  useEffect(() => {
    let live = true;
    const stops: (() => void)[] = [];
    const started = [
      events.promptRequested.listen(({ payload }) => add(payload as PromptRequest)),
      events.promptWithdrawn.listen(({ payload }) => withdraw(payload.prompt_id)),
    ];
    Promise.all(started).then(
      (fns) => {
        if (!live) return fns.forEach((f) => f());
        stops.push(...fns);
        // Prompts raised before the listeners were in place. Ones held now that the core
        // no longer lists have been answered or withdrawn meanwhile; ones that arrive
        // while it answers are kept.
        const known = layer.pending.map((p) => p.prompt_id);
        commands.promptCurrent().then(
          (list) => {
            if (!live) return;
            const listed = new Set(list.map((p) => p.prompt_id));
            for (const id of known) if (!listed.has(id)) withdraw(id);
            list.forEach((p) => add(p as PromptRequest));
          },
          (e) => notifyError(toCoreError(e)),
        );
      },
      (e) => console.error("could not listen to credential prompts", e),
    );
    return () => {
      live = false;
      stops.forEach((s) => s());
    };
  }, []);

  if (shown.notice) return <View key={`notice-${shown.notice.prompt_id}`} request={shown.notice} waiting={shown.pending.length} withdrawn onClose={closeNotice} />;
  const front = shown.pending[0];
  if (!front) return null;
  // A new prompt gets a new form, so nothing typed for one can reach another.
  return <View key={front.prompt_id} request={front} waiting={shown.pending.length - 1} onClose={() => answer(front, null)} />;
}

/** The dialog's view, loaded on first use (`lazyDialog.tsx`). */
const LazyPromptView = lazyDialog<PromptViewProps>(() => import("./PromptDialog").then((m) => m.PromptDialog));

/** The app's prompt layer: the listener here, the dialog in its own chunk. */
export function PromptLayer() {
  return <PromptRequests View={LazyPromptView} />;
}
