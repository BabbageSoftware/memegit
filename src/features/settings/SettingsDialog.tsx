/**
 * The settings screen: a layer that fills the window down to the status bar (whose running
 * indicator stays live above it), a navigation column on the left and
 * the chosen section on the right, its name as the heading. Mounted only while open; a
 * choice takes effect once the core has saved it.
 *
 * The navigation: `Close` (also Escape); the group `Preferences`, with `General` (auto
 * fetch, the commit limit, merging and the default pull: `GeneralSection`), `Appearance`
 * (the theme: `AppearanceSection`) and `GitHub` (the account and the app's SSH key:
 * `github/GithubSection`); then, only while a repository tab is the active one (its
 * workspace shown), the group `This repository`, with the tab's name under it and `Git flow`
 * (`GitFlowSection`). The chosen entry is marked (`aria-current="page"`); Up and Down move
 * between entries, choosing each. When the repository group goes (its tab closed or no
 * longer active) while `Git flow` is chosen, `General` is shown; with another tab active,
 * its group and its `Git flow` are shown. When what went had the focus, the focus goes to
 * the `General` entry (no repository) or to the chosen entry (another tab's).
 *
 * It opens at `General`, or at the section asked for (`askSettingsAt` in
 * `github/account.ts`: the profile button asks for `GitHub`). Focus starts on the chosen
 * entry. Every section stays mounted while the screen is open, only the chosen one shown, so
 * what was typed and not applied in one stays in its field when it is shown again.
 *
 * Layers: it is a dialog of the layer stack (`layout/Modal`): Tab and Shift+Tab stay inside,
 * Escape closes it, and focus goes back to the control that had it before. A credential
 * prompt and a confirmation are drawn above it; while either is shown this screen is inert,
 * so a key meant for them never acts here, and when they close focus comes back to the
 * control that had it.
 */
import { useEffect, useId, useLayoutEffect, useRef, useState, useSyncExternalStore, type ComponentType, type KeyboardEvent } from "react";
import { toCoreError } from "../../ipc/errors";
import { subscribeContext, workspaceContext } from "../actions/context";
import { accountAsked, settingsSectionAsked, settingsSectionOpened, type SettingsSection } from "../github/account";
import { GithubSection } from "../github/GithubSection";
import { AppearanceIcon, CloudIcon, ExitIcon, FlowIcon, SlidersIcon } from "../icons/icons";
import { Modal } from "../layout/Modal";
import { notifyError } from "../oplog/Notice";
import { oneLine } from "../oplog/text";
import { AppearanceSection } from "./AppearanceSection";
import { GeneralSection } from "./GeneralSection";
import { GitFlowSection } from "./GitFlowSection";
import { Section } from "./Row";

/** One entry of the navigation column: its section, its words and its icon. */
type Entry = { id: SettingsSection; label: string; Icon: ComponentType<{ className?: string }> };

/** The `Preferences` group's entries, in order. */
const PREFERENCES: Entry[] = [
  { id: "General", label: "General", Icon: SlidersIcon },
  { id: "Appearance", label: "Appearance", Icon: AppearanceIcon },
  { id: "GitHub", label: "GitHub", Icon: CloudIcon },
];
/** The `This repository` group's one entry. */
const GIT_FLOW: Entry = { id: "GitFlow", label: "Git flow", Icon: FlowIcon };

/** The classes of a navigation entry, `Close` included. */
const ENTRY =
  "flex w-full items-center gap-2 rounded px-2 py-1.5 text-left hover:bg-raised focus-visible:outline-2 focus-visible:outline-accent";
/** The classes of a group's heading. */
const GROUP = "px-2 pb-1 text-xs font-semibold text-fg-muted";

/** The screen's props. */
type Props = {
  /** Closes the screen (`Close`, Escape). */
  onClose: () => void;
  /** Where a failure to save goes; `notifyError` by default. */
  onError?: (e: unknown) => void;
};

/** The settings screen; see the file's comment. Its default export is the same component, for `React.lazy`. */
export function SettingsDialog({ onClose, onError }: Props) {
  const fail = onError ?? report;
  const box = useRef<HTMLDivElement>(null);
  const preferencesId = useId();
  const repositoryId = useId();
  // The active tab's workspace, while its repository's own view is shown.
  const workspace = useSyncExternalStore(subscribeContext, workspaceContext);
  // The tab's name, a getter on the context that tells no one of a rename. A rename draws the
  // app again, this dialog before the workspace takes the new name: so it is read again once
  // everything is drawn, and drawn again (before paint) only when it changed.
  const [tabName, setTabName] = useState(() => workspace?.name ?? "");
  useLayoutEffect(() => {
    if (workspace !== null && workspace.name !== tabName) setTabName(workspace.name);
  });
  // Read when mounted (no side effect in render); the ask is spent once opened.
  const [chosen, setChosen] = useState<SettingsSection>(() => settingsSectionAsked() ?? "General");
  useEffect(() => settingsSectionOpened(), []);
  const shown: SettingsSection = chosen === "GitFlow" && workspace === null ? "General" : chosen;
  // The person looks at the GitHub section: a failed read of the account is said again.
  useEffect(() => {
    if (shown === "GitHub") accountAsked();
  }, [shown]);

  const current = () => box.current?.querySelector<HTMLElement>('nav [aria-current="page"]') ?? null;

  // The repository group gone (or another tab's) with the focus in what went: with no
  // repository, `General` is shown and its entry has the focus; else the chosen entry.
  useLayoutEffect(() => {
    const active = document.activeElement;
    if (active !== null && active !== document.body && active.isConnected) return;
    if (workspace === null) setChosen((c) => (c === "GitFlow" ? "General" : c));
    const target = workspace === null ? "General" : null;
    const entry = target ? box.current?.querySelector<HTMLElement>(`nav [data-entry="${target}"]`) : current();
    entry?.focus();
  }, [workspace]);

  /** Up and Down: the entry above or below, chosen. */
  function onNavKey(e: KeyboardEvent<HTMLElement>) {
    if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
    const entries = [...e.currentTarget.querySelectorAll<HTMLButtonElement>("button[data-entry]")];
    const at = entries.indexOf(document.activeElement as HTMLButtonElement);
    if (at < 0) return;
    e.preventDefault();
    const next = entries[Math.min(Math.max(at + (e.key === "ArrowDown" ? 1 : -1), 0), entries.length - 1)];
    next.focus();
    setChosen(next.dataset.entry as SettingsSection);
  }

  const entry = (en: Entry) => (
    <li key={en.id}>
      <button
        type="button"
        data-entry={en.id}
        aria-current={shown === en.id ? "page" : undefined}
        className={`${ENTRY} ${shown === en.id ? "bg-(--mg-selection) font-medium text-fg" : "text-fg-muted"}`}
        onClick={() => setChosen(en.id)}
      >
        <en.Icon className="size-4 shrink-0" />
        {en.label}
      </button>
    </li>
  );

  return (
    <Modal rank="dialog" initialFocus={current} onEscape={onClose}>
      {({ top }) => (
        <div ref={box} role="dialog" aria-modal="true" aria-label="Settings" className="fixed inset-x-0 top-0 bottom-6 flex bg-bg text-sm text-fg">
          <nav aria-label="Settings" onKeyDown={onNavKey} className="flex w-60 shrink-0 flex-col gap-5 overflow-y-auto border-r border-line bg-surface p-3">
            <button type="button" className={`${ENTRY} text-fg-muted`} onClick={onClose}>
              <ExitIcon className="size-4 shrink-0" />
              Close
            </button>
            <div>
              <p id={preferencesId} className={GROUP}>
                Preferences
              </p>
              <ul aria-labelledby={preferencesId} className="flex flex-col gap-0.5">
                {PREFERENCES.map(entry)}
              </ul>
            </div>
            {workspace && (
              <div>
                <p id={repositoryId} className={GROUP}>
                  This repository
                </p>
                <p className="truncate px-2 pb-1 font-medium">{oneLine(tabName)}</p>
                <ul aria-labelledby={repositoryId} className="flex flex-col gap-0.5">
                  {entry(GIT_FLOW)}
                </ul>
              </div>
            )}
          </nav>
          <div className="min-w-0 flex-1 overflow-y-auto px-10 py-8">
            <Section title="General" shown={shown === "General"}>
              <GeneralSection top={top} fail={fail} />
            </Section>
            <Section title="Appearance" shown={shown === "Appearance"}>
              <AppearanceSection top={top} fail={fail} />
            </Section>
            <Section title="GitHub" shown={shown === "GitHub"}>
              <GithubSection top={top} />
            </Section>
            {workspace && (
              <Section title="Git flow" shown={shown === "GitFlow"}>
                <GitFlowSection key={workspace.bench.repoId} workspace={workspace} />
              </Section>
            )}
          </div>
        </div>
      )}
    </Modal>
  );
}

/** The default `onError`: a notice with the core's error. */
function report(e: unknown) {
  notifyError(toCoreError(e));
}

export default SettingsDialog;
