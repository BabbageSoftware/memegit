/**
 * Clone a repository: an address, a folder chosen with the native dialog
 * (`pick_directory`; the only path the interface handles), then the clone runs with its
 * progress, Cancel and any credential prompt shown app-wide, so this dialog closes as it
 * starts. The core names the new folder from the address, refuses addresses it cannot
 * clone safely (its message is shown as it is), and opens the result in a tab; this then
 * re-reads the tabs. On failure or cancel the core leaves nothing behind.
 *
 * The address is sent with surrounding spaces trimmed and otherwise as typed. Mounted
 * only while open. When the clone fails, its notice offers to open this dialog again
 * with the same address and folder (`onRetry`), so nothing has to be typed again.
 */
import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { commands } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { Modal } from "../layout/Modal";
import { notifyError } from "../oplog/Notice";
import { cloneRepo } from "./ops";

/** What the dialog starts with: empty, or what a failed clone was asked for. */
export type CloneRequest = { address: string; dest: string | null };

type Props = {
  onClose: () => void;
  /** A clone finished and the core opened it in a tab. */
  onCloned: () => void;
  initial?: CloneRequest;
  /** The clone failed and the person asked to try again with `request`. */
  onRetry?: (request: CloneRequest) => void;
};

/** What the address carries before the `@` of an `http(s)://` authority, if anything. */
export function userInfoShape(address: string): "none" | "user" | "password" {
  const m = /^https?:\/\/([^/]*)@/i.exec(address.trim());
  if (!m) return "none";
  return m[1].includes(":") ? "password" : "user";
}

/**
 * `address` with the password of an `http(s)://user:password@` authority taken out (the
 * user name and the rest kept), so a retry never shows or holds it.
 */
export function withoutPassword(address: string): string {
  return address.replace(/^(\s*https?:\/\/)([^/@]*)@/i, (whole, scheme: string, info: string) => {
    const colon = info.indexOf(":");
    if (colon < 0) return whole;
    const user = info.slice(0, colon);
    return user === "" ? scheme : `${scheme}${user}@`;
  });
}

/** The retry, made outside the dialog so that it holds only what it is given. */
function retryWith(onRetry: (request: CloneRequest) => void, request: CloneRequest): () => void {
  return () => onRetry(request);
}

export function CloneDialog({ onClose, onCloned, initial, onRetry }: Props) {
  const [address, setAddress] = useState(initial?.address ?? "");
  const [dest, setDest] = useState<string | null>(initial?.dest ?? null);
  const [picking, setPicking] = useState(false);
  const input = useRef<HTMLInputElement>(null);
  const alive = useRef(true);
  const titleId = useId();
  const hintId = useId();

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  const url = address.trim();
  const shape = userInfoShape(url);

  function pick() {
    setPicking(true);
    commands.pickDirectory().then(
      (chosen) => {
        if (!alive.current) return;
        setPicking(false);
        if (chosen !== null) setDest(chosen);
      },
      (e) => {
        if (alive.current) setPicking(false);
        notifyError(toCoreError(e));
      },
    );
  }

  function submit(e: FormEvent) {
    e.preventDefault();
    if (url === "" || dest === null) return;
    onClose();
    cloneRepo(url, dest, onRetry && retryWith(onRetry, { address: withoutPassword(address), dest })).then((info) => {
      if (info) onCloned();
    });
  }

  return (
    <Modal rank="dialog" initialFocus={() => input.current} onEscape={onClose}>
      {() => (
      <form
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        onSubmit={submit}
        className="flex max-h-full w-full overflow-y-auto max-w-md flex-col gap-3 rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
      >
        <h2 id={titleId} className="font-semibold">
          Clone a repository
        </h2>
        <label className="flex flex-col gap-1">
          <span className="text-xs text-fg-muted">Address (https://, ssh://, git://, file:// or user@host:path)</span>
          <input
            ref={input}
            value={address}
            spellCheck={false}
            autoCapitalize="off"
            autoCorrect="off"
            autoComplete="off"
            aria-describedby={shape === "none" ? undefined : hintId}
            onChange={(e) => setAddress(e.target.value)}
            className="rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent"
          />
        </label>
        {shape !== "none" && (
          <p id={hintId} className="text-xs text-fg-muted">
            {shape === "password"
              ? "This address holds a password. It will not be used or saved: Git asks for it when it is needed. "
              : ""}
            The user name in this address is kept in the new repository’s settings (its remote “origin”). If it is a
            token, take it out of the address: Git will ask for it instead.
          </p>
        )}
        <div className="flex items-center gap-2">
          <button type="button" className="rounded border border-border px-3 py-1 hover:bg-surface disabled:opacity-50" disabled={picking} onClick={pick}>
            Choose folder…
          </button>
          <span className="min-w-0 flex-1 truncate font-mono text-xs" title={dest ?? undefined}>
            {dest ?? "No folder chosen"}
          </span>
        </div>
        {dest !== null && (
          <p className="text-xs text-fg-muted">
            The clone goes into a new folder inside {dest}, named after the repository in the address (for example,
            …/team/app.git becomes “app”). That folder must not exist yet, or must be empty.
          </p>
        )}
        <div className="flex justify-end gap-2">
          <button type="button" className="rounded border border-border px-3 py-1 hover:bg-surface" onClick={onClose}>
            Cancel
          </button>
          <button
            type="submit"
            disabled={url === "" || dest === null}
            className="rounded border border-accent bg-accent px-3 py-1 font-semibold text-bg hover:opacity-90 disabled:opacity-50"
          >
            Clone
          </button>
        </div>
      </form>
      )}
    </Modal>
  );
}
