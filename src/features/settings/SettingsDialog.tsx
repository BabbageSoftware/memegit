/**
 * The settings dialog: in this phase, the theme (Light, Dark or System). Mounted only
 * while open; a choice takes effect once the core has saved it.
 *
 * Focus starts on the checked theme; Tab and Shift+Tab stay inside the dialog; Escape
 * closes it, and focus goes back to the control that had it before.
 *
 * Layers: it is a dialog of the layer stack (`layout/Modal`). A credential prompt and a
 * confirmation are drawn above it; while either is shown this dialog is inert, so a key
 * meant for them never acts here. When they close, focus comes back to the checked theme.
 */
import { useId, useRef } from "react";
import type { Theme } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { Modal } from "../layout/Modal";
import { notifyError } from "../oplog/Notice";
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
  const box = useRef<HTMLDivElement>(null);
  const titleId = useId();
  const name = useId();

  const checked = () => box.current?.querySelector<HTMLInputElement>("input[type=radio]:checked") ?? null;

  return (
    <Modal rank="dialog" initialFocus={checked} onEscape={onClose}>
      {({ top }) => (
      <div
        ref={box}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        className="flex max-h-full w-full overflow-y-auto max-w-sm flex-col gap-3 rounded-md border border-border bg-bg p-4 text-sm text-fg shadow-lg"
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
                onChange={() => top && chooseTheme(t.value, onError ?? report)}
                className="accent-accent"
              />
              {t.label}
            </label>
          ))}
        </fieldset>
        <div className="flex justify-end">
          <button
            type="button"
            className="rounded border border-border px-3 py-1 hover:bg-surface focus-visible:outline-2 focus-visible:outline-accent"
            onClick={onClose}
          >
            Close
          </button>
        </div>
      </div>
      )}
    </Modal>
  );
}

function report(e: unknown) {
  notifyError(toCoreError(e));
}

export default SettingsDialog;
