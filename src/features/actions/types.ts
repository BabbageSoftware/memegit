/**
 * An action the interface offers, defined once: the menus, the toolbar, the conflict
 * banner, the tab bar, the running band and the palette all build from these
 * definitions, so their wording, availability, danger mark and what runs cannot
 * disagree. Each place keeps its own order, separators and look.
 */
import type { ForecastKind, RebaseStart } from "../../ipc/bindings";
import type { MenuItem } from "../menu/Menu";
import { oneLine } from "../oplog/text";
import type { RefTarget } from "../refs/target";
import type { PreviewKey } from "./previewKey";

/** The forecast an action asks for while it is about to be chosen. */
export type GhostAsk = {
  /** Which write the core forecasts (`forecast`'s kind). */
  kind: ForecastKind;
  /** A full reference name or a full commit id, as the write takes it. */
  rev: string;
  /** X: the reference's short name, or the commit's first 7 characters. */
  name: string;
  /** B: the current branch's name as `headName` gives it. */
  branch: string;
};

/**
 * One thing the person can run, as a surface draws it. The lists of this folder build their
 * actions from what the interface holds when they are called (references, status, steps,
 * settings already read): building one asks the core nothing.
 *
 * - `disabled` is the first reason that applies, written by the list that builds it. Most
 *   lists put the write gate's busy reason first (`busyText`, through `busyTitle` or
 *   `useBusyTitle`), then their own. Among the actions a running write leaves enabled: those
 *   that open a dialog which waits for the write itself (Add a remote…, New worktree…),
 *   copying, the view's, the app's, Commit… and Amend… (they move focus), and the priority
 *   list's.
 * - `run` may start a write (through the write gate: `write` in `refs/actions.ts`,
 *   `gatedWrite`, or the remote operations of `remotes/ops.ts`), ask a confirmation first,
 *   open a dialog, ask the core something (Open on GitHub), or only move focus or change
 *   the view. Whatever it starts reports its own outcome.
 */
export type Action = {
  /** Tells an action from a picker in a palette list. */
  kind: "run";
  /** Stable, e.g. "remote.fetch", "ref.merge", "commit.reset.hard". */
  id: string;
  /** What menus and the palette show. */
  label: string;
  /** A button's text where shorter (toolbar, banner, tab bar, band). */
  short?: string;
  /** The tooltip while enabled. */
  title?: string;
  /** Why it cannot run now; shown as the title while disabled. */
  disabled: string | null;
  /** Destructive (discards, removes, rewrites): drawn as a danger item. */
  danger?: boolean;
  /** The core's write variant, as known when drawn; null when it runs no Git command. */
  preview: PreviewKey | null;
  /** The command it runs, filled in, where known in full, or the commands it runs joined with `&&` in their order (the palette shows it in place of the preview's template). */
  command?: string | null;
  /** The same function the menu runs, confirmations and offers included. */
  run: () => void;
  /** The forecast to show while it is about to be chosen; none for actions with no ghost. */
  ghost?: GhostAsk;
};

/** An action that needs a reference chosen first (the palette's second step). */
export type RefPicker = {
  /** Tells a reference picker from an action or a commit picker. */
  kind: "pick";
  /** The reference menu's item it runs for the chosen target (`ref.merge`, `stash.drop`). */
  id: string;
  /** What the palette's first step shows. */
  label: string;
  /** The heading of step two, where the reference is chosen. */
  stepTitle: string;
  /** Why it cannot be opened now; null when it can. */
  disabled: string | null;
  /** Destructive: drawn as a danger row. */
  danger?: boolean;
  /** The core's write variant of the item it leads to; null when not known or none. */
  preview: PreviewKey | null;
  /** Whether step two lists `target`. */
  accepts: (target: RefTarget) => boolean;
  /** What step two lists: the references (when absent), or the configured remotes. */
  over?: "remotes";
  /** The reference menu's own item for that target. */
  forTarget: (target: RefTarget) => Action;
};

/** An action that needs a commit of the current branch chosen first (the palette's second step). */
export type CommitPicker = {
  /** Tells a commit picker from an action or a reference picker. */
  kind: "pickCommit";
  /** Stable, as an action's. */
  id: string;
  /** What the palette's first step shows. */
  label: string;
  /** The heading of step two, where the commit is chosen. */
  stepTitle: string;
  /** Why it cannot be opened now; null when it can. */
  disabled: string | null;
  /** The core's write variant of the action it leads to. */
  preview: PreviewKey | null;
  /** The action for the commit chosen. */
  forCommit: (commit: RebaseStart) => Action;
};

/** One entry of a menu's list: an action, or a separator line between groups. */
export type Entry = Action | "separator";
/** One row of the palette's first step: an action, or a picker that opens step two. */
export type PaletteEntry = Action | RefPicker | CommitPicker;

/**
 * The menu item for `a`: disabled with its reason as the tooltip, else its `title`. The
 * label goes in as it is; `Menu` shows it through `oneLine`.
 */
export function toMenuItem(a: Action): MenuItem {
  return { label: a.label, onSelect: a.run, disabled: !!a.disabled, title: a.disabled ?? a.title, danger: a.danger };
}

/**
 * The reason writes are disabled while `running` runs, or null. The label may hold
 * repository text, so this function puts it through `oneLine`.
 */
export function busyText(running: string | null): string | null {
  return running ? `Wait for “${oneLine(running)}” to finish` : null;
}
