/**
 * The app's prompt layer (`prompts.tsx`), whose dialog is its own chunk: when that chunk does
 * not load, the prompt is refused (Git gets its answer), the failure is told once, and the
 * next prompt is handled; nothing typed elsewhere meanwhile goes anywhere else.
 */
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { PromptRequest } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({ promptAnswer: vi.fn(), promptCurrent: vi.fn() }));
type Listener = (e: { payload: unknown }) => void;
const listeners = vi.hoisted(() => new Map<string, Listener[]>());
vi.mock("../../ipc/bindings", () => {
  const event = (name: string) => ({
    listen: (cb: Listener) => {
      listeners.set(name, [...(listeners.get(name) ?? []), cb]);
      return Promise.resolve(() => listeners.set(name, (listeners.get(name) ?? []).filter((l) => l !== cb)));
    },
  });
  return { commands, events: { promptRequested: event("promptRequested"), promptWithdrawn: event("promptWithdrawn") } };
});
const shown = vi.hoisted(() => [] as { kind: string; message: string }[]);
vi.mock("../oplog/Notice", () => ({ notifyError: (e: { kind: string; message: string }) => shown.push(e) }));
// The dialog's chunk: fails while `chunk.fails` is set.
const chunk = vi.hoisted(() => ({ fails: true, loads: 0 }));
vi.mock("./PromptDialog", async (importOriginal) => {
  chunk.loads++;
  if (chunk.fails) throw new Error("chunk gone");
  return importOriginal();
});

import { DIALOG_NOT_LOADED } from "../layout/lazyDialog";
import { PromptLayer, resetPromptsForTests } from "./prompts";

async function settle() {
  for (let i = 0; i < 5; i++) await act(async () => new Promise((r) => setTimeout(r, 0)));
}
async function emit(name: string, payload: unknown) {
  await act(async () => {
    for (const l of listeners.get(name) ?? []) l({ payload });
  });
}
const prompt = (over: Partial<PromptRequest> = {}): PromptRequest => ({
  prompt_id: 1,
  text: "Password for 'https://git.example.com': ",
  secret: true,
  context: { op_id: "0b7c4f2e-1d3a-4c5b-8e9f-a0b1c2d3e4f5", operation: "Fetch", asker: { kind: "Repository", id: 1, name: "app" } },
  ...over,
});

beforeEach(() => {
  listeners.clear();
  shown.length = 0;
  resetPromptsForTests();
  commands.promptAnswer.mockReset().mockResolvedValue(null);
  commands.promptCurrent.mockReset().mockResolvedValue([]);
});
afterEach(cleanup);

test("a prompt whose dialog does not load is refused and told once; the next prompt shows, its field empty", async () => {
  const elsewhere = document.createElement("input");
  document.body.append(elsewhere);
  elsewhere.focus();
  render(<PromptLayer />);
  await settle();

  await emit("promptRequested", prompt());
  // Typed elsewhere while the dialog's code loads, and fails.
  elsewhere.value = "commit message";
  await settle();
  expect(commands.promptAnswer.mock.calls).toEqual([[1, null]]);
  expect(shown.filter((e) => e.message === DIALOG_NOT_LOADED)).toHaveLength(1);
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(elsewhere.value).toBe("commit message");
  expect(document.activeElement).toBe(elsewhere);

  // The next prompt loads the chunk again, which comes in now.
  chunk.fails = false;
  const loadsBefore = chunk.loads;
  await emit("promptRequested", prompt({ prompt_id: 2 }));
  await settle();
  expect(chunk.loads).toBeGreaterThan(loadsBefore);
  const field = (await screen.findByRole("dialog")).querySelector("input") as HTMLInputElement;
  expect(field.value).toBe("");
  expect(commands.promptAnswer.mock.calls).toEqual([[1, null]]);
  expect(shown.filter((e) => e.message === DIALOG_NOT_LOADED)).toHaveLength(1);
  elsewhere.remove();
});
