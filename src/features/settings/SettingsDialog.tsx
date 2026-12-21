/**
 * The settings dialog: in this phase, the theme (Light, Dark or System). Mounted only
 * while open; a choice takes effect once the core has saved it.
 *
 * Focus starts on the checked theme; Tab and Shift+Tab stay inside the dialog; Escape
 * closes it, and focus goes back to the control that had it before.
 *
 * Layers: a credential prompt and a confirmation are drawn above it. While either is
 * shown this dialog is inert: it takes no focus, no key and no press, so a key meant for
 * them never acts here. When they close, focus comes back to the checked theme.
 */
import { useEffect, useId, useRef, useSyncExternalStore, type KeyboardEvent } from "react";
import type { Theme } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { notifyError } from "../oplog/Notice";
import { confirmQueue, subscribeConfirm } from "../confirm/confirm";
import { promptShown, subscribePrompts } from "../remotes/PromptDialog";
import { settingsOpened } from "./settingsOpen";
import { chooseTheme, useThemeChoice } from "./theme";

const THEMES: { value: Theme; label: string }[] = [
  { value: "Light", label: "Light" },
  { value: "Dark", label: "Dark" },
  { value: "System", label: "System" },
];

type Props = {
  onClose: () => void;
  /** Where a failure to save goes; `notifyError` by default. */
  onError?: (e: unknown) => void;
};

export function SettingsDialog({ onClose, onError }: Props) {
  const theme = useThemeChoice();
  const prompt = useSyncExternalStore(subscribePrompts, promptShown);
  const confirming = useSyncExternalStore(subscribeConfirm, () => confirmQueue().open !== null);
  const covered = prompt || confirming;
  const box = useRef<HTMLDivElement>(null);
  const close = useRef<HTMLButtonElement>(null);
  const titleId = useId();
  const name = useId();

  const checked = () => box.current?.querySelector<HTMLInputElement>("input[type=radio]:checked") ?? null;

  // The layers below (the terminal) take no key while this is open.
  useEffect(() => settingsOpened(), []);

  // Focus goes back to what had it before, unless it moved elsewhere meanwhile.
  useEffect(() => {
    const before = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const el = box.current;
    return () => {
      const active = document.activeElement;
      if ((!active || active === document.body || el?.contains(active)) && before?.isConnected) before.focus();
    };
  }, []);

  // Focus starts on the checked theme, and comes back to it when a layer above closes.
  useEffect(() => {
    if (!covered) checked()?.focus();
  }, [covered]);

  function onKeyDown(e: KeyboardEvent) {
    if (covered) {
      e.preventDefault();
      return;
    }
    if (e.key === "Escape") {
      e.preventDefault();
      onClose();
    } else if (e.key === "Tab") {
      // Two stops, as the browser has them: the radio group (its checked radio) and Close.
      e.preventDefault();
      const next = document.activeElement === close.current ? checked() : close.current;
      next?.focus();
    }
  }

  return (
    <div
      inert={covered}
      aria-hidden={covered || undefined}
      className="fixed inset-0 z-40 flex items-center justify-center bg-fg/30 p-6"
      onMouseDown={(e) => e.target === e.currentTarget && e.preventDefault()}
    >
      <div
        ref={box}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        onKeyDown={onKeyDown}
        className="flex w-full max-w-sm flex-col gap-3 rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
      >
        <h2 id={titleId} className="font-semibold">
          Settings
        </h2>
        <fieldset className="flex flex-col gap-1">
          <legend className="mb-1 text-xs text-fg-muted">Theme (System follows the system’s appearance)</legend>
          {THEMES.map((t) => (
            <label key={t.value} className="flex items-center gap-2">
              <input
                type="radio"
                name={name}
                value={t.value}
                checked={theme === t.value}
                onChange={() => chooseTheme(t.value, onError ?? report)}
                className="accent-accent"
              />
              {t.label}
            </label>
          ))}
        </fieldset>
        <div className="flex justify-end">
          <button
            ref={close}
            type="button"
            className="rounded border border-border px-3 py-1 hover:bg-surface focus-visible:outline-2 focus-visible:outline-accent"
            onClick={onClose}
          >
            Close
          </button>
        </div>
      </div>
    </div>
  );
}

function report(e: unknown) {
  notifyError(toCoreError(e));
}

export default SettingsDialog;
