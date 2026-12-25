/**
 * Automatic conflict resolution, the work and the views, loaded on first use
 * (`autoState.ts` holds what the first screen needs).
 *
 * - The run (`conflict_auto_resolve`), through the write gate: at once when an operation
 *   the app ran stops with conflicts and the setting `Resolve conflicts automatically` is
 *   on (`afterStop`), or when the person presses `Resolve automatically` in the conflict
 *   banner (shown while no run has been made at this stop). Files with unsaved edits in
 *   the conflict editor, or saved from it and not resolved, are not sent: an automatic
 *   resolution is never written over them.
 * - The list of files resolved and not accepted (`conflict_auto_resolved`), read when the
 *   banner shows conflicts, when the conflicted files change, and after each of these
 *   writes.
 * - Under the banner, a line: how many files were resolved, and `Accept all` (those files
 *   only); or `Resolve automatically`.
 * - In the conflict editor of such a file: what was kept from which side, `Accept` (marks
 *   it resolved) and `Put the conflict back` (its bytes from before; asks first when the
 *   file changed since, or when it has unsaved edits, which stay in the editor).
 *
 * Every write goes through the write gate; nothing is accepted without a press. Names
 * from the file reach the screen only through `oneLine`.
 */
import { useEffect, useSyncExternalStore } from "react";
import { commands, type Kept_Serialize, type KeptKind, type OpKind, type RepoId, type Status } from "../../ipc/bindings";
import { confirm } from "../confirm/confirm";
import { currentStatus } from "../changes/statusStore";
import { gatedWrite } from "../layout/gatedWrite";
import { useWriteInFlight, writeInFlight } from "../layout/writeGate";
import { oneLine } from "../oplog/text";
import { setAutoResolved, useAutoResolved } from "./autoState";
import { draftPaths, dropDraft, savedEdits, setSavedEdits, stopNumber } from "./drafts";
import { conflictLabels, type SideLabels } from "./labels";

/** The labels of the writes, as the write gate shows them. */
const RESOLVING = "Resolving conflicts automatically";
const ACCEPTING_ALL = "Accepting the files resolved automatically";
/** The start of the core's refusal when no operation is stopped (a stash applied with conflicts). */
const NOTHING_STOPPED = "Conflicts are resolved automatically only while";

/** The stop a run was made at (`drafts.ts`'s number), and what it resolved, per repository. */
type Ran = { stop: number; resolved: number };
const ran = new Map<RepoId, Ran>();
const listeners = new Set<() => void>();

function setRan(repoId: RepoId, next: Ran | null) {
  if (next === null) ran.delete(repoId);
  else ran.set(repoId, next);
  for (const l of [...listeners]) l();
}

function useRan(repoId: RepoId): Ran | null {
  return useSyncExternalStore(
    (cb) => {
      listeners.add(cb);
      return () => listeners.delete(cb);
    },
    () => ran.get(repoId) ?? null,
  );
}

/** A call that cannot throw before it is under way (a command missing in a test stand-in rejects instead). */
const call = <T,>(f: () => Promise<T>): Promise<T> => Promise.resolve().then(f);

/** An operation the app ran stopped with conflicts: resolved at once when the setting is on. */
export function afterStop(repoId: RepoId): void {
  call(() => commands.settingsGet()).then(
    (s) => {
      if (s?.auto_resolve_conflicts) resolveAutomatically(repoId, true);
    },
    () => {},
  );
}

/** Reads the files resolved automatically and not accepted. A failed read leaves the list as it was. */
export function readAutoResolved(repoId: RepoId): Promise<void> {
  return call(() => commands.conflictAutoResolved(repoId)).then(
    (list) => setAutoResolved(repoId, list ?? []),
    () => {},
  );
}

/**
 * The run. `quiet`: started by a stop, not a press; the core's refusal (nothing in progress:
 * a stash applied with conflicts) is then no failure to show.
 */
export function resolveAutomatically(repoId: RepoId, quiet = false): void {
  // Another write still holds the gate (a chain that stopped here goes on, or the person
  // started one): not after a stop, which would only say so; the button stays.
  if (quiet && writeInFlight(repoId) !== null) return;
  const status = currentStatus(repoId);
  const drafts = new Set(draftPaths(repoId));
  const held = (p: string) => drafts.has(p) || savedEdits(repoId, p) !== undefined;
  // Every conflicted file the core lists, unless some have edits of the person's: then
  // only the others, as the status last listed them.
  let paths: string[] | null = null;
  if (drafts.size > 0 || (status?.conflicted ?? []).some(held)) {
    if (!status) return;
    paths = status.conflicted.filter((p) => !held(p));
    if (paths.length === 0) return;
  }
  const stop = stopNumber(repoId);
  gatedWrite(repoId, RESOLVING, (opId) => commands.conflictAutoResolve(repoId, paths, opId), {
    handled: quiet ? (e) => e.kind === "GitFailed" && e.message.startsWith(NOTHING_STOPPED) : undefined,
  }).then((r) => {
    if (r?.ok) setRan(repoId, { stop, resolved: r.value.resolved });
    return readAutoResolved(repoId);
  });
}

function accept(repoId: RepoId, paths: string[], label: string): void {
  gatedWrite(repoId, label, async (opId) => {
    for (const path of paths) await commands.conflictMarkResolved(repoId, path, opId);
  }).then((r) => {
    // Resolved: what was saved from the editor no longer counts over it.
    if (r?.ok) for (const path of paths) setSavedEdits(repoId, path, null);
    return readAutoResolved(repoId);
  });
}

/** Accepting over unsaved edits asks first: they are not part of the file on disk. */
function acceptAsking(repoId: RepoId, paths: string[], label: string, title: string, action: string): void {
  const edited = draftPaths(repoId).filter((p) => paths.includes(p));
  if (edited.length === 0) return accept(repoId, paths, label);
  confirm({
    title,
    body: `${paths.length === 1 ? "It is" : "They are"} accepted as on disk. Your unsaved edits to ${edited.map(oneLine).join(", ")} in the conflict editor are not part of ${paths.length === 1 ? "it" : "them"} and are dropped.`,
    action,
    danger: true,
  }).then((yes) => {
    if (!yes) return;
    for (const p of edited) dropDraft(repoId, p);
    accept(repoId, paths, label);
  });
}

/** Puts the conflict of `path` back, asking first when the file changed since or has unsaved edits. */
function putBack(repoId: RepoId, path: string): void {
  const shown = oneLine(path);
  const label = `Putting the conflict back in ${path}`;
  const send = (anyway: boolean) =>
    gatedWrite(repoId, label, (opId) => commands.conflictAutoPutBack(repoId, path, anyway, opId)).then((r) => {
      if (r?.ok && r.value === "Changed") {
        confirm({
          title: `${shown} changed since it was resolved automatically. Put the conflict back anyway?`,
          body: `${shown} gets back the content Git wrote, with its conflict markers. What it holds now is lost.`,
          action: "Put the conflict back",
          danger: true,
        }).then((yes) => void (yes && send(true)));
      }
      return readAutoResolved(repoId);
    });
  if (!draftPaths(repoId).includes(path)) return void send(false);
  confirm({
    title: `Put the conflict back in ${shown}?`,
    body: `${shown} gets back the content Git wrote, with its conflict markers. Your unsaved edits to it in the conflict editor are kept there, and the editor says the file changed on disk.`,
    action: "Put the conflict back",
    danger: true,
  }).then((yes) => void (yes && send(false)));
}

const BUTTON =
  "rounded border px-2.5 py-0.5 text-xs font-medium disabled:border-border disabled:text-fg-muted disabled:hover:bg-transparent aria-busy:cursor-progress aria-busy:opacity-60";

/**
 * A button like the working changes' row buttons: disabled while another write runs, saying
 * which; while its own write runs it is busy (`aria-busy`, `aria-disabled`) and stays
 * focusable, so focus stays where the press left it.
 */
function GateButton({ label, running, mine, title, className, onPress }: { label: string; running: string | null; mine: string; title: string; className: string; onPress: () => void }) {
  const own = running === mine;
  return (
    <button
      type="button"
      className={`${BUTTON} ${className}`}
      disabled={running !== null && !own}
      aria-busy={own || undefined}
      aria-disabled={own || undefined}
      title={running !== null ? `Wait for “${running}” to finish` : title}
      onClick={() => !own && onPress()}
    >
      {label}
    </button>
  );
}

type BannerProps = { repoId: RepoId; status: Status; op: OpKind };

/** The banner's part: the count, `Accept all`, and `Resolve automatically` while no run was made at this stop. */
export function AutoBanner({ repoId, status }: BannerProps) {
  const files = useAutoResolved(repoId);
  const lastRun = useRan(repoId);
  const running = useWriteInFlight(repoId);
  const conflicted = status.conflicted;
  const key = conflicted.join("\u0000");

  // Read when shown and whenever the conflicted files change.
  useEffect(() => {
    readAutoResolved(repoId);
  }, [repoId, key]);
  // Gone with the stop: the next one starts with no run made.
  useEffect(() => () => setRan(repoId, null), [repoId]);

  const shown = files.filter((f) => conflicted.includes(f.path));
  const n = shown.length;
  const total = conflicted.length;
  const ranHere = lastRun !== null && lastRun.stop === stopNumber(repoId);
  return (
    <section aria-label="Automatic resolution" className="flex shrink-0 flex-wrap items-center gap-x-3 gap-y-1 border-b border-line bg-surface px-3 py-1 text-sm">
      {n > 0 && (
        <span className="min-w-0 flex-1">
          {n} of {total} {total === 1 ? "file" : "files"} {n === 1 ? "was" : "were"} resolved automatically. Look at {n === 1 ? "it" : "them"}, then accept.
        </span>
      )}
      {n === 0 && ranHere && <span className="min-w-0 flex-1 text-fg-muted">None of the conflicted files could be resolved automatically.</span>}
      {n > 0 && (
        <GateButton
          label="Accept all"
          running={running}
          mine={ACCEPTING_ALL}
          title="Marks every file resolved automatically as resolved"
          className="border-accent text-accent hover:bg-bg"
          onPress={() => acceptAsking(repoId, shown.map((f) => f.path), ACCEPTING_ALL, "Accept the files resolved automatically?", "Accept all")}
        />
      )}
      {!ranHere && n === 0 && (
        <GateButton
          label="Resolve automatically"
          running={running}
          mine={RESOLVING}
          title="Merges each conflicted file again by function, class and key where it safely can; nothing is accepted until you press Accept"
          className="border-border hover:bg-bg"
          onPress={() => resolveAutomatically(repoId)}
        />
      )}
    </section>
  );
}

/** The words of a kind of thing kept. */
const KIND: Record<KeptKind, string> = {
  Function: "function",
  Method: "method",
  Class: "class",
  Struct: "struct",
  Enum: "enum",
  Interface: "interface",
  Trait: "trait",
  Impl: "impl",
  Type: "type",
  Key: "key",
  Variable: "variable",
  Import: "import",
  Module: "module",
  Member: "member",
  File: "the keys of the file",
  Item: "item",
};

/** At most this many things are named; the rest are counted. */
const MOST_NAMED = 20;

/** "Kept both: function `a` (current branch), function `b` (incoming change)", in the side words of `labels`. */
export function keptLine(kept: readonly Kept_Serialize[], labels: SideLabels): string {
  if (kept.length === 0) return "Kept the changes of both sides.";
  const side = (k: Kept_Serialize) => (k.side === "Both" ? "both sides" : (k.side === "Ours" ? labels.ours : labels.theirs).toLowerCase());
  const thing = (k: Kept_Serialize) => {
    if (k.kind === "File") return KIND.File;
    const name = `${KIND[k.kind]} \`${oneLine(k.name)}\``;
    if (k.removed) return `removed ${name}`;
    if (k.renamed_from != null) return `${KIND[k.kind]} \`${oneLine(k.renamed_from)}\` renamed to \`${oneLine(k.name)}\``;
    return name;
  };
  const both = kept.some((k) => k.side === "Both") || (kept.some((k) => k.side === "Ours") && kept.some((k) => k.side === "Theirs"));
  const named = kept.slice(0, MOST_NAMED).map((k) => `${thing(k)} (${side(k)})`);
  const more = kept.length > MOST_NAMED ? `, and ${kept.length - MOST_NAMED} more` : "";
  return `${both ? "Kept both" : "Kept"}: ${named.join(", ")}${more}.`;
}

type PanelProps = { repoId: RepoId; path: string; op: OpKind | null };

/** The conflict editor's part for a file resolved automatically: what was kept, `Accept`, `Put the conflict back`. */
export function AutoPanel({ repoId, path, op }: PanelProps) {
  const files = useAutoResolved(repoId);
  const running = useWriteInFlight(repoId);
  const file = files.find((f) => f.path === path);
  if (!file) return null;
  const labels = conflictLabels(op);
  const acceptLabel = `Accepting ${path}`;
  return (
    <div role="note" aria-label="Resolved automatically" className="flex shrink-0 flex-wrap items-center gap-x-3 gap-y-1 border-b border-line bg-surface px-3 py-1 text-xs">
      <p className="min-w-0 flex-1">
        <span className="font-medium">Resolved automatically, not accepted yet.</span> Look at the result, then accept it or put the conflict back.{" "}
        <span className="select-text text-fg-muted">{keptLine(file.kept, labels)}</span>
      </p>
      <span className="flex shrink-0 gap-1.5">
        <GateButton
          label="Accept"
          running={running}
          mine={acceptLabel}
          title="Marks this file resolved as it is on disk"
          className="border-accent text-accent hover:bg-raised"
          onPress={() => acceptAsking(repoId, [path], acceptLabel, `Accept ${oneLine(path)} as it is on disk?`, "Accept")}
        />
        <GateButton
          label="Put the conflict back"
          running={running}
          mine={`Putting the conflict back in ${path}`}
          title="Gives the file back the content Git wrote, with its conflict markers"
          className="border-border hover:bg-raised"
          onPress={() => putBack(repoId, path)}
        />
      </span>
    </div>
  );
}

/** Tests only. */
export function clearAutoRuns(): void {
  ran.clear();
  for (const l of [...listeners]) l();
}

