/**
 * The credential prompt: a held Enter or Escape answers nothing, an answer the core did not
 * receive brings the prompt back empty, and two tabs of one name are told apart by folder.
 */
import { act, cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { PromptRequest } from "../../ipc/bindings";

const commands = vi.hoisted(() => ({
  promptAnswer: vi.fn(),
  promptCurrent: vi.fn(),
}));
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
const shown = vi.hoisted(() => [] as { kind: string; message: string; detail: string | null }[]);
vi.mock("../oplog/Notice", () => ({ notifyError: (e: { kind: string; message: string; detail: string | null }) => shown.push(e) }));

import { passArming } from "../../test/clock";
import { ARMING_MS } from "../layout/layers";
import { useProvideApp } from "../actions/context";
import { KEYBOARD_CLOSE_QUIET_MS, PromptLayer, resetPromptsForTests } from "./PromptDialog";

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
  vi.clearAllMocks();
  listeners.clear();
  shown.length = 0;
  resetPromptsForTests();
  commands.promptAnswer.mockResolvedValue(null);
  commands.promptCurrent.mockResolvedValue([]);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

test("a held Enter or Escape (auto-repeat) after a quiet close neither sends nor refuses the next prompt (B27)", async () => {
  render(<PromptLayer />);
  await settle();
  await emit("promptRequested", prompt());
  await emit("promptRequested", prompt({ prompt_id: 2, text: "Password for 'https://other.example': " }));
  vi.useFakeTimers({ toFake: ["Date"] });
  await emit("promptWithdrawn", { prompt_id: 1 });
  // Each repeat comes an arming delay after the one before, as the clock tells it.
  const user = userEvent.setup({ delay: 1, advanceTimers: () => vi.setSystemTime(Date.now() + ARMING_MS) });
  for (const key of ["Enter", "Escape"]) {
    vi.setSystemTime(Date.now() + KEYBOARD_CLOSE_QUIET_MS);
    if (key === "Escape") {
      await emit("promptRequested", prompt({ prompt_id: 3 }));
      await emit("promptWithdrawn", { prompt_id: 2 });
      vi.setSystemTime(Date.now() + KEYBOARD_CLOSE_QUIET_MS);
    }
    // The first press closes the notice; its repeats land on the next prompt, past its arming.
    await user.keyboard(`{${key}>4/}`);
    await settle();
    expect(commands.promptAnswer).not.toHaveBeenCalled();
    expect(screen.getByLabelText("Secret answer")).toBeTruthy();
  }
  // A fresh press answers it.
  await user.keyboard("{Escape}");
  expect(commands.promptAnswer).toHaveBeenCalledExactlyOnceWith(3, null);
});

test("a repeated Enter on a prompt sends nothing; a fresh press sends the answer once", async () => {
  const user = userEvent.setup();
  render(<PromptLayer />);
  await settle();
  await emit("promptRequested", prompt());
  const field = screen.getByLabelText("Secret answer") as HTMLInputElement;
  passArming();
  await user.keyboard("pw");
  await user.keyboard("{Enter>1}{Enter>4/}");
  expect(commands.promptAnswer).toHaveBeenCalledExactlyOnceWith(1, "pw");
  expect(field.value).toBe("");
});

test("an answer the core did not receive brings the prompt back, empty, while the core still waits for it (B28)", async () => {
  render(<PromptLayer />);
  await settle();
  await emit("promptRequested", prompt());
  const field = screen.getByLabelText("Secret answer") as HTMLInputElement;
  commands.promptAnswer.mockRejectedValueOnce({ kind: "Internal", message: "The answer could not be delivered.", detail: null });
  commands.promptCurrent.mockResolvedValue([prompt()]);
  passArming();
  await userEvent.type(field, "hunter2{Enter}");
  await settle();
  expect(commands.promptAnswer).toHaveBeenCalledExactlyOnceWith(1, "hunter2");
  expect(shown).toEqual([expect.objectContaining({ message: "The answer could not be delivered." })]);
  // Shown again, with a new empty field; what was typed is nowhere.
  const again = screen.getByLabelText("Secret answer") as HTMLInputElement;
  expect(again.value).toBe("");
  expect(JSON.stringify(shown)).not.toContain("hunter2");
  passArming();
  await userEvent.type(again, "hunter3{Enter}");
  expect(commands.promptAnswer).toHaveBeenLastCalledWith(1, "hunter3");
});

test("a failed answer to a prompt the core no longer lists, or withdrew meanwhile, does not bring it back", async () => {
  render(<PromptLayer />);
  await settle();
  await emit("promptRequested", prompt());
  let fail!: (e: unknown) => void;
  commands.promptAnswer.mockReturnValueOnce(new Promise((_, rej) => (fail = rej)));
  passArming();
  await userEvent.type(screen.getByLabelText("Secret answer"), "pw{Enter}");
  // Withdrawn while the answer is in flight; the core's list, read before that, still had it.
  commands.promptCurrent.mockResolvedValue([prompt()]);
  await emit("promptWithdrawn", { prompt_id: 1 });
  await act(async () => fail({ kind: "Internal", message: "no", detail: null }));
  await settle();
  expect(screen.queryByRole("dialog")).toBeNull();

  await emit("promptRequested", prompt({ prompt_id: 2 }));
  commands.promptAnswer.mockRejectedValueOnce({ kind: "Internal", message: "no", detail: null });
  commands.promptCurrent.mockResolvedValue([]);
  passArming();
  await userEvent.type(screen.getByLabelText("Secret answer"), "pw{Enter}");
  await settle();
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("two tabs with the same name: the title adds the asking repository's folder, on one line (B190)", async () => {
  const tabs = [
    { id: 1, name: "app", path: "/work/one/app", head: null },
    { id: 2, name: "app", path: "/work/two/app\u202E", head: null },
    { id: 3, name: "site", path: "/work/site", head: null },
  ];
  const app = { tabs, activeId: 1, recent: [], openRepo() {}, initRepo() {}, cloneRepo() {}, openSettings() {}, activateTab() {}, closeTab() {}, openRecent() {} };
  function Harness() {
    useProvideApp(app);
    return <PromptLayer />;
  }
  render(<Harness />);
  await settle();
  await emit("promptRequested", prompt({ prompt_id: 7, context: { op_id: null, operation: "Fetch", asker: { kind: "Repository", id: 2, name: "app" } } }));
  await settle();
  expect(screen.getByRole("heading").textContent).toBe("Fetch in the repository “app” at /work/two/app[U+202E] asks for a secret");
  cleanup();
  // A name no other tab has: no folder.
  resetPromptsForTests();
  render(<Harness />);
  await settle();
  await emit("promptRequested", prompt({ prompt_id: 8, context: { op_id: null, operation: "Fetch", asker: { kind: "Repository", id: 3, name: "site" } } }));
  await settle();
  expect(screen.getByRole("heading").textContent).toBe("Fetch in the repository “site” asks for a secret");
});
