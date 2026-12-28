/**
 * The rows of the settings' `General` section, in order: `Auto fetch`, `Commits loaded per
 * repository`, `Merging`, `Default pull`, `Conflicts` and `Updates`. A choice takes effect once the core has saved it.
 *
 * `Auto fetch` reads `every [60] seconds` and is applied with Enter or when the field is
 * left. A whole number is sent (at most 3600) and the field then shows what the core kept:
 * 0 is off, anything else is kept from 10 to 3600. Anything else is refused with a message
 * and left as typed.
 *
 * The commit limit is typed in a field and applied with Enter or Apply. A value that is
 * not a whole number from 100 to 100,000 is refused with a message and left as typed;
 * the core saves a valid one and restarts every open tab's graph with it.
 *
 * `Merging` is whether a merge fast-forwards; `Default pull` is the pull the Pull button
 * runs (the three pulls of its menu).
 *
 * `Conflicts` is whether, when a write of the app stops with conflicts, they are
 * resolved automatically where that is safe (on unless turned off). The interface reads the
 * setting at each such stop; the switch shows what the core saved, and a read answered
 * after a choice never undoes it.
 *
 * `Updates` is whether a new version of GitPerseus downloads in the background and installs
 * when the app quits (`features/updates`); off, and while the first start's question is
 * unanswered, a new version is only announced.
 */
import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { commands } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { commitCount } from "../graph/limitText";
import { chooseFastForward, fastForwardChoices, readFastForward, useFastForward } from "./fastForward";
import { choosePullMode, PULL_MODES, pullModeChoices, readPullMode, usePullMode } from "./pullMode";
import { HELP, Row } from "./Row";

/** The commit limits the core accepts. */
const MIN_COMMITS = 100;
/** The largest commit limit the core accepts (the smallest is `MIN_COMMITS`). */
const MAX_COMMITS = 100_000;
/** The limits as the help and the refusal say them, written as the graph writes a limit (`commitCount`). */
const RANGE = `${commitCount(MIN_COMMITS)} to ${commitCount(MAX_COMMITS)}`;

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

/** The classes of the section's text fields. */
const field = "rounded border border-border bg-bg px-2 py-0.5 outline-none focus:border-accent";

/** What the settings dialog gives the section. */
type Props = {
  /** Whether the settings are the top layer: only then does a control act. */
  top: boolean;
  /** Where a failure to read or save goes. */
  fail: (e: unknown) => void;
};

/**
 * The `General` rows, as the file's opening comment describes: it reads the settings when
 * it mounts (`settings_get`) and saves each choice with its own command (among them
 * `settings_set_graph_commit_limit`, `settings_set_auto_fetch_seconds` and
 * `settings_set_auto_resolve_conflicts`). While the settings are not the top layer
 * (`top`), its controls act on nothing.
 */
export function GeneralSection({ top, fail }: Props) {
  const limitId = useId();
  const fastForwardHelp = useId();
  const autoFetchId = useId();
  const pullModeName = useId();
  const pullLabel = useId();
  const autoHelp = useId();
  const updateHelp = useId();
  // Null until read; an unanswered first start's question shows as off.
  const [autoUpdate, setAutoUpdate] = useState<boolean | null>(null);
  const updateChoices = useRef(0);
  // Null until read; a read answered after a choice never undoes it.
  const [autoResolve, setAutoResolve] = useState<boolean | null>(null);
  const autoChoices = useRef(0);
  const fastForward = useFastForward();
  const pull = usePullMode();
  const [limit, setLimit] = useState<string | null>(null);
  const [limitError, setLimitError] = useState(false);
  const [seconds, setSeconds] = useState<string | null>(null);
  const [secondsError, setSecondsError] = useState(false);
  // The interval last saved or read, so leaving an unchanged field saves nothing.
  const savedSeconds = useRef<string | null>(null);

  useEffect(() => {
    let alive = true;
    const since = fastForwardChoices();
    const pullSince = pullModeChoices();
    const autoSince = autoChoices.current;
    const updateSince = updateChoices.current;
    commands.settingsGet().then(
      (s) => {
        readFastForward(s.merge_fast_forward, since);
        readPullMode(s.pull_mode, pullSince);
        if (alive && autoSince === autoChoices.current && typeof s.auto_resolve_conflicts === "boolean") setAutoResolve(s.auto_resolve_conflicts);
        if (alive && updateSince === updateChoices.current) setAutoUpdate(s.auto_update === true);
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


  /** Saves `next`; the switch shows it once saved. A failure changes nothing and is reported. */
  function chooseAutoResolve(next: boolean) {
    const asked = ++autoChoices.current;
    commands.settingsSetAutoResolveConflicts(next).then(
      () => asked === autoChoices.current && setAutoResolve(next),
      (e) => fail(toCoreError(e)),
    );
  }

  /** Saves whether updates install automatically; the switch shows it once saved. A failure changes nothing and is reported. */
  function chooseAutoUpdate(next: boolean) {
    const asked = ++updateChoices.current;
    commands.settingsSetAutoUpdate(next).then(
      () => asked === updateChoices.current && setAutoUpdate(next),
      (e) => fail(toCoreError(e)),
    );
  }
  return (
    <>
      <Row label="Auto fetch" labelId={`${autoFetchId}-label`}>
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
            <span id={`${autoFetchId}-before`}>every</span>
            <input
              type="text"
              inputMode="numeric"
              value={seconds ?? ""}
              onChange={(e) => setSeconds(e.target.value)}
              onBlur={() => top && applySeconds()}
              aria-labelledby={`${autoFetchId}-label ${autoFetchId}-before ${autoFetchId}-after`}
              aria-describedby={`${autoFetchId}-help${secondsError ? ` ${autoFetchId}-error` : ""}`}
              aria-invalid={secondsError}
              className={`w-16 ${field}`}
            />
            <span id={`${autoFetchId}-after`}>seconds</span>
          </div>
          <p id={`${autoFetchId}-help`} className={HELP}>
            0 turns it off. A background fetch never asks for a password and never interrupts what you are doing.
          </p>
          {secondsError && (
            <p id={`${autoFetchId}-error`} role="alert" className="select-text text-xs text-danger">
              Enter a whole number of seconds: 0, or from 10 to 3600.
            </p>
          )}
        </form>
      </Row>
      <Row label="Commits loaded per repository" htmlFor={limitId}>
        <form className="flex flex-col gap-1" onSubmit={(e) => (top ? applyLimit(e) : e.preventDefault())}>
          <div className="flex gap-2">
            <input
              id={limitId}
              type="text"
              inputMode="numeric"
              value={limit ?? ""}
              onChange={(e) => setLimit(e.target.value)}
              aria-describedby={`${limitId}-range${limitError ? ` ${limitId}-error` : ""}`}
              aria-invalid={limitError}
              className={`w-28 ${field}`}
            />
            <button
              type="submit"
              className="rounded border border-border px-3 py-0.5 hover:bg-surface focus-visible:outline-2 focus-visible:outline-accent"
            >
              Apply
            </button>
          </div>
          <p id={`${limitId}-range`} className={HELP}>
            From {RANGE}, newest first. Open repositories reload.
          </p>
          {limitError && (
            <p id={`${limitId}-error`} role="alert" className="select-text text-xs text-danger">
              Enter a whole number from {RANGE}.
            </p>
          )}
        </form>
      </Row>
      <Row label="Merging">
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
        <p id={fastForwardHelp} className={HELP}>
          Off: a merge always makes a merge commit, so the merged branch stays visible in the history. On: when the current
          branch has nothing of its own, it just moves forward.
        </p>
      </Row>
      <Row label="Default pull" labelId={pullLabel}>
        <div role="group" aria-labelledby={pullLabel} className="flex flex-col gap-1 pt-1">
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
        </div>
      </Row>
      <Row label="Conflicts">
        <label className="flex items-center gap-2">
          <input
            type="checkbox"
            checked={autoResolve ?? false}
            disabled={autoResolve === null}
            onChange={(e) => top && chooseAutoResolve(e.target.checked)}
            aria-describedby={autoHelp}
            className="accent-accent"
          />
          Resolve conflicts automatically
        </label>
        <p id={autoHelp} className={HELP}>
          When a merge, rebase, cherry-pick, revert or pull you start here stops with conflicts, each file whose two sides
          changed different functions, classes or keys is merged again and written, in the languages it knows, where that
          is safe. Nothing is accepted until you press Accept or Accept all.
        </p>
      </Row>
      <Row label="Updates">
        <label className="flex items-center gap-2">
          <input
            type="checkbox"
            checked={autoUpdate ?? false}
            disabled={autoUpdate === null}
            onChange={(e) => top && chooseAutoUpdate(e.target.checked)}
            aria-describedby={updateHelp}
            className="accent-accent"
          />
          Install updates automatically
        </label>
        <p id={updateHelp} className={HELP}>
          A new version downloads in the background and installs when you quit GitPerseus. When this is off, GitPerseus
          reminds you when a new version is available and installs it only when you press Update now.
        </p>
      </Row>
    </>
  );
}
