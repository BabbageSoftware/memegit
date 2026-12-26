/**
 * `buildOs`: the system the interface is built for, from Tauri's `TAURI_ENV_PLATFORM`, else
 * from the building machine's `process.platform`; anything else fails the build.
 */
import { expect, test } from "vitest";
import { buildOs } from "./buildOs";

test("Tauri's platform names the system", () => {
  expect(buildOs({ TAURI_ENV_PLATFORM: "darwin" }, "linux")).toBe("macos");
  expect(buildOs({ TAURI_ENV_PLATFORM: "windows" }, "darwin")).toBe("windows");
  expect(buildOs({ TAURI_ENV_PLATFORM: "linux" }, "win32")).toBe("linux");
});

test("unset or empty, the building machine names it", () => {
  expect(buildOs({}, "darwin")).toBe("macos");
  expect(buildOs({}, "win32")).toBe("windows");
  expect(buildOs({}, "linux")).toBe("linux");
  expect(buildOs({ TAURI_ENV_PLATFORM: "" }, "win32")).toBe("windows");
});

test("an unknown value fails with a message that names it, never macOS", () => {
  expect(() => buildOs({ TAURI_ENV_PLATFORM: "ios" }, "darwin")).toThrow('TAURI_ENV_PLATFORM is "ios"');
  expect(() => buildOs({ TAURI_ENV_PLATFORM: "macos" }, "darwin")).toThrow('TAURI_ENV_PLATFORM is "macos"');
  expect(() => buildOs({}, "freebsd")).toThrow('process.platform is "freebsd"');
});

test("under Vitest the value is macOS: tests inject the other systems", () => {
  expect(buildOs({ VITEST: "true" }, "linux")).toBe("macos");
  expect(buildOs({ VITEST: "true", TAURI_ENV_PLATFORM: "windows" }, "win32")).toBe("macos");
});
