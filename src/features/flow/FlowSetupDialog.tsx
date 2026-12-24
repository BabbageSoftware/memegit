/**
 * `Set up git flow` (once set up, or naming a branch that does not exist: `Git flow
 * settings`, with `Save`): the production branch among the local branches, the development
 * branch by name, and the prefixes. Mounted while open only.
 *
 * It starts from the repository's own settings, else from `main` (or `master`, or the current
 * branch), `develop` and the usual prefixes. A development branch that does not exist is said
 * beside its field. Before it is created the core checks the settings as set up would,
 * that branch aside (`flowSetupCheck`); a refusal is said under the form and nothing is
 * created. Then it is created, without switching to it, from the active remote's branch of
 * that name when there is one, else from the production branch: the usual `Create branch`
 * step. When that does not succeed nothing is set up and the dialog stays open. Then
 * the settings are written: one step, `Set up git flow`. What the form shows already (the same
 * branch twice, an empty prefix) is said under its field before anything is sent; the core's
 * own refusals are said under the form while the fields stay as sent. Once the dialog is
 * gone (cancelled, or withdrawn) it starts no further write, and what a write already sent
 * answers is shown as the usual notice.
 */
import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { commands, type CoreError, type FlowSettings } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { busyText } from "../actions/types";
import { Modal } from "../layout/Modal";
import { useWriteInFlight } from "../layout/writeGate";
import { notifyError } from "../oplog/Notice";
import { oneLine, visibleText } from "../oplog/text";
import { write, type Workbench } from "../refs/actions";
import { EMPTY_PREFIX, SAME_BRANCH, defaultProduction, developmentStart, flowOf, missingBranch, ready } from "./flow";

type Props = { bench: Workbench; onClose: () => void };

/** A refusal made before any Git command ran: `GitFailed` with no log entry. */
const isRefusal = (e: CoreError) => e.kind === "GitFailed" && e.log_entry == null;

const PREFIXES = [
  { key: "feature", label: "Feature" },
  { key: "release", label: "Release" },
  { key: "hotfix", label: "Hotfix" },
  { key: "version_tag", label: "Version tag" },
] as const;

export function FlowSetupDialog({ bench, onClose }: Props) {
  const refs = bench.refs();
  const flow = flowOf(refs);
  const settingsMode = ready(flow) || missingBranch(flow) !== null;
  const [form, setForm] = useState<FlowSettings>(() => ({
    production: flow?.production || defaultProduction(refs),
    development: flow?.development || "develop",
    feature: flow?.feature || "feature/",
    release: flow?.release || "release/",
    hotfix: flow?.hotfix || "hotfix/",
    version_tag: flow?.version_tag ?? "",
  }));
  const [refusal, setRefusal] = useState<{ sent: string; text: string } | null>(null);
  const [sending, setSending] = useState(false);
  const titleId = useId();
  const noteId = useId();
  const productionField = useRef<HTMLSelectElement>(null);
  const busy = busyText(useWriteInFlight(bench.repoId));
  // Set once the dialog is gone: no further write starts, and a refusal is a notice.
  const gone = useRef(false);
  useEffect(() => {
    gone.current = false;
    return () => {
      gone.current = true;
    };
  }, []);
  const close = () => {
    gone.current = true;
    onClose();
  };

  const settings: FlowSettings = {
    production: form.production,
    development: form.development.trim(),
    feature: form.feature.trim(),
    release: form.release.trim(),
    hotfix: form.hotfix.trim(),
    version_tag: form.version_tag.trim(),
  };
  const branches = (refs?.locals ?? []).map((b) => b.name);
  if (form.production !== "" && !branches.includes(form.production)) branches.push(form.production);
  const created = settings.development === "" ? null : developmentStart(refs, settings.development, settings.production);
  const sameBranch = settings.development !== "" && settings.development === settings.production ? SAME_BRANCH : null;
  const empty = (key: (typeof PREFIXES)[number]["key"]) => (key !== "version_tag" && settings[key] === "" ? EMPTY_PREFIX : null);
  const said = refusal !== null && refusal.sent === JSON.stringify(settings) ? refusal.text : null;
  const blocked =
    busy !== null || sending || settings.production === "" || settings.development === "" || sameBranch !== null || PREFIXES.some((p) => empty(p.key) !== null);

  const set = (key: keyof FlowSettings) => (value: string) => setForm((f) => ({ ...f, [key]: value }));

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (blocked) return;
    setSending(true);
    setRefusal(null);
    const sent = settings;
    if (created !== null) {
      // Nothing is created for settings the core would refuse.
      const refused = await commands.flowSetupCheck(bench.repoId, sent).then(
        () => false,
        (e) => {
          const err = toCoreError(e);
          if (gone.current) return true;
          if (isRefusal(err)) setRefusal({ sent: JSON.stringify(sent), text: err.message });
          else notifyError(err);
          return true;
        },
      );
      if (refused || gone.current) {
        if (!gone.current) setSending(false);
        return;
      }
      const made = await write(bench, `Creating ${sent.development}`, (opId) => commands.branchCreate(bench.repoId, sent.development, created.start, false, opId));
      if (!made?.ok) {
        setSending(false);
        return;
      }
      if (gone.current) return;
    }
    const r = await write(
      bench,
      "Setting up git flow",
      (opId) => commands.flowSetup(bench.repoId, sent, opId),
      (err) => {
        if (!isRefusal(err) || gone.current) return false;
        setRefusal({ sent: JSON.stringify(sent), text: err.message });
        return true;
      },
    );
    setSending(false);
    if (r?.ok && !gone.current) close();
  }

  const field = "rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent";
  const reason = (text: string | null) =>
    text !== null && (
      <span role="alert" className="select-text text-xs break-words text-danger">
        {visibleText(text)}
      </span>
    );
  const input = (label: string, key: keyof FlowSettings, describedBy?: string) => (
    <label className="flex flex-col gap-1">
      <span className="text-xs text-fg-muted">{label}</span>
      <input
        aria-describedby={describedBy}
        value={form[key]}
        spellCheck={false}
        autoCapitalize="off"
        autoCorrect="off"
        onChange={(e) => set(key)(e.target.value)}
        className={field}
      />
    </label>
  );
  const title = settingsMode ? "Git flow settings" : "Set up git flow";
  return (
    <Modal rank="dialog" initialFocus={() => productionField.current} onEscape={close}>
      {() => (
        <form
          role="dialog"
          aria-modal="true"
          aria-labelledby={titleId}
          onSubmit={submit}
          className="flex max-h-full w-full max-w-lg flex-col gap-3 overflow-y-auto rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
        >
          <h2 id={titleId} className="font-semibold">
            {title}
          </h2>
          <label className="flex flex-col gap-1">
            <span className="text-xs text-fg-muted">Production branch</span>
            <select ref={productionField} value={form.production} onChange={(e) => set("production")(e.target.value)} className={field}>
              {branches.map((b) => (
                <option key={b} value={b}>
                  {oneLine(b)}
                </option>
              ))}
            </select>
          </label>
          <div className="flex flex-col gap-1">
            {input("Development branch", "development", created !== null ? noteId : undefined)}
            {created !== null && (
              <span id={noteId} className="text-xs break-words text-fg-muted">
                {visibleText(`${settings.development} does not exist yet: it is created from ${created.label}.`)}
              </span>
            )}
            {reason(sameBranch)}
          </div>
          <fieldset className="flex flex-col gap-2">
            <legend className="mb-1 text-xs text-fg-muted">Prefixes</legend>
            {PREFIXES.map((p) => (
              <div key={p.key} className="flex flex-col gap-1">
                {input(p.label, p.key)}
                {reason(empty(p.key))}
              </div>
            ))}
          </fieldset>
          {reason(said)}
          {busy && <p className="text-xs text-fg-muted">{busy}.</p>}
          <div className="flex justify-end gap-2">
            <button type="button" className="rounded border border-border px-3 py-1 hover:bg-surface" onClick={close}>
              Cancel
            </button>
            <button
              type="submit"
              disabled={blocked}
              className="rounded border border-accent px-3 py-1 font-medium text-accent hover:bg-surface disabled:border-border disabled:text-fg-muted disabled:hover:bg-transparent"
            >
              {settingsMode ? "Save" : "Set up git flow"}
            </button>
          </div>
        </form>
      )}
    </Modal>
  );
}
