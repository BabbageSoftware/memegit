/**
 * The account store (`account.ts`), which the profile button shows, is told by whoever
 * already learns how the account stands, with no call of its own to the core: the pull
 * request panel's answer `SignIn`, and the GitHub dialogs' status reads.
 */
import { act, cleanup, render, renderHook } from "@testing-library/react";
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
vi.mock("../oplog/Notice", () => ({ notifyError: () => {} }));

import { knownAccount, resetAccountForTests, tellAccount } from "./account";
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
  commands.githubStatus.mockResolvedValue(status("hubot"));
  render(<ChooseFromGithub onPick={() => {}} />);
  await settle();
  expect(commands.githubStatus).toHaveBeenCalledTimes(1);
  expect(knownAccount()).toEqual({ setUp: true, connected: true, login: "hubot" });
});

test("the new repository and fork dialogs' status read tells the account store", async () => {
  tellAccount(status("octocat"));
  commands.githubStatus.mockResolvedValue(status(null));
  renderHook(() => useGithubAccount(false));
  await settle();
  expect(commands.githubStatus).toHaveBeenCalledTimes(1);
  expect(knownAccount()).toEqual({ setUp: true, connected: false, login: null });
});
