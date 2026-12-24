/**
 * The profile button at the right end of the toolbar: `Sign in` (the Connect dialog) when
 * not connected, the login when connected (Settings at the GitHub section). It shows the
 * account the interface already holds and asks the core nothing to be drawn.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);

import type { GithubStatus } from "../../ipc/bindings";
import { useProvideApp, type AppContext } from "../actions/context";
import { commands, resetBindings } from "../../test/bindings";
import { resetAccountForTests, tellAccount } from "./account";
import { closeConnect } from "./connect";
import { ProfileButton } from "./ProfileButton";
import { SignInLayer } from "./SignInLayer";
import { clearAll, notifications } from "../notify/store";
import { githubSectionAsked, resetGithubSectionAskForTests } from "./GithubSection";

const settle = () => act(async () => void (await new Promise((r) => setTimeout(r, 0))));

const status = (s: Partial<GithubStatus>): GithubStatus => ({
  set_up: true,
  connected: false,
  login: null,
  key_fingerprint: null,
  notice: null,
  can_list: true,
  ...s,
});

const openSettings = vi.fn();
const app: AppContext = {
  tabs: [],
  activeId: null,
  recent: [],
  openRepo: () => {},
  initRepo: () => {},
  cloneRepo: () => {},
  openSettings,
  activateTab: () => {},
  closeTab: () => {},
  openRecent: () => {},
};

function Harness() {
  useProvideApp(app);
  return (
    <>
      <SignInLayer />
      <ProfileButton />
    </>
  );
}

/** Every command the core has that was called, by name. */
const called = () => Object.entries(commands).filter(([, c]) => c.mock.calls.length > 0).map(([n]) => n);

const group = () => screen.getByRole("group", { name: "GitHub account" });
const profile = () => within(group()).getByRole("button");

beforeEach(() => {
  resetBindings();
  resetAccountForTests();
  resetGithubSectionAskForTests();
  openSettings.mockReset();
  clearAll();
  commands.githubConnectStart.mockReturnValue(new Promise(() => {}));
});
afterEach(() => {
  act(() => closeConnect());
  cleanup();
});

test("drawn with the account unknown (at launch), it says Sign in and asks the core nothing", async () => {
  render(<Harness />);
  await settle();
  expect(profile().textContent).toBe("Sign in");
  expect(profile().querySelectorAll('svg[aria-hidden="true"]')).toHaveLength(1);
  // SignInLayer listens to events; listening is not a command.
  expect(called()).toEqual([]);
});

test("not connected: Sign in opens the Connect dialog", async () => {
  tellAccount(status({ connected: false }));
  render(<Harness />);
  expect(profile().textContent).toBe("Sign in");
  expect(called()).toEqual([]);
  fireEvent.click(profile());
  await settle();
  expect(screen.getByRole("dialog", { name: "Connect to GitHub" })).toBeTruthy();
  expect(openSettings).not.toHaveBeenCalled();
  expect(commands.githubStatus).not.toHaveBeenCalled();
});

test("connected: the login, through oneLine, opens Settings at the GitHub section", async () => {
  tellAccount(status({ connected: true, login: "octocat" }));
  render(<Harness />);
  expect(profile().textContent).toBe("octocat");
  expect(called()).toEqual([]);
  fireEvent.click(profile());
  await settle();
  expect(openSettings).toHaveBeenCalledTimes(1);
  expect(githubSectionAsked()).toBe(true);
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(called()).toEqual([]);
  cleanup();

  // A login is shown on one line, whatever it holds (the core only passes a login's shape).
  tellAccount(status({ connected: true, login: "a\u202eb\nc" }));
  render(<Harness />);
  expect(profile().textContent).toBe("a[U+202E]b[U+000A]c");
});

test("it follows the account the interface learns, with no call of its own", async () => {
  render(<Harness />);
  expect(profile().textContent).toBe("Sign in");
  act(() => tellAccount(status({ connected: true, login: "octocat" })));
  expect(profile().textContent).toBe("octocat");
  act(() => tellAccount(status({ connected: false })));
  expect(profile().textContent).toBe("Sign in");
  expect(called()).toEqual([]);
});

test("pressed while the account is unknown, it asks the core once and goes where the answer says", async () => {
  commands.githubStatus.mockResolvedValue(status({ connected: true, login: "octocat" }));
  render(<Harness />);
  fireEvent.click(profile());
  await settle();
  expect(commands.githubStatus).toHaveBeenCalledTimes(1);
  expect(openSettings).toHaveBeenCalledTimes(1);
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(profile().textContent).toBe("octocat");
  cleanup();

  resetAccountForTests();
  resetGithubSectionAskForTests();
  openSettings.mockReset();
  commands.githubStatus.mockReset();
  commands.githubStatus.mockResolvedValue(status({ connected: false }));
  render(<Harness />);
  fireEvent.click(profile());
  await settle();
  expect(commands.githubStatus).toHaveBeenCalledTimes(1);
  expect(openSettings).not.toHaveBeenCalled();
  expect(screen.getByRole("dialog", { name: "Connect to GitHub" })).toBeTruthy();
});

test("not set up in this build: Sign in opens Settings at the GitHub section, which says so", async () => {
  tellAccount(status({ set_up: false }));
  render(<Harness />);
  expect(profile().textContent).toBe("Sign in");
  fireEvent.click(profile());
  await settle();
  expect(openSettings).toHaveBeenCalledTimes(1);
  expect(githubSectionAsked()).toBe(true);
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("a failure to read the account is reported, and nothing opens", async () => {
  commands.githubStatus.mockRejectedValue({ kind: "Io", message: "no", detail: null });
  render(<Harness />);
  fireEvent.click(profile());
  await settle();
  expect(notifications().map((n) => [n.kind, n.message])).toEqual([["error", "no"]]);
  expect(openSettings).not.toHaveBeenCalled();
  expect(screen.queryByRole("dialog")).toBeNull();
});
