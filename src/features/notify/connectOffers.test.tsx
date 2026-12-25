/**
 * B166: the sign-in's `Connect…` offers. Connected through one notice, every notice's
 * `Connect…` ends (no second sign-in from another one). A clone that fails as
 * `SignInFailed` keeps its "Edit and try again…" beside `Connect…`, so the address is not
 * typed again.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);

import { commands, resetBindings } from "../../test/bindings";
import { accountConnected, resetAccountForTests } from "../github/account";
import { closeConnect, connectAction, connectAsk } from "../github/connect";
import { clearNotices, notifyError } from "../oplog/Notice";
import { addNotification, notifications, type NoticeAction } from "./store";
import { Toasts } from "./Toasts";

beforeEach(() => {
  resetBindings();
  resetAccountForTests();
  clearNotices();
  closeConnect();
});
afterEach(() => {
  cleanup();
  closeConnect();
});

test("connected through one notice's Connect…, every other notice's Connect… ends too", () => {
  addNotification({ kind: "info", message: "needed for alpha", detail: null, repoId: 1, action: connectAction(), leaves: false });
  addNotification({ kind: "info", message: "needed for beta", detail: null, repoId: 2, action: connectAction(), leaves: false });
  const other: NoticeAction = { label: "Force push…", repoId: 1, run: () => {} };
  addNotification({ kind: "error", message: "push refused", detail: null, action: other });

  const pressed = notifications().find((n) => n.message === "needed for alpha")!;
  act(() => pressed.action!.run(() => {}));
  expect(connectAsk()).not.toBeNull();
  act(() => connectAsk()!.onConnected());

  const byMessage = (m: string) => notifications().find((n) => n.message === m)!;
  expect(byMessage("needed for alpha").action).toBeNull();
  expect(byMessage("needed for beta")).toMatchObject({ action: null, card: false });
  // An offer that is not a sign-in stays.
  expect(byMessage("push refused").action).toBe(other);
});

test("a cancelled Connect dialog leaves every offer as it was", () => {
  addNotification({ kind: "info", message: "needed", detail: null, action: connectAction(), leaves: false });
  act(() => notifications()[0].action!.run(() => {}));
  act(() => closeConnect());
  expect(notifications()[0].action?.label).toBe("Connect…");
});

test("a clone that fails as SignInFailed shows Connect… and keeps Edit and try again…", () => {
  const retry = vi.fn();
  const edit: NoticeAction = {
    label: "Edit and try again…",
    repoId: null,
    run: (dismiss) => {
      dismiss();
      retry();
    },
  };
  render(<Toasts />);
  act(() => notifyError({ kind: "SignInFailed", message: "could not sign in", detail: null, log_entry: 5 }, edit));
  const card = within(screen.getByRole("list", { name: "Notifications" })).getByText("could not sign in").closest("li") as HTMLElement;
  expect(within(card).getByRole("button", { name: "Connect…" })).toBeTruthy();
  fireEvent.click(within(card).getByRole("button", { name: "Edit and try again…" }));
  expect(retry).toHaveBeenCalledTimes(1);
  // The pressed offer goes; Connect… is still offered, so the notice stays.
  expect(notifications()[0]).toMatchObject({ also: null, card: true });
  expect(notifications()[0].action?.label).toBe("Connect…");
});

test("another failure keeps its one offer and no second", () => {
  const edit: NoticeAction = { label: "Edit and try again…", repoId: null, run: () => {} };
  notifyError({ kind: "GitFailed", message: "clone failed", detail: null }, edit);
  expect(notifications()[0]).toMatchObject({ action: edit, also: null });
});

test("connected from elsewhere (not a notice), every notice's Connect… ends; one raised after stays (B166 fix round 1)", () => {
  render(<Toasts />);
  act(() => {
    addNotification({ kind: "info", message: "needed for alpha", detail: null, repoId: 1, action: connectAction(), leaves: false });
    addNotification({ kind: "info", message: "needed for beta", detail: null, repoId: 2, action: connectAction(), leaves: false });
  });
  const reads = Object.values(commands).reduce((n, m) => n + m.mock.calls.length, 0);
  // The profile button's or Settings' connect: no notice was pressed.
  act(() => accountConnected());
  expect(notifications().every((n) => n.action === null && !n.card)).toBe(true);
  // Nothing was read for it.
  expect(Object.values(commands).reduce((n, m) => n + m.mock.calls.length, 0)).toBe(reads);
  // An offer raised while connected (the organisation refused this run) is kept.
  act(() => notifyError({ kind: "SignInFailed", message: "could not sign in", detail: null }));
  expect(notifications()[0].action?.label).toBe("Connect…");
});
