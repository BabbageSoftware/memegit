/**
 * The clone dialog's address may hold a password. Once the clone settles (done, failed or
 * cancelled), nothing that outlives the dialog holds it: not the operations' list, not the
 * notices, not the retry. (What a JavaScript closure keeps alive cannot be read from a test:
 * the code builds the clone's call, its notice and its retry in functions of their own, so
 * none of them shares a scope with the typed address; that part is checked by reading.)
 */
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);

import { commands, resetBindings } from "../../test/bindings";
import { clearAll, notifications } from "../notify/store";
import { CloneDialog, type CloneRequest } from "./CloneDialog";
import { remoteOps, resetOpsForTests } from "./ops";

const SECRET = "s3cret";
const ADDRESS = `https://alice:${SECRET}@git.example.com/team/app.git`;
const settle = () => act(async () => void (await new Promise((r) => setTimeout(r, 0))));

beforeEach(() => {
  resetBindings();
  resetOpsForTests();
  clearAll();
  commands.githubStatus.mockResolvedValue(null);
  commands.pickDirectory.mockResolvedValue("/Users/me/src");
});
afterEach(() => cleanup());

/** What the app still holds, as text (functions left out). */
const held = () => JSON.stringify({ ops: remoteOps(), notices: notifications() });

async function cloneWith(answer: () => Promise<unknown>, onRetry: (r: CloneRequest) => void, onCloned = () => {}) {
  commands.clone.mockImplementationOnce(answer);
  render(<CloneDialog onClose={() => {}} onCloned={onCloned} onRetry={onRetry} />);
  fireEvent.change(screen.getByRole("textbox"), { target: { value: ADDRESS } });
  fireEvent.click(screen.getByRole("button", { name: "Choose folder…" }));
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Clone" }));
  await settle();
  // The write itself is given the address as typed.
  expect(commands.clone.mock.calls.at(-1)![0]).toBe(ADDRESS);
}

test("failed: the notice and the operations hold no password; its retry asks with the address without it", async () => {
  const onRetry = vi.fn();
  await cloneWith(() => Promise.reject({ kind: "GitFailed", message: "The clone failed.", detail: null }), onRetry);
  await settle();
  expect(held()).not.toContain(SECRET);
  const action = notifications().at(-1)!.action!;
  act(() => action.run(() => {}));
  expect(onRetry).toHaveBeenCalledWith({ address: "https://alice@git.example.com/team/app.git", dest: "/Users/me/src" });
  expect(JSON.stringify(onRetry.mock.calls)).not.toContain(SECRET);
});

test("cancelled or done: nothing held has the password", async () => {
  await cloneWith(() => Promise.reject({ kind: "Cancelled", message: "Cancelled.", detail: null }), vi.fn());
  await settle();
  expect(held()).not.toContain(SECRET);
  cleanup();
  const onCloned = vi.fn();
  await cloneWith(() => Promise.resolve({ id: 2, name: "app", path: "/Users/me/src/app", head: null }), vi.fn(), onCloned);
  await settle();
  expect(onCloned).toHaveBeenCalledOnce();
  expect(held()).not.toContain(SECRET);
});
