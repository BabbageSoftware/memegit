/**
 * The open pull requests of the current branch, as number chips straight after the
 * branch's name in the top bar: `#12`, `#15 draft`, lowest number first,
 * at most three, then `+N`, which does nothing. A chip opens its pull request in the
 * browser on a click, Enter or Space (the core builds the address and refuses a number it
 * does not hold); a refusal is reported as any failed action.
 *
 * The chips tell the store the key their references give (`followPulls`), and show what
 * is held only when it was held for that same key: until the store has caught up with a
 * new branch or remote, no chip is shown. With no references read yet, nothing is told and
 * nothing shown.
 */
import { useEffect } from "react";
import { commands, type Refs_Serialize, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { PullRequestIcon } from "../icons/icons";
import { notifyError } from "../oplog/Notice";
import { chip, into, more, moreSpoken, openTip } from "./pullText";
import { followPulls, pullsKey, useHeldPulls } from "./store";

/** The most chips shown before `+N`. */
export const MAX_CHIPS = 3;

// The ring of the active remote's mark, in existing tokens; the default cursor (the app's rule).
const ring = "flex items-center gap-1 rounded-sm px-1 text-[11px] leading-4 font-semibold ring-1 ring-inset";
/** A chip: the accent ring, a hover and a visible focus. */
const chipClass = `${ring} text-accent ring-accent hover:bg-surface focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-accent`;
/** `+N`: the muted ring; it is not a button. */
const moreClass = `${ring} text-fg-muted ring-border`;

/** Opens pull request `n` in the browser; the core builds the address and refuses a number it does not hold. A refusal is a notice. */
function open(repoId: RepoId, n: number) {
  commands.prOpen(repoId, n).then(
    () => {},
    (e) => notifyError(toCoreError(e)),
  );
}

/**
 * The chips for repository `repoId`, from its references `refs` (null: not read yet, so
 * nothing is told or shown).
 */
export function PullChips({ repoId, refs }: { repoId: RepoId; refs: Refs_Serialize | null }) {
  const key = refs ? pullsKey(refs) : undefined;
  useEffect(() => {
    if (key !== undefined) followPulls(repoId, key);
  }, [repoId, key]);
  const held = useHeldPulls(repoId);
  if (typeof key !== "string" || held.key !== key || held.pulls.length === 0) return null;
  const shown = held.pulls.slice(0, MAX_CHIPS);
  const rest = held.pulls.length - shown.length;
  return (
    <ul aria-label="Pull requests" className="flex shrink-0 items-center gap-1">
      {shown.map((p) => (
        <li key={p.number} className="flex">
          <button
            type="button"
            className={chipClass}
            aria-label={openTip(p.number)}
            title={p.base ? `${openTip(p.number)}\n${into(p.base)}` : openTip(p.number)}
            onClick={() => open(repoId, p.number)}
          >
            <PullRequestIcon className="size-3 shrink-0" />
            {chip(p.number, p.draft)}
          </button>
        </li>
      ))}
      {rest > 0 && (
        <li className="flex">
          <span className={moreClass}>
            <span aria-hidden="true">{more(rest)}</span>
            <span className="sr-only">{moreSpoken(rest)}</span>
          </span>
        </li>
      )}
    </ul>
  );
}
