/**
 * The row of the settings' `Appearance` section: `Theme`, Light, Dark or System (which
 * follows the system's appearance). A choice takes effect once the core has saved it.
 */
import { useId } from "react";
import type { Theme } from "../../ipc/bindings";
import { HELP, Row } from "./Row";
import { chooseTheme, useThemeChoice } from "./theme";

/** The three choices, in the order shown. */
const THEMES: { value: Theme; label: string }[] = [
  { value: "Light", label: "Light" },
  { value: "Dark", label: "Dark" },
  { value: "System", label: "System" },
];

/** The section's props, as the settings screen passes them to each section. */
type Props = {
  /** Whether the settings are the top layer: only then does a choice act. */
  top: boolean;
  /** Where a failure to save goes. */
  fail: (e: unknown) => void;
};

/** The `Theme` row: three radio buttons, the one checked being the saved choice. */
export function AppearanceSection({ top, fail }: Props) {
  const theme = useThemeChoice();
  const name = useId();
  const labelId = useId();
  const noteId = useId();
  return (
    <Row label="Theme" labelId={labelId}>
      <div role="group" aria-labelledby={labelId} aria-describedby={noteId} className="flex flex-col gap-1 pt-1">
        {THEMES.map((t) => (
          <label key={t.value} className="flex items-center gap-2">
            <input
              type="radio"
              name={name}
              value={t.value}
              checked={theme === t.value}
              onChange={() => top && chooseTheme(t.value, fail)}
              className="accent-accent"
            />
            {t.label}
          </label>
        ))}
      </div>
      <p id={noteId} className={HELP}>
        System follows the system’s appearance.
      </p>
    </Row>
  );
}
