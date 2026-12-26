/**
 * The launch in `main.tsx`: what it asks the core before the window shows anything.
 */
import { afterEach, beforeEach, expect, test, vi } from "vitest";

vi.mock("./ipc/bindings", async () => (await import("./test/bindings")).bindingsModule);
vi.mock("./Root", () => ({ Root: () => null }));
const told = vi.hoisted(() => vi.fn());
vi.mock("./features/oplog/Notice", async (actual) => ({ ...(await actual<object>()), notifyError: told }));

/** A settings answer the launch's readers accept. */
const SETTINGS = { theme: "System", graph_commit_limit: 1000, merge_fast_forward: false, pull_mode: "FfIfPossible" };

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

test("the platform is asked once, alongside the launch's other reads, and the first render waits for its answer", async () => {
  const rendered = vi.fn();
  vi.doMock("./Root", async () => {
    const { os } = await import("./platform");
    return { Root: () => (rendered(os()), null) };
  });
  commands.settingsGet.mockResolvedValue(SETTINGS);
  let answer!: (p: { os: string }) => void;
  commands.appPlatform.mockReturnValue(new Promise((r) => (answer = r)));
  const add = vi.spyOn(window, "addEventListener");
  await import("./main");
  await flush();
  expect(commands.appPlatform).toHaveBeenCalledTimes(1);
  // The other reads did not wait for it.
  expect(commands.settingsGet).toHaveBeenCalledTimes(1);
  expect(commands.previewTemplates).toHaveBeenCalledTimes(1);
  expect(rendered).not.toHaveBeenCalled();
  answer({ os: "windows" });
  await flush();
  expect(rendered).toHaveBeenCalled();
  expect(rendered.mock.calls.every(([o]) => o === "windows")).toBe(true);
  // On Windows the web engine's reload key is switched off.
  const f5 = new KeyboardEvent("keydown", { key: "F5", bubbles: true, cancelable: true });
  document.body.dispatchEvent(f5);
  expect(f5.defaultPrevented).toBe(true);
  // The guard stays on the window: taken off here, so the next test starts without it.
  for (const [type, listener, options] of add.mock.calls) if (type === "keydown" && options === true) window.removeEventListener(type, listener, true);
  add.mockRestore();
});

test("a failed platform read is told, and the app starts as on macOS", async () => {
  const rendered = vi.fn();
  vi.doMock("./Root", async () => {
    const { os } = await import("./platform");
    return { Root: () => (rendered(os()), null) };
  });
  commands.settingsGet.mockResolvedValue(SETTINGS);
  commands.appPlatform.mockRejectedValue({ kind: "Internal", message: "No platform.", detail: null });
  await import("./main");
  await flush();
  expect(told.mock.calls.filter(([e]) => (e as { message?: string }).message === "No platform.")).toHaveLength(1);
  expect(rendered).toHaveBeenCalled();
  expect(rendered.mock.calls.every(([o]) => o === "macos")).toBe(true);
  const f5 = new KeyboardEvent("keydown", { key: "F5", bubbles: true, cancelable: true });
  document.body.dispatchEvent(f5);
  expect(f5.defaultPrevented).toBe(false);
});
