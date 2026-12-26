/**
 * The Create pull request dialog: From (the current branch, as text, with
 * `as NAME on REMOTE` when it is pushed to a branch of another name), Into, Title,
 * Description, Reviewers, Assignees, Labels and Draft; the line above the buttons says
 * what pressing the button will do. Mounted while open only, and loaded only when first
 * opened.
 *
 * It opens with what the core read when the entry was chosen (`PrPrepare`, no request to
 * GitHub). Into is preset with the branch the menu named when the remote has it (a branch
 * the remote lacks leaves Into empty), else, when the menu named none, with the core's
 * preset. The people (Reviewers and Assignees) and the labels are asked for when it
 * opens, each by itself; one that has not loaded never blocks creating. The last lists are
 * kept for the repository (`lists.ts`): shown at once while asked again, a failed re-ask
 * keeping them silently. A failed list read asks the chips again, so how the account
 * stands is learned. The account's own login, read from the same status the Settings
 * section reads, is left out of Reviewers (GitHub refuses the author); with none known (or
 * the read failed, which is not reported), nobody is.
 *
 * Pressing the button (or ⌘↩, Ctrl+Enter off macOS) sends one create (`createPull`); a
 * second press while one runs sends nothing. Meanwhile every field is disabled and the button reads
 * `Pushing…`, then `Creating…`; Cancel cancels the push while it runs and is disabled
 * during the requests to GitHub. A pull request created closes the dialog (the
 * notification follows from `createPull`); a refusal leaves it open with the sentence and
 * every field as it was (the core's sentence shown through `visibleText`); a cancelled push
 * leaves it as it was, with nothing said. Escape with the focused picker's list shown
 * closes that list only; otherwise it cancels while idle only.
 *
 * Title and description are capped in characters (code points), as the core counts them:
 * what is typed or pasted past the limit is cut at a character, never inside a pair.
 *
 * Title and description are only ever sent with `prCreate`: they are kept in this
 * dialog's state and nowhere else.
 *
 * When the repository on GitHub is a fork (as the pull requests' list says: asked for when
 * the dialog opens with none held), `Into repository` offers the fork itself or the one it
 * was forked from, the default. Into the parent, Into is its default branch, the only one
 * the core takes. A pull request created asks the pull requests' list again.
 */
import { useEffect, useId, useRef, useState } from "react";
import { commands, type Label_Serialize as Label, type PrPrepare_Serialize as PrPrepare, type PullParent_Serialize as PullParent, type RepoId } from "../../ipc/bindings";
import { isMac, modPressed } from "../../platform";
import { toCoreError } from "../../ipc/errors";
import { busyText } from "../actions/types";
import { Modal } from "../layout/Modal";
import { cancelWrite, useRunningWrite, useWriteInFlight } from "../layout/writeGate";
import { appContext } from "../actions/context";
import { notifyError } from "../oplog/Notice";
import { addNotification } from "../notify/store";
import { oneLine, visibleText } from "../oplog/text";
import type { Workbench } from "../refs/actions";
import { createPull, type Phase } from "./create";
import { keepList, keptList, listsAge, type KeptList, type ListKind } from "./lists";
import { Picker, type PickState } from "./Picker";
import * as t from "./pullText";
import { refreshList, startList, useHeldList } from "./listStore";
import { tellAccount } from "../github/account";
import { pullsKey, refreshPulls } from "./store";

/** The label of the fork's choice between itself and the repository it was forked from. */
export const INTO_REPOSITORY = "Into repository";

/** The most characters of a title. */
export const MAX_TITLE = 256;
/** The most characters of a description. */
export const MAX_BODY = 65_536;

/** `s` cut to at most `most` characters (code points, as the core counts), never inside a pair. */
export function cutTo(s: string, most: number): string {
  // No more UTF-16 units than allowed: no more characters either.
  if (s.length <= most) return s;
  let at = 0;
  for (let n = 0; n < most && at < s.length; n++) at += s.codePointAt(at)! > 0xffff ? 2 : 1;
  return s.slice(0, at);
}
/** The most reviewers chosen. */
export const MOST_REVIEWERS = 15;
/** The most assignees chosen. */
export const MOST_ASSIGNEES = 10;
/** The most labels chosen. */
export const MOST_LABELS = 20;

/** What the dialog is opened with, from the entry chosen. */
type Props = {
  /** The repository's workbench: its id, its references (for the chip's key) and the write gate. */
  bench: Workbench;
  /** What the core read when the entry was chosen (`prEntry`): branch, remote, Into's list and preset, the title, how the branch stands against its remote. */
  prepare: PrPrepare;
  /** The branch the entry named, preset in Into when the remote has it. */
  target: string | null;
  /** Closes the dialog: after a create, or Cancel or Escape while idle (Escape with a picker's list open closes only the list). */
  onClose: () => void;
};

/** An entry that is its own name (a login, or a branch in Into); the picker shows it through `oneLine`. */
const self = (s: string) => s;
/** A label is chosen and shown by its name. */
const labelName = (l: Label) => l.name;
/** A label's colour as GitHub gave it; the picker draws it only when it is six hex digits. */
const labelColour = (l: Label) => l.colour ?? null;

/** A kept list as the picker's state; none kept is `loading`. */
const shown = <T,>(list: KeptList<T> | undefined): PickState<T> => (list ? { kind: "ready", entries: list.entries, capped: list.capped } : { kind: "loading" });

/**
 * A list asked for again each time `ask` changes, the one kept for the repository shown
 * meanwhile. Its failure is shown in its picker when none is kept (kept, it stays,
 * silently), and `failed` is told either way.
 */
function useList<T>(repoId: RepoId, kind: ListKind, load: () => Promise<KeptList<T>>, ask: number, failed: () => void): PickState<T> {
  const [state, setState] = useState<PickState<T>>(() => shown(keptList<T>(repoId, kind)));
  useEffect(() => {
    let alive = true;
    const askedAt = listsAge();
    const before = keptList<T>(repoId, kind);
    setState(shown(before));
    load().then(
      (list) => {
        keepList(repoId, kind, list, askedAt);
        if (alive) setState({ kind: "ready", entries: list.entries, capped: list.capped });
      },
      // Shown in the picker, as its sentence: never a notice (the dialog may be closed).
      () => {
        if (!alive) return;
        failed();
        if (before === undefined) setState({ kind: "failed" });
      },
    );
    return () => {
      alive = false;
    };
  }, [ask]);
  return state;
}

/**
 * The dialog itself, for the repository of `bench`; see the header for what it shows and
 * when it sends. Title and description leave its state only in the create it sends
 * (`createPull`, then `prCreate`).
 */
export function CreatePullDialog({ bench, prepare, target, onClose }: Props) {
  const { repoId } = bench;
  const titleId = useId();
  const box = useRef<HTMLDivElement>(null);
  // The chip's key the dialog was opened for: a create's number is held only for it.
  const [key] = useState(() => {
    const refs = bench.refs();
    return refs ? pullsKey(refs) : null;
  });
  const [into, setInto] = useState<string[]>(() => {
    const first = target !== null ? target : (prepare.preset ?? null);
    return first !== null && prepare.targets.includes(first) ? [first] : [];
  });
  const [title, setTitle] = useState(prepare.title);
  const [body, setBody] = useState("");
  const [reviewers, setReviewers] = useState<string[]>([]);
  const [assignees, setAssignees] = useState<string[]>([]);
  const [labels, setLabels] = useState<string[]>([]);
  const [draft, setDraft] = useState(false);
  const [peopleAsk, setPeopleAsk] = useState(0);
  const [labelsAsk, setLabelsAsk] = useState(0);
  // A failed read may be a sign-in GitHub no longer accepts: the chips' answer says.
  const failed = () => refreshPulls(repoId);
  const people = useList(repoId, "people", () => commands.prPeople(repoId), peopleAsk, failed);
  const labelList = useList(repoId, "labels", () => commands.prLabels(repoId), labelsAsk, failed);
  const [login, setLogin] = useState<string | null>(null);
  const [phase, setPhase] = useState<Phase | null>(null);
  const [error, setError] = useState<string | null>(null);
  const sending = useRef(false);
  const alive = useRef(true);
  const running = useRunningWrite(repoId);
  const busy = busyText(useWriteInFlight(repoId));
  // A fork's parent, as the pull requests' list holds it; the list is asked for when none is held.
  const held = useHeldList(repoId);
  const listed = held.shown.kind === "listed" ? held.shown.list : null;
  // Latched: the parent the dialog has seen is never dropped while it is open (a list gone
  // unknown does not move the pull request back to the fork); one that first arrives after
  // the person changed the form shows up with the fork kept chosen.
  const [seen, setSeen] = useState<{ parent: PullParent; fork: string } | null>(() =>
    listed?.parent ? { parent: listed.parent, fork: listed.repo_key } : null,
  );
  const parent = seen?.parent ?? null;
  const [toFork, setToFork] = useState(false);
  const intoParent = parent !== null && !toFork;
  useEffect(() => {
    if (held.shown.kind === "unknown") startList(repoId);
  }, [repoId]);

  useEffect(() => {
    alive.current = true;
    commands.githubStatus().then(
      (s) => {
        // What the dialog learned, the profile button shows too.
        if (s) tellAccount(s);
        if (alive.current) setLogin(s?.login ?? null);
      },
      // Not reported: with no login known nobody is left out of Reviewers, and the
      // dialog's own requests say what is wrong.
      () => {},
    );
    return () => {
      alive.current = false;
    };
  }, []);

  // What the form opened with, to tell whether the person has changed it.
  const [opened] = useState(() => ({ into: into[0] ?? null, title }));
  const changed =
    (into[0] ?? null) !== opened.into ||
    title !== opened.title ||
    body !== "" ||
    reviewers.length > 0 ||
    assignees.length > 0 ||
    labels.length > 0 ||
    draft;
  useEffect(() => {
    if (!listed?.parent) return;
    if (seen === null && changed) setToFork(true);
    setSeen({ parent: listed.parent, fork: listed.repo_key });
  }, [listed]);

  const own = login?.toLowerCase() ?? null;
  const reviewerList: PickState<string> =
    people.kind === "ready" && own !== null ? { ...people, entries: people.entries.filter((p) => p.toLowerCase() !== own) } : people;

  const { standing, remote, remote_branch: remoteBranch, branch } = prepare;
  const ahead = typeof standing === "object" && standing !== null && "Ahead" in standing ? standing.Ahead : null;
  const push = standing === "NotOnRemote" || ahead !== null;
  const diverged = standing === "BehindOrDiverged";
  const line =
    standing === "NotOnRemote" ? t.notOnRemote(remote)
    : ahead !== null ? t.aheadOf(ahead, remote, remoteBranch)
    : diverged ? t.diverged(remote, remoteBranch)
    : standing === "NotCompared" ? t.NOT_COMPARED
    : null;

  const locked = phase !== null;
  const base = intoParent ? (parent.base ?? null) : (into[0] ?? null);
  const blocked = locked || diverged || title.trim() === "" || base === null || busy !== null;

  function send() {
    if (sending.current || blocked) return;
    sending.current = true;
    setError(null);
    const input = { branch, remote, remote_branch: remoteBranch, target: base!, title, body, draft, reviewers, assignees, labels, push, ...(intoParent ? { into_parent: true } : {}) };
    // Named now: the tab may be gone, with its name, by the time the core answers.
    const repository = appContext()?.tabs.find((tab) => tab.id === repoId)?.name ?? null;
    createPull(repoId, input, key, (p) => alive.current && setPhase(p)).then((end) => {
      sending.current = false;
      if (end.kind === "done") refreshList(repoId);
      if (!alive.current) {
        // Closed while it ran (its tab closed): the refusal is told in a notice, unless a
        // sign-in failure, which the run told already.
        if (end.kind === "refused" && end.error.kind !== "SignInFailed") {
          const e = end.error;
          addNotification({
            kind: "error",
            message: repository === null ? e.message : t.refusedIn(repository, e.message),
            detail: e.detail ?? null,
            logEntry: typeof e.log_entry === "number" ? e.log_entry : null,
            repoId,
          });
        }
        return;
      }
      if (end.kind === "done") {
        onClose();
        return;
      }
      setPhase(null);
      if (end.kind === "refused") setError(end.message);
    });
  }

  function cancel() {
    if (phase === null) onClose();
    else if (phase === "pushing") cancelWrite(repoId, (e) => notifyError(toCoreError(e)));
  }

  const button = "rounded border border-border px-3 py-1 hover:bg-surface disabled:text-fg-muted disabled:hover:bg-transparent";
  const field = "rounded border border-border bg-bg px-2 py-1 text-xs outline-none focus:border-accent disabled:text-fg-muted";
  const word = phase === "pushing" ? t.PUSHING : phase === "creating" ? t.CREATING : push ? t.PUSH_AND_CREATE : t.CREATE;

  return (
    <Modal
      rank="dialog"
      initialFocus={() => box.current?.querySelector<HTMLElement>("[role=combobox]") ?? null}
      onEscape={() => phase === null && onClose()}
      onKey={(e) => {
        // Escape with the focused picker's list shown is the picker's: it goes on to its field, which closes the list.
        const focused = document.activeElement;
        if (e.key === "Escape" && focused?.matches('[role=combobox][aria-expanded="true"]') && box.current?.contains(focused)) return true;
        // ⌘↩ on macOS (with or without Control, as before), Ctrl+Enter elsewhere, sends; off
        // macOS never with Alt (Windows reports AltGr as Ctrl+Alt).
        if (e.key !== "Enter" || !(isMac() ? e.metaKey : modPressed(e) && !e.altKey)) return false;
        e.preventDefault();
        e.stopPropagation();
        send();
        return true;
      }}
    >
      {() => (
        <div
          ref={box}
          role="dialog"
          aria-modal="true"
          aria-labelledby={titleId}
          className="flex max-h-full w-full max-w-lg flex-col gap-3 overflow-y-auto rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
        >
          <h2 id={titleId} className="font-semibold">
            {t.DIALOG_TITLE}
          </h2>
          <div className="flex flex-col gap-0.5">
            <span className="text-xs text-fg-muted">{t.FROM}</span>
            <span className="truncate font-mono text-xs">{oneLine(branch)}</span>
            {remoteBranch !== branch && <span className="text-xs text-fg-muted">{t.asOn(remoteBranch, remote)}</span>}
          </div>
          {seen !== null && (
            <label className="flex flex-col gap-1">
              <span className="text-xs text-fg-muted">{INTO_REPOSITORY}</span>
              <select value={toFork ? "fork" : "parent"} disabled={locked} onChange={(e) => setToFork(e.target.value === "fork")} className={field}>
                <option value="parent">{`${oneLine(seen.parent.owner)}/${oneLine(seen.parent.name)}`}</option>
                <option value="fork">{oneLine(seen.fork)}</option>
              </select>
            </label>
          )}
          {intoParent ?
            <Picker
              key="parent"
              label={t.INTO}
              state={{ kind: "ready", entries: parent.base === null ? [] : [parent.base], capped: false }}
              nameOf={self}
              chosen={parent.base === null ? [] : [parent.base]}
              onChange={() => {}}
              limit={1}
              single
              disabled
            />
          : <Picker
              key="fork"
              label={t.INTO}
              state={{ kind: "ready", entries: prepare.targets, capped: false }}
              nameOf={self}
              chosen={into}
              onChange={setInto}
              limit={1}
              single
              disabled={locked}
            />
          }
          <label className="flex flex-col gap-1">
            <span className="text-xs text-fg-muted">{t.TITLE}</span>
            <input
              value={title}
              disabled={locked}
              spellCheck={false}
              autoComplete="off"
              onChange={(e) => setTitle(cutTo(e.target.value, MAX_TITLE))}
              className={field}
            />
          </label>
          <label className="flex flex-col gap-1">
            <span className="text-xs text-fg-muted">{t.DESCRIPTION}</span>
            <textarea
              value={body}
              rows={5}
              disabled={locked}
              onChange={(e) => setBody(cutTo(e.target.value, MAX_BODY))}
              className={`${field} resize-y`}
            />
          </label>
          <Picker
            label={t.REVIEWERS}
            placeholder={t.ADD_REVIEWERS}
            state={reviewerList}
            failed={t.COULD_NOT_LOAD_REVIEWERS}
            onRetry={() => setPeopleAsk((n) => n + 1)}
            nameOf={self}
            chosen={reviewers}
            onChange={setReviewers}
            limit={MOST_REVIEWERS}
            disabled={locked}
          />
          <Picker
            label={t.ASSIGNEES}
            placeholder={t.ADD_ASSIGNEES}
            state={people}
            failed={t.COULD_NOT_LOAD_ASSIGNEES}
            onRetry={() => setPeopleAsk((n) => n + 1)}
            nameOf={self}
            chosen={assignees}
            onChange={setAssignees}
            limit={MOST_ASSIGNEES}
            disabled={locked}
          />
          <Picker
            label={t.LABELS}
            placeholder={t.ADD_LABELS}
            state={labelList}
            failed={t.COULD_NOT_LOAD_LABELS}
            onRetry={() => setLabelsAsk((n) => n + 1)}
            nameOf={labelName}
            colourOf={labelColour}
            chosen={labels}
            onChange={setLabels}
            limit={MOST_LABELS}
            disabled={locked}
          />
          <label className="flex items-center gap-2 self-start">
            <input type="checkbox" checked={draft} disabled={locked} onChange={(e) => setDraft(e.target.checked)} />
            <span>{t.DRAFT}</span>
          </label>
          {line && <p className={`text-xs ${diverged ? "text-danger" : "text-fg-muted"}`}>{line}</p>}
          {error && (
            <p role="alert" className="select-text text-xs break-words text-danger">
              {visibleText(error)}
            </p>
          )}
          {busy && !locked && <p className="text-xs text-fg-muted">{busy}.</p>}
          <div className="flex justify-end gap-2">
            <button
              type="button"
              className={button}
              disabled={phase === "creating" || (phase === "pushing" && (running?.cancelling ?? false))}
              onClick={cancel}
            >
              {t.CANCEL}
            </button>
            <button
              type="button"
              disabled={blocked}
              onClick={send}
              className="rounded border border-accent px-3 py-1 font-medium text-accent hover:bg-surface disabled:border-border disabled:text-fg-muted disabled:hover:bg-transparent"
            >
              {word}
            </button>
          </div>
        </div>
      )}
    </Modal>
  );
}

export default CreatePullDialog;
