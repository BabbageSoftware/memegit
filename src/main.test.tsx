/**
 * The launch in `main.tsx`: what it asks the core before the window shows anything.
 */
import { afterEach, beforeEach, expect, test, vi } from "vitest";

vi.mock("./ipc/bindings", async () => (await import("./test/bindings")).bindingsModule);
vi.mock("./Root", () => ({ Root: () => null }));
const told = vi.hoisted(() => vi.fn());
vi.mock("./features/oplog/Notice", async (actual) => ({ ...(await actual<object>()), notifyError: told }));

const flush = () => new Promise<void>((resolve) => setTimeout(resolve, 0));

/** The stand-in commands, as the mocked bindings hand them to the app. */
let commands: typeof import("./test/bindings").commands;

beforeEach(async () => {
  vi.resetModules();
  commands = (await import("./ipc/bindings")).commands as unknown as typeof commands;
  for (const c of Object.values(commands)) c.mockReset().mockResolvedValue(null);
  commands.previewTemplates.mockResolvedValue([]);
  told.mockReset();
  vi.stubGlobal("matchMedia", (query: string) => ({ media: query, matches: false, addEventListener: () => {}, removeEventListener: () => {} }));
  document.body.innerHTML = '<div id="root"></div>';
});
afterEach(() => {
  vi.unstubAllGlobals();
  document.body.replaceChildren();
});

test("the launch reads the settings once, for the theme, the fast-forward and the saved pull", async () => {
  commands.settingsGet.mockResolvedValue({ theme: "Dark", graph_commit_limit: 1000, merge_fast_forward: true, pull_mode: "Rebase" });
  await import("./main");
  await flush();
  expect(commands.settingsGet).toHaveBeenCalledTimes(1);
  expect(document.documentElement.dataset.theme).toBe("dark");
  expect((await import("./features/settings/fastForward")).mergePreview()).toBe("MergeFastForward");
  expect((await import("./features/settings/pullMode")).pullMode()).toBe("Rebase");
});

test("a failed launch settings read is told once", async () => {
  commands.settingsGet.mockRejectedValue({ kind: "Io", message: "Could not read settings.", detail: null });
  await import("./main");
  await flush();
  expect(commands.settingsGet).toHaveBeenCalledTimes(1);
  expect(told.mock.calls.filter(([e]) => (e as { message?: string }).message === "Could not read settings.")).toHaveLength(1);
});
