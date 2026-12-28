/**
 * The repository picker (`Choose a repository`, over the shared `RepoList`) and its
 * `Choose from GitHub…` button: addresses built from the two names, pages as they arrive,
 * the filter, keys and picks, the address form, failures and Retry, names as plain text,
 * the listing stopped by its id, focus after a pick, and the `Related` group.
 */
import { StrictMode, useRef } from "react";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

const commands = vi.hoisted(() => ({
  githubStatus: vi.fn(),
  githubReposStart: vi.fn(),
  githubReposRead: vi.fn(),
  githubReposCancel: vi.fn(),
  githubRelated: vi.fn(),
  githubAppAccessOpen: vi.fn(() => Promise.resolve(null)),
}));
const notices = vi.hoisted(() => ({ errors: [] as unknown[] }));
vi.mock("../../ipc/bindings", () => ({ commands }));
vi.mock("../oplog/Notice", () => ({ notifyError: (e: unknown) => notices.errors.push(e) }));

import { resetAccountForTests, tellAccount } from "./account";
import { ChooseFromGithub } from "./ChooseFromGithub";
import { GRANT_ACCESS, HELP, POLL_MS, RepoPicker, TRUNCATED, addressOf } from "./RepoPicker";

type Repo = { owner: string; name: string; private: boolean };
const repo = (owner: string, name: string, priv = false): Repo => ({ owner, name, private: priv });
const page = (listing: number | null, repos: Repo[], total: number, state: unknown) => ({ listing, repos, total, state });
const settle = () => act(async () => void (await new Promise((r) => setTimeout(r, 0))));
const filter = () => screen.getByRole("textbox", { name: "Filter repositories" }) as HTMLInputElement;
const lines = () => screen.queryAllByTestId("github-repo").map((e) => e.textContent);
const form = () => screen.getByRole("combobox", { name: "Address form" }) as HTMLSelectElement;

const THREE = [repo("octocat", "app", true), repo("octocat", "dotfiles"), repo("some-org", "service", true)];

beforeEach(() => {
  vi.clearAllMocks();
  resetAccountForTests();
  notices.errors = [];
  commands.githubReposStart.mockResolvedValue(1);
  commands.githubReposCancel.mockResolvedValue(null);
  commands.githubReposRead.mockResolvedValue(page(1, THREE, 3, { Done: { truncated: false } }));
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

async function open(onPick = vi.fn(), onClose = vi.fn()) {
  render(<RepoPicker onPick={onPick} onClose={onClose} />);
  await settle();
  await settle();
  return { onPick, onClose };
}

test("the addresses are built from the two names", () => {
  expect(addressOf(repo("octocat", "app"), "SSH")).toBe("git@github.com:octocat/app.git");
  expect(addressOf(repo("octocat", "app"), "HTTPS")).toBe("https://github.com/octocat/app.git");
});

test("the line under the list offers Grant access on GitHub, which asks the core to open the app's access page", async () => {
  await open();
  const grant = screen.getByRole("button", { name: GRANT_ACCESS });
  expect(grant.closest("p")?.textContent).toBe(`${HELP} ${GRANT_ACCESS}`);
  fireEvent.click(grant);
  expect(commands.githubAppAccessOpen).toHaveBeenCalledTimes(1);
  expect(commands.githubAppAccessOpen).toHaveBeenCalledWith();
});

test("its layout: title, Refresh, filter, lines with private, the help line, the switch and Cancel", async () => {
  await open();
  expect(commands.githubReposStart).toHaveBeenCalledWith(false);
  expect(commands.githubReposRead).toHaveBeenCalledWith(0);
  expect(screen.getByRole("dialog", { name: "Choose a repository" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Refresh" })).toBeTruthy();
  expect(filter().placeholder).toBe("filter…");
  expect(document.activeElement).toBe(filter());
  expect(lines()).toEqual(["octocat/appprivate", "octocat/dotfiles", "some-org/serviceprivate"]);
  expect(screen.getByText(HELP, { exact: false })).toBeTruthy();
  expect(HELP).toBe("Missing a repository? Its organisation may not have approved GitPerseus.");
  expect(form().value).toBe("SSH");
  expect(screen.getByRole("button", { name: "Cancel" })).toBeTruthy();
  expect(screen.queryByText(TRUNCATED)).toBeNull();
});

test("pages appear as they arrive, and the filter works while they do", async () => {
  vi.useFakeTimers();
  commands.githubReposRead
    .mockResolvedValueOnce(page(1, THREE.slice(0, 2), 2, "Loading"))
    .mockResolvedValueOnce(page(1, [THREE[2]], 3, { Done: { truncated: false } }));
  render(<RepoPicker onPick={() => {}} onClose={() => {}} />);
  await act(async () => {});
  await act(async () => {});
  expect(lines()).toHaveLength(2);
  fireEvent.change(filter(), { target: { value: "ORG" } });
  expect(lines()).toEqual([]);
  await act(async () => void (await vi.advanceTimersByTimeAsync(POLL_MS)));
  // The next read asks from where the list ends.
  expect(commands.githubReposRead).toHaveBeenLastCalledWith(2);
  expect(lines()).toEqual(["some-org/serviceprivate"]);
  await act(async () => void (await vi.advanceTimersByTimeAsync(POLL_MS * 5)));
  // Done: no more reads.
  expect(commands.githubReposRead).toHaveBeenCalledTimes(2);
});

test("the filter narrows by any part of owner/name", async () => {
  await open();
  fireEvent.change(filter(), { target: { value: "cat/d" } });
  expect(lines()).toEqual(["octocat/dotfiles"]);
  fireEvent.change(filter(), { target: { value: "SERV" } });
  expect(lines()).toEqual(["some-org/serviceprivate"]);
  fireEvent.change(filter(), { target: { value: "nothing" } });
  expect(lines()).toEqual([]);
  expect(screen.getByText("No repository matches.")).toBeTruthy();
});

test("arrow keys and Enter pick, in the SSH form by default", async () => {
  const { onPick } = await open();
  fireEvent.keyDown(filter(), { key: "ArrowDown" });
  fireEvent.keyDown(filter(), { key: "ArrowDown" });
  fireEvent.keyDown(filter(), { key: "ArrowDown" });
  fireEvent.keyDown(filter(), { key: "ArrowUp" });
  fireEvent.keyDown(filter(), { key: "Enter" });
  expect(onPick).toHaveBeenCalledWith("git@github.com:octocat/dotfiles.git");
});

test("a double-click picks; the HTTPS switch is remembered for the session", async () => {
  const first = await open();
  fireEvent.change(form(), { target: { value: "HTTPS" } });
  fireEvent.doubleClick(screen.getAllByTestId("github-repo")[2]);
  expect(first.onPick).toHaveBeenCalledWith("https://github.com/some-org/service.git");
  cleanup();
  const second = await open();
  expect(form().value).toBe("HTTPS");
  fireEvent.keyDown(filter(), { key: "Enter" });
  expect(second.onPick).toHaveBeenCalledWith("https://github.com/octocat/app.git");
  fireEvent.change(form(), { target: { value: "SSH" } });
});

test("a filter that narrows the list keeps the choice on a line that is shown", async () => {
  const { onPick } = await open();
  fireEvent.keyDown(filter(), { key: "ArrowDown" });
  fireEvent.keyDown(filter(), { key: "ArrowDown" });
  fireEvent.change(filter(), { target: { value: "app" } });
  fireEvent.keyDown(filter(), { key: "Enter" });
  expect(onPick).toHaveBeenCalledWith("git@github.com:octocat/app.git");
});

test("a list stopped at 1,000 says so", async () => {
  const many = Array.from({ length: 1000 }, (_, i) => repo("o", `r${i}`));
  commands.githubReposRead.mockResolvedValue(page(1, many, 1000, { Done: { truncated: true } }));
  await open();
  expect(screen.getByText(TRUNCATED)).toBeTruthy();
  expect(TRUNCATED).toBe("Showing the first 1,000. Type the address for others.");
  // Only the lines in view (and a margin) are in the document.
  expect(lines().length).toBeLessThan(100);
  fireEvent.change(filter(), { target: { value: "r999" } });
  expect(lines()).toEqual(["o/r999"]);
});

test("Refresh asks again and replaces the list", async () => {
  await open();
  commands.githubReposStart.mockResolvedValue(2);
  commands.githubReposRead.mockResolvedValue(page(2, [repo("octocat", "fresh")], 1, { Done: { truncated: false } }));
  fireEvent.click(screen.getByRole("button", { name: "Refresh" }));
  await settle();
  await settle();
  expect(commands.githubReposStart).toHaveBeenLastCalledWith(true);
  expect(lines()).toEqual(["octocat/fresh"]);
});

test("no network: one sentence and Retry, which asks again", async () => {
  const message = "Could not reach GitHub. Check the connection and try again.";
  commands.githubReposRead.mockResolvedValueOnce(page(1, [], 0, { Failed: { problem: "Network", message } }));
  await open();
  expect(screen.getByRole("alert").textContent).toBe(message);
  commands.githubReposStart.mockResolvedValue(2);
  commands.githubReposRead.mockResolvedValue(page(2, THREE, 3, { Done: { truncated: false } }));
  fireEvent.click(screen.getByRole("button", { name: "Retry" }));
  await settle();
  await settle();
  expect(commands.githubReposStart).toHaveBeenLastCalledWith(true);
  expect(lines()).toHaveLength(3);
});

test("a refused sign-in or a missing permission: the sentence, and no Retry", async () => {
  for (const [problem, message] of [
    ["SignedOut", "GitHub no longer accepts this sign-in. Connect again."],
    ["NoPermission", "GitPerseus cannot list your repositories yet. Connect again in the GitHub section of Settings."],
  ]) {
    commands.githubReposRead.mockResolvedValueOnce(page(1, [], 0, { Failed: { problem, message } }));
    await open();
    expect(screen.getByRole("alert").textContent).toBe(message);
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
    cleanup();
  }
});

test("names are shown as plain text", async () => {
  commands.githubReposRead.mockResolvedValue(page(1, [repo("o", "<b>x</b>")], 1, { Done: { truncated: false } }));
  await open();
  expect(lines()).toEqual(["o/<b>x</b>"]);
  expect(document.querySelector("b")).toBeNull();
});

test("closing stops the listing by its id; Escape and Cancel close", async () => {
  const { onClose } = await open();
  fireEvent.keyDown(filter(), { key: "Escape" });
  expect(onClose).toHaveBeenCalledTimes(1);
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  expect(onClose).toHaveBeenCalledTimes(2);
  cleanup();
  await settle();
  expect(commands.githubReposCancel).toHaveBeenCalledWith(1);
});

test("mounted twice (StrictMode): it follows the listing the core keeps", async () => {
  commands.githubReposStart.mockResolvedValueOnce(1).mockResolvedValue(2);
  commands.githubReposRead.mockImplementation(() => Promise.resolve(page(2, THREE, 3, { Done: { truncated: false } })));
  render(
    <StrictMode>
      <RepoPicker onPick={() => {}} onClose={() => {}} />
    </StrictMode>,
  );
  await settle();
  await settle();
  await settle();
  expect(lines()).toHaveLength(3);
});

test("the button follows the account already known, with no read when it is drawn; picking fills through onPick (B265)", async () => {
  const status = (connected: boolean, canList: boolean) => ({ set_up: true, connected, login: connected ? "o" : null, key_fingerprint: null, notice: null, can_list: canList });
  for (const [known, shown] of [
    [status(false, false), false],
    [status(true, true), true],
  ] as const) {
    resetAccountForTests();
    tellAccount(known);
    commands.githubStatus.mockResolvedValue(known);
    const onPick = vi.fn();
    render(<ChooseFromGithub onPick={onPick} />);
    await settle();
    // Drawing it reads nothing: no Keychain read, no ssh-keygen, when a dialog opens.
    expect(commands.githubStatus).not.toHaveBeenCalled();
    const button = screen.queryByRole("button", { name: "Choose from GitHub…" });
    expect(button !== null).toBe(shown);
    if (button) {
      fireEvent.click(button);
      await settle();
      await settle();
      // Known: the press opens the picker with no read first.
      fireEvent.doubleClick(screen.getAllByTestId("github-repo")[1]);
      expect(onPick).toHaveBeenCalledWith("git@github.com:octocat/dotfiles.git");
      expect(screen.queryByRole("dialog", { name: "Choose a repository" })).toBeNull();
      // The picker closed: the status is read once, as before.
      expect(commands.githubStatus).toHaveBeenCalledTimes(1);
    }
    cleanup();
    vi.clearAllMocks();
  }
  // Connected but unable to list: shown until a read says so (the picker's listing says why), then not.
  resetAccountForTests();
  tellAccount(status(true, false));
  commands.githubStatus.mockResolvedValue(status(true, false));
  function Beside() {
    const field = useRef<HTMLInputElement>(null);
    return (
      <div>
        <input ref={field} aria-label="Address" />
        <ChooseFromGithub field={() => field.current} onPick={() => {}} />
      </div>
    );
  }
  render(<Beside />);
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Choose from GitHub…" }));
  await settle();
  fireEvent.keyDown(filter(), { key: "Escape" });
  await settle();
  expect(screen.queryByRole("button", { name: "Choose from GitHub…" })).toBeNull();
  // Focus went back to the button, which then went: it is on the address field, not the page.
  expect(document.activeElement).toBe(screen.getByRole("textbox", { name: "Address" }));
});

test("the account not known: the button shows with no read; a press reads once, busy meanwhile, and opens the picker only when it can list", async () => {
  const status = (connected: boolean, canList: boolean) => ({ set_up: true, connected, login: connected ? "o" : null, key_fingerprint: null, notice: null, can_list: canList });
  // Connected and able: one read, then the picker.
  let answer: (s: unknown) => void = () => {};
  commands.githubStatus.mockImplementation(() => new Promise((r) => (answer = r)));
  render(<ChooseFromGithub onPick={() => {}} />);
  await settle();
  expect(commands.githubStatus).not.toHaveBeenCalled();
  const button = screen.getByRole("button", { name: "Choose from GitHub…" }) as HTMLButtonElement;
  button.focus();
  fireEvent.click(button);
  // Busy, not disabled: the button keeps the focus.
  expect(button.disabled).toBe(false);
  expect(button.getAttribute("aria-disabled")).toBe("true");
  expect(button.getAttribute("aria-busy")).toBe("true");
  expect(document.activeElement).toBe(button);
  // Presses (a click, Enter, Space) while it reads add nothing.
  fireEvent.click(button);
  fireEvent.keyDown(button, { key: "Enter" });
  fireEvent.keyDown(button, { key: " " });
  expect(commands.githubStatus).toHaveBeenCalledTimes(1);
  expect(document.activeElement).toBe(button);
  await act(async () => answer(status(true, true)));
  await settle();
  await settle();
  expect(screen.getByRole("dialog", { name: "Choose a repository" })).toBeTruthy();
  expect(commands.githubStatus).toHaveBeenCalledTimes(1);
  cleanup();

  // Not connected, or connected and unable to list: no picker, and the button goes; the
  // focus it held moves to the address field beside it, not to the page.
  function Beside() {
    const field = useRef<HTMLInputElement>(null);
    return (
      <div>
        <input ref={field} aria-label="Address" />
        <ChooseFromGithub field={() => field.current} onPick={() => {}} />
      </div>
    );
  }
  for (const s of [status(false, false), status(true, false), null]) {
    vi.clearAllMocks();
    resetAccountForTests();
    commands.githubStatus.mockResolvedValue(s);
    render(<Beside />);
    await settle();
    const pressed = screen.getByRole("button", { name: "Choose from GitHub…" });
    pressed.focus();
    fireEvent.click(pressed);
    await settle();
    await settle();
    expect(commands.githubStatus).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole("dialog", { name: "Choose a repository" })).toBeNull();
    expect(screen.queryByRole("button", { name: "Choose from GitHub…" })).toBeNull();
    expect(document.activeElement).not.toBe(document.body);
    expect(document.activeElement).toBe(screen.getByRole("textbox", { name: "Address" }));
    cleanup();
  }

  // A failed read is told, and no picker opens.
  vi.clearAllMocks();
  resetAccountForTests();
  commands.githubStatus.mockRejectedValue({ kind: "Io", message: "The Keychain could not be read.", detail: null });
  render(<ChooseFromGithub onPick={() => {}} />);
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Choose from GitHub…" }));
  await settle();
  expect(notices.errors).toEqual([{ kind: "Io", message: "The Keychain could not be read.", detail: null }]);
  expect(screen.queryByRole("dialog", { name: "Choose a repository" })).toBeNull();
});

test("after a listing fails part-way, the keys pick nothing: no line is shown", async () => {
  vi.useFakeTimers();
  const onPick = vi.fn();
  commands.githubReposRead
    .mockResolvedValueOnce(page(1, THREE.slice(0, 2), 2, "Loading"))
    .mockResolvedValueOnce(page(1, [], 2, { Failed: { problem: "Network", message: "No network." } }));
  render(<RepoPicker onPick={onPick} onClose={() => {}} />);
  await act(async () => {});
  await act(async () => {});
  expect(lines()).toHaveLength(2);
  await act(async () => void (await vi.advanceTimersByTimeAsync(POLL_MS)));
  expect(screen.getByRole("alert").textContent).toBe("No network.");
  expect(lines()).toEqual([]);
  fireEvent.keyDown(filter(), { key: "ArrowDown" });
  fireEvent.keyDown(filter(), { key: "Enter" });
  expect(onPick).not.toHaveBeenCalled();
  expect(screen.getByRole("dialog", { name: "Choose a repository" })).toBeTruthy();
});

test("after a pick, focus goes to the address field beneath; after Cancel, back to the button", async () => {
  commands.githubStatus.mockResolvedValue({ set_up: true, connected: true, login: "o", key_fingerprint: null, notice: null, can_list: true });
  tellAccount({ set_up: true, connected: true, login: "o", key_fingerprint: null, notice: null, can_list: true });
  function Beneath() {
    const field = useRef<HTMLInputElement>(null);
    return (
      <div>
        <input ref={field} aria-label="Address" />
        <ChooseFromGithub field={() => field.current} onPick={() => {}} />
      </div>
    );
  }
  render(<Beneath />);
  await settle();
  const button = screen.getByRole("button", { name: "Choose from GitHub…" });
  button.focus();
  fireEvent.click(button);
  await settle();
  await settle();
  fireEvent.keyDown(filter(), { key: "Enter" });
  await settle();
  expect(document.activeElement).toBe(screen.getByRole("textbox", { name: "Address" }));
  screen.getByRole("button", { name: "Choose from GitHub…" }).focus();
  fireEvent.click(screen.getByRole("button", { name: "Choose from GitHub…" }));
  await settle();
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await settle();
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Choose from GitHub…" }));
});

describe("the Related group", () => {
  const groups = () => screen.queryAllByTestId("github-group").map((e) => e.textContent);

  test("opened for a repository: asked once; first, under Related, the parent marked then the forks; the filter narrows them; Enter picks a related one", async () => {
    commands.githubRelated.mockResolvedValue({ parent: repo("upstream", "app"), forks: [repo("ann", "app"), repo("bob", "app\u202e")] });
    const onPick = vi.fn();
    render(<RepoPicker related={7} onPick={onPick} onClose={() => {}} />);
    await settle();
    await settle();
    expect(commands.githubRelated).toHaveBeenCalledTimes(1);
    expect(commands.githubRelated).toHaveBeenCalledWith(7);
    expect(groups()).toEqual(["Related"]);
    // Its name is a heading, for a screen reader.
    expect(screen.getByRole("heading", { name: "Related", level: 3 })).toBeTruthy();
    const shown = lines();
    expect(shown.slice(0, 3)).toEqual(["upstream/appparent", "ann/app", expect.stringMatching(/^bob\/app/)]);
    // Names are shown on one line, the direction override marked.
    expect(shown[2]).not.toContain("\u202e");
    expect(shown.slice(3)).toEqual(["octocat/appprivate", "octocat/dotfiles", "some-org/serviceprivate"]);
    fireEvent.click(screen.getByRole("button", { name: "Refresh" }));
    await settle();
    expect(commands.githubRelated).toHaveBeenCalledTimes(1);
    fireEvent.change(filter(), { target: { value: "ann" } });
    expect(lines()).toEqual(["ann/app"]);
    fireEvent.keyDown(filter(), { key: "Enter" });
    expect(onPick).toHaveBeenCalledWith("git@github.com:ann/app.git");
    fireEvent.change(filter(), { target: { value: "dotfiles" } });
    expect(groups()).toEqual([]);
    expect(lines()).toEqual(["octocat/dotfiles"]);
  });

  test("absent when there is none, and when not opened for a repository", async () => {
    commands.githubRelated.mockResolvedValue({ parent: null, forks: [] });
    render(<RepoPicker related={7} onPick={() => {}} onClose={() => {}} />);
    await settle();
    await settle();
    expect(groups()).toEqual([]);
    expect(lines()).toEqual(["octocat/appprivate", "octocat/dotfiles", "some-org/serviceprivate"]);
    cleanup();
    commands.githubRelated.mockClear();
    await open();
    expect(commands.githubRelated).not.toHaveBeenCalled();
    expect(groups()).toEqual([]);
  });

  test("when the person's own listing fails, Related stays shown above the failure, and can be picked", async () => {
    commands.githubRelated.mockResolvedValue({ parent: repo("upstream", "app"), forks: [repo("ann", "app")] });
    const message = "Could not reach GitHub. Check the connection and try again.";
    commands.githubReposRead.mockResolvedValueOnce(page(1, [], 0, { Failed: { problem: "Network", message } }));
    const onPick = vi.fn();
    render(<RepoPicker related={7} onPick={onPick} onClose={() => {}} />);
    await settle();
    await settle();
    expect(groups()).toEqual(["Related"]);
    expect(lines()).toEqual(["upstream/appparent", "ann/app"]);
    const alert = screen.getByRole("alert");
    expect(alert.textContent).toBe(message);
    expect(screen.getAllByTestId("github-repo")[1].compareDocumentPosition(alert) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    expect(screen.getByRole("button", { name: "Retry" })).toBeTruthy();
    fireEvent.keyDown(filter(), { key: "ArrowDown" });
    fireEvent.keyDown(filter(), { key: "Enter" });
    expect(onPick).toHaveBeenCalledWith("git@github.com:ann/app.git");
  });

  test("a failure is a notice and the picker works on without the group", async () => {
    commands.githubRelated.mockRejectedValue({ kind: "Io", message: "Could not reach GitHub. Try again.", detail: null });
    const onPick = vi.fn();
    render(<RepoPicker related={7} onPick={onPick} onClose={() => {}} />);
    await settle();
    await settle();
    expect(groups()).toEqual([]);
    expect(lines()).toHaveLength(3);
    expect(notices.errors).toHaveLength(1);
    fireEvent.keyDown(filter(), { key: "Enter" });
    expect(onPick).toHaveBeenCalledWith("git@github.com:octocat/app.git");
  });
});
