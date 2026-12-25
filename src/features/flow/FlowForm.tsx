/**
 * The git flow form, one for both of its surfaces: the `Set up git flow` dialog
 * (`FlowSetupDialog`) and the settings' `Git flow` section. The production branch among the
 * local branches, the development branch by name, and the prefixes; then `Set up git flow`,
 * or `Save` once set up (or naming a branch that does not exist).
 *
 * It shows the repository's own settings, else `main` (or `master`, or the current branch),
 * `develop` and the usual prefixes, as they are when drawn: a field follows them as they
 * arrive or change until the person changes it. A name that would not show as it is
 * (`oneLine(n) !== n`) is never offered nor put into a field: such a branch is not in the
 * production list, and such a saved name leaves its field empty (a saved version tag prefix,
 * which may be empty, is then kept as saved until the person changes its field or clears it,
 * and a line under the field says so). A development branch that does not exist is said
 * beside its field. Before it is created the core checks the settings as set up would,
 * that branch aside (`flowSetupCheck`); a refusal is said under the form and nothing is
 * created. Then it is created, without switching to it, from the active remote's branch of
 * that name when there is one, else from the production branch: the usual `Create branch`
 * step. When that does not succeed nothing is set up and the form stays. Then the settings
 * are written: one step, `Set up git flow`. What the form shows already (the same branch
 * twice, an empty prefix) is said under its field before anything is sent; the core's own
 * refusals are said under the form while the fields stay as sent. Once what holds the form
 * is gone (`gone`: the dialog cancelled or withdrawn, the section's repository no longer the
 * active tab, or the form unmounted) it starts no further write, and what a write already
 * sent answers is shown as the usual notice.
 *
 * Laid out as the dialog's fields (`dialog`), or as the section's rows under `Branches` and
 * `Prefixes` (`section`).
 */
import { useEffect, useId, useRef, useState, type ComponentProps, type FormEvent, type ReactNode, type Ref, type RefObject } from "react";
import { commands, type FlowSettings, type Refs_Serialize } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { busyText } from "../actions/types";
import { useWriteInFlight } from "../layout/writeGate";
import { notifyError } from "../oplog/Notice";
import { oneLine, showsAsIs, visibleText } from "../oplog/text";
import { write, type Workbench } from "../refs/actions";
import { Row, RowGroup } from "../settings/Row";
import { EMPTY_PREFIX, SAME_BRANCH, defaultProduction, developmentStart, flowOf, missingBranch, ready } from "./flow";
import { isRefusal } from "../actions/refusal";

/** The four prefix fields, by settings key, with their labels, in the order shown. */
const PREFIXES = [
  { key: "feature", label: "Feature" },
  { key: "release", label: "Release" },
  { key: "hotfix", label: "Hotfix" },
  { key: "version_tag", label: "Version tag" },
] as const;

/** Said under the version tag field while a saved prefix that cannot be shown is kept. */
export const KEPT_TAG = "A saved prefix that cannot be shown here is kept until you type a new one.";
/** The button beside `KEPT_TAG`: it empties the version tag field and stops keeping the saved prefix. */
export const CLEAR_TAG = "Clear it";

/**
 * What the form starts from: the repository's own settings, else `main` (or `master`, or the
 * current branch), `develop` and the usual prefixes. A saved name that would not show as it
 * is leaves its field empty (a field left empty says nothing about what is saved).
 */
function startValues(refs: Refs_Serialize | null): FlowSettings {
  const flow = flowOf(refs);
  const kept = (saved: string | undefined, usual: string) => (saved ? (showsAsIs(saved) ? saved : "") : usual);
  const production = flow?.production || defaultProduction(refs);
  return {
    production: showsAsIs(production) ? production : "",
    development: kept(flow?.development, "develop"),
    feature: kept(flow?.feature, "feature/"),
    release: kept(flow?.release, "release/"),
    hotfix: kept(flow?.hotfix, "hotfix/"),
    version_tag: kept(flow?.version_tag, ""),
  };
}

/** Whether the repository has git flow settings to change (`Save`) rather than to set up. */
export function flowSettingsMode(refs: Refs_Serialize | null): boolean {
  const flow = flowOf(refs);
  return ready(flow) || missingBranch(flow) !== null;
}

/** The form's props. */
type Props = {
  /** The repository whose settings the form shows and writes. */
  bench: Workbench;
  /** Drawn as the dialog's fields or as the settings section's rows. */
  layout: "dialog" | "section";
  /**
   * Called once a write has set git flow up, while the form is not gone; `edited` when the
   * person changed a field while it was being sent.
   */
  onSaved: (edited: boolean) => void;
  /** Called on every change the person makes to a field. */
  onEdit?: () => void;
  /** Set by what holds the form when it goes; the form also sets it when it unmounts. */
  gone?: RefObject<boolean>;
  /** The production branch's field (where the dialog's focus starts). */
  productionRef?: Ref<HTMLSelectElement>;
  /** Drawn first inside the form: the dialog's title. */
  header?: ReactNode;
  /** The dialog's `Cancel`, left of the button. */
  onCancel?: () => void;
  /** The form element's own attributes (the dialog's role and name). */
  formProps?: ComponentProps<"form">;
};

/**
 * The git flow form. Its writes, the development branch's `branch_create` when that branch
 * does not exist and then `flow_setup`, go through the write gate (`write`); the check
 * before creating (`flow_setup_check`) writes nothing. Branch names in the production list
 * pass through `oneLine`, and so do the names in the note on where the development branch is
 * created from; the reasons under the fields go through `visibleText`.
 */
export function FlowForm({ bench, layout, onSaved, onEdit, gone: given, productionRef, header, onCancel, formProps }: Props) {
  const refs = bench.refs();
  const settingsMode = flowSettingsMode(refs);
  // What the person changed; every other field shows what the repository has now, so the
  // form follows the repository's settings as they arrive or change, never over a typed field.
  const [edits, setEdits] = useState<Partial<FlowSettings>>({});
  const form: FlowSettings = { ...startValues(refs), ...edits };
  const savedTag = flowOf(refs)?.version_tag;
  const hiddenTag = savedTag && !showsAsIs(savedTag) ? savedTag : null;
  const [refusal, setRefusal] = useState<{ sent: string; text: string } | null>(null);
  const [sending, setSending] = useState(false);
  const noteId = useId();
  const fieldId = useId();
  const busy = busyText(useWriteInFlight(bench.repoId));
  // Set once what holds the form is gone: no further write starts, and a refusal is a notice.
  const own = useRef(false);
  const gone = given ?? own;
  // The person's changes so far, counted: a save says whether one came while it was sent.
  const editCount = useRef(0);
  useEffect(() => {
    gone.current = false;
    return () => {
      gone.current = true;
    };
  }, []);

  const settings: FlowSettings = {
    production: form.production,
    development: form.development.trim(),
    feature: form.feature.trim(),
    release: form.release.trim(),
    hotfix: form.hotfix.trim(),
    // A saved version tag prefix that would not show as it is starts as an empty field, which
    // may be sent as it is: until the person changes that field, the saved prefix is kept.
    version_tag: edits.version_tag === undefined && hiddenTag !== null ? hiddenTag : form.version_tag.trim(),
  };
  // Only a branch whose name shows as it is can be chosen.
  const branches = (refs?.locals ?? []).map((b) => b.name).filter(showsAsIs);
  if (form.production !== "" && !branches.includes(form.production)) branches.push(form.production);
  const created = settings.development === "" ? null : developmentStart(refs, settings.development, settings.production);
  const sameBranch = settings.development !== "" && settings.development === settings.production ? SAME_BRANCH : null;
  const empty = (key: (typeof PREFIXES)[number]["key"]) => (key !== "version_tag" && settings[key] === "" ? EMPTY_PREFIX : null);
  const said = refusal !== null && refusal.sent === JSON.stringify(settings) ? refusal.text : null;
  const blocked =
    busy !== null || sending || settings.production === "" || settings.development === "" || sameBranch !== null || PREFIXES.some((p) => empty(p.key) !== null);

  const set = (key: keyof FlowSettings) => (value: string) => {
    editCount.current += 1;
    onEdit?.();
    setEdits((f) => ({ ...f, [key]: value }));
  };

  async function submit(e: FormEvent) {
    e.preventDefault();
    if (blocked) return;
    setSending(true);
    setRefusal(null);
    const sent = settings;
    const editsAtSubmit = editCount.current;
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
    if (r?.ok && !gone.current) onSaved(editCount.current !== editsAtSubmit);
  }

  const field = "rounded border border-border bg-bg px-2 py-1 font-mono text-xs outline-none focus:border-accent";
  const reason = (text: string | null) =>
    text !== null && (
      <span role="alert" className="select-text text-xs break-words text-danger">
        {visibleText(text)}
      </span>
    );
  const textInput = (key: keyof FlowSettings, describedBy?: string, id?: string) => (
    <input
      id={id}
      aria-describedby={describedBy}
      value={form[key]}
      spellCheck={false}
      autoCapitalize="off"
      autoCorrect="off"
      onChange={(e) => set(key)(e.target.value)}
      className={field}
    />
  );
  const productionSelect = (id?: string) => (
    <select id={id} ref={productionRef} value={form.production} onChange={(e) => set("production")(e.target.value)} className={field}>
      {form.production === "" && branches.length > 0 && <option value="" />}
      {branches.map((b) => (
        <option key={b} value={b}>
          {oneLine(b)}
        </option>
      ))}
    </select>
  );
  // The saved version tag prefix kept unseen: said under its field, with a way to clear it.
  const keptTag = hiddenTag !== null && edits.version_tag === undefined;
  const keptId = useId();
  const kept = (key: (typeof PREFIXES)[number]["key"]) =>
    key === "version_tag" &&
    keptTag && (
      <span className="flex flex-wrap items-center gap-2 text-xs text-fg-muted">
        <span id={keptId}>{KEPT_TAG}</span>
        <button type="button" className="rounded border border-border px-2 py-0.5 hover:bg-surface" onClick={() => set("version_tag")("")}>
          {CLEAR_TAG}
        </button>
      </span>
    );
  const note =
    created !== null ? (
      <span id={noteId} className="text-xs break-words text-fg-muted">
        {`${oneLine(settings.development)} does not exist yet: it is created from ${oneLine(created.label)}.`}
      </span>
    ) : null;
  const button = (
    <button
      type="submit"
      disabled={blocked}
      className="rounded border border-accent px-3 py-1 font-medium text-accent hover:bg-surface disabled:border-border disabled:text-fg-muted disabled:hover:bg-transparent"
    >
      {settingsMode ? "Save" : "Set up git flow"}
    </button>
  );
  const busyLine = busy && <p className="text-xs text-fg-muted">{busy}.</p>;
  const described = created !== null ? noteId : undefined;

  if (layout === "section") {
    const id = (key: string) => `${fieldId}-${key}`;
    return (
      <form {...formProps} onSubmit={submit} className="flex flex-col gap-6">
        {header}
        <RowGroup title="Branches">
          <Row label="Production" htmlFor={id("production")}>
            {productionSelect(id("production"))}
          </Row>
          <Row label="Development" htmlFor={id("development")}>
            {textInput("development", described, id("development"))}
            {note}
            {reason(sameBranch)}
          </Row>
        </RowGroup>
        <RowGroup title="Prefixes">
          {PREFIXES.map((p) => (
            <Row key={p.key} label={p.label} htmlFor={id(p.key)}>
              {textInput(p.key, p.key === "version_tag" && keptTag ? keptId : undefined, id(p.key))}
              {reason(empty(p.key))}
              {kept(p.key)}
            </Row>
          ))}
        </RowGroup>
        <Row label="">
          {reason(said)}
          {busyLine}
          {button}
        </Row>
      </form>
    );
  }

  const labelled = (label: string, control: ReactNode) => (
    <label className="flex flex-col gap-1">
      <span className="text-xs text-fg-muted">{label}</span>
      {control}
    </label>
  );
  return (
    <form {...formProps} onSubmit={submit}>
      {header}
      {labelled("Production branch", productionSelect())}
      <div className="flex flex-col gap-1">
        {labelled("Development branch", textInput("development", described))}
        {note}
        {reason(sameBranch)}
      </div>
      <fieldset className="flex flex-col gap-2">
        <legend className="mb-1 text-xs text-fg-muted">Prefixes</legend>
        {PREFIXES.map((p) => (
          <div key={p.key} className="flex flex-col gap-1">
            {labelled(p.label, textInput(p.key, p.key === "version_tag" && keptTag ? keptId : undefined))}
            {reason(empty(p.key))}
            {kept(p.key)}
          </div>
        ))}
      </fieldset>
      {reason(said)}
      {busyLine}
      <div className="flex justify-end gap-2">
        {onCancel && (
          <button type="button" className="rounded border border-border px-3 py-1 hover:bg-surface" onClick={onCancel}>
            Cancel
          </button>
        )}
        {button}
      </div>
    </form>
  );
}
