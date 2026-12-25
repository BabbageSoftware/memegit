/**
 * An action the interface offers, defined once: the menus, the toolbar, the conflict
 * banner, the tab bar, the running band and the palette all build from these
 * definitions, so their wording, availability, danger mark and what runs cannot
 * disagree. Each place keeps its own order, separators and look.
 */
import type { ForecastKind, RebaseStart, RepoId } from "../../ipc/bindings";
import { writeInFlight } from "../layout/writeGate";
import type { MenuItem } from "../menu/Menu";
import { oneLine } from "../oplog/text";
import type { RefTarget } from "../refs/RefMenu";
import type { PreviewKey } from "./previewKey";

/** The forecast an action asks for while it is about to be chosen. */
export type GhostAsk = {
  kind: ForecastKind;
  /** A full reference name or a full commit id, as the write takes it. */
  rev: string;
  /** X: the reference's short name, or the commit's first 7 characters. */
  name: string;
  /** B: the current branch's name as `headName` gives it. */
  branch: string;
};

export type Action = {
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
  kind: "pick";
  id: string;
  label: string;
  stepTitle: string;
  disabled: string | null;
  danger?: boolean;
  preview: PreviewKey | null;
  accepts: (target: RefTarget) => boolean;
  /** What step two lists: the references (when absent), or the configured remotes. */
  over?: "remotes";
  /** The reference menu's own item for that target. */
  forTarget: (target: RefTarget) => Action;
};

/** An action that needs a commit of the current branch chosen first (the palette's second step). */
export type CommitPicker = {
  kind: "pickCommit";
  id: string;
  label: string;
  stepTitle: string;
  disabled: string | null;
  preview: PreviewKey | null;
  /** The action for the commit chosen. */
  forCommit: (commit: RebaseStart) => Action;
};

export type Entry = Action | "separator";
export type PaletteEntry = Action | RefPicker | CommitPicker;

export function toMenuItem(a: Action): MenuItem {
  return { label: a.label, onSelect: a.run, disabled: !!a.disabled, title: a.disabled ?? a.title, danger: a.danger };
}

/** The reason writes are disabled while `running` runs, or null. The label may hold repository text. */
export function busyText(running: string | null): string | null {
  return running ? `Wait for “${oneLine(running)}” to finish` : null;
}

/** The reason writes of `repoId` are disabled now, or null. */
export function busyTitle(repoId: RepoId): string | null {
  return busyText(writeInFlight(repoId));
}
