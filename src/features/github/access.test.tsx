/**
 * An access finding in the interface (`access.ts`): the failed run's notice (headline,
 * reason, Git's words, the finding's button, which asks the core to open the page for that
 * remote), the automatic fetch's notice, and the mark the side panel's remote line and menu
 * show while the core holds one.
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { AccessNote, CoreError, Refs_Serialize } from "../../ipc/bindings";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);

import { commands, emit, resetBindings } from "../../test/bindings";
import { refMenuEntries } from "../actions/refActions";
import type { Action, Entry } from "../actions/types";
import { notifications } from "../notify/store";
import { Toasts } from "../notify/Toasts";
import { clearNotices, notifyError } from "../oplog/Notice";
import type { Workbench } from "../refs/actions";
import { RefsPanel } from "../refs/RefsPanel";
import { notifyAutoFetchFailed } from "../remotes/autoFetch";
import { accessMarkOf, resetAccessForTests, startAccessMarks } from "./access";
import { MISSING_REPOSITORY } from "./sentences";

const note = (finding: AccessNote["finding"], login: string | null = "octo-me"): AccessNote => ({
  tab: 3,
  remote: "origin",
  owner: "acme",
  name: "app",
  login,
  finding,
});

const failed = (access: AccessNote | AccessNote[], kind: CoreError["kind"] = "GitFailed"): CoreError => ({
  kind,
  message: "fatal: repository 'https://github.com/acme/app.git/' not found",
  detail: "remote: Repository not found.",
  log_entry: 4,
  access: Array.isArray(access) ? access : [access],
});

beforeEach(() => {
  resetBindings();
  clearNotices();
  resetAccessForTests();
});
afterEach(cleanup);

test("a failed run's notice: the headline, the reason then Git's words, and Grant access on GitHub", () => {
  render(<Toasts />);
  act(() => notifyError(failed(note("OrgNotApproved"))));
  const n = notifications()[0];
  expect(n.message).toBe("GitPerseus has no access to acme/app on GitHub");
  expect(n.detail).toBe(
    "GitHub refused GitPerseus access to acme/app. If it belongs to an organisation, the organisation may need to approve GitPerseus: grant access if you own acme, or request it and wait for an owner of acme to approve it.\n\n" +
      "fatal: repository 'https://github.com/acme/app.git/' not found\nremote: Repository not found.",
  );
  expect(n.logEntry).toBe(4);
  const card = within(screen.getByRole("list", { name: "Notifications" })).getByText(n.message).closest("li") as HTMLElement;
  fireEvent.click(within(card).getByRole("button", { name: "Grant access on GitHub" }));
  // The interface names the tab and the remote; the core builds the page.
  expect(commands.githubAccessOpen).toHaveBeenCalledWith(3, "origin");
  // The notice stays: access is not granted by opening the page.
  expect(notifications()[0].action?.label).toBe("Grant access on GitHub");
});

test("each finding has its own reason and button; the account is named by its login when known", () => {
  notifyError(failed(note("NotVisible", null)));
  expect(notifications()[0]).toMatchObject({ message: "GitPerseus has no access to acme/app on GitHub", action: { label: "Grant access on GitHub" } });
  expect(notifications()[0].detail).toMatch(/^GitHub does not show this repository to your GitHub account: it may not exist/);
  notifyError(failed(note("SignOnNeeded")));
  expect(notifications()[0].action?.label).toBe("Sign in to the organisation");
  expect(notifications()[0].detail).toMatch(/^The organisation acme uses single sign-on: sign in to it with your GitHub account octo-me before/);
  notifyError(failed(note("ReadOnly")));
  expect(notifications()[0]).toMatchObject({
    message: "Your GitHub account, or GitPerseus's access, does not allow pushing to acme/app",
    action: { label: "Open on GitHub" },
    also: { label: "Grant access on GitHub" },
  });
  expect(notifications()[0].detail).toMatch(
    /^Your GitHub account octo-me can read this repository but GitHub does not let GitPerseus push to it: the account may lack write access, or the repository's organisation may not have approved GitPerseus\./,
  );
  // Open on GitHub names the remote; Grant access opens GitPerseus's own page.
  act(() => notifications()[0].action!.run(() => {}));
  expect(commands.githubAccessOpen).toHaveBeenCalledWith(3, "origin");
  act(() => notifications()[0].also!.run(() => {}));
  expect(commands.githubAppAccessOpen).toHaveBeenCalledWith();
});

test("a run with findings on two remotes shows a notice for each, with its own repository and button", () => {
  notifyError(failed([{ ...note("NotVisible"), remote: "fork", name: "fork" }, note("SignOnNeeded")]));
  const [second, first] = notifications();
  expect(first).toMatchObject({ message: "GitPerseus has no access to acme/fork on GitHub", action: { label: "Grant access on GitHub" } });
  expect(second).toMatchObject({ message: "GitPerseus has no access to acme/app on GitHub", action: { label: "Sign in to the organisation" } });
  act(() => first.action!.run(() => {}));
  expect(commands.githubAccessOpen).toHaveBeenLastCalledWith(3, "fork");
});

test("an old notice's button whose finding is gone opens nothing and says so plainly", async () => {
  commands.githubAccessOpen.mockResolvedValue(false);
  notifyError(failed(note("OrgNotApproved")));
  await act(async () => notifications()[0].action!.run(() => {}));
  expect(notifications()[0]).toMatchObject({
    kind: "info",
    message: "GitPerseus no longer finds an access problem with acme/app. Fetch or push again to check.",
  });
  expect(notifications().filter((n) => n.kind === "error")).toHaveLength(1);
});

test("names from GitHub and the remote are shown on one line", () => {
  notifyError(failed({ ...note("OrgNotApproved"), owner: "ac\nme", login: "a\u202eb" }));
  expect(notifications()[0].message).toBe("GitPerseus has no access to ac[U+000A]me/app on GitHub");
  expect(notifications()[0].detail).toContain("access to ac[U+000A]me/app.");
});

test("a sign-in failure with a finding keeps Connect… beside the finding's button", () => {
  notifyError(failed(note("OrgNotApproved"), "SignInFailed"));
  expect(notifications()[0].action?.label).toBe("Grant access on GitHub");
  expect(notifications()[0].also?.label).toBe("Connect…");
});

test("a failure without a finding is shown as before", () => {
  notifyError({ kind: "GitFailed", message: "fatal: could not read", detail: "x", log_entry: 2 });
  expect(notifications()[0]).toMatchObject({ message: "fatal: could not read", detail: "x", action: null });
});

test("the automatic fetch's notice of a finding is worded as the run's, with its button", () => {
  notifyAutoFetchFailed(3, { ...failed(note("OrgNotApproved")), message: "Auto fetch failed for app" });
  const n = notifications()[0];
  expect(n).toMatchObject({ message: "GitPerseus has no access to acme/app on GitHub", inStatusBar: false, action: { label: "Grant access on GitHub" } });
  expect(n.detail).toContain("Auto fetch failed for app");
  act(() => n.action!.run(() => {}));
  expect(commands.githubAccessOpen).toHaveBeenCalledWith(3, "origin");
});

const refs: Refs_Serialize = {
  head: { Branch: "main" },
  locals: [],
  remotes: [],
  tags: [],
  stashes: [],
  remote_names: ["mirror", "origin"],
  active_remote: "origin",
  unborn_upstream: null,
  worktrees: [],
  remote_addresses: [
    { name: "mirror", address: "https://github.com/acme/mirror.git", separate_push: false, holds_secret: false },
    { name: "origin", address: "https://github.com/acme/app.git", separate_push: false, holds_secret: false },
  ],
};

/** A remote's line in the side panel. */
async function line(name: string) {
  const group = await screen.findByRole("group", { name: "Remote (0)" });
  return within(group).getByText(name).parentElement!;
}

const bench = (): Workbench => ({
  repoId: 3,
  refs: () => refs,
  watch: () => ({ signal: new AbortController().signal, stop: () => {} }),
  openDialog: vi.fn<Workbench["openDialog"]>(),
});
const actions = (entries: Entry[]) => entries.filter((e): e is Action => e !== "separator");

test("a remote with a finding shows the warning mark and its menu offers the finding's button, until the core clears it", async () => {
  commands.refsList.mockResolvedValue(refs);
  startAccessMarks(() => {});
  render(<RefsPanel repoId={3} onJump={() => {}} onMenu={() => {}} onAddRemote={() => {}} />);
  expect((await line("origin")).querySelector("[data-testid=access-mark]")).toBeNull();
  await emit("githubAccessChanged", { id: 3, marks: [note("OrgNotApproved")] });
  const mark = (await line("origin")).querySelector("[data-testid=access-mark]") as HTMLElement;
  expect(mark.getAttribute("title")).toBe("GitPerseus has no access to acme/app on GitHub\nOpen the remote's menu for Grant access on GitHub…");
  expect(mark.querySelector("svg")?.getAttribute("aria-hidden")).toBe("true");
  expect(mark.textContent).toBe(", GitPerseus has no access to acme/app on GitHub");
  expect((await line("mirror")).querySelector("[data-testid=access-mark]")).toBeNull();
  // Another tab's marks are its own.
  expect(accessMarkOf(4, "origin")).toBeNull();

  const item = actions(refMenuEntries(bench(), { kind: "RemoteRepo", name: "origin" }, "A write runs")).find((a) => a.id === "remote.githubAccess")!;
  expect(item.label).toBe("Grant access on GitHub…");
  // Opening a page is not a write.
  expect(item.disabled).toBeNull();
  item.run();
  expect(commands.githubAccessOpen).toHaveBeenCalledWith(3, "origin");
  expect(actions(refMenuEntries(bench(), { kind: "RemoteRepo", name: "mirror" }, null)).some((a) => a.id === "remote.githubAccess")).toBe(false);

  // A sign-on finding names its own button.
  await emit("githubAccessChanged", { id: 3, marks: [note("SignOnNeeded")] });
  expect(actions(refMenuEntries(bench(), { kind: "RemoteRepo", name: "origin" }, null)).find((a) => a.id === "remote.githubAccess")!.label).toBe(
    "Sign in to the organisation…",
  );

  // A read-only finding offers Open on GitHub and Grant access on GitHub.
  await emit("githubAccessChanged", { id: 3, marks: [note("ReadOnly")] });
  const readOnly = actions(refMenuEntries(bench(), { kind: "RemoteRepo", name: "origin" }, null)).filter((a) => a.id.startsWith("remote.github"));
  expect(readOnly.slice(0, 2).map((a) => a.label)).toEqual(["Open on GitHub…", "Grant access on GitHub…"]);
  readOnly[1].run();
  expect(commands.githubAppAccessOpen).toHaveBeenCalledWith();

  // A run on the remote succeeded: the core sends no marks, and the mark goes.
  await emit("githubAccessChanged", { id: 3, marks: [] });
  expect((await line("origin")).querySelector("[data-testid=access-mark]")).toBeNull();
  expect(actions(refMenuEntries(bench(), { kind: "RemoteRepo", name: "origin" }, null)).some((a) => a.id === "remote.githubAccess")).toBe(false);
});

test("the picker's line names why a repository may be missing", () => {
  expect(MISSING_REPOSITORY).toBe("Missing a repository? Its organisation may not have approved GitPerseus.");
});
