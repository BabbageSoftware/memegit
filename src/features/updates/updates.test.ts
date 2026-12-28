/**
 * The updates' question, looks and notices (`updates.ts`), with the core's commands stood in.
 */
import { afterEach, beforeEach, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);

import { commands, resetBindings } from "../../test/bindings";
import { clearNotices } from "../oplog/Notice";
import { notifications } from "../notify/store";
import { look, readUpdateAnswer, startUpdates, stopUpdatesForTests } from "./updates";

const found = { version: "0.2.0", current_version: "0.1.0", notes: "Faster graphs." };

/** The settings as the core sends them, with `auto_update` as given. */
function settings(auto_update: boolean | null) {
  return { theme: "System", graph_commit_limit: 1000, merge_fast_forward: false, pull_mode: "FfIfPossible", auto_fetch_seconds: 60, auto_resolve_conflicts: true, auto_update };
}

/** Lets pending promise callbacks run. */
const settle = () => new Promise((r) => setTimeout(r, 0));

beforeEach(() => {
  resetBindings();
  clearNotices();
  stopUpdatesForTests();
});
afterEach(() => stopUpdatesForTests());

test("the first start asks once whether updates install automatically, and the answer is saved", async () => {
  readUpdateAnswer(Promise.resolve(settings(null)) as never);
  commands.updateCheck.mockResolvedValue(null);
  commands.settingsSetAutoUpdate.mockResolvedValue(null);
  startUpdates();
  await settle();
  const asked = notifications().find((n) => n.message.startsWith("Install new versions of GitPerseus automatically?"));
  expect(asked?.action?.label).toBe("Install automatically");
  expect(asked?.also?.label).toBe("Ask me first");
  expect(asked?.leaves).toBe(false);
  asked!.also!.run(() => {});
  await settle();
  expect(commands.settingsSetAutoUpdate).toHaveBeenCalledWith(false);
});

test("an answered question is not asked again", async () => {
  readUpdateAnswer(Promise.resolve(settings(false)) as never);
  commands.updateCheck.mockResolvedValue(null);
  startUpdates();
  await settle();
  expect(notifications()).toHaveLength(0);
});

test("without automatic updates a new version is announced with Update now, and every look reminds again", async () => {
  commands.settingsGet.mockResolvedValue(settings(false));
  commands.updateCheck.mockResolvedValue(found);
  commands.updateInstall.mockResolvedValue(null);
  await look();
  await look();
  const [n] = notifications();
  expect(notifications()).toHaveLength(1);
  expect(n.message).toBe("GitPerseus 0.2.0 is available. You have 0.1.0.");
  expect(n.detail).toBe("Faster graphs.");
  expect(n.count).toBe(2);
  expect(commands.updateDownload).not.toHaveBeenCalled();
  n.action!.run(() => {});
  expect(commands.updateInstall).toHaveBeenCalledTimes(1);
});

test("with automatic updates a new version is downloaded once and said to install at quit", async () => {
  commands.settingsGet.mockResolvedValue(settings(true));
  commands.updateCheck.mockResolvedValue(found);
  commands.updateDownload.mockResolvedValue(null);
  await look();
  await look();
  expect(commands.updateDownload).toHaveBeenCalledTimes(1);
  const [n] = notifications();
  expect(notifications()).toHaveLength(1);
  expect(n.message).toBe("GitPerseus 0.2.0 is ready. It installs when you quit GitPerseus.");
  expect(n.action?.label).toBe("Restart now");
});

test("a failed look is not a notice; a failed download is", async () => {
  const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
  commands.updateCheck.mockRejectedValue({ kind: "Io", message: "offline" });
  await look();
  expect(notifications()).toHaveLength(0);
  expect(warn).toHaveBeenCalled();
  commands.updateCheck.mockResolvedValue(found);
  commands.settingsGet.mockResolvedValue(settings(true));
  commands.updateDownload.mockRejectedValue({ kind: "Io", message: "Could not download the new version of GitPerseus: 404" });
  await look();
  expect(notifications().map((n) => n.kind)).toEqual(["error"]);
  warn.mockRestore();
});
