/**
 * Clone a repository: an address, a folder chosen with the native dialog
 * (`pick_directory`; the only path the interface handles), then the clone runs with its
 * progress, Cancel and any credential prompt shown app-wide, so this dialog closes as it
 * starts. The core names the new folder from the address, refuses addresses it cannot
 * clone safely (its message is shown as it is), and opens the result in a tab; this then
 * re-reads the tabs. On failure or cancel the core leaves nothing behind.
 *
 * The address is sent with surrounding spaces trimmed and otherwise as typed. Mounted
 * only while open. `Choose from GitHub…` (when connected with the permission) fills the
 * address as typing would. When the clone fails, its notice offers to open this dialog again
 * with the same address and folder (`onRetry`), so nothing has to be typed again.
 */
import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { commands, type RepoInfo } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { ChooseFromGithub } from "../github/ChooseFromGithub";
import { Modal } from "../layout/Modal";
import { notifyError } from "../oplog/Notice";
import { cloneRepo } from "./ops";

/** What the dialog starts with: empty, or what a failed clone was asked for. */
export type CloneRequest = { address: string; dest: string | null };

/** What the clone dialog is opened with. */
type Props = {
  /** Closes the dialog: Cancel, Escape, or as the clone starts. */
  onClose: () => void;
  /** A clone finished and the core opened it in a tab. */
  onCloned: () => void;
  /**
   * What to start with: empty by default; for a retry, the folder and the address with its
   * user part taken out by `withoutPassword` (so no password, or token written as the user
   * name); a query or fragment, and a plain sign-in name outside HTTP(S) and FTP(S), are
   * kept as typed.
   */
  initial?: CloneRequest;
  /** The clone failed and the person asked to try again with `request`. */
  onRetry?: (request: CloneRequest) => void;
};

/**
 * An address split around its user part, read as the core reads it (`user_part` in
 * `crates/core/src/write/remote_address.rs`; both test suites pin the table in
 * `crates/core/tests/fixtures/remote_addresses.json`). The authority is not parsed. An
 * address that begins with `/`, `./`, `../` or `~/`, or is exactly `~` (a local path), or that has no `@`, has no
 * user part (`info` null). Otherwise the user part runs from just after a scheme at the very
 * start (`scheme://`), or from the start, up to the LAST `@`. It is a sign-in name (`name`)
 * only when it is a plain name (`[A-Za-z0-9._-]+`) and the scheme is not HTTP(S) or FTP(S),
 * where a token is often written as the user name; any other user part is dropped whole.
 */
function splitUserInfo(address: string): { head: string; info: string | null; tail: string; name: boolean } {
  const at = address.lastIndexOf("@");
  if (at < 0 || address === "~" || /^(\/|\.\/|\.\.\/|~\/)/.test(address)) return { head: address, info: null, tail: "", name: false };
  const head = /^[A-Za-z][A-Za-z0-9+.-]*:\/\//.exec(address)?.[0] ?? "";
  const info = address.slice(head.length, at);
  const name = /^[A-Za-z0-9._-]+$/.test(info) && !/^(https?|ftps?):\/\/$/i.test(head);
  return { head, info, tail: address.slice(at + 1), name };
}

/**
 * What the address carries before the last `@` of an `http(s)://` address, if anything: a
 * password when that part holds a `:`, a user name only when it is not empty and holds no
 * `/`, `?` or `#` (`https://host/a@b` has an `@` in its path, not a user name: no hint).
 */
export function userInfoShape(address: string): "none" | "user" | "password" {
  if (!/^https?:\/\//i.test(address)) return "none";
  const { info } = splitUserInfo(address);
  if (info === null) return "none";
  if (info.includes(":")) return "password";
  return info === "" || /[/?#]/.test(info) ? "none" : "user";
}

/**
 * `address` with its user part taken out whole, the scheme and everything after the last `@`
 * kept, so a retry never shows or holds a password or a token written in the user part. A
 * query and a fragment are kept as typed (unlike the core's `cut`), and so are a plain
 * sign-in name (outside HTTP(S) and FTP(S)) and a local path.
 */
export function withoutPassword(address: string): string {
  const { head, info, tail, name } = splitUserInfo(address);
  return info === null || name ? address : head + tail;
}

/**
 * Starts the clone, made outside the dialog: the address typed (it may hold a password) is
 * handed to the clone and held by nothing here once it settles; what waits on the clone
 * holds only `onCloned`.
 */
function startClone(url: string, dest: string, retry: (() => void) | undefined, onCloned: () => void): void {
  void cloneRepo(url, dest, retry).then(clonedThen(onCloned));
}

/** What follows a clone, holding only `onCloned`: it runs when the core opened the clone. */
function clonedThen(onCloned: () => void): (info: RepoInfo | null) => void {
  return (info) => {
    if (info) onCloned();
  };
}

/** The retry, made outside the dialog so that it holds only what it is given. */
function retryWith(onRetry: (request: CloneRequest) => void, request: CloneRequest): () => void {
  return () => onRetry(request);
}

/**
 * The dialog itself. The address typed lives in its state until the dialog closes, as the
 * clone starts; a retry is given it through `withoutPassword` (user part out, query and
 * fragment kept).
 */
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
    startClone(url, dest, onRetry && retryWith(onRetry, { address: withoutPassword(url), dest }), onCloned);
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
        <div className="flex items-end gap-2">
        <label className="flex min-w-0 flex-1 flex-col gap-1">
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
        <ChooseFromGithub field={() => input.current} onPick={setAddress} />
        </div>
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
          <span className="min-w-0 flex-1 truncate font-mono text-xs select-text" title={dest ?? undefined}>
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
