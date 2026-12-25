/**
 * The chips above the graph that choose which commits it shows: All, Current branch,
 * Mine. One radio group named "Commits shown": Tab reaches the checked chip, Left and
 * Up, Right and Down move to the previous and next available chip (wrapping) and choose
 * it.
 *
 * The checked chip is the scope of the graph the core reports (`info`), never the one
 * clicked: a choice asks the graph, and the chip follows once the core answers. Every
 * available chip asks, the checked one included (All, Mine, All quickly ends in All).
 * Mine is unavailable while Git has no `user.email`, and says why in its `title` and, for
 * assistive technology, through `aria-describedby` to a visually hidden element (not
 * `aria-description`, which is not yet in a published ARIA standard); before the graph
 * reports, none is checked and none can be chosen. The arrows skip it, but a click on it
 * still asks: the core reads `user.email` again and builds Mine only with one. Once its
 * tip has been shown (the pointer on Mine, or focus in the group), coming back to the
 * window asks for the graph's scope again, so the core reads `user.email` again (never on
 * a timer).
 */
import { useEffect, useId, useRef, type KeyboardEvent } from "react";
import type { GraphScope } from "../../ipc/bindings";
import type { GraphInfo } from "./GraphCanvas";
import { NO_EMAIL, SCOPES } from "./limitText";

/**
 * `info`: the scope, limit and e-mail of the graph in place, as the core reports them (null
 * before the first report); `onChoose`: asks the graph for a scope.
 */
type Props = { info: GraphInfo | null; onChoose: (scope: GraphScope) => void };

// No `outline-none`: in Tailwind 4 it sets `--tw-outline-style: none`, which `outline-2`
// then reads, and the focus ring would never show. `outline-solid` sets the style itself.
// The offset keeps the ring apart from the checked chip's own accent border and ring.
const CHIP =
  "shrink-0 rounded border px-2 py-0.5 text-xs focus-visible:outline-2 focus-visible:outline-solid focus-visible:outline-offset-2 focus-visible:outline-accent aria-disabled:opacity-50";
// Marked by more than colour: a filled background, a heavier border and heavier text.
const ON = "border-accent bg-surface font-semibold text-fg ring-1 ring-accent";
// An unchecked chip: muted until hovered.
const OFF = "border-border text-fg-muted hover:text-fg";

/** The radio group of the three scopes, checked as `info` says, and Mine's hidden reason when Git has no `user.email`. */
export function ScopeChips({ info, onChoose }: Props) {
  const chips = useRef<(HTMLButtonElement | null)[]>([]);
  const whyId = useId();
  const available = (scope: GraphScope) => info !== null && !(scope === "Mine" && info.email === null);
  const checkedAt = SCOPES.findIndex((c) => c.scope === info?.scope);
  // Mine's tip, which says to set user.email, has been shown since the graph had none.
  const told = useRef(false);
  const ask = useRef(onChoose);
  ask.current = onChoose;
  const scope = info?.scope ?? null;
  const noEmail = info !== null && info.email === null;
  useEffect(() => {
    if (!noEmail || scope === null) {
      told.current = false;
      return;
    }
    const back = () => {
      if (told.current) ask.current(scope);
    };
    window.addEventListener("focus", back);
    return () => window.removeEventListener("focus", back);
  }, [noEmail, scope]);

  // The checked chip asks too: the core judges against the scope last asked for, which
  // may not be the graph on screen yet, and starts nothing when it is the same.
  // Mine without an e-mail asks too: the core reads it again.
  function choose(scope: GraphScope) {
    if (available(scope) || (scope === "Mine" && info !== null)) onChoose(scope);
  }

  function onKeyDown(e: KeyboardEvent, at: number) {
    const step =
      e.key === "ArrowRight" || e.key === "ArrowDown" ? 1 : e.key === "ArrowLeft" || e.key === "ArrowUp" ? -1 : 0;
    if (step === 0) return;
    e.preventDefault();
    const n = SCOPES.length;
    for (let k = 1; k < n; k++) {
      const next = (at + step * k + n) % n;
      if (!available(SCOPES[next].scope)) continue;
      chips.current[next]?.focus();
      choose(SCOPES[next].scope);
      return;
    }
  }

  return (
    <>
      <div
        role="radiogroup"
        aria-label="Commits shown"
        className="flex shrink-0 items-center gap-1"
        // Reached by keyboard or a screen reader, the group shows Mine unavailable and says
        // why: the tip is shown, as on hover.
        onFocus={noEmail ? () => void (told.current = true) : undefined}
      >
        {SCOPES.map(({ scope, label }, i) => {
          const on = i === checkedAt;
          const off = !available(scope);
          const why = info !== null && off;
          return (
            <button
              key={scope}
              ref={(el) => void (chips.current[i] = el)}
              type="button"
              role="radio"
              aria-checked={on}
              aria-disabled={off || undefined}
              title={why ? NO_EMAIL : undefined}
              aria-describedby={why ? whyId : undefined}
              // Tab reaches the checked chip; the first one while none is.
              tabIndex={on || (checkedAt < 0 && i === 0) ? 0 : -1}
              className={`${CHIP} ${on ? ON : OFF}`}
              onClick={() => choose(scope)}
              onMouseEnter={why ? () => void (told.current = true) : undefined}
              onKeyDown={(e) => onKeyDown(e, i)}
            >
              {label}
            </button>
          );
        })}
      </div>
      {/* Outside the group, which holds only its radios. */}
      {info !== null && info.email === null && (
        <span id={whyId} className="sr-only">
          {NO_EMAIL}
        </span>
      )}
    </>
  );
}
