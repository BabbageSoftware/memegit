import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);

import { commands, resetBindings } from "../../test/bindings";
import { resetAccountForTests, tellAccount } from "../github/account";
import { CloneDialog } from "./CloneDialog";

// The repository picker loads when first opened: loaded here once, so opening it takes no
// longer than a render.
beforeAll(async () => {
  await import("../github/RepoPicker");
});

const flush = () => act(async () => {});
const CONNECTED = { set_up: true, connected: true, login: "octocat", key_fingerprint: null, notice: null, can_list: true };

beforeEach(() => {
  resetBindings();
  resetAccountForTests();
  commands.githubReposStart.mockResolvedValue(1);
  commands.githubReposRead.mockResolvedValue({
    listing: 1,
    repos: [{ owner: "some-org", name: "service", private: true }],
    total: 1,
    state: { Done: { truncated: false } },
  });
});
afterEach(async () => {
  cleanup();
  await flush();
});

test("Clone: picking from GitHub fills the address and clones nothing", async () => {
  commands.githubStatus.mockResolvedValue(CONNECTED);
  // The button follows the account already known: the dialog reads nothing when it opens.
  tellAccount(CONNECTED);
  render(<CloneDialog onClose={() => {}} onCloned={() => {}} />);
  await flush();
  fireEvent.click(screen.getByRole("button", { name: "Choose from GitHub…" }));
  await flush();
  await flush();
  fireEvent.keyDown(screen.getByRole("textbox", { name: "Filter repositories" }), { key: "Enter" });
  await flush();
  const address = screen.getByRole("textbox", { name: /^Address/ }) as HTMLInputElement;
  expect(address.value).toBe("git@github.com:some-org/service.git");
  expect(commands.clone).not.toHaveBeenCalled();
  expect(commands.pickDirectory).not.toHaveBeenCalled();
  expect(screen.getByRole("dialog", { name: "Clone a repository" })).toBeTruthy();
});

test("Clone: no button when not connected", async () => {
  render(<CloneDialog onClose={() => {}} onCloned={() => {}} />);
  await flush();
  expect(screen.queryByRole("button", { name: "Choose from GitHub…" })).toBeNull();
});
