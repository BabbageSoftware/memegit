/**
 * Repositories on GitHub in the whole app, over one stand-in for the core: where each
 * entry is found (the tab bar's `New…`, the REMOTE heading's menu, a GitHub remote's menu,
 * `Add a remote`'s `GitHub` tab) and what it opens.
 */
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);

import App from "../../App";
import { resetConfirmsForTests } from "../confirm/confirm";
import { resetViews } from "../layout/viewState";
import { clearNotices } from "../oplog/Notice";
import { resetOpsForTests } from "../remotes/ops";
import { commands, resetBindings } from "../../test/bindings";

const alpha = { id: 1, name: "alpha", path: "/work/alpha", head: { Branch: "main" } };

async function settle() {
  for (let i = 0; i < 6; i++) await act(async () => new Promise((r) => setTimeout(r, 0)));
}

beforeEach(() => {
  resetBindings();
  resetOpsForTests();
  resetConfirmsForTests();
  clearNotices();
  vi.spyOn(HTMLCanvasElement.prototype, "getContext").mockReturnValue(null);
  commands.sessionRestore.mockResolvedValue({ tabs: [alpha], active: 0, recent: [], dropped: [], notices: [], seq: 1 });
  commands.githubStatus.mockResolvedValue({ set_up: true, connected: true, login: "octo", key_fingerprint: null, notice: null, can_list: true });
  commands.githubOwners.mockResolvedValue(["octo"]);
  commands.refsList.mockResolvedValue({
    head: { Branch: "main" },
    locals: [{ name: "main", oid: "a".repeat(40), upstream: null, upstream_configured: false, upstream_remote: null, upstream_branch: null, ahead: 0, behind: 0, is_head: true, worktree: null }],
    remotes: [],
    tags: [],
    stashes: [],
    remote_names: ["origin"],
    active_remote: "origin",
    worktrees: [],
    remote_addresses: [{ name: "origin", address: "https://github.com/up/app.git", separate_push: false, secret_held: false }],
  });
});

afterEach(() => {
  cleanup();
  resetViews();
});

async function start() {
  render(<App />);
  expect(await screen.findByRole("tab", { name: "alpha", selected: true })).toBeTruthy();
  await settle();
}

test("New… opens New repository, with Local only and On GitHub; Local only runs today's folder dialog", async () => {
  await start();
  fireEvent.click(screen.getByRole("button", { name: "New…" }));
  // The dialog is loaded when first opened: waited for, not counted in ticks (a busy machine
  // takes longer to load it).
  const dialog = await screen.findByRole("dialog", { name: "New repository" });
  expect(within(dialog).getByRole("radio", { name: "Local only" })).toBeTruthy();
  expect(within(dialog).getByRole("radio", { name: "On GitHub" })).toBeTruthy();
  expect(commands.repoInitDialog).not.toHaveBeenCalled();
  fireEvent.click(within(dialog).getByRole("button", { name: "Choose folder…" }));
  await waitFor(() => expect(commands.repoInitDialog).toHaveBeenCalledTimes(1));
  await waitFor(() => expect(screen.queryByRole("dialog", { name: "New repository" })).toBeNull());
});

test("the REMOTE heading's menu offers Publish to GitHub…, which opens its dialog", async () => {
  await start();
  const heading = screen.getAllByRole("button").find((b) => b.getAttribute("aria-expanded") !== null && /^remote/i.test(b.textContent ?? ""))!;
  fireEvent.contextMenu(heading, { button: 2, clientX: 10, clientY: 10 });
  await settle();
  const menu = screen.getByRole("menu");
  fireEvent.click(within(menu).getByRole("menuitem", { name: "Publish to GitHub…" }));
  // Loaded when first opened, then its status read: waited for, not counted in ticks.
  const publish = await screen.findByRole("dialog", { name: "Publish to GitHub" });
  // origin is taken: the remote's name is asked, prefilled with the login.
  await waitFor(() => expect((within(publish).getByRole("textbox", { name: "Remote name" }) as HTMLInputElement).value).toBe("octo"));
});

test("a GitHub remote's menu: Fork on GitHub… opens the fork dialog; Add a remote's GitHub tab shows Related, asked once", async () => {
  await start();
  fireEvent.contextMenu(screen.getByText("origin"), { button: 2, clientX: 10, clientY: 10 });
  await settle();
  fireEvent.click(within(screen.getByRole("menu")).getByRole("menuitem", { name: "Fork on GitHub…" }));
  // The dialog is loaded when first opened: waited for, not counted in ticks (a busy machine
  // takes longer to load it).
  const fork = await screen.findByRole("dialog", { name: "Fork on GitHub" });
  await waitFor(() => expect((within(fork).getByRole("textbox", { name: "Remote name" }) as HTMLInputElement).value).toBe("octo"));
  fireEvent.click(within(fork).getByRole("button", { name: "Cancel" }));
  await settle();

  commands.githubReposStart.mockResolvedValue(1);
  commands.githubReposRead.mockResolvedValue({ listing: 1, repos: [], total: 0, state: { Done: { truncated: false } } });
  commands.githubRelated.mockResolvedValue({ parent: { owner: "root", name: "app", private: false }, forks: [] });
  fireEvent.click(screen.getByRole("button", { name: "Add remote" }));
  // Loaded when first opened, then its status read and the list: waited for, not counted.
  await screen.findAllByTestId("github-repo");
  // Nothing more comes after: asked once.
  await settle();
  // The fork dialog's status read said connected: Add a remote opens on GitHub.
  expect(screen.getByRole("tab", { name: "GitHub" }).getAttribute("aria-selected")).toBe("true");
  expect(commands.githubRelated).toHaveBeenCalledTimes(1);
  expect(commands.githubRelated).toHaveBeenCalledWith(alpha.id);
  expect(screen.getAllByTestId("github-group").map((e) => e.textContent)).toEqual(["Related"]);
  expect(screen.getAllByTestId("github-repo").map((e) => e.textContent)).toEqual(["root/appparent"]);
});
