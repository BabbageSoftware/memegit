/**
 * `New repository` (the tab bar's `New…`), which makes a new repository locally or on
 * GitHub, and `Publish to GitHub…`, which publishes the open repository to GitHub.
 *
 * `New repository` offers two choices. `Local only` is today's flow: the core's folder
 * dialog and `git init` (`repoInitDialog`), nothing else. `On GitHub` is a form: the folder,
 * chosen only with the core's own folder dialog (`githubPickFolder`; the core accepts no
 * other); `Owner` (the account first, then the organisations, as `githubOwners` lists
 * them); `Name`, prefilled from the folder's last part and prefilled again when another
 * folder is chosen, unless the person edited it; `Description`; `Private`, ticked. While
 * no account is connected `On GitHub` is disabled and `Connect…` opens the existing
 * Connect dialog; once connected the form is offered without reopening.
 *
 * `Publish to GitHub…` is the same form without the folder, for the open repository. It
 * asks for a remote name only when `origin` is taken (prefilled with the account's login),
 * checked against the remotes the references read lists, with no call to the core while
 * typing. It runs as the repository's one write.
 *
 * The sign-in's status and the owners are asked once when a dialog opens (and again after
 * a connect), never on render. The fields are checked here, with short sentences under
 * each; the core checks again, and its refusal (the app's sentence, never GitHub's text) is
 * shown in the dialog with every field kept. Once something was made the core answers with
 * what exists (`notice`): the dialog closes and the sentence is a notice.
 */
import { useEffect, useId, useRef, useState, type FormEvent, type ReactNode, type RefObject } from "react";
import { commands, type CoreError, type NewRepo_Deserialize } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { busyText } from "../actions/types";
import { Modal } from "../layout/Modal";
import { cancelWrite, useWriteInFlight } from "../layout/writeGate";
import { notifyError } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { write, type Workbench } from "../refs/actions";
import { newOpId } from "../remotes/ops";
import { tellAccount } from "./account";
import { ConnectDialog } from "./ConnectDialog";
import { NOT_SET_UP } from "./sentences";
import { originTaken, remoteNameProblem } from "./remoteName";

export { originTaken, REMOTE_EMPTY, REMOTE_INVALID, remoteNameProblem, remoteTaken } from "./remoteName";

/** Under Name: nothing typed (in `New repository`, shown once a folder is chosen or the name was edited; in `Publish`, at once). */
export const NAME_EMPTY = "Give the repository a name.";
/** Under Name: a character GitHub does not take. */
export const NAME_CHARS = 'Use only letters, digits, ".", "-" and "_".';
/** Under Name: past GitHub's 100 characters. */
export const NAME_LONG = "A name is at most 100 characters.";
/** Under Name: `.`, `..` or `.git`. */
export const NAME_RESERVED = 'A name cannot be ".", ".." or ".git".';
/** Under Name: a name starting with `-`. */
export const NAME_DASH = 'A name cannot start with "-".';
/** Under Description: past 350 characters. */
export const DESCRIPTION_LONG = "A description is at most 350 characters.";
/** Under Description: a line break or another control or format character. */
export const DESCRIPTION_LINE = "A description is one line of plain text.";
/** Said with no account connected, beside `Connect…`. */
export const NOT_CONNECTED = "Connect to GitHub to create repositories there.";
/** In the folder line before one is chosen. */
export const NO_FOLDER = "No folder chosen";

/** What is wrong with repository name `name`; null when GitHub's rule accepts it. */
export function nameProblem(name: string): string | null {
  if (name === "") return NAME_EMPTY;
  if (!/^[A-Za-z0-9._-]*$/.test(name)) return NAME_CHARS;
  if (name.length > 100) return NAME_LONG;
  if (name === "." || name === ".." || name === ".git") return NAME_RESERVED;
  if (name.startsWith("-")) return NAME_DASH;
  return null;
}

/** Control and format characters (a line break among them), and the Unicode line and paragraph separators. */
const NOT_PLAIN = /[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/u;

/** What is wrong with description `text`; null when it may be sent. */
export function descriptionProblem(text: string): string | null {
  if ([...text].length > 350) return DESCRIPTION_LONG;
  if (NOT_PLAIN.test(text)) return DESCRIPTION_LINE;
  return null;
}

/** The last part of folder `path`. */
function lastPart(path: string): string {
  const parts = path.split("/").filter((p) => p !== "");
  return parts[parts.length - 1] ?? "";
}

/**
 * The sign-in as a dialog needs it: set up in this build (`setUp`), connected
 * (`connected`), the account's login (`login`, prefilled as a remote name). Never the
 * token.
 */
export type Account = { setUp: boolean; connected: boolean; login: string | null };

/**
 * The sign-in's status (and, with `withOwners`, the owners), asked when the dialog opens
 * and again by `reread` (after a connect); null until the core has answered.
 */
export function useGithubAccount(withOwners: boolean): { account: Account | null; owners: string[]; reread: () => void } {
  const [account, setAccount] = useState<Account | null>(null);
  const [owners, setOwners] = useState<string[]>([]);
  const alive = useRef(true);
  const report = (e: unknown) => notifyError(toCoreError(e));
  const read = () => {
    commands.githubStatus().then(
      (s) => {
        // What the dialog learned, the profile button shows too.
        if (s) tellAccount(s);
        if (alive.current) setAccount({ setUp: s?.set_up === true, connected: s?.connected === true, login: s?.login ?? null });
      },
      report,
    );
    if (withOwners) commands.githubOwners(null).then((o) => alive.current && setOwners(o ?? []), report);
  };
  useEffect(() => {
    alive.current = true;
    read();
    return () => {
      alive.current = false;
    };
  }, []);
  return { account, owners, reread: read };
}

/** The dialogs' text fields and selects. */
const field = "rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent";
/** The dialogs' secondary buttons. */
const button = "rounded border border-border px-3 py-1 hover:bg-surface focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50";
/** The dialogs' main button (`Create`, `Publish`). */
const primary =
  "rounded border border-accent px-3 py-1 font-medium text-accent hover:bg-surface disabled:border-border disabled:text-fg-muted disabled:hover:bg-transparent";

/** A field's label, the field, and the sentence under it when there is one. */
function Field({ label, problem, children }: { label: string; problem: string | null; children: (describedBy: string | undefined) => ReactNode }) {
  const id = useId();
  return (
    <div className="flex flex-col gap-1">
      <label className="flex flex-col gap-1">
        <span className="text-xs text-fg-muted">{label}</span>
        {children(problem ? id : undefined)}
      </label>
      {problem && (
        <p id={id} className="select-text text-xs text-danger">
          {problem}
        </p>
      )}
    </div>
  );
}

/** The form's values. */
type Values = { owner: string; name: string; description: string; private: boolean };

/** Owner, Name, Description and Private. */
function RepoFields({
  owners,
  values,
  onChange,
  nameInput,
  showEmptyName,
}: {
  owners: string[];
  values: Values;
  onChange: (change: Partial<Values>) => void;
  nameInput: RefObject<HTMLInputElement | null>;
  showEmptyName: boolean;
}) {
  const named = nameProblem(values.name);
  const described = descriptionProblem(values.description);
  return (
    <>
      <Field label="Owner" problem={null}>
        {() => (
          <select value={values.owner} onChange={(e) => onChange({ owner: e.target.value })} className={field}>
            {owners.map((o) => (
              <option key={o} value={o}>
                {oneLine(o)}
              </option>
            ))}
          </select>
        )}
      </Field>
      <Field label="Name" problem={named === NAME_EMPTY && !showEmptyName ? null : named}>
        {(describedBy) => (
          <input
            ref={nameInput}
            value={values.name}
            spellCheck={false}
            autoCapitalize="off"
            autoCorrect="off"
            autoComplete="off"
            aria-describedby={describedBy}
            onChange={(e) => onChange({ name: e.target.value })}
            className={field}
          />
        )}
      </Field>
      <Field label="Description" problem={described}>
        {(describedBy) => (
          <input
            value={values.description}
            placeholder="optional"
            aria-describedby={describedBy}
            onChange={(e) => onChange({ description: e.target.value })}
            className={field}
          />
        )}
      </Field>
      <label className="flex items-center gap-2">
        <input type="checkbox" checked={values.private} onChange={(e) => onChange({ private: e.target.checked })} />
        <span>Private</span>
      </label>
    </>
  );
}

/** Whether the form's own checks pass. */
function valid(owners: string[], v: Values): boolean {
  return owners.includes(v.owner) && nameProblem(v.name) === null && descriptionProblem(v.description) === null;
}

/** The owner shown: the one chosen while it is listed, else the first listed (the account). */
function ownerOf(owners: string[], chosen: string): string {
  return owners.includes(chosen) ? chosen : (owners[0] ?? "");
}

/** `Connect…` and why, while not connected; the sentence alone when sign-in is not set up. */
function NotConnected({ account, onConnect }: { account: Account; onConnect: () => void }) {
  if (!account.setUp) return <p className="text-xs text-fg-muted">{NOT_SET_UP}</p>;
  return (
    <div className="flex items-center gap-2">
      <span className="flex-1 text-xs text-fg-muted">{NOT_CONNECTED}</span>
      <button type="button" className={button} onClick={onConnect}>
        Connect…
      </button>
    </div>
  );
}

/** What `New repository` is opened with, from the tab bar. */
type NewProps = {
  /** Closes the dialog: Cancel or Escape while idle, `Choose folder…` (before `onLocal`), or once the core answered a create with what it made. */
  onClose: () => void;
  /** `Local only`: today's flow, the core's folder dialog and `git init`. */
  onLocal: () => void;
  /** A repository was created and opened in a tab: the session is read again. */
  onCreated: () => void;
};

/** `New repository`: `Local only` or `On GitHub`; see the header. */
export function NewRepositoryDialog({ onClose, onLocal, onCreated }: NewProps) {
  const titleId = useId();
  const { account, owners, reread } = useGithubAccount(true);
  const connected = account?.connected === true;
  const [where, setWhere] = useState<"local" | "github">("local");
  const [folder, setFolder] = useState<string | null>(null);
  const [values, setValues] = useState<Values>({ owner: "", name: "", description: "", private: true });
  const [nameEdited, setNameEdited] = useState(false);
  const [connecting, setConnecting] = useState(false);
  const [refusal, setRefusal] = useState<string | null>(null);
  // The create in flight: its operation id, which Cancel stops.
  const [sending, setSending] = useState<string | null>(null);
  const [cancelling, setCancelling] = useState(false);
  const localRadio = useRef<HTMLInputElement>(null);
  const nameInput = useRef<HTMLInputElement>(null);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  const github = where === "github" && connected;
  const v = { ...values, owner: ownerOf(owners, values.owner) };
  const change = (c: Partial<Values>) => {
    if (c.name !== undefined) setNameEdited(true);
    setRefusal(null);
    setValues((old) => ({ ...old, ...c }));
  };

  const pickFolder = () =>
    commands.githubPickFolder().then(
      (picked) => {
        if (!alive.current || !picked) return;
        setFolder(picked);
        setRefusal(null);
        if (!nameEdited) setValues((old) => ({ ...old, name: oneLine(lastPart(picked)) }));
      },
      (e) => notifyError(toCoreError(e)),
    );

  const cancel = () => {
    if (sending === null || cancelling) return;
    setCancelling(true);
    commands.opCancel(sending).then(undefined, (e) => notifyError(toCoreError(e)));
  };

  function submit(e: FormEvent) {
    e.preventDefault();
    if (sending !== null) return;
    if (where === "local") {
      onClose();
      onLocal();
      return;
    }
    if (!github || folder === null || !valid(owners, v)) return;
    const opId = newOpId();
    const input: NewRepo_Deserialize = { folder, owner: v.owner, name: v.name, description: v.description, private: v.private };
    setSending(opId);
    setRefusal(null);
    commands.githubCreate(input, opId).then(
      (out) => {
        if (out.repo) onCreated();
        if (out.notice) notifyError({ kind: "Io", message: out.notice, detail: null });
        if (alive.current) onClose();
      },
      (err) => {
        const error = toCoreError(err);
        if (!alive.current) {
          if (error.kind !== "Cancelled") notifyError(error);
          return;
        }
        setSending(null);
        setCancelling(false);
        setRefusal(error.message);
      },
    );
  }

  const blocked = sending !== null || (where === "github" && (!github || folder === null || !valid(owners, v)));

  return (
    <Modal rank="dialog" initialFocus={() => localRadio.current} onEscape={() => (sending !== null ? cancel() : onClose())}>
      {() => (
        <form
          role="dialog"
          aria-modal="true"
          aria-labelledby={titleId}
          onSubmit={submit}
          className="flex max-h-full w-full max-w-md flex-col gap-3 overflow-y-auto rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
        >
          <h2 id={titleId} className="font-semibold">
            New repository
          </h2>
          <div role="radiogroup" aria-label="Where" className="flex flex-col gap-1">
            <label className="flex items-center gap-2">
              <input ref={localRadio} type="radio" name="where" checked={where === "local"} disabled={sending !== null} onChange={() => setWhere("local")} />
              <span>Local only</span>
            </label>
            <label className="flex items-center gap-2">
              <input type="radio" name="where" checked={where === "github"} disabled={!connected || sending !== null} onChange={() => setWhere("github")} />
              <span className={connected ? "" : "text-fg-muted"}>On GitHub</span>
            </label>
            {account !== null && !connected && <NotConnected account={account} onConnect={() => setConnecting(true)} />}
          </div>
          {github && (
            <fieldset disabled={sending !== null} className="flex flex-col gap-3">
              <div className="flex flex-col gap-1">
                <span className="text-xs text-fg-muted">Folder</span>
                <div className="flex items-center gap-2">
                  <span data-testid="github-folder" className={`min-w-0 flex-1 truncate font-mono text-xs ${folder ? "" : "text-fg-muted"}`}>
                    {folder ? oneLine(folder) : NO_FOLDER}
                  </span>
                  <button type="button" aria-label="Choose folder…" className={button} onClick={pickFolder}>
                    Choose…
                  </button>
                </div>
              </div>
              <RepoFields owners={owners} values={v} onChange={change} nameInput={nameInput} showEmptyName={folder !== null || nameEdited} />
            </fieldset>
          )}
          {refusal && (
            <p role="alert" className="select-text text-xs break-words text-danger">
              {refusal}
            </p>
          )}
          <div className="flex items-center justify-end gap-2">
            {sending !== null && (
              <span role="status" className="flex-1 text-xs text-fg-muted">
                {cancelling ? "Cancelling…" : "Creating the repository on GitHub…"}
              </span>
            )}
            <button type="button" className={button} disabled={cancelling} onClick={() => (sending !== null ? cancel() : onClose())}>
              Cancel
            </button>
            <button type="submit" disabled={blocked} className={primary}>
              {where === "local" ? "Choose folder…" : "Create"}
            </button>
          </div>
          {connecting && (
            <ConnectDialog
              onConnected={() => {
                setConnecting(false);
                reread();
              }}
              onClose={() => setConnecting(false)}
            />
          )}
        </form>
      )}
    </Modal>
  );
}

export default NewRepositoryDialog;

/** What `Publish to GitHub…` is opened with. */
type PublishProps = {
  /** The open repository's workbench: its remotes (for the remote name) and the write gate. */
  bench: Workbench;
  /** The repository's name, the name prefilled. */
  name: string;
  /** Closes the dialog: Cancel or Escape while idle, a publish done, or a push the sign-in could not answer. */
  onClose: () => void;
};

/** `Publish to GitHub…`: the open repository created on GitHub, added as a remote, its branch pushed. */
export function PublishDialog({ bench, name, onClose }: PublishProps) {
  const titleId = useId();
  const { account, owners, reread } = useGithubAccount(true);
  const connected = account?.connected === true;
  const remotes = bench.refs()?.remote_names ?? [];
  const asksRemote = originTaken(remotes);
  const [values, setValues] = useState<Values>({ owner: "", name: oneLine(name), description: "", private: true });
  const [remote, setRemote] = useState<string | null>(null);
  const [connecting, setConnecting] = useState(false);
  const [refusal, setRefusal] = useState<string | null>(null);
  const [sending, setSending] = useState(false);
  const running = useWriteInFlight(bench.repoId);
  const busy = sending ? null : busyText(running);
  const nameInput = useRef<HTMLInputElement>(null);
  const alive = useRef(true);
  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
    };
  }, []);

  const v = { ...values, owner: ownerOf(owners, values.owner) };
  // The remote's name: `origin` when free; else the field, prefilled with the login.
  const remoteName = asksRemote ? (remote ?? account?.login ?? "") : "origin";
  const remoteProblem = asksRemote ? remoteNameProblem(remoteName, remotes) : null;
  const change = (c: Partial<Values>) => {
    setRefusal(null);
    setValues((old) => ({ ...old, ...c }));
  };

  function submit(e: FormEvent) {
    e.preventDefault();
    if (blocked) return;
    setSending(true);
    setRefusal(null);
    const input: NewRepo_Deserialize = {
      publish: { id: bench.repoId, remote: remoteName },
      owner: v.owner,
      name: v.name,
      description: v.description,
      private: v.private,
    };
    // A push the GitHub sign-in could not answer is not the dialog's to show: the write
    // raises its one notice, which offers Connect…
    const handled = (e: CoreError) => e.kind !== "SignInFailed" && alive.current;
    write(bench, "Publishing to GitHub", (opId) => commands.githubCreate(input, opId), handled).then((r) => {
      if (r?.ok) {
        // The core's sentence may name the branch as it is (that it could not be set to follow
        // the new remote): shown on one line, by the name rule.
        if (r.value.notice) notifyError({ kind: "Io", message: oneLine(r.value.notice), detail: null });
        if (alive.current) onClose();
        return;
      }
      // The repository exists on GitHub: the dialog closes, as for any failed push.
      if (r && r.error.kind === "SignInFailed") {
        if (alive.current) onClose();
        return;
      }
      if (!alive.current) return;
      setSending(false);
      if (r && !r.ok) setRefusal(r.error.message);
    });
  }

  const blocked = sending || busy !== null || !connected || !valid(owners, v) || remoteProblem !== null;
  const cancel = () => cancelWrite(bench.repoId, (e) => notifyError(toCoreError(e)));

  return (
    <Modal rank="dialog" initialFocus={() => nameInput.current} onEscape={() => (sending ? cancel() : onClose())}>
      {() => (
        <form
          role="dialog"
          aria-modal="true"
          aria-labelledby={titleId}
          onSubmit={submit}
          className="flex max-h-full w-full max-w-md flex-col gap-3 overflow-y-auto rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
        >
          <h2 id={titleId} className="font-semibold">
            Publish to GitHub
          </h2>
          {account !== null && !connected && <NotConnected account={account} onConnect={() => setConnecting(true)} />}
          <fieldset disabled={sending || !connected} className="flex flex-col gap-3">
            <RepoFields owners={owners} values={v} onChange={change} nameInput={nameInput} showEmptyName />
            {asksRemote && (
              <Field label="Remote name" problem={remoteProblem}>
                {(describedBy) => (
                  <input
                    value={remoteName}
                    spellCheck={false}
                    autoCapitalize="off"
                    autoCorrect="off"
                    autoComplete="off"
                    aria-describedby={describedBy}
                    onChange={(e) => {
                      setRemote(e.target.value);
                      setRefusal(null);
                    }}
                    className={field}
                  />
                )}
              </Field>
            )}
          </fieldset>
          {refusal && (
            <p role="alert" className="select-text text-xs break-words text-danger">
              {refusal}
            </p>
          )}
          {busy && <p className="text-xs text-fg-muted">{busy}.</p>}
          <div className="flex items-center justify-end gap-2">
            {sending && (
              <span role="status" className="flex-1 text-xs text-fg-muted">
                Publishing to GitHub…
              </span>
            )}
            <button type="button" className={button} onClick={() => (sending ? cancel() : onClose())}>
              Cancel
            </button>
            <button type="submit" disabled={blocked} className={primary}>
              Publish
            </button>
          </div>
          {connecting && (
            <ConnectDialog
              onConnected={() => {
                setConnecting(false);
                reread();
              }}
              onClose={() => setConnecting(false)}
            />
          )}
        </form>
      )}
    </Modal>
  );
}
