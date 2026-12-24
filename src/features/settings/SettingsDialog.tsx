/**
 * The settings dialog: the theme (Light, Dark or System), how many commits each
 * repository's graph loads, whether a merge fast-forwards, the pull the Pull button runs
 * (`Default pull`: the three pulls of its menu), how often the core fetches in
 * the background, and the GitHub sign-in (see `github/GithubSection`). Mounted only while
 * open; a choice takes effect once the core has saved it.
 *
 * The commit limit is typed in a field and applied with Enter or Apply. A value that is
 * not a whole number from 100 to 100,000 is refused with a message and left as typed;
 * the core saves a valid one and restarts every open tab's graph with it.
 *
 * The auto fetch interval reads `Fetch automatically every [60] seconds` and is applied
 * with Enter or when the field is left. A whole number is sent (at most 3600) and the
 * field then shows what the core kept: 0 is off, anything else is kept from 10 to 3600.
 * Anything else is refused with a message and left as typed.
 *
 * Focus starts on the checked theme; Tab and Shift+Tab stay inside the dialog; Escape
 * closes it, and focus goes back to the control that had it before.
 *
 * Layers: it is a dialog of the layer stack (`layout/Modal`). A credential prompt and a
 * confirmation are drawn above it; while either is shown this dialog is inert, so a key
 * meant for them never acts here. When they close, focus comes back to the checked theme.
 */
import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { commands, type Theme } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { Modal } from "../layout/Modal";
import { notifyError } from "../oplog/Notice";
import { GithubSection } from "../github/GithubSection";
import { chooseFastForward, fastForwardChoices, readFastForward, useFastForward } from "./fastForward";
import { choosePullMode, PULL_MODES, pullModeChoices, readPullMode, usePullMode } from "./pullMode";
import { chooseTheme, useThemeChoice } from "./theme";

/** The commit limits the core accepts. */
const MIN_COMMITS = 100;
const MAX_COMMITS = 100_000;
const RANGE = `${MIN_COMMITS.toLocaleString()} to ${MAX_COMMITS.toLocaleString()}`;

/** The longest auto fetch interval the core keeps, in seconds. */
const MAX_AUTO_FETCH = 3600;

/** The interval typed, if it is a whole number, brought down to {@link MAX_AUTO_FETCH}. */
function parseSeconds(text: string): number | null {
  if (!/^\d+$/.test(text.trim())) return null;
  return Math.min(Number(text.trim()), MAX_AUTO_FETCH);
}

/** The limit typed, if it is a whole number in range. */
function parseLimit(text: string): number | null {
  if (!/^\d+$/.test(text.trim())) return null;
  const n = Number(text.trim());
  return n >= MIN_COMMITS && n <= MAX_COMMITS ? n : null;
}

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
  const limitId = useId();
  const fastForwardHelp = useId();
  const autoFetchId = useId();
  const fastForward = useFastForward();
  const pullModeName = useId();
  const pull = usePullMode();
  const [limit, setLimit] = useState<string | null>(null);
  const [limitError, setLimitError] = useState(false);
  const [seconds, setSeconds] = useState<string | null>(null);
  const [secondsError, setSecondsError] = useState(false);
  // The interval last saved or read, so leaving an unchanged field saves nothing.
  const savedSeconds = useRef<string | null>(null);
  const fail = onError ?? report;

  useEffect(() => {
    let alive = true;
    const since = fastForwardChoices();
    const pullSince = pullModeChoices();
    commands.settingsGet().then(
      (s) => {
        readFastForward(s.merge_fast_forward, since);
        readPullMode(s.pull_mode, pullSince);
        // Not over what the person has started typing.
        if (alive) setLimit((typed) => typed ?? String(s.graph_commit_limit));
        if (alive && typeof s.auto_fetch_seconds === "number") {
          savedSeconds.current = String(s.auto_fetch_seconds);
          setSeconds((typed) => typed ?? String(s.auto_fetch_seconds));
        }
      },
      (e) => alive && fail(toCoreError(e)),
    );
    return () => void (alive = false);
  }, []);

  function applyLimit(e: FormEvent) {
    e.preventDefault();
    const n = parseLimit(limit ?? "");
    setLimitError(n === null);
    if (n === null) return;
    commands.settingsSetGraphCommitLimit(n).then(
      () => {},
      (err) => fail(toCoreError(err)),
    );
  }

  function applySeconds() {
    if (seconds === null || seconds === savedSeconds.current) return;
    const n = parseSeconds(seconds);
    setSecondsError(n === null);
    if (n === null) return;
    commands.settingsSetAutoFetchSeconds(n).then(
      (kept) => {
        savedSeconds.current = String(kept);
        setSeconds(String(kept));
      },
      (err) => fail(toCoreError(err)),
    );
  }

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
        <form className="flex flex-col gap-1" onSubmit={(e) => (top ? applyLimit(e) : e.preventDefault())}>
          <label htmlFor={limitId} className="text-xs text-fg-muted">
            Commits loaded per repository
          </label>
          <div className="flex gap-2">
            <input
              id={limitId}
              type="text"
              inputMode="numeric"
              value={limit ?? ""}
              onChange={(e) => setLimit(e.target.value)}
              aria-describedby={`${limitId}-range${limitError ? ` ${limitId}-error` : ""}`}
              aria-invalid={limitError}
              className="w-28 rounded border border-border bg-bg px-2 py-0.5 outline-none focus:border-accent"
            />
            <button
              type="submit"
              className="rounded border border-border px-3 py-0.5 hover:bg-surface focus-visible:outline-2 focus-visible:outline-accent"
            >
              Apply
            </button>
          </div>
          <p id={`${limitId}-range`} className="text-xs text-fg-muted">
            From {RANGE}, newest first. Open repositories reload.
          </p>
          {limitError && (
            <p id={`${limitId}-error`} role="alert" className="select-text text-xs text-danger">
              Enter a whole number from {RANGE}.
            </p>
          )}
        </form>
        <form
          className="flex flex-col gap-1"
          onSubmit={(e) => {
            e.preventDefault();
            // Enter applies even what equals the saved value, so a refusal is said again.
            if (top) savedSeconds.current = null;
            if (top) applySeconds();
          }}
        >
          <div className="flex items-center gap-2">
            <span id={`${autoFetchId}-before`}>Fetch automatically every</span>
            <input
              type="text"
              inputMode="numeric"
              value={seconds ?? ""}
              onChange={(e) => setSeconds(e.target.value)}
              onBlur={() => top && applySeconds()}
              aria-labelledby={`${autoFetchId}-before ${autoFetchId}-after`}
              aria-describedby={`${autoFetchId}-help${secondsError ? ` ${autoFetchId}-error` : ""}`}
              aria-invalid={secondsError}
              className="w-16 rounded border border-border bg-bg px-2 py-0.5 outline-none focus:border-accent"
            />
            <span id={`${autoFetchId}-after`}>seconds</span>
          </div>
          <p id={`${autoFetchId}-help`} className="text-xs text-fg-muted">
            0 turns it off. A background fetch never asks for a password and never interrupts what you are doing.
          </p>
          {secondsError && (
            <p id={`${autoFetchId}-error`} role="alert" className="select-text text-xs text-danger">
              Enter a whole number of seconds: 0, or from 10 to 3600.
            </p>
          )}
        </form>
        <div className="flex flex-col gap-1">
          <label className="flex items-center gap-2">
            <input
              type="checkbox"
              checked={fastForward}
              onChange={(e) => top && chooseFastForward(e.target.checked, fail)}
              aria-describedby={fastForwardHelp}
              className="accent-accent"
            />
            Fast-forward merges when possible
          </label>
          <p id={fastForwardHelp} className="text-xs text-fg-muted">
            Off: a merge always makes a merge commit, so the merged branch stays visible in the history. On: when the current
            branch has nothing of its own, it just moves forward.
          </p>
        </div>
        <fieldset className="flex flex-col gap-1">
          <legend className="mb-1 text-xs text-fg-muted">Default pull</legend>
          {PULL_MODES.map((m) => (
            <label key={m.mode} className="flex items-center gap-2">
              <input
                type="radio"
                name={pullModeName}
                value={m.mode}
                checked={pull === m.mode}
                onChange={() => top && choosePullMode(m.mode, fail)}
                className="accent-accent"
              />
              {m.label}
            </label>
          ))}
        </fieldset>
        <GithubSection top={top} />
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
