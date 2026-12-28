/**
 * The sign-in's notices, over the whole app and one stand-in for the core: the core's
 * three events and the `SignInFailed` error, each shown once as it arrives, at the level
 * the other operation notices use, with `Connect…` where the design gives one; and no
 * password dialog for a sign-in run.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);

import App from "../../App";
import { resetConfirmsForTests } from "../confirm/confirm";
import { resetViews } from "../layout/viewState";
import { runningWrite } from "../layout/writeGate";
import { clearNotices } from "../oplog/Notice";
import { notifications } from "../notify/store";
import { cloneRepo, resetOpsForTests } from "../remotes/ops";
import { createPull } from "../pulls/create";
import { resetAutoFetchForTests, startAutoFetch } from "../remotes/autoFetch";
import { resetPromptsForTests } from "../remotes/PromptDialog";
import { commands, emit, resetBindings } from "../../test/bindings";
import { resetAccountForTests } from "./account";
import { closeConnect } from "./connect";
import { PublishDialog } from "./NewRepositoryDialog";
import { BLOCKED, NEEDED, PUSH_BLOCKED } from "./SignInLayer";

const SIGN_IN_FAILED = "GitPerseus could not sign in to GitHub for this run. Connect again, or ask the organisation to allow GitPerseus.";

const alpha = { id: 1, name: "alpha", path: "/work/alpha", head: { Branch: "main" } };
const beta = { id: 2, name: "be\u202eta", path: "/work/beta", head: { Branch: "trunk" } };

async function settle() {
  for (let i = 0; i < 5; i++) await act(async () => new Promise((r) => setTimeout(r, 0)));
}

const toasts = () => screen.getByRole("list", { name: "Notifications" });
const card = (text: string) => within(toasts()).getByText(text).closest("li") as HTMLElement;

/** No credential prompt, confirmation or other dialog is up. */
function noDialog() {
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(commands.promptAnswer).not.toHaveBeenCalled();
}

beforeEach(async () => {
  resetBindings();
  resetOpsForTests();
  resetPromptsForTests();
  resetConfirmsForTests();
  resetAccountForTests();
  clearNotices();
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  commands.sessionRestore.mockResolvedValue({ tabs: [alpha, beta], active: 0, recent: [], dropped: [], notices: [], seq: 1 });
  commands.githubConnectStart.mockReturnValue(new Promise(() => {}));
  commands.refsList.mockResolvedValue({
    head: { Branch: "main" },
    locals: [{ name: "main", oid: "a".repeat(40), upstream: "origin/main", upstream_remote: "origin", upstream_branch: "main", ahead: 1, behind: 0, is_head: true }],
    remotes: [],
    tags: [],
    stashes: [],
    remote_names: ["origin"],
    active_remote: "origin",
    worktrees: [],
  });
  render(<App />);
  expect(await screen.findByRole("tab", { name: "alpha", selected: true })).toBeTruthy();
  await settle();
});

afterEach(() => {
  act(() => closeConnect());
  cleanup();
  resetViews();
});

test("not connected, HTTPS to GitHub: information with Connect…, which opens the Connect dialog", async () => {
  await emit("githubSignInNeeded", { id: alpha.id, op_id: "op-1" });
  const shown = notifications();
  expect(shown).toHaveLength(1);
  expect(shown[0]).toMatchObject({ kind: "info", message: NEEDED, detail: null, repoId: alpha.id, repoName: "alpha" });
  expect(NEEDED).toBe("Connect to GitHub to use HTTPS without a password.");
  noDialog();

  fireEvent.click(within(card(NEEDED)).getByRole("button", { name: "Connect…" }));
  await settle();
  expect(await screen.findByRole("dialog", { name: "Connect to GitHub" })).toBeTruthy();
  expect(commands.githubConnectStart).toHaveBeenCalledTimes(1);
});

test("the repository's own settings, and a push hook: information with no button, for a tab that is not shown too", async () => {
  await emit("githubSignInBlocked", { id: beta.id, op_id: "op-2" });
  await emit("githubSignInPushBlocked", { id: beta.id, op_id: "op-3" });
  expect(BLOCKED).toBe("This repository's own Git settings change how it connects. GitPerseus will not use your GitHub sign-in here.");
  expect(PUSH_BLOCKED).toBe("This repository runs its own program when you push. GitPerseus will not use your GitHub sign-in for pushes here.");
  const shown = notifications();
  expect(shown.map((n) => [n.kind, n.message, n.action])).toEqual([
    ["info", PUSH_BLOCKED, null],
    ["info", BLOCKED, null],
  ]);
  // Named as the tab is (the inbox shows it through oneLine), nothing else of the repository.
  for (const n of shown) expect([n.repoId, n.repoName, n.detail]).toEqual([beta.id, beta.name, null]);
  expect(within(card(BLOCKED)).queryByRole("button", { name: "Connect…" })).toBeNull();
  expect(within(card(PUSH_BLOCKED)).queryByRole("button", { name: "Connect…" })).toBeNull();
  noDialog();
});

test("each event that arrives is shown: the core decides once per repository, the interface does not again", async () => {
  await emit("githubSignInNeeded", { id: alpha.id, op_id: "a" });
  await emit("githubSignInNeeded", { id: beta.id, op_id: "b" });
  await emit("githubSignInNeeded", { id: null, op_id: "clone" });
  const shown = notifications();
  expect(shown.map((n) => n.repoId)).toEqual([null, beta.id, alpha.id]);
  expect(shown.every((n) => n.message === NEEDED && n.action?.label === "Connect…")).toBe(true);
  noDialog();
});

test("a push that fails as SignInFailed: one failure notice, the core's sentence, with Connect…", async () => {
  commands.pushBranch.mockRejectedValue({ kind: "SignInFailed", message: SIGN_IN_FAILED, detail: null, log_entry: 4 });
  fireEvent.click(screen.getByRole("button", { name: "Push" }));
  await settle();
  expect(commands.pushBranch).toHaveBeenCalledTimes(1);
  expect(runningWrite(alpha.id)).toBeNull();
  const shown = notifications();
  expect(shown).toHaveLength(1);
  expect(shown[0]).toMatchObject({ kind: "error", message: SIGN_IN_FAILED, detail: null, logEntry: 4 });
  expect(shown[0].action?.label).toBe("Connect…");
  noDialog();

  fireEvent.click(within(card(SIGN_IN_FAILED)).getByRole("button", { name: "Connect…" }));
  await settle();
  expect(await screen.findByRole("dialog", { name: "Connect to GitHub" })).toBeTruthy();
});

test("a clone that fails as SignInFailed offers Connect…, not Edit and try again", async () => {
  commands.clone.mockRejectedValue({ kind: "SignInFailed", message: SIGN_IN_FAILED, detail: null, log_entry: 5 });
  let result: unknown = "pending";
  await act(async () => {
    result = await cloneRepo("https://github.com/o/r", "/tmp/x", () => {});
  });
  expect(result).toBeNull();
  const shown = notifications();
  expect(shown).toHaveLength(1);
  expect(shown[0]).toMatchObject({ kind: "error", message: SIGN_IN_FAILED });
  expect(shown[0].action?.label).toBe("Connect…");
  noDialog();
});

test("only these events arriving raise no password dialog", async () => {
  await emit("githubSignInNeeded", { id: alpha.id, op_id: "x" });
  await emit("githubSignInBlocked", { id: alpha.id, op_id: "y" });
  await emit("githubSignInPushBlocked", { id: alpha.id, op_id: "z" });
  await settle();
  noDialog();
  expect(screen.queryByRole("textbox", { name: /password/i })).toBeNull();
  expect(notifications()).toHaveLength(3);
});

test("connecting from a notice closes the dialog, takes the offer away and learns the account", async () => {
  await emit("githubSignInNeeded", { id: alpha.id, op_id: "x" });
  commands.githubConnectStart.mockResolvedValue(7);
  commands.githubConnectStatus.mockResolvedValue("Connected");
  commands.githubStatus.mockResolvedValue({ set_up: true, connected: true, login: "octocat", key_fingerprint: null, notice: null, can_list: true });
  fireEvent.click(within(card(NEEDED)).getByRole("button", { name: "Connect…" }));
  await settle();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(notifications()[0].action).toBeNull();
  expect(commands.githubStatus).toHaveBeenCalledTimes(1);
  expect(within(screen.getByRole("group", { name: "GitHub account" })).getByRole("button").textContent).toBe("octocat");
});

test("a pull request's push that fails as SignInFailed: the dialog's own line, and the one notice with Connect…", async () => {
  commands.prCreate.mockRejectedValue({ kind: "SignInFailed", message: SIGN_IN_FAILED, detail: null, log_entry: 6 });
  const input = { branch: "main", remote: "origin", remote_branch: "main", target: "main", title: "t", body: "", draft: false, reviewers: [], assignees: [], labels: [], push: true };
  let end: unknown = null;
  await act(async () => {
    end = await createPull(alpha.id, input, null, () => {});
  });
  // The dialog shows its failure line as for any failure.
  expect(end).toEqual({ kind: "refused", message: SIGN_IN_FAILED, error: expect.objectContaining({ kind: "SignInFailed", message: SIGN_IN_FAILED }) });
  const shown = notifications();
  expect(shown).toHaveLength(1);
  expect(shown[0]).toMatchObject({ kind: "error", message: SIGN_IN_FAILED, logEntry: 6 });
  expect(shown[0].action?.label).toBe("Connect…");
  noDialog();
});

/** The Publish dialog for alpha, connected as octo (the remote name taken by origin, so octo), Publish pressed. */
async function publishAlpha() {
  commands.githubStatus.mockResolvedValue({ set_up: true, connected: true, login: "octo", key_fingerprint: null, notice: null, can_list: true });
  commands.githubOwners.mockResolvedValue(["octo"]);
  const onClose = vi.fn();
  const bench = { repoId: alpha.id, refs: () => null, watch: () => ({ signal: new AbortController().signal, stop: () => {} }), openDialog: vi.fn() };
  render(<PublishDialog bench={bench} name="my-app" onClose={onClose} />);
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Publish" }));
  await settle();
  expect(commands.githubCreate).toHaveBeenCalledTimes(1);
  return onClose;
}

test("a publish whose push fails as SignInFailed: the one notice, the core's two sentences, with Connect…; the dialog closes as for any failed push", async () => {
  const message = `octo/my-app was created on GitHub, but the push failed. Push again from the toolbar. ${SIGN_IN_FAILED}`;
  commands.githubCreate.mockRejectedValue({ kind: "SignInFailed", message, detail: null, log_entry: 8 });
  const onClose = await publishAlpha();
  expect(onClose).toHaveBeenCalledTimes(1);
  // Not the dialog's own line: the notice says it.
  expect(within(screen.getByRole("dialog", { name: "Publish to GitHub" })).queryByRole("alert")).toBeNull();
  expect(runningWrite(alpha.id)).toBeNull();
  const shown = notifications();
  expect(shown).toHaveLength(1);
  expect(shown[0]).toMatchObject({ kind: "error", message, detail: null, logEntry: 8 });
  expect(shown[0].action?.label).toBe("Connect…");
});

test("a publish whose push fails otherwise: the sentence of what exists, as before, with no Connect…", async () => {
  const message = "octo/my-app was created on GitHub, but the push failed. Push again from the toolbar.";
  commands.githubCreate.mockResolvedValue({ repo: null, owner: "octo", name: "my-app", on_github: true, remote: "octo", pushed: false, notice: message });
  const onClose = await publishAlpha();
  expect(onClose).toHaveBeenCalledTimes(1);
  const shown = notifications();
  expect(shown).toHaveLength(1);
  expect(shown[0]).toMatchObject({ kind: "error", message, detail: null });
  expect(shown[0].action?.label).not.toBe("Connect…");
});

test("a publish refused before anything was made stays the dialog's own line, with no notice", async () => {
  commands.githubCreate.mockRejectedValue({ kind: "GitFailed", message: "Git could not add the remote.", detail: "fatal: x", log_entry: 9 });
  const onClose = await publishAlpha();
  expect(onClose).not.toHaveBeenCalled();
  expect(within(screen.getByRole("dialog", { name: "Publish to GitHub" })).getByRole("alert").textContent).toBe("Git could not add the remote.");
  expect(notifications()).toHaveLength(0);
});

test("an auto fetch streak failing as SignInFailed: its one notice, with Connect…", async ({ onTestFinished }) => {
  onTestFinished(() => resetAutoFetchForTests());
  startAutoFetch(() => {});
  await settle();
  await emit("autoFetchFailed", { id: beta.id, error: { kind: "SignInFailed", message: SIGN_IN_FAILED, detail: null, log_entry: 7 } });
  const shown = notifications();
  expect(shown).toHaveLength(1);
  expect(shown[0]).toMatchObject({ kind: "error", message: SIGN_IN_FAILED, logEntry: 7, inStatusBar: false });
  expect(shown[0].action?.label).toBe("Connect…");
  // Any other streak: no button, as before.
  await emit("autoFetchFailed", { id: alpha.id, error: { kind: "GitFailed", message: "fatal: x", detail: null, log_entry: 8 } });
  expect(notifications()).toHaveLength(2);
  expect(notifications()[0].action).toBeNull();
  noDialog();
});
