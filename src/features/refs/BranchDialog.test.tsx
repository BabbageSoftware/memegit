/** The new-branch and rename dialogs: a name from Git in the title is one visible line. */
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", () => ({
  commands: {},
  events: { stepsChanged: { listen: () => Promise.resolve(() => {}) } },
}));

import { BranchDialog } from "./BranchDialog";
import type { Workbench } from "./actions";

afterEach(cleanup);

const bench: Workbench = { repoId: 1, refs: () => null, watch: () => ({ still: () => true, stop: () => {} }) as never, openDialog: () => {} };
const rlo = String.fromCodePoint(0x202e);

test("New branch from a reference names it as one visible line", () => {
  render(<BranchDialog bench={bench} request={{ kind: "CreateBranch", start: `refs/tags/v${rlo}1`, startLabel: `v${rlo}1\nx` }} onClose={() => {}} />);
  expect(screen.getByRole("heading").textContent).toBe("New branch from v[U+202E]1[U+000A]x");
});

test("Rename names the branch as one visible line; the field keeps the name as it is", () => {
  render(<BranchDialog bench={bench} request={{ kind: "RenameBranch", name: `f${rlo}x`, oid: "a".repeat(40) }} onClose={() => {}} />);
  expect(screen.getByRole("heading").textContent).toBe("Rename f[U+202E]x");
  expect((screen.getByRole("textbox") as HTMLInputElement).value).toBe(`f${rlo}x`);
});
