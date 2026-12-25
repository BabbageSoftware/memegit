/**
 * The dialog through which Git and SSH ask the person for a user name, password,
 * passphrase or a yes/no answer (§7.5). Mounted once by the app (`<PromptLayer />`).
 *
 * Which prompts are pending comes from the core: `PromptRequested` adds one,
 * `PromptWithdrawn` removes it (its operation ended or was cancelled), and on mount
 * `prompt_current` lists those raised before the app listened. Both paths are matched by
 * prompt id: an id seen through both is shown once, an id the core no longer lists is
 * closed. One prompt is shown at a time, the oldest first; each is answered once, to its
 * own id. An answer the core did not take (the call failed) brings the prompt back, with
 * an empty field, if the core still lists it.
 *
 * The dialog says who asks (the repository or clone, and the operation, as the core
 * attached them) above Git's own text, which is shown as text with its line breaks. Each
 * value is isolated (`<bdi>`) and the title and text scroll within bounds, so the input
 * and the buttons always stay in view.
 *
 * What is typed lives only in the input element: never in React state, never logged.
 * It is read once when sent, and the input is emptied on answer, on refusal and, first
 * of all, on withdrawal. A secret prompt's input is masked, with no autocomplete,
 * autocorrect or spell check, and no "show" toggle: the dialog is for one short answer,
 * and a visible password on screen is the larger risk.
 *
 * Closing the dialog (Escape or "Refuse") answers nothing, so Git's request fails.
 *
 * Withdrawn while shown (its operation ended, was cancelled or timed out), the dialog
 * does not vanish under the person's fingers: its input is emptied and removed, and it
 * stays in place as a notice ("… no longer needs this. Nothing was sent.") with one
 * Close button, which has the focus. Every key is swallowed. The keyboard closes it
 * (Enter, Space or Escape) only after a quiet moment, `KEYBOARD_CLOSE_QUIET_MS` with no
 * key pressed since the notice appeared or since the last key: someone still typing a
 * passphrase with spaces would otherwise close it with a Space and type the rest into
 * the next prompt. A pointer click on Close closes it at once. Only the person closes
 * it; a prompt queued behind it
 * is shown after that, with an empty field. When the notice closes, focus is left on the
 * page, never put into a text field. A prompt that closes without the person's answer
 * (withdrawn, or no longer listed by the core) gives focus back to the control that had
 * it before only if that control is not editable. After the person's own Send or
 * Refuse, focus goes back to that control even if it is editable: they finished typing
 * and pressed Enter, which the dialog consumed.
 *
 * Layers: this dialog is the top rank of the layer stack (`layout/Modal`), above the
 * confirmation and every dialog. While it is shown everything else is inert: it takes no
 * focus and no key, so Enter typed here can never confirm anything below, and nothing
 * opening below can move focus out of a password field. Keys typed here act only on
 * this dialog's own form; the notice's keys are taken at document level, so the quiet
 * moment counts every key wherever focus is.
 *
 * Send does nothing until the prompt has been shown for `ARMING_MS`: a prompt that
 * comes up while the person is typing elsewhere (a sudo password in the terminal, a
 * commit message) takes focus, and the rest of what they type plus Enter must never be
 * sent as a credential. Such an early Send empties the field instead. A held Enter or
 * Escape (the key's auto-repeat) neither sends nor refuses, at any time: only a fresh
 * press answers.
 */
import { useEffect, useId, useRef, useSyncExternalStore, type FormEvent, type ReactNode } from "react";
import { commands, events, type PromptContext, type PromptRequest } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { appContext } from "../actions/context";
import { Modal } from "../layout/Modal";
import { notifyError } from "../oplog/Notice";
import { oneLine } from "../oplog/text";

// ---- the pending prompts, outside React so the confirmation dialog can see them ----

type Layer = {
  /** Waiting for an answer, oldest first; the first is shown unless `notice` is. */
  pending: PromptRequest[];
  /** A shown prompt that was withdrawn, kept as a notice until the person closes it. */
  notice: PromptRequest | null;
};

let layer: Layer = { pending: [], notice: null };
/** Ids answered or withdrawn: never shown again, whatever arrives late. */
const finished = new Set<number>();
/** Prompts whose answer is on its way to the core, each with its request; see `answer`. */
const sending = new Map<number, PromptRequest>();
const listeners = new Set<() => void>();
/** Empties the input of the prompt shown, by id; registered by its dialog. */
const clearers = new Map<number, () => void>();

function publish(next: Layer) {
  layer = next;
  for (const l of [...listeners]) l();
}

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

/**
 * How long no key must be pressed before the keyboard may close a withdrawn prompt's
 * notice: longer than the gap between keys of someone typing, so the rest of a
 * passphrase typed through a withdrawal (spaces and Enter included) never closes it.
 */
export const KEYBOARD_CLOSE_QUIET_MS = 1000;

function closeNotice() {
  if (layer.notice) publish({ ...layer, notice: null });
}

export function subscribePrompts(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** Whether a prompt (or a withdrawn prompt's notice) is shown now. */
export function promptShown(): boolean {
  return layer.pending.length > 0 || layer.notice !== null;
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
function answer(request: PromptRequest, value: string | null) {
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

// ---- the layer ----

/** Listens for prompts while mounted and shows the oldest pending one, or a notice. */
export function PromptLayer() {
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

  if (shown.notice) return <PromptDialog key={`notice-${shown.notice.prompt_id}`} request={shown.notice} waiting={shown.pending.length} withdrawn />;
  const front = shown.pending[0];
  if (!front) return null;
  // A new prompt gets a new form, so nothing typed for one can reach another.
  return <PromptDialog key={front.prompt_id} request={front} waiting={shown.pending.length - 1} />;
}

/** The operation that asks, in words: "Fetch", "Clone", "A Git command". */
export function operationName(context: PromptContext): string {
  return context.operation === "OtherGitCommand" ? "A Git command" : context.operation;
}

/**
 * The folder of open repository `id`, on one line, when another tab shows the same name
 * `name`; null when the name alone tells which (or the tabs are not known).
 */
function folderWhenShared(id: number, name: string): string | null {
  const tabs = appContext()?.tabs ?? [];
  if (!tabs.some((t) => t.id !== id && t.name === name)) return null;
  const path = tabs.find((t) => t.id === id)?.path;
  return path === undefined ? null : oneLine(path);
}

/**
 * Who asks, each value isolated: "Fetch in the repository “app”", with "at FOLDER" when
 * another tab has the same name.
 */
function asker(context: PromptContext): ReactNode {
  const a = context.asker;
  const operation = operationName(context);
  if (a.kind === "Repository") {
    const folder = folderWhenShared(a.id, a.name);
    return (
      <>
        {operation} in the repository “<bdi>{a.name}</bdi>”
        {folder !== null && (
          <>
            {" "}
            at <bdi>{folder}</bdi>
          </>
        )}
      </>
    );
  }
  return (
    <>
      {operation} of <bdi>{a.address}</bdi> into a new folder “<bdi>{a.folder}</bdi>”
    </>
  );
}

type DialogProps = { request: PromptRequest; waiting: number; withdrawn?: boolean };

/** One prompt, or its notice once withdrawn. Exported for tests; shown through `PromptLayer`. */
export function PromptDialog({ request, waiting, withdrawn = false }: DialogProps) {
  const input = useRef<HTMLInputElement>(null);
  const close = useRef<HTMLButtonElement>(null);
  // How the dialog ended: by the person's own Send or Refuse, or not.
  const answered = useRef(false);
  // When the notice appeared or a key was last pressed on it.
  const lastKey = useRef(Date.now());
  const titleId = useId();
  const textId = useId();
  const operation = operationName(request.context);

  useEffect(() => {
    const field = input.current;
    if (field) clearers.set(request.prompt_id, () => (field.value = ""));
    return () => {
      // Whatever was typed goes with the dialog.
      if (field) field.value = "";
      clearers.delete(request.prompt_id);
    };
  }, []);

  function send(e: FormEvent, armed: boolean) {
    e.preventDefault();
    const field = input.current;
    if (withdrawn || !field) return;
    if (!armed) {
      // Too soon after it appeared: what is in the field was meant for something else.
      field.value = "";
      return;
    }
    const value = field.value;
    field.value = "";
    answered.current = true;
    answer(request, value);
  }

  function refuse() {
    if (input.current) input.current.value = "";
    answered.current = true;
    answer(request, null);
  }

  /**
   * The notice swallows every key; Enter, Space or Escape close it only after a quiet moment.
   * On a prompt, a held Enter or Escape (auto-repeat) neither sends nor refuses: the key was
   * pressed for something else, such as the notice it closed.
   */
  function noticeKey(e: KeyboardEvent): boolean {
    if (!withdrawn) {
      if (!e.repeat || (e.key !== "Enter" && e.key !== "Escape")) return false;
      e.preventDefault();
      e.stopPropagation();
      return true;
    }
    e.preventDefault();
    e.stopPropagation();
    const now = Date.now();
    const quiet = now - lastKey.current >= KEYBOARD_CLOSE_QUIET_MS;
    lastKey.current = now;
    if (quiet && (e.key === "Enter" || e.key === " " || e.key === "Escape")) closeNotice();
    return true;
  }

  return (
    <Modal
      rank="prompt"
      initialFocus={() => (withdrawn ? close.current : input.current)}
      onEscape={refuse}
      onKey={noticeKey}
      // After the person's own Send or Refuse, focus goes back even into a text field.
      mayReturnToEditable={() => answered.current}
    >
      {({ armed }) => (
      <form
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={textId}
        data-prompt-dialog=""
        onSubmit={(e) => send(e, armed())}
        // Keys typed here stay here.
        onKeyDown={(e) => e.stopPropagation()}
        onKeyUp={(e) => {
          // A Space released on Close would click it: the keyboard closes only through onKeyDown.
          if (withdrawn) e.preventDefault();
        }}
        className="flex max-h-full w-full max-w-md flex-col gap-3 rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
      >
        <h2 id={titleId} className="max-h-24 min-h-0 shrink overflow-y-auto font-semibold break-words">
          {asker(request.context)} {withdrawn ? "no longer needs this." : `asks for ${request.secret ? "a secret" : "an answer"}`}
        </h2>
        {withdrawn ? (
          <p id={textId} aria-live="polite" className="shrink-0">
            Nothing was sent. {operation === "A Git command" ? "The command" : `The ${operation.toLowerCase()}`} ended or was
            cancelled before an answer.
          </p>
        ) : null}
        {withdrawn && <p className="shrink-0 text-xs text-fg-muted">Stop typing to close this with the keyboard.</p>}
        {withdrawn ? null : (
          <p id={textId} className="max-h-60 min-h-0 shrink select-text overflow-y-auto rounded border border-border bg-surface p-2 font-mono text-xs break-words whitespace-pre-wrap">
            <bdi>{request.text}</bdi>
          </p>
        )}
        {!withdrawn && (
          <input
            ref={input}
            type={request.secret ? "password" : "text"}
            aria-label={request.secret ? "Secret answer" : "Answer"}
            autoComplete="off"
            autoCorrect="off"
            autoCapitalize="off"
            spellCheck={false}
            className="shrink-0 rounded border border-border bg-bg px-2 py-1 font-mono text-sm focus-visible:outline-2 focus-visible:outline-accent"
          />
        )}
        {!withdrawn && (
          <p className="shrink-0 text-xs text-fg-muted">
            The text above comes from Git or the server. Refusing answers nothing, so the{" "}
            {operation === "A Git command" ? "command" : operation.toLowerCase()} fails to sign in.
          </p>
        )}
        {waiting > 0 && <p className="shrink-0 text-xs text-fg-muted">{waiting} more waiting after this one.</p>}
        <div className="flex shrink-0 justify-end gap-2">
          {withdrawn ? (
            <button
              ref={close}
              type="button"
              className="rounded border border-border px-3 py-1 hover:bg-surface focus-visible:outline-2 focus-visible:outline-accent"
              onClick={(e) => {
                // A click the keyboard made (detail 0) goes through the quiet moment instead.
                if (e.detail > 0) closeNotice();
              }}
            >
              Close
            </button>
          ) : (
            <>
              <button
                type="button"
                className="rounded border border-border px-3 py-1 hover:bg-surface focus-visible:outline-2 focus-visible:outline-accent"
                onClick={refuse}
              >
                Refuse
              </button>
              <button
                type="submit"
                className="rounded border border-accent bg-accent px-3 py-1 font-semibold text-bg hover:opacity-90 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
              >
                Send
              </button>
            </>
          )}
        </div>
      </form>
      )}
    </Modal>
  );
}
