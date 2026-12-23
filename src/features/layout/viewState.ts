/**
 * What each tab's workspace was showing, kept while the app runs so that switching tabs
 * and back finds it as it was left: the selected commit, the graph's scroll position,
 * the pane widths, the graph's branch column's width, the search query, and the file whose diff was open (in the working
 * changes or in the selected commit). Only one workspace is mounted at a time; this is
 * what the others would have kept. Plain data, outside React: writing it renders
 * nothing (the graph writes its scroll position here as it scrolls).
 *
 * Forgotten with the tab (`forgetView`, from the app's `forgetTab`).
 */
import type { RepoId } from "../../ipc/bindings";
import { REFS_DEFAULT } from "../graph/draw";

export type TabView = {
  selectedOid: string | null;
  scrollTop: number;
  left: number;
  right: number;
  /** The graph's branch column's width. */
  refsCol: number;
  query: string;
  /** The working-changes file whose diff was open. */
  changesFile: { side: "Unstaged" | "Staged"; path: string } | null;
  /** The selected commit's file whose diff was open. */
  commitFile: { oid: string; path: string } | null;
};

const DEFAULT: TabView = { selectedOid: null, scrollTop: 0, left: 220, right: 320, refsCol: REFS_DEFAULT, query: "", changesFile: null, commitFile: null };

const views = new Map<RepoId, TabView>();

/** Tab `repoId`'s view as last left; the defaults for a tab not seen yet. */
export function viewOf(repoId: RepoId): TabView {
  return views.get(repoId) ?? DEFAULT;
}

export function saveView(repoId: RepoId, change: Partial<TabView>): void {
  views.set(repoId, { ...viewOf(repoId), ...change });
}

/** Tab `repoId` has left the session. */
export function forgetView(repoId: RepoId): void {
  views.delete(repoId);
}

/** Tests only. */
export function resetViews(): void {
  views.clear();
}
