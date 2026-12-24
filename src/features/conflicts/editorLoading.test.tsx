// The conflict editor before its editor's code is in, and when that code cannot be
// loaded: the view switch is there, disabled, and says why.
import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const commands = vi.hoisted(() => ({
  stepsList: vi.fn(() => Promise.resolve({ steps: [], target: { Nothing: { older: false } } })),
  undoCover: vi.fn(() => Promise.resolve({ undoable: true, reason: null })),
  fileRead: vi.fn(),
  mergeToolName: vi.fn(() => Promise.resolve(null)),
}));
vi.mock("../../ipc/bindings", () => ({
  commands,
  events: {
    stepsChanged: { listen: () => Promise.resolve(() => {}) },
    repoChanged: { listen: () => Promise.resolve(() => {}) },
    repoGone: { listen: () => Promise.resolve(() => {}) },
  },
}));
const chunk = vi.hoisted(() => ({ load: (): Promise<never> => new Promise(() => {}) }));
vi.mock("../diff/editorChunk", () => ({
  loadedEditor: () => null,
  loadEditor: () => chunk.load(),
  LazyWorkbench: () => null,
  LazyDiffEditor: () => null,
}));

import { ConflictEditor } from "./ConflictEditor";

const settle = () => act(async () => new Promise((r) => setTimeout(r, 0)));

beforeEach(() => {
  vi.clearAllMocks();
  commands.fileRead.mockResolvedValue("<<<<<<< HEAD\na\n=======\nb\n>>>>>>> x\n");
});
afterEach(cleanup);

function side() {
  return screen.getByRole("button", { name: "Side by side" }) as HTMLButtonElement;
}

test("while the editor's code loads, the switch is shown disabled and says so", async () => {
  chunk.load = () => new Promise(() => {});
  render(<ConflictEditor repoId={1} path="a.txt" op="Merge" onClose={() => {}} />);
  expect(side().disabled).toBe(true);
  expect(side().title).toBe("Reading a.txt…");
  await settle();
  expect(side().disabled).toBe(true);
  expect(side().title).toBe("The editor is loading.");
  expect((screen.getByRole("button", { name: "Text" }) as HTMLButtonElement).disabled).toBe(true);
});

test("when the editor's code cannot be loaded, the switch is shown disabled with the reason", async () => {
  vi.spyOn(console, "error").mockImplementation(() => {});
  chunk.load = () => Promise.reject(new Error("offline"));
  render(<ConflictEditor repoId={1} path="a.txt" op="Merge" onClose={() => {}} />);
  await settle();
  await settle();
  expect(side().disabled).toBe(true);
  expect(side().title).toBe("The editor could not be loaded.");
});
