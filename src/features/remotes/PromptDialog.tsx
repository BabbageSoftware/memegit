/**
 * The dialog through which Git and SSH ask the person for a user name, password,
 * passphrase or a yes/no answer (§7.5). Mounted once by the app (`<PromptLayer />`).
 *
 * Which prompts are pending comes from the core: `PromptRequested` adds one,
 * `PromptWithdrawn` removes it (its operation ended or was cancelled), and on mount
 * `prompt_current` lists those raised before the app listened. Both paths are matched by
 * prompt id: an id seen through both is shown once, an id the core no longer lists is
 * closed. One prompt is shown at a time, the oldest first; each is answered once, to its
 * own id.
 *
 * The dialog says who asks (the repository or clone, and the operation, as the core
 * attached them) above Git's own text, which is shown as text with its line breaks.
 *
 * What is typed lives only in the input element: never in React state, never logged.
 * It is read once when sent and the input is emptied on answer, on cancel and on
 * withdrawal (the element is removed). A secret prompt's input is masked, with no
 * autocomplete, autocorrect or spell check, and no "show" toggle: the dialog is for one
 * short answer, and a visible password on screen is the larger risk.
 *
 * Closing the dialog (Escape or "Refuse") answers nothing, so Git's request fails.
 *
 * Layers: this dialog is drawn above the confirmation dialog. While it is shown, the
 * confirmation is inert (see `ConfirmDialog`): it takes no focus and no key, so Enter
 * typed here can never confirm it, and its opening can never move focus out of a
 * password field. Keys typed here act only on this dialog's own form.
 */
import { useEffect, useId, useRef, useSyncExternalStore, type FormEvent, type KeyboardEvent } from "react";
import { commands, events, type PromptContext, type PromptRequest } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { notifyError } from "../oplog/Notice";

// ---- the pending prompts, outside React so the confirmation dialog can see them ----

let pending: PromptRequest[] = [];
/** Ids answered or withdrawn: never shown again, whatever arrives late. */
const finished = new Set<number>();
const listeners = new Set<() => void>();

function publish(next: PromptRequest[]) {
  pending = next;
  for (const l of [...listeners]) l();
}

function add(request: PromptRequest) {
  if (finished.has(request.prompt_id) || pending.some((p) => p.prompt_id === request.prompt_id)) return;
  publish([...pending, request].sort((a, b) => a.prompt_id - b.prompt_id));
}

function finish(promptId: number) {
  finished.add(promptId);
  if (pending.some((p) => p.prompt_id === promptId)) publish(pending.filter((p) => p.prompt_id !== promptId));
}

export function subscribePrompts(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** Whether a prompt is shown now. */
export function promptShown(): boolean {
  return pending.length > 0;
}

/** Tests only. */
export function resetPromptsForTests(): void {
  finished.clear();
  publish([]);
}

/** Sends `answer` (null: refuse) to prompt `promptId`, once. */
function answer(promptId: number, value: string | null) {
  if (finished.has(promptId)) return;
  finish(promptId);
  commands.promptAnswer(promptId, value).then(undefined, (e) => notifyError(toCoreError(e)));
}

// ---- the layer ----

/** Listens for prompts while mounted and shows the oldest pending one. */
export function PromptLayer() {
  const shown = useSyncExternalStore(subscribePrompts, () => pending);

  useEffect(() => {
    let live = true;
    const stops: (() => void)[] = [];
    const started = [
      events.promptRequested.listen(({ payload }) => add(payload as PromptRequest)),
      events.promptWithdrawn.listen(({ payload }) => finish(payload.prompt_id)),
    ];
    Promise.all(started).then(
      (fns) => {
        if (!live) return fns.forEach((f) => f());
        stops.push(...fns);
        // Prompts raised before the listeners were in place. Ones held now that the core
        // no longer lists have been answered or withdrawn meanwhile; ones that arrive
        // while it answers are kept.
        const known = pending.map((p) => p.prompt_id);
        commands.promptCurrent().then(
          (list) => {
            if (!live) return;
            const listed = new Set(list.map((p) => p.prompt_id));
            for (const id of known) if (!listed.has(id)) finish(id);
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

  const front = shown[0];
  if (!front) return null;
  // A new prompt gets a new form, so nothing typed for one can reach another.
  return <PromptDialog key={front.prompt_id} request={front} waiting={shown.length - 1} />;
}

/** What the run that asks is doing, in words: "Fetch in memegit". */
export function describeAsker(context: PromptContext): { operation: string; where: string } {
  const operation =
    context.operation === "OtherGitCommand" ? "A Git command" : context.operation === "Clone" ? "Clone" : context.operation;
  const asker = context.asker;
  if (asker.kind === "Repository") return { operation, where: `in the repository “${asker.name}”` };
  return { operation, where: `of ${asker.address} into a new folder “${asker.folder}”` };
}

type DialogProps = { request: PromptRequest; waiting: number };

/** One prompt. Exported for tests; the app shows it through `PromptLayer`. */
export function PromptDialog({ request, waiting }: DialogProps) {
  const input = useRef<HTMLInputElement>(null);
  const box = useRef<HTMLFormElement>(null);
  const titleId = useId();
  const textId = useId();
  const { operation, where } = describeAsker(request.context);

  useEffect(() => {
    const before = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    input.current?.focus();
    const field = input.current;
    return () => {
      // Whatever was typed goes with the dialog.
      if (field) field.value = "";
      const active = document.activeElement;
      const stranded = !active || active === document.body || (box.current?.contains(active) ?? false);
      if (stranded && before?.isConnected) before.focus();
    };
  }, []);

  function send(e: FormEvent) {
    e.preventDefault();
    const field = input.current;
    if (!field) return;
    const value = field.value;
    field.value = "";
    answer(request.prompt_id, value);
  }

  function refuse() {
    if (input.current) input.current.value = "";
    answer(request.prompt_id, null);
  }

  function onKeyDown(e: KeyboardEvent) {
    // Keys typed here stay here.
    e.stopPropagation();
    if (e.key === "Escape") {
      e.preventDefault();
      refuse();
    } else if (e.key === "Tab") {
      const focusable = [...(box.current?.querySelectorAll<HTMLElement>("input, button") ?? [])];
      const at = focusable.indexOf(document.activeElement as HTMLElement);
      const next = focusable[(at + (e.shiftKey ? -1 : 1) + focusable.length) % focusable.length];
      e.preventDefault();
      next?.focus();
    }
  }

  return (
    <div className="fixed inset-0 z-[60] flex items-center justify-center bg-fg/30 p-6" onMouseDown={(e) => e.target === e.currentTarget && e.preventDefault()}>
      <form
        ref={box}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        aria-describedby={textId}
        data-prompt-dialog=""
        onSubmit={send}
        onKeyDown={onKeyDown}
        className="flex max-h-full w-full max-w-md flex-col gap-3 rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
      >
        <h2 id={titleId} className="font-semibold break-words">
          {operation} {where} asks for {request.secret ? "a secret" : "an answer"}
        </h2>
        <p id={textId} className="max-h-60 min-h-0 overflow-y-auto rounded border border-border bg-surface p-2 font-mono text-xs break-words whitespace-pre-wrap">
          {request.text}
        </p>
        <input
          ref={input}
          type={request.secret ? "password" : "text"}
          aria-label={request.secret ? "Secret answer" : "Answer"}
          autoComplete="off"
          autoCorrect="off"
          autoCapitalize="off"
          spellCheck={false}
          className="rounded border border-border bg-bg px-2 py-1 font-mono text-sm focus-visible:outline-2 focus-visible:outline-accent"
        />
        <p className="text-xs text-fg-muted">
          The text above comes from Git or the server. Refusing answers nothing, so the {operation === "A Git command" ? "command" : operation.toLowerCase()} fails to sign in.
        </p>
        {waiting > 0 && <p className="text-xs text-fg-muted">{waiting} more waiting after this one.</p>}
        <div className="flex justify-end gap-2">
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
        </div>
      </form>
    </div>
  );
}
