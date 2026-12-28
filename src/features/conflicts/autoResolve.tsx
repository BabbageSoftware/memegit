/**
 * Automatic conflict resolution, the work and the views, loaded on first use
 * (`autoState.ts` holds what the first screen needs).
 *
 * - The run (`conflict_auto_resolve`), through the write gate: when a write of the app
 *   answers `Conflicts` and the setting `Resolve conflicts automatically` is on
 *   (`afterStop`; not while another write holds the gate), or when the person presses
 *   `Resolve automatically` in the conflict banner (shown, once the list of files resolved
 *   was read, while no run has been made at this stop and none of its files is still
 *   conflicted, or whenever the last run at this stop was cancelled). Files with unsaved edits in the conflict editor, or saved from it and not resolved, are not sent: an automatic
 *   resolution is never written over them. Files that failed are told once, and a run that
 *   was cancelled is told as cancelled; the files left, and why, are listed under the banner.
 * - The list of files resolved and not accepted (`conflict_auto_resolved`), read when the
 *   banner shows (a tab switch shows it again), when the conflicted files change, on each
 *   change the watcher reports, and after each of these writes. Reads are numbered: an
 *   older answer never replaces a newer one. The list is cleared when the banner goes (the
 *   operation ended, or no conflict is left), and when a read fails: a list that is not
 *   known is never acted on, and the banner says it could not be read.
 * - Under the banner, a line: how many files were resolved, and `Accept all` (those files
 *   only, after a question naming them; a file whose sides changed parts side by side is
 *   left to be accepted on its own); or `Resolve automatically`.
 * - In the conflict editor of such a file: what was kept from which side, what to check,
 *   `Accept` and `Put the conflict back` (its bytes from before; asks first when the file
 *   changed since, or when it has unsaved edits, which stay in the editor).
 *
 * Accepting goes through the core's `conflict_auto_accept`, which accepts a file only while
 * it holds exactly what was written, and refuses the others in words. Every write goes
 * through the write gate; nothing is accepted without a press. After each press here, when
 * focus fell to the page, it is moved to a control in the page if one of those `keepFocus`
 * looks for is there. Names from the file reach the sentences here through `oneLine`. The
 * labels of the writes on one file (`Accepting …`, `Putting the conflict back in …`) hold
 * the path as it is; where they are shown, `oneLine` cleans them (among them the disabled
 * reasons, `busyText`, the status bar's running indicator and its Cancel button, the busy notice
 * and the merge tool button's tip).
 */
import { useEffect, useSyncExternalStore } from "react";
import {
  commands,
  type AutoAccept,
  type AutoResolveRun_Serialize,
  type Kept_Serialize,
  type KeptKind,
  type LeftReason,
  type NotTried,
  type OpKind,
  type RepoId,
  type Status,
} from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { onRepoChanged } from "../../ipc/events";
import { busyText } from "../actions/types";
import { confirm } from "../confirm/confirm";
import { currentStatus } from "../changes/statusStore";
import { gatedWrite } from "../layout/gatedWrite";
import { useWriteInFlight, writeInFlight } from "../layout/writeGate";
import { notifyError, notifyInfo } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { setAutoResolved, useAutoResolved, type AutoFiles } from "./autoState";
import { draftPaths, dropDraft, operationNumber, savedEdits, setSavedEdits, stopNumber, useOperationNumber } from "./drafts";
import { conflictLabels, type SideLabels } from "./labels";

/** The labels of the writes, as the write gate shows them. */
const RESOLVING = "Resolving conflicts automatically";
/** The label of `Accept all`'s write; its button is busy while this label runs. */
const ACCEPTING_ALL = "Accepting the files resolved automatically";
/** The start of the core's refusal when no operation is stopped (a stash applied with conflicts). */
const NOTHING_STOPPED = "Conflicts are resolved automatically only while";

/**
 * The stop and the operation a run was made at (`drafts.ts`'s numbers), what it resolved,
 * whether it was cancelled (a file of it is `NotTried` as `Cancelled`), and the files it
 * left with why, per repository. Kept across a tab switch; a new stop, and an operation seen
 * to end or give way to another, has a new number.
 */
type Ran = { stop: number; op: number; resolved: number; cancelled: boolean; left: { path: string; why: string }[] };
/** The last run of each repository, kept until a later run replaces it. */
const ran = new Map<RepoId, Ran>();
/** Repositories whose list of files resolved could not be read (cleared by the next good read). */
const unread = new Set<RepoId>();
/** The components following `ran` and `unread` (`useStore`). */
const listeners = new Set<() => void>();

/** Tells the followers that `ran`, `unread` or the list changed. */
function changed() {
  for (const l of [...listeners]) l();
}

/** Keeps `next` as `repoId`'s last run (null drops it) and tells the followers. */
function setRan(repoId: RepoId, next: Ran | null) {
  if (next === null) ran.delete(repoId);
  else ran.set(repoId, next);
  changed();
}

/** `read` of this module's state, re-rendering on each change of it. */
function useStore<T>(read: () => T): T {
  return useSyncExternalStore((cb) => {
    listeners.add(cb);
    return () => listeners.delete(cb);
  }, read);
}

/** The words of why a file was left. */
const LEFT: Record<LeftReason, string> = {
  TooLarge: "The file is too large to merge here.",
  NotText: "The file is not text.",
  NoGrammar: "Files of this kind are not merged here.",
  Declined: "Files of this kind merge better line by line.",
  // The core says NotClean for more than one cause; the interface cannot tell which.
  NotClean: "This file could not be resolved automatically.",
  MarkerLine: "The file has a line that reads as a conflict marker.",
  LineEndings: "The line endings or the end of the file could not be kept.",
  DoesNotParse: "A version of the file does not parse.",
  WhitespaceOnly: "One side changed only whitespace.",
  EnumOrLayout: "Both sides changed an enum or the layout of a type.",
  Panicked: "The file could not be read as its language.",
  OutOfTime: "The run ran out of time.",
  Converted: "Git converts this file when it writes it (line endings, encoding or a filter).",
  NotTextMerge: "Git does not merge this file as text.",
  ChangedAfterConflict: "The file was changed after the conflict.",
  LinesLost: "The result would not keep every change from both sides.",
  SameValue: "Both sides added a member with the same value.",
  Generated: "This file is generated.",
  TooDeep: "The file nests too deeply to merge here.",
  TooSlow: "The file takes too long to merge here.",
  NoThread: "The merge could not be started for this file.",
  AttributesConflicted: "Git’s attributes file is in conflict. Resolve it first.",
  GitTooOld: "Automatic resolution needs Git 2.43 or newer.",
};

/** The words of why a file was not tried (none for a file resolved earlier at this stop). */
const NOT_TRIED: Record<NotTried, string | null> = {
  NotBothChanged: "It was not changed on both sides.",
  NotAFile: "It is not a regular file.",
  AlreadyResolved: null,
  Changed: "It changed while it was being resolved.",
  OverLimit: "The run reached its limit of files.",
  ReadOnly: "The file is read-only.",
  Cancelled: "Cancelled before this file was resolved.",
};

/** "2 of 5 files were resolved automatically.", the banner's count, also in a cancelled run's notice. */
function resolvedCount(n: number, total: number): string {
  return `${n} of ${total} ${total === 1 ? "file" : "files"} ${n === 1 ? "was" : "were"} resolved automatically.`;
}

/** At most this many names in one sentence; the rest are counted. */
const MOST_IN_SENTENCE = 5;

/** "a.ts, b.ts and c.ts", or "a.ts, …, e.ts, and 3 more", each name through `oneLine`. */
export function names(paths: readonly string[]): string {
  const shown = paths.slice(0, MOST_IN_SENTENCE).map(oneLine);
  if (paths.length > MOST_IN_SENTENCE) return `${shown.join(", ")}, and ${paths.length - MOST_IN_SENTENCE} more`;
  if (shown.length <= 1) return shown.join("");
  return `${shown.slice(0, -1).join(", ")} and ${shown[shown.length - 1]}`;
}

/**
 * A write of the app answered `Conflicts`: a quiet run when the setting is on, unless
 * another write holds the gate by then or every conflicted file has edits of the person's.
 */
export function afterStop(repoId: RepoId): void {
  commands.settingsGet().then(
    (s) => {
      if (s?.auto_resolve_conflicts) void resolveAutomatically(repoId, true);
    },
    (e) => notifyError(toCoreError(e)),
  );
}

/** The number of the newest read of each repository; an answer to an older one is dropped. */
const reads = new Map<RepoId, number>();

/**
 * Reads the files resolved automatically and not accepted. A failed read is told, and the
 * list is cleared (never acted on while not known); the banner then offers to read again.
 */
export function readAutoResolved(repoId: RepoId): Promise<void> {
  const mine = (reads.get(repoId) ?? 0) + 1;
  reads.set(repoId, mine);
  const newest = () => reads.get(repoId) === mine;
  return commands.conflictAutoResolved(repoId).then(
    (list) => {
      if (!newest()) return;
      unread.delete(repoId);
      setAutoResolved(repoId, list ?? []);
      changed();
    },
    (e) => {
      if (!newest()) return;
      unread.add(repoId);
      setAutoResolved(repoId, []);
      changed();
      notifyError(toCoreError(e));
    },
  );
}

/** The banner went (the operation ended, or no conflict is left): the list goes, and any read under way is dropped. */
function forgetList(repoId: RepoId) {
  reads.set(repoId, (reads.get(repoId) ?? 0) + 1);
  unread.delete(repoId);
  setAutoResolved(repoId, []);
  changed();
}

/**
 * The files a run left and why, and the files that failed, told once. A cancelled run is
 * told as cancelled, with the count of files resolved before the cancel, and never as
 * failed; the failures in it are in that notice's details.
 */
function takeRun(repoId: RepoId, [stop, op]: [number, number], run: AutoResolveRun_Serialize) {
  const left: Ran["left"] = [];
  const failed: { path: string; message: string }[] = [];
  let cancelled = false;
  for (const f of run.files) {
    const o = f.outcome;
    if (o.Left) left.push({ path: f.path, why: LEFT[o.Left.reason] });
    else if (o.NotTried) {
      if (o.NotTried.why === "Cancelled") cancelled = true;
      const why = NOT_TRIED[o.NotTried.why];
      if (why) left.push({ path: f.path, why });
    } else if (o.Failed) {
      failed.push({ path: f.path, message: o.Failed.message });
      left.push({ path: f.path, why: "Something failed; it is left as Git wrote it." });
    }
  }
  setRan(repoId, { stop, op, resolved: run.resolved, cancelled, left });
  const detail = failed.map((f) => `${oneLine(f.path)}: ${f.message}`).join("\n");
  if (cancelled) {
    const words = `Automatic resolution was cancelled.${run.resolved > 0 ? ` ${resolvedCount(run.resolved, run.files.length)}` : ""}`;
    if (failed.length > 0) notifyError({ kind: "Cancelled", message: words, detail });
    else notifyInfo(words);
  } else if (failed.length > 0) {
    const one = failed.length === 1;
    notifyError({
      kind: "Io",
      message: `Automatic resolution failed for ${names(failed.map((f) => f.path))}; ${one ? "it is" : "they are"} left as Git wrote ${one ? "it" : "them"}.`,
      detail,
    });
  }
}

/**
 * The run. `quiet`: started by a stop, not a press; the core's refusal (nothing in progress:
 * a stash applied with conflicts) is then no failure to show.
 */
export function resolveAutomatically(repoId: RepoId, quiet = false): Promise<void> {
  // Another write still holds the gate (a chain that stopped here goes on, or the person
  // started one): not after a stop, which would only say so; the button stays.
  if (quiet && writeInFlight(repoId) !== null) return Promise.resolve();
  const status = currentStatus(repoId);
  const drafts = new Set(draftPaths(repoId));
  const held = (p: string) => drafts.has(p) || savedEdits(repoId, p) !== undefined;
  // Every conflicted file the core lists, unless some have edits of the person's: then
  // only the others, as the status last listed them.
  let paths: string[] | null = null;
  if (drafts.size > 0 || (status?.conflicted ?? []).some(held)) {
    if (!status) return Promise.resolve();
    paths = status.conflicted.filter((p) => !held(p));
    if (paths.length === 0) return Promise.resolve();
  }
  const stop: [number, number] = [stopNumber(repoId), operationNumber(repoId)];
  return gatedWrite(repoId, RESOLVING, (opId) => commands.conflictAutoResolve(repoId, paths, opId), {
    handled: quiet ? (e) => e.kind === "GitFailed" && e.message.startsWith(NOTHING_STOPPED) : undefined,
  }).then((r) => {
    if (r?.ok) takeRun(repoId, stop, r.value);
    return readAutoResolved(repoId);
  });
}

/**
 * The words of an accept that did not accept every file, each group not accepted in its own
 * sentence; `null` when every file was accepted.
 */
export function notAcceptedWords(answer: AutoAccept): string | null {
  const { accepted, changed, not_conflicted, failed } = answer;
  if (changed.length + not_conflicted.length + failed.length === 0) return null;
  const parts = accepted.length > 0 ? [`Accepted ${names(accepted)}.`] : [];
  if (changed.length === 1)
    parts.push(`${oneLine(changed[0])} was not accepted. The file changed since it was resolved automatically. Open it and check it.`);
  else if (changed.length > 1)
    parts.push(`${names(changed)} were not accepted. The files changed since they were resolved automatically. Open them and check them.`);
  if (not_conflicted.length === 1) parts.push(`${oneLine(not_conflicted[0])} was not accepted. The file is no longer in conflict.`);
  else if (not_conflicted.length > 1) parts.push(`${names(not_conflicted)} were not accepted. The files are no longer in conflict.`);
  for (const f of failed) parts.push(`${oneLine(f.path)} could not be accepted.`);
  return parts.join(" ");
}

/** Accepts `paths` through the core, which accepts only files still as written. */
function accept(repoId: RepoId, paths: string[], label: string): Promise<void> {
  return gatedWrite(repoId, label, (opId) => commands.conflictAutoAccept(repoId, paths, opId)).then((r) => {
    if (r?.ok) {
      // Resolved: what was saved from the editor no longer counts over it.
      for (const path of r.value.accepted) setSavedEdits(repoId, path, null);
      const words = notAcceptedWords(r.value);
      if (words) {
        const failed = r.value.failed;
        notifyError({
          kind: "GitFailed",
          message: words,
          detail: failed.length > 0 ? failed.map((f) => `${oneLine(f.path)}: ${f.message}`).join("\n") : null,
        });
      }
    }
    return readAutoResolved(repoId);
  });
}

/** The sentence about unsaved edits to `edited` among `count` files accepted, or "". */
function editsDropped(edited: readonly string[], count: number): string {
  if (edited.length === 0) return "";
  return ` Your unsaved edits to ${names(edited)} in the conflict editor are not part of ${count === 1 ? "it" : "them"} and will be dropped.`;
}

/** Accepting one file; over unsaved edits it asks first, since they are not part of the file on disk. */
function acceptOne(repoId: RepoId, path: string): Promise<void> {
  const label = `Accepting ${path}`;
  if (!draftPaths(repoId).includes(path)) return accept(repoId, [path], label);
  return confirm({
    title: `Accept ${oneLine(path)} as it is on disk?`,
    body: `It will be accepted as it is on disk.${editsDropped([path], 1)}`,
    action: "Accept",
    danger: true,
    repoId,
  }).then((yes) => {
    if (!yes) return;
    dropDraft(repoId, path);
    return accept(repoId, [path], label);
  });
}

/** The files `Accept all` accepts: those with nothing to check. */
function acceptable(files: AutoFiles): string[] {
  return files.filter((f) => f.check.length === 0).map((f) => f.path);
}

/** `Accept all`: always asks first, naming the files it accepts and those it leaves. */
function acceptAll(repoId: RepoId, files: AutoFiles): Promise<void> {
  const paths = acceptable(files);
  if (paths.length === 0) return Promise.resolve();
  const leaves = files.filter((f) => f.check.length > 0).map((f) => f.path);
  const edited = draftPaths(repoId).filter((p) => paths.includes(p));
  const left =
    leaves.length > 0
      ? ` Left to accept on ${leaves.length === 1 ? "its" : "their"} own, since both sides changed parts that sit side by side: ${names(leaves)}.`
      : "";
  const accepts =
    paths.length === 1 ? `This will be accepted as it is on disk: ${names(paths)}.` : `These will be accepted as they are on disk: ${names(paths)}.`;
  return confirm({
    title: paths.length === 1 ? "Accept the file resolved automatically?" : `Accept the ${paths.length} files resolved automatically?`,
    body: `${accepts}${left}${editsDropped(edited, paths.length)}`,
    action: "Accept all",
    danger: true,
    repoId,
  }).then((yes) => {
    if (!yes) return;
    for (const p of edited) dropDraft(repoId, p);
    return accept(repoId, paths, ACCEPTING_ALL);
  });
}

/** What putting a conflict back gives the file. */
const PUT_BACK_GETS = "gets back what it held before it was resolved automatically, with its conflict markers.";

/** Puts the conflict of `path` back, asking first when the file changed since or has unsaved edits. */
function putBack(repoId: RepoId, path: string): Promise<void> {
  const shown = oneLine(path);
  const label = `Putting the conflict back in ${path}`;
  const send = (anyway: boolean): Promise<void> =>
    gatedWrite(repoId, label, (opId) => commands.conflictAutoPutBack(repoId, path, anyway, opId)).then(async (r) => {
      await readAutoResolved(repoId);
      if (r?.ok && r.value === "Changed") {
        const yes = await confirm({
          title: `${shown} changed since it was resolved automatically. Put the conflict back anyway?`,
          body: `${shown} ${PUT_BACK_GETS} Your changes to it since then will be lost.`,
          action: "Put the conflict back",
          danger: true,
          repoId,
        });
        if (yes) await send(true);
      }
    });
  if (!draftPaths(repoId).includes(path)) return send(false);
  return confirm({
    title: `Put the conflict back in ${shown}?`,
    body: `${shown} ${PUT_BACK_GETS} Your unsaved edits to it in the conflict editor are kept there, and the editor says the file changed on disk.`,
    action: "Put the conflict back",
    danger: true,
    repoId,
  }).then((yes) => (yes ? send(false) : undefined));
}

/**
 * After one of these writes: when the control pressed is gone (focus fell to the page),
 * focus lands on the banner's first enabled button, else the operation's `Continue` when
 * enabled, else the first conflicted file's row, a control that shows its focus. With none
 * of them in the page, focus stays where it fell.
 */
function keepFocus(): void {
  setTimeout(() => {
    const now = document.activeElement;
    if (now && now !== document.body && now.isConnected) return;
    const target =
      document.querySelector<HTMLElement>("[data-auto-banner] button:not(:disabled)") ??
      document.querySelector<HTMLElement>("[data-conflict-banner] [data-stop-next]:not(:disabled)") ??
      document.querySelector<HTMLElement>("[data-conflict-row]");
    target?.focus();
  }, 0);
}

/** `act`, then focus kept. */
function andKeepFocus(act: () => Promise<void>): () => void {
  return () => void act().then(keepFocus, keepFocus);
}

/** The classes every button of the banner's and the editor's part share. */
const BUTTON =
  "rounded border px-2.5 py-0.5 text-xs font-medium disabled:border-border disabled:text-fg-muted disabled:hover:bg-transparent aria-disabled:opacity-60";

/**
 * A button like the working changes' row buttons: disabled while another write runs, saying
 * which; while its own write runs it is busy (`aria-busy`, `aria-disabled`) and stays
 * focusable, so focus stays where the press left it. `running`: the label of the write
 * running now; `mine`: the label of the button's own write; `title`: its tip when idle.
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
      title={busyText(running) ?? title}
      onClick={() => !own && onPress()}
    >
      {label}
    </button>
  );
}

/** At most this many files are listed as left; the rest are counted. */
const MOST_LEFT = 20;

/**
 * `repoId`: the repository; `status`: its status as last read, whose conflicted files the
 * part counts and lists; `op`: the operation stopped (not read by the part).
 */
type BannerProps = { repoId: RepoId; status: Status; op: OpKind };

/**
 * The banner's part: the count, `Accept all`, and, once the list was read, `Resolve
 * automatically` while no run was made at this stop and no file is listed as resolved, or
 * whenever the last run at this stop was cancelled.
 */
export function AutoBanner({ repoId, status }: BannerProps) {
  const files = useAutoResolved(repoId);
  const lastRun = useStore(() => ran.get(repoId) ?? null);
  const listUnread = useStore(() => unread.has(repoId));
  const running = useWriteInFlight(repoId);
  const operation = useOperationNumber(repoId);
  const conflicted = status.conflicted;
  const key = conflicted.join("\u0000");

  // Read when shown and whenever the conflicted files change.
  useEffect(() => {
    void readAutoResolved(repoId);
  }, [repoId, key]);
  // Read on every change the watcher reports (an edit in another editor, a checkout); the
  // list goes with the banner (the operation ended, or no conflict is left).
  useEffect(() => {
    const stop = onRepoChanged(repoId, () => void readAutoResolved(repoId));
    return () => {
      stop();
      forgetList(repoId);
    };
  }, [repoId]);

  const shown = files.filter((f) => conflicted.includes(f.path));
  const n = shown.length;
  const total = conflicted.length;
  // A run counts only at its own stop of its own operation: an operation that ended (in a
  // terminal, say) or gave way to another takes its run with it.
  const ranHere = lastRun !== null && lastRun.stop === stopNumber(repoId) && lastRun.op === operation ? lastRun : null;
  const toAccept = acceptable(shown);
  const left = ranHere ? ranHere.left.filter((l) => conflicted.includes(l.path)) : [];
  // Nothing to say or to press: no band at all.
  if (!listUnread && n === 0 && ranHere !== null && ranHere.resolved > 0 && left.length === 0) return null;
  return (
    <section
      aria-label="Automatic resolution"
      data-auto-banner=""
      className="flex shrink-0 flex-wrap items-center gap-x-3 gap-y-1 border-b border-line bg-surface px-3 py-1 text-sm"
    >
      {listUnread ? (
        <>
          <span className="min-w-0 flex-1 text-warn">The list of files resolved automatically could not be read.</span>
          <GateButton
            label="Read again"
            running={null}
            mine=""
            title="Reads the list of files resolved automatically again"
            className="border-border hover:bg-bg"
            onPress={andKeepFocus(() => readAutoResolved(repoId))}
          />
        </>
      ) : (
        <>
          {n > 0 && (
            <span className="min-w-0 flex-1">
              {resolvedCount(n, total)} Look at {n === 1 ? "it" : "them"}, then accept.
            </span>
          )}
          {n === 0 && ranHere?.resolved === 0 && !ranHere.cancelled && <span className="min-w-0 flex-1 text-fg-muted">None of the conflicted files could be resolved automatically.</span>}
          {toAccept.length > 0 && (
            <GateButton
              label="Accept all"
              running={running}
              mine={ACCEPTING_ALL}
              title={toAccept.length === 1 ? "Marks the file resolved automatically as resolved; asks first" : `Marks the ${toAccept.length} files resolved automatically as resolved; asks first`}
              className="border-accent text-accent hover:bg-bg"
              onPress={andKeepFocus(() => acceptAll(repoId, shown))}
            />
          )}
          {((ranHere === null && n === 0) || ranHere?.cancelled) && (
            <GateButton
              label="Resolve automatically"
              running={running}
              mine={RESOLVING}
              title="Merges each conflicted file again by function, class and key where it safely can; nothing is accepted until you press Accept"
              className="border-border hover:bg-bg"
              onPress={andKeepFocus(() => resolveAutomatically(repoId))}
            />
          )}
        </>
      )}
      {left.length > 0 && (
        <details className="w-full text-xs">
          <summary className="text-fg-muted">{left.length === 1 ? "Why 1 file was left" : `Why ${left.length} files were left`}</summary>
          <ul className="mt-0.5 select-text">
            {left.slice(0, MOST_LEFT).map((l) => (
              <li key={l.path}>
                {oneLine(l.path)}: {l.why}
              </li>
            ))}
            {left.length > MOST_LEFT && <li>and {left.length - MOST_LEFT} more</li>}
          </ul>
        </details>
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
  File: "the whole file",
  Item: "item",
};

/** At most this many things are named; the rest are counted. */
const MOST_NAMED = 20;

/** "Kept both: function “a” (current branch), function “b” (incoming change)", in the side words of `labels`. */
export function keptLine(kept: readonly Kept_Serialize[], labels: SideLabels): string {
  if (kept.length === 0) return "Kept the changes of both sides.";
  const side = (k: Kept_Serialize) => (k.side === "Both" ? "both sides" : (k.side === "Ours" ? labels.ours : labels.theirs).toLowerCase());
  const thing = (k: Kept_Serialize) => {
    if (k.kind === "File") return KIND.File;
    const name = `${KIND[k.kind]} “${oneLine(k.name)}”`;
    if (k.removed) return `removed ${name}`;
    if (k.renamed_from != null) return `${KIND[k.kind]} “${oneLine(k.renamed_from)}” renamed to “${oneLine(k.name)}”`;
    return name;
  };
  const both = kept.some((k) => k.side === "Both") || (kept.some((k) => k.side === "Ours") && kept.some((k) => k.side === "Theirs"));
  const named = kept.slice(0, MOST_NAMED).map((k) => `${thing(k)} (${side(k)})`);
  const more = kept.length > MOST_NAMED ? `, and ${kept.length - MOST_NAMED} more` : "";
  return `${both ? "Kept both" : "Kept"}: ${named.join(", ")}${more}.`;
}

/** The line about a part to check: both sides changed members of `name` side by side. */
export function checkLine(name: string): string {
  return `Both sides changed parts of ${oneLine(name)} that sit side by side. Check that they still fit together.`;
}

/** `repoId` and `path`: the file in the editor; `op`: the operation in progress, which names the sides, null for none. */
type PanelProps = { repoId: RepoId; path: string; op: OpKind | null };

/** The conflict editor's part for a file resolved automatically: what was kept, what to check, `Accept`, `Put the conflict back`. */
export function AutoPanel({ repoId, path, op }: PanelProps) {
  const files = useAutoResolved(repoId);
  const running = useWriteInFlight(repoId);
  const file = files.find((f) => f.path === path);
  if (!file) return null;
  const labels = conflictLabels(op);
  return (
    <div role="note" aria-label="Resolved automatically" className="flex shrink-0 flex-wrap items-center gap-x-3 gap-y-1 border-b border-line bg-surface px-3 py-1 text-xs">
      <div className="min-w-0 flex-1">
        <p>
          <span className="font-medium">Resolved automatically, not accepted yet.</span> Look at the result, then accept it or put the conflict back.{" "}
          <span className="select-text text-fg-muted">{keptLine(file.kept, labels)}</span>
        </p>
        {file.check.map((name) => (
          <p key={name} className="select-text">
            <span className="font-medium text-warn">Check:</span> {checkLine(name)}
          </p>
        ))}
      </div>
      <span className="flex shrink-0 gap-1.5">
        <GateButton
          label="Accept"
          running={running}
          mine={`Accepting ${path}`}
          title="Marks this file resolved as it is on disk, if it still holds what was resolved"
          className="border-accent text-accent hover:bg-raised"
          onPress={andKeepFocus(() => acceptOne(repoId, path))}
        />
        <GateButton
          label="Put the conflict back"
          running={running}
          mine={`Putting the conflict back in ${path}`}
          title="Gives the file back what it held before it was resolved automatically, with its conflict markers"
          className="border-border hover:bg-raised"
          onPress={andKeepFocus(() => putBack(repoId, path))}
        />
      </span>
    </div>
  );
}

/** Tests only. */
export function clearAutoRuns(): void {
  ran.clear();
  unread.clear();
  reads.clear();
  changed();
}
