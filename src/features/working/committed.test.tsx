/**
 * A commit from the commit box tells the working row HEAD's new id from the core's answer, so
 * the "committed" moment reads no references (B247).
 */
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";

const commands = vi.hoisted(() => ({ commit: vi.fn(), refsList: vi.fn(), commitDetails: vi.fn() }));
vi.mock("../../ipc/bindings", () => ({ commands }));

import { CommitBox } from "../changes/CommitBox";
import { followCommitted } from "./committed";

afterEach(cleanup);

test("a commit from the box tells the new commit's id, and reads no references for it", async () => {
  const NEW = "c".repeat(40);
  commands.commit.mockResolvedValue(NEW);
  const told = vi.fn();
  const stop = followCommitted(9, told);
  render(<CommitBox repoId={9} hasStaged busy={false} write={(op) => op("op-1").then(() => true)} />);
  fireEvent.change(screen.getByRole("textbox", { name: "Commit summary" }), { target: { value: "Add things" } });
  fireEvent.click(screen.getByRole("button", { name: "Commit" }));
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  expect(commands.commit).toHaveBeenCalledWith(9, "Add things", false, "op-1");
  expect(told).toHaveBeenCalledWith(NEW);
  expect(commands.refsList).not.toHaveBeenCalled();
  stop();
});

test("a commit that fails tells nothing", async () => {
  commands.commit.mockRejectedValue({ kind: "GitFailed", message: "no", detail: null });
  const told = vi.fn();
  const stop = followCommitted(9, told);
  render(<CommitBox repoId={9} hasStaged busy={false} write={(op) => op("op-2").then(() => true, () => false)} />);
  fireEvent.change(screen.getByRole("textbox", { name: "Commit summary" }), { target: { value: "Add things" } });
  fireEvent.click(screen.getByRole("button", { name: "Commit" }));
  await act(async () => new Promise((r) => setTimeout(r, 0)));
  expect(told).not.toHaveBeenCalled();
  stop();
});
