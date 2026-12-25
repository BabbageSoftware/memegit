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

type Props = {
  onClose: () => void;
  /** A clone finished and the core opened it in a tab. */
  onCloned: () => void;
  initial?: CloneRequest;
  /** The clone failed and the person asked to try again with `request`. */
  onRetry?: (request: CloneRequest) => void;
};

/**
 * An address split around its user part. After `scheme://`, the authority runs to the first
 * `/`, `?` or `#`, as a URL parser reads it, and its user part ends at the LAST `@` in it (a
 * password may hold `@`). Where that reading and another disagree, the one that hides more
 * wins: an authority with no `@` but a `:` followed by something that is not a port (1 to 5
 * digits), with an `@` later in the address, is not a host and port but a user part whose
 * password holds `/`, `?` or `#`: everything up to the address's last `@` is the user part
 * (`unsure`: it is dropped whole). With no `:` in the authority, an `@` before the first `/`
 * that ends a part holding a `:` (`https://h?x:y@host/x`) ends a user part too, as the core's
 * older reading takes it, and that part is dropped whole (`unsure`); an `@` in a query with no
 * `/` after it (`https://host?q=u:p@x`) is not. Otherwise an `@` after a host (or a host and
 * numeric port) is not the user part's. Without `scheme://` (the scp-like `user@host:path`), the user part ends at the
 * last `@` before the first `/`. `info` is null when there is no user part.
 */
function splitUserInfo(address: string): { head: string; info: string | null; tail: string; unsure: boolean } {
  const scheme = /^\s*[A-Za-z][A-Za-z0-9+.-]*:\/\//.exec(address);
  const start = scheme ? scheme[0].length : address.length - address.trimStart().length;
  const stop = address.slice(start).search(scheme ? /[/?#]/ : /\//);
  const end = stop < 0 ? address.length : start + stop;
  const at = address.lastIndexOf("@", end - 1);
  if (at >= start) return { head: address.slice(0, start), info: address.slice(start, at), tail: address.slice(at + 1), unsure: false };
  const authority = address.slice(start, end);
  const colon = authority.lastIndexOf(":");
  const last = address.lastIndexOf("@");
  // An all-digit password reads as a port and is kept as typed: an accepted limit.
  if (scheme && colon >= 0 && !/^\d{1,5}$/.test(authority.slice(colon + 1)) && last > end) {
    return { head: address.slice(0, start), info: address.slice(start, last), tail: address.slice(last + 1), unsure: true };
  }
  // No `:` in the authority, but the other reading (the user part ends at the last `@` before
  // the first `/`) finds one with a `:` in it, past a `?` or `#`: a user name holding `?` or
  // `#` and a password. That reading hides more, so it wins (`unsure`: dropped whole).
  if (scheme && colon < 0) {
    const slash = address.indexOf("/", end);
    const coreAt = slash < 0 ? -1 : address.lastIndexOf("@", slash - 1);
    if (coreAt > end && address.slice(start, coreAt).includes(":")) {
      return { head: address.slice(0, start), info: address.slice(start, coreAt), tail: address.slice(coreAt + 1), unsure: true };
    }
  }
  return { head: address, info: null, tail: "", unsure: false };
}

/** What the address carries before the `@` of an `http(s)://` authority, if anything. */
export function userInfoShape(address: string): "none" | "user" | "password" {
  if (!/^\s*https?:\/\//i.test(address)) return "none";
  const { info } = splitUserInfo(address);
  if (info === null) return "none";
  return info.includes(":") ? "password" : "user";
}

/**
 * `address` with the password of its user part (everything after the first `:` of
 * `user:password@`) taken out, the user name and the rest kept, so a retry never shows
 * or holds it. A user part read only by the reading that hides more (`unsure`), and in the
 * scp-like form a user part with a `:` (where Git might read it as the host), is dropped whole.
 */
export function withoutPassword(address: string): string {
  const { head, info, tail, unsure } = splitUserInfo(address);
  if (info === null || !info.includes(":")) return address;
  if (unsure || !head.includes("://")) return head + tail;
  const user = info.slice(0, info.indexOf(":"));
  return user === "" ? head + tail : `${head}${user}@${tail}`;
}

/**
 * Starts the clone, made outside the dialog: the address typed (it may hold a password) is
 * handed to the clone and held by nothing here once it settles; what waits on the clone
 * holds only `onCloned`.
 */
function startClone(url: string, dest: string, retry: (() => void) | undefined, onCloned: () => void): void {
  void cloneRepo(url, dest, retry).then(clonedThen(onCloned));
}

function clonedThen(onCloned: () => void): (info: RepoInfo | null) => void {
  return (info) => {
    if (info) onCloned();
  };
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
    startClone(url, dest, onRetry && retryWith(onRetry, { address: withoutPassword(address), dest }), onCloned);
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
