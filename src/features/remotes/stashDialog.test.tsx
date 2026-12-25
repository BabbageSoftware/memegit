/** The toolbar's Stash dialog: what it stashes is said before it is pressed (B189). */
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);

import type { Workbench } from "../refs/actions";
import { STASH_INCLUDES, StashDialog } from "./Toolbar";

afterEach(() => cleanup());

const bench: Workbench = {
  repoId: 1,
  refs: () => null,
  watch: () => ({ signal: new AbortController().signal, stop: () => {} }),
  openDialog: () => {},
};

test("the stash dialog says untracked files are stashed too, and is described by it", () => {
  render(<StashDialog bench={bench} onClose={() => {}} />);
  const dialog = screen.getByRole("dialog", { name: "Stash all changes" });
  expect(STASH_INCLUDES).toBe("Untracked files are stashed too. Ignored files are not.");
  const note = screen.getByText(STASH_INCLUDES);
  expect(dialog.contains(note)).toBe(true);
  expect(dialog.getAttribute("aria-describedby")).toBe(note.id);
});
