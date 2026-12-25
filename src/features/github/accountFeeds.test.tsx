/**
 * The account store (`account.ts`), which the profile button shows, is told by whoever
 * already learns how the account stands, with no call of its own to the core: the pull
 * request panel's answer `SignIn`, and the GitHub dialogs' status reads.
 */
import { act, cleanup, fireEvent, render, renderHook, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const commands = vi.hoisted(() => ({
  githubStatus: vi.fn(),
  githubOwners: vi.fn(),
  githubReposStart: vi.fn(),
  githubReposRead: vi.fn(),
  githubReposCancel: vi.fn(),
  githubRelated: vi.fn(),
  prList: vi.fn(),
}));
vi.mock("../../ipc/bindings", () => ({ commands }));
const notices = vi.hoisted(() => ({ notifyError: vi.fn() }));
vi.mock("../oplog/Notice", () => notices);

import { accountAsked, accountSignedOut, knownAccount, readAccount, resetAccountForTests, tellAccount } from "./account";
import { accountSaid, resetPullsForTests } from "../pulls/store";
import { ChooseFromGithub } from "./ChooseFromGithub";
import { useGithubAccount } from "./NewRepositoryDialog";
import { resetListsForTests, startList } from "../pulls/listStore";

const settle = () => act(async () => void (await new Promise((r) => setTimeout(r, 0))));
const status = (login: string | null, connected = login !== null) => ({
  set_up: true,
  connected,
  login,
  key_fingerprint: null,
  notice: null,
  can_list: connected,
});

beforeEach(() => {
  vi.clearAllMocks();
  resetAccountForTests();
  resetListsForTests();
  resetPullsForTests();
  commands.githubOwners.mockResolvedValue([]);
});

afterEach(() => cleanup());

test("the pull request panel's answer SignIn tells the profile button no account is signed in", async () => {
  tellAccount(status("octocat"));
  expect(knownAccount()?.login).toBe("octocat");
  commands.prList.mockResolvedValue("SignIn");
  startList(1);
  await settle();
  await settle();
  expect(commands.prList).toHaveBeenCalledTimes(1);
  expect(knownAccount()).toBeNull();
});

test("ConnectAgain keeps the account: it is connected, with too few permissions", async () => {
  tellAccount(status("octocat"));
  commands.prList.mockResolvedValue("ConnectAgain");
  startList(2);
  await settle();
  await settle();
  expect(knownAccount()?.login).toBe("octocat");
});

test("the repository picker's status read tells the account store, with no other call", async () => {
  // Since B265 the button reads nothing when it is drawn; pressed while the account is not
  // known, it reads the status once. This account cannot list, so the picker stays shut and
  // the read is the only call.
  commands.githubStatus.mockResolvedValue({ ...status("hubot"), can_list: false });
  render(<ChooseFromGithub onPick={() => {}} />);
  await settle();
  expect(commands.githubStatus).not.toHaveBeenCalled();
  expect(knownAccount()).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Choose from GitHub…" }));
  await settle();
  expect(commands.githubStatus).toHaveBeenCalledTimes(1);
  expect(knownAccount()).toEqual({ setUp: true, connected: true, login: "hubot" });
  for (const [name, fn] of Object.entries(commands)) if (name !== "githubStatus") expect(fn, name).not.toHaveBeenCalled();
});

test("the new repository and fork dialogs' status read tells the account store", async () => {
  tellAccount(status("octocat"));
  commands.githubStatus.mockResolvedValue(status(null));
  renderHook(() => useGithubAccount(false));
  await settle();
  expect(commands.githubStatus).toHaveBeenCalledTimes(1);
  expect(knownAccount()).toEqual({ setUp: true, connected: false, login: null });
});

test("readAccount: one read at a time; asked again while one runs, it reads once more after it, and that answer is kept", async () => {
  let answer!: (s: unknown) => void;
  commands.githubStatus.mockReturnValueOnce(new Promise((r) => (answer = r))).mockResolvedValueOnce(status("octocat"));
  void readAccount();
  void readAccount();
  void readAccount();
  await settle();
  expect(commands.githubStatus).toHaveBeenCalledTimes(1);
  // The older read answers last-but-one: not connected, from before a connect.
  await act(async () => answer(status(null)));
  await settle();
  expect(commands.githubStatus).toHaveBeenCalledTimes(2);
  expect(knownAccount()).toEqual({ setUp: true, connected: true, login: "octocat" });
});

test("the pull requests store's first Ready answer while the account is unknown reads it, once; known, it is not read", async () => {
  commands.githubStatus.mockResolvedValue(status("octocat"));
  accountSaid("Ready");
  accountSaid("Ready");
  await settle();
  expect(commands.githubStatus).toHaveBeenCalledTimes(1);
  expect(knownAccount()?.login).toBe("octocat");
  accountSaid("Ready");
  await settle();
  expect(commands.githubStatus).toHaveBeenCalledTimes(1);
  // Nothing is read for an answer that is not Ready.
  resetAccountForTests();
  accountSaid("ConnectAgain");
  await settle();
  expect(commands.githubStatus).toHaveBeenCalledTimes(1);
});

test("a read that keeps failing raises one notice per streak: again only after a read succeeded or the person asked", async () => {
  commands.githubStatus.mockRejectedValue({ kind: "Io", message: "Could not read the sign-in.", detail: null });
  const ready = async () => {
    accountSaid("Ready");
    await settle();
  };
  await ready();
  await ready();
  await ready();
  // Each automatic Ready answer while the account is unknown reads again; one notice.
  expect(commands.githubStatus).toHaveBeenCalledTimes(3);
  expect(notices.notifyError).toHaveBeenCalledTimes(1);
  // The person opened Settings → GitHub: the next failure is said.
  accountAsked();
  await ready();
  await ready();
  expect(notices.notifyError).toHaveBeenCalledTimes(2);
  // A read that succeeded in between ends the streak.
  tellAccount(status("octocat"));
  accountSignedOut();
  await ready();
  await ready();
  expect(notices.notifyError).toHaveBeenCalledTimes(3);
  // A read the person asked for (a connect approved) is always said.
  await act(async () => readAccount());
  expect(notices.notifyError).toHaveBeenCalledTimes(4);
});
