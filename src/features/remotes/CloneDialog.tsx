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
 * An address split around its user part, read as the core reads it (`user_part` in
 * `crates/core/src/write/remote_address.rs`; both test suites pin the table in
 * `crates/core/tests/fixtures/remote_addresses.json`). Where two readings disagree, the one
 * that hides more wins. After `scheme://`: if the authority (up to the first `/`, `?` or `#`)
 * holds an `@`, the user part ends at the last `@` before the first `/` (or the end): the
 * authority's last (a password may hold `@`), or one past a `?` or `#` in a password, which
 * hides more. Otherwise, if a
 * `:` stands before the first `/` (or the end) and before the address's last `@`, and it is
 * neither a port (the authority's last `:`, followed by 1 to 5 digits that end it) nor inside a
 * leading IPv6 literal, everything up to the address's last `@` is a user part whose password
 * holds `/`, `?` or `#` (`unsure`: it is dropped whole). So an `@` in a query
 * (`https://host?q=u:p@x`) may take the host with it: an accepted limit. Without `scheme://`
 * (the scp-like `user@host:path`), the user part ends at the last `@` before the first `/`;
 * otherwise, with a `:` before the first `/` and the last `@` followed by `host:`, it runs to
 * that `@` (`unsure`). `info` is null when there is no user part.
 */
function splitUserInfo(address: string): { head: string; info: string | null; tail: string; unsure: boolean } {
  const scheme = /^\s*[A-Za-z][A-Za-z0-9+.-]*:\/\//.exec(address);
  const start = scheme ? scheme[0].length : address.length - address.trimStart().length;
  const part = scheme ? userPart(address.slice(start)) : scpUserPart(address.slice(start));
  if (part === null) return { head: address, info: null, tail: "", unsure: false };
  const at = start + part.at;
  return { head: address.slice(0, start), info: address.slice(start, at), tail: address.slice(at + 1), unsure: part.whole };
}

/** 1 to 5 digits and nothing else. */
const port = (text: string) => /^\d{1,5}$/.test(text);

/** Where the user part of `rest` (an address after its `scheme://`) ends: see `splitUserInfo`. */
function userPart(rest: string): { at: number; whole: boolean } | null {
  const stop = rest.search(/[/?#]/);
  const authority = rest.slice(0, stop < 0 ? rest.length : stop);
  const slash = rest.indexOf("/");
  const end = slash < 0 ? rest.length : slash;
  // An `@` past a `?` or `#` but before the first `/` hides more: it ends the part.
  if (authority.includes("@")) return { at: rest.lastIndexOf("@", end - 1), whole: false };
  const lastAt = rest.lastIndexOf("@");
  if (lastAt < 0) return null;
  const region = Math.min(end, lastAt);
  const lastColon = authority.lastIndexOf(":");
  const portColon = lastColon >= 0 && port(authority.slice(lastColon + 1)) ? lastColon : -1;
  // A leading IPv6 literal (with or without a port): its `:`s are not a password's.
  const ipv6End = /^\[[0-9A-Fa-f:.]*\](?::\d{1,5})?$/.test(authority) ? authority.indexOf("]") : -1;
  for (let c = rest.indexOf(":"); c >= 0 && c < region; c = rest.indexOf(":", c + 1)) {
    if (c !== portColon && c > ipv6End) return { at: lastAt, whole: true };
  }
  return null;
}

/** Where the user part of `user@host:path` address `address` ends: see `splitUserInfo`. */
function scpUserPart(address: string): { at: number; whole: boolean } | null {
  const slash = address.indexOf("/");
  const head = address.slice(0, slash < 0 ? address.length : slash);
  const at = head.lastIndexOf("@");
  if (at >= 0) return { at, whole: false };
  const lastAt = address.lastIndexOf("@");
  if (lastAt < 0 || !head.includes(":")) return null;
  const host = address.slice(lastAt + 1);
  const colon = host.indexOf(":");
  const hostSlash = host.indexOf("/");
  return colon >= 0 && (hostSlash < 0 || colon < hostSlash) ? { at: lastAt, whole: true } : null;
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
