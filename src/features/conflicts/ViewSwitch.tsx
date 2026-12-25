/**
 * `Text | Side by side`, the conflict editor's view switch. It is with the first screen,
 * not in the editor's chunk: before that code is in, or when it cannot be loaded, the bar
 * still shows the switch, disabled, and says why (`ConflictEditor.tsx`).
 *
 * `side`: whether `Side by side` is the view shown. The `Side by side` choice is disabled,
 * with `reason` as its title, when that view cannot be offered (`reason` not null); with
 * no `onPick`, both choices are disabled and it only shows why.
 */
export function ViewSwitch({ side = false, reason, onPick }: { side?: boolean; reason: string | null; onPick?: (view: "text" | "side") => void }) {
  const option = (which: "text" | "side", name: string) => (
    <button
      className={`px-2 py-px disabled:opacity-50 ${side === (which === "side") ? "bg-raised text-fg hover:bg-raised" : "text-fg-muted hover:bg-raised"}`}
      aria-pressed={side === (which === "side")}
      disabled={!onPick || (which === "side" && reason !== null)}
      title={which === "side" && reason !== null ? reason : undefined}
      onClick={() => onPick?.(which)}
    >
      {name}
    </button>
  );
  return (
    <span role="group" aria-label="View" className="flex shrink-0 overflow-hidden rounded border border-border">
      {option("text", "Text")}
      {option("side", "Side by side")}
    </span>
  );
}
