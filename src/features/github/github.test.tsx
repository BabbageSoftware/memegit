/**
 * The Settings GitHub section and the Connect dialog: what each state of the core's status
 * shows (never a login of no GitHub shape, never more of the status), the SSH key's rows,
 * and the device flow as the dialog runs it: the user code shown and copied, GitHub opened
 * once by the connect's id, polling, the endings, Cancel and Escape, StrictMode's double
 * mount.
 */
import { StrictMode } from "react";
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";

const commands = vi.hoisted(() => ({
  githubStatus: vi.fn(),
  githubConnectStart: vi.fn(),
  githubConnectStatus: vi.fn(),
  githubConnectCancel: vi.fn(),
  githubOpenDevicePage: vi.fn(),
  githubConnectShow: vi.fn(),
  githubGenerateKey: vi.fn(),
  githubRemoveKey: vi.fn(),
  githubDisconnect: vi.fn(),
}));
const notices = vi.hoisted(() => ({ errors: [] as unknown[] }));
vi.mock("../../ipc/bindings", () => ({ commands }));
vi.mock("../oplog/Notice", () => ({ notifyError: (e: unknown) => notices.errors.push(e) }));

import { NOT_SET_UP, KEY_REMOVED, CANNOT_LIST, HTTPS_LINE, GithubSection } from "./GithubSection";
import { knownAccount, resetAccountForTests, tellAccount } from "./account";
import { ConnectDialog, NOT_OPENED, OPENED_COPIED, OPENED_NOT_COPIED, POLL_MS, STOPPED } from "./ConnectDialog";
import { setOsForTests } from "../../platform";

const settle = () => act(async () => void (await new Promise((r) => setTimeout(r, 0))));
const status = (
  s: Partial<{ set_up: boolean; connected: boolean; login: string | null; key_fingerprint: string | null; notice: string | null; can_list: boolean }>,
) => ({
  set_up: true,
  connected: false,
  login: null,
  key_fingerprint: null,
  notice: null,
  can_list: false,
  ...s,
});
const FP = "SHA256:47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU";

beforeEach(() => {
  vi.clearAllMocks();
  notices.errors = [];
  commands.githubConnectStart.mockResolvedValue(7);
  commands.githubConnectCancel.mockResolvedValue(null);
  commands.githubOpenDevicePage.mockResolvedValue(null);
  commands.githubConnectShow.mockResolvedValue({ opened: true, copied: true });
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

test("not set up in this build: one sentence, nothing offered", async () => {
  commands.githubStatus.mockResolvedValue(status({ set_up: false }));
  render(<GithubSection top />);
  await settle();
  expect(screen.getByText(NOT_SET_UP)).toBeTruthy();
  expect(screen.queryAllByRole("button")).toHaveLength(0);
});

test("not connected: Connect to GitHub, and the notice of a dropped sign-in", async () => {
  commands.githubStatus.mockResolvedValue(status({ notice: "GitHub no longer accepts this sign-in. Connect again." }));
  render(<GithubSection top />);
  await settle();
  expect(screen.getByRole("button", { name: "Connect to GitHub" })).toBeTruthy();
  expect(screen.getByRole("alert").textContent).toBe("GitHub no longer accepts this sign-in. Connect again.");
  expect(screen.queryByText(/Generate an SSH key/)).toBeNull();
});

test("the login is shown through oneLine, whatever it holds", async () => {
  commands.githubStatus.mockResolvedValue(status({ connected: true, login: "octo\u202Ecat\nx" }));
  render(<GithubSection top />);
  await settle();
  expect(screen.getByText("Connected as octo[U+202E]cat[U+000A]x")).toBeTruthy();
});

test("connected without a key: generate one, then its fingerprint shows", async () => {
  commands.githubStatus.mockResolvedValue(status({ connected: true, login: "octocat" }));
  commands.githubGenerateKey.mockResolvedValue(status({ connected: true, login: "octocat", key_fingerprint: FP }));
  render(<GithubSection top />);
  await settle();
  expect(screen.getByText("Connected as octocat")).toBeTruthy();
  expect(screen.getByRole("button", { name: "Disconnect" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Generate an SSH key and add it to GitHub" }));
  expect(commands.githubGenerateKey).toHaveBeenCalledTimes(1);
  await settle();
  expect(screen.getByText("SSH key added to GitHub")).toBeTruthy();
  expect(screen.getByText(FP)).toBeTruthy();
});

test("a generate that put the key in place but left a file says so once, and shows the key", async () => {
  const said = "memegit's new SSH key is in place. A leftover file could not be removed: /x/memegit_ed25519.new.1-2. memegit does not use it; you can delete it.";
  commands.githubStatus.mockResolvedValue(status({ connected: true, login: "octocat" }));
  commands.githubGenerateKey.mockResolvedValue({ ...status({ connected: true, login: "octocat", key_fingerprint: FP }), key_notice: said });
  render(<GithubSection top />);
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Generate an SSH key and add it to GitHub" }));
  await settle();
  expect(notices.errors).toEqual([expect.objectContaining({ message: said })]);
  expect(screen.getByText(FP)).toBeTruthy();
});

test("a failed generate reports and re-reads the status", async () => {
  commands.githubStatus
    .mockResolvedValueOnce(status({ connected: true, login: "octocat" }))
    .mockResolvedValueOnce(status({ notice: "GitHub no longer accepts this sign-in. Connect again." }));
  commands.githubGenerateKey.mockRejectedValue({ kind: "Internal", message: "GitHub no longer accepts this sign-in. Connect again.", detail: null });
  render(<GithubSection top />);
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Generate an SSH key and add it to GitHub" }));
  await settle();
  expect(notices.errors).toHaveLength(1);
  expect(screen.getByRole("button", { name: "Connect to GitHub" })).toBeTruthy();
});

test("remove key says where it is still listed; disconnect keeps the key", async () => {
  commands.githubStatus.mockResolvedValue(status({ connected: true, login: "octocat", key_fingerprint: FP }));
  commands.githubDisconnect.mockResolvedValue(status({ key_fingerprint: FP }));
  commands.githubRemoveKey.mockResolvedValue(status({}));
  render(<GithubSection top />);
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Disconnect" }));
  await settle();
  expect(screen.getByRole("button", { name: "Connect to GitHub" })).toBeTruthy();
  expect(screen.getByText(FP)).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Remove key" }));
  await settle();
  expect(screen.getByText(KEY_REMOVED)).toBeTruthy();
  expect(screen.queryByText(FP)).toBeNull();
});

test("a login of no GitHub shape is never named; nothing else of the status is shown", async () => {
  commands.githubStatus.mockResolvedValue({ ...status({ connected: true, login: null }), token: "gho_secret", device_code: "dev_secret" });
  render(<GithubSection top />);
  await settle();
  expect(screen.getByText("Connected to GitHub")).toBeTruthy();
  expect(document.body.textContent).not.toMatch(/gho_secret|dev_secret/);
});

/** Opens the dialog from a not-connected section. */
async function openDialog() {
  commands.githubStatus.mockResolvedValue(status({}));
  render(<GithubSection top />);
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Connect to GitHub" }));
}

test("the dialog shows the code, copies it, opens GitHub, and closes by itself when approved", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  const writeText = vi.fn(() => Promise.resolve());
  vi.stubGlobal("navigator", { clipboard: { writeText } });
  commands.githubConnectStatus.mockResolvedValueOnce("Starting").mockResolvedValueOnce({ Waiting: { user_code: "WDJB-MJHT" } });
  await openDialog();
  expect(screen.getByRole("dialog", { name: "Connect to GitHub" })).toBeTruthy();
  await settle();
  expect(screen.getByText("Asking GitHub for a code…")).toBeTruthy();
  await act(async () => void (await vi.advanceTimersByTimeAsync(POLL_MS)));
  expect(screen.getByTestId("github-user-code").textContent).toBe("WDJB-MJHT");
  expect(screen.getByText("1. Copy this code:")).toBeTruthy();
  expect(screen.getByText("2. Enter it on GitHub:")).toBeTruthy();
  expect(screen.getByText("Waiting for GitHub…")).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Copy" }));
  expect(writeText).toHaveBeenCalledWith("WDJB-MJHT");
  await settle();
  expect(screen.getByRole("button", { name: "Copied" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Open GitHub" }));
  expect(commands.githubOpenDevicePage).toHaveBeenCalledTimes(1);

  commands.githubConnectStatus.mockResolvedValue("Connected");
  commands.githubStatus.mockResolvedValue(status({ connected: true, login: "octocat" }));
  await act(async () => void (await vi.advanceTimersByTimeAsync(POLL_MS)));
  await settle();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByText("Connected as octocat")).toBeTruthy();
  expect(commands.githubConnectCancel).not.toHaveBeenCalled();
});

test("the sentences are the design's, verbatim", () => {
  expect(OPENED_COPIED).toBe("GitHub opened in your browser. The code is copied: paste it there.");
  expect(OPENED_NOT_COPIED).toBe("GitHub opened in your browser. Copy this code and paste it there.");
  expect(NOT_OPENED).toBe("Could not open the browser. Copy the code, then open GitHub.");
});

test("once the code is there, GitHub is opened and the code copied once, by the connect's id, and the dialog says so", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  commands.githubConnectStatus.mockResolvedValueOnce("Starting").mockResolvedValue({ Waiting: { user_code: "WDJB-MJHT" } });
  await openDialog();
  await settle();
  expect(commands.githubConnectShow).not.toHaveBeenCalled();
  await act(async () => void (await vi.advanceTimersByTimeAsync(POLL_MS)));
  await settle();
  expect(commands.githubConnectShow.mock.calls).toEqual([[7]]);
  expect(screen.getByText(OPENED_COPIED)).toBeTruthy();
  // Not on each poll, nor when the dialog draws again.
  await act(async () => void (await vi.advanceTimersByTimeAsync(3 * POLL_MS)));
  expect(commands.githubConnectShow).toHaveBeenCalledTimes(1);
  // Both buttons stay; Open GitHub only opens.
  expect(screen.getByRole("button", { name: "Copy" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Open GitHub" }));
  expect(commands.githubOpenDevicePage).toHaveBeenCalledTimes(1);
  expect(commands.githubConnectShow).toHaveBeenCalledTimes(1);
  expect(notices.errors).toEqual([]);
});

test.each([
  [{ opened: true, copied: false }, OPENED_NOT_COPIED],
  [{ opened: false, copied: true }, NOT_OPENED],
  [{ opened: false, copied: false }, NOT_OPENED],
])("what was done (%o) picks the sentence; a failure is no notice", async (shown, sentence) => {
  commands.githubConnectShow.mockResolvedValue(shown);
  commands.githubConnectStatus.mockResolvedValue({ Waiting: { user_code: "WDJB-MJHT" } });
  await openDialog();
  await settle();
  await settle();
  expect(screen.getByText(sentence)).toBeTruthy();
  expect(screen.getByTestId("github-user-code").textContent).toBe("WDJB-MJHT");
  expect(screen.getByRole("button", { name: "Copy" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "Open GitHub" })).toBeTruthy();
  expect(notices.errors).toEqual([]);
});

test("a refused ask says the browser could not be opened; no answer (another connect) says nothing", async () => {
  commands.githubConnectShow.mockRejectedValueOnce({ kind: "Internal", message: "The command stopped unexpectedly.", detail: null });
  commands.githubConnectStatus.mockResolvedValue({ Waiting: { user_code: "WDJB-MJHT" } });
  await openDialog();
  await settle();
  await settle();
  expect(screen.getByText(NOT_OPENED)).toBeTruthy();
  cleanup();
  commands.githubConnectShow.mockResolvedValue(null);
  await openDialog();
  await settle();
  await settle();
  for (const s of [OPENED_COPIED, OPENED_NOT_COPIED, NOT_OPENED]) expect(screen.queryByText(s)).toBeNull();
  expect(screen.getByTestId("github-user-code")).toBeTruthy();
});

test("an ending leaves one sentence and a Close button, and polling stops", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  const sentence = "The code expired before it was entered on GitHub. Connect again to get a new one.";
  commands.githubConnectStatus.mockResolvedValue({ Failed: { message: sentence } });
  await openDialog();
  await settle();
  expect(screen.getByRole("alert").textContent).toBe(sentence);
  expect(screen.queryByText("Waiting for GitHub…")).toBeNull();
  const polls = commands.githubConnectStatus.mock.calls.length;
  await act(async () => void (await vi.advanceTimersByTimeAsync(3 * POLL_MS)));
  expect(commands.githubConnectStatus.mock.calls.length).toBe(polls);
  fireEvent.click(screen.getByRole("button", { name: "Close" }));
  expect(screen.queryByRole("dialog")).toBeNull();
});

test("Cancel stops the connect and closes the dialog", async () => {
  commands.githubConnectStatus.mockResolvedValue({ Waiting: { user_code: "WDJB-MJHT" } });
  await openDialog();
  await settle();
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(commands.githubConnectCancel.mock.calls).toEqual([[7]]);
});

test("Escape stops the connect and closes the dialog", async () => {
  commands.githubConnectStatus.mockResolvedValue({ Waiting: { user_code: "WDJB-MJHT" } });
  await openDialog();
  await settle();
  fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
  await settle();
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(commands.githubConnectCancel.mock.calls).toEqual([[7]]);
});

test("the core's connect stopping underneath ends the dialog with a sentence", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  commands.githubConnectStatus.mockResolvedValueOnce({ Waiting: { user_code: "WDJB-MJHT" } }).mockResolvedValue("Idle");
  await openDialog();
  await settle();
  expect(screen.getByTestId("github-user-code")).toBeTruthy();
  await act(async () => void (await vi.advanceTimersByTimeAsync(POLL_MS)));
  expect(screen.getByRole("alert").textContent).toBe(STOPPED);
  const polls = commands.githubConnectStatus.mock.calls.length;
  await act(async () => void (await vi.advanceTimersByTimeAsync(3 * POLL_MS)));
  expect(commands.githubConnectStatus.mock.calls.length).toBe(polls);
});

test("mounted twice (StrictMode): one connect alive, the code shown, polling, and closing cancels it", async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true });
  const order: string[] = [];
  let next = 0;
  commands.githubConnectStart.mockImplementation(() => {
    next += 1;
    order.push(`start ${next}`);
    return Promise.resolve(next);
  });
  commands.githubConnectCancel.mockImplementation((id: number) => {
    order.push(`cancel ${id}`);
    return Promise.resolve(null);
  });
  commands.githubConnectStatus.mockResolvedValue({ Waiting: { user_code: "WDJB-MJHT" } });
  const view = render(
    <StrictMode>
      <ConnectDialog onConnected={() => {}} onClose={() => {}} />
    </StrictMode>,
  );
  await settle();
  await act(async () => void (await vi.advanceTimersByTimeAsync(POLL_MS)));
  expect(screen.getByTestId("github-user-code").textContent).toBe("WDJB-MJHT");
  expect(commands.githubConnectStatus.mock.calls.length).toBeGreaterThanOrEqual(2);
  // The first mount's connect is cancelled by its own id; the second stays alive.
  expect(order).toEqual(["start 1", "start 2", "cancel 1"]);
  // GitHub is opened once, for the connect that has the code.
  expect(commands.githubConnectShow.mock.calls).toEqual([[2]]);
  view.unmount();
  await settle();
  expect(order).toEqual(["start 1", "start 2", "cancel 1", "cancel 2"]);
});

test("a refused start says why in the dialog", async () => {
  commands.githubConnectStart.mockRejectedValue({ kind: "Internal", message: NOT_SET_UP, detail: null });
  await openDialog();
  await settle();
  expect(screen.getByRole("alert").textContent).toBe(NOT_SET_UP);
  expect(commands.githubConnectStatus).not.toHaveBeenCalled();
});

test("connected without the repo permission: the sentence and Connect again, which runs the connect flow", async () => {
  commands.githubStatus.mockResolvedValue(status({ connected: true, login: "octocat" }));
  commands.githubConnectStatus.mockResolvedValue("Starting");
  render(<GithubSection top />);
  await settle();
  expect(CANNOT_LIST).toBe("memegit cannot list your repositories yet.");
  const line = screen.getByText(CANNOT_LIST);
  // Under `Connected as LOGIN`.
  expect(screen.getByText("Connected as octocat").compareDocumentPosition(line) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Connect again" }));
  await settle();
  expect(commands.githubConnectStart).toHaveBeenCalledTimes(1);
  expect(screen.getByRole("dialog", { name: "Connect to GitHub" })).toBeTruthy();
  // Cancelling keeps the sign-in: still connected, nothing disconnected.
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await settle();
  expect(commands.githubConnectCancel).toHaveBeenCalledWith(7);
  expect(commands.githubDisconnect).not.toHaveBeenCalled();
  expect(screen.getByText("Connected as octocat")).toBeTruthy();
});

test("connected with the repo permission: no sentence, no Connect again", async () => {
  commands.githubStatus.mockResolvedValue(status({ connected: true, login: "octocat", can_list: true }));
  render(<GithubSection top />);
  await settle();
  expect(screen.queryByText(CANNOT_LIST)).toBeNull();
  expect(screen.queryByRole("button", { name: "Connect again" })).toBeNull();
});

test("connected: under the account, HTTPS to github.com uses this sign-in; not connected: no such line", async () => {
  commands.githubStatus.mockResolvedValue(status({ connected: true, login: "octocat" }));
  const { unmount } = render(<GithubSection top />);
  await settle();
  const line = screen.getByText(HTTPS_LINE);
  expect(HTTPS_LINE).toBe("HTTPS to github.com uses this sign-in.");
  // Straight under the account's line.
  expect(screen.getByText("Connected as octocat").parentElement!.nextElementSibling).toBe(line);
  unmount();

  commands.githubStatus.mockResolvedValue(status({}));
  render(<GithubSection top />);
  await settle();
  expect(screen.queryByText(HTTPS_LINE)).toBeNull();
});

test("what the section reads is what the profile button shows", async () => {
  resetAccountForTests();
  commands.githubStatus.mockResolvedValue(status({ connected: true, login: "octocat" }));
  commands.githubDisconnect.mockResolvedValue(status({}));
  render(<GithubSection top />);
  await settle();
  expect(knownAccount()).toEqual({ setUp: true, connected: true, login: "octocat" });
  fireEvent.click(screen.getByRole("button", { name: "Disconnect" }));
  await settle();
  expect(knownAccount()).toEqual({ setUp: true, connected: false, login: null });
});

test("a connect approved in a dialog opened anywhere (the pull request entry's) tells the account store, then reads its login once", async () => {
  resetAccountForTests();
  tellAccount(status({ connected: false }));
  commands.githubConnectStatus.mockResolvedValue("Connected");
  let answer!: (s: unknown) => void;
  commands.githubStatus.mockReturnValue(new Promise((r) => (answer = r)));
  const onConnected = vi.fn();
  render(<ConnectDialog onConnected={onConnected} onClose={() => {}} />);
  await settle();
  expect(onConnected).toHaveBeenCalledTimes(1);
  // Connected at once; the login once the core's status is read (changed on purpose: one
  // read in the dialog, wherever it was opened from).
  expect(knownAccount()).toEqual({ setUp: true, connected: true, login: null });
  expect(commands.githubStatus).toHaveBeenCalledTimes(1);
  await act(async () => answer(status({ connected: true, login: "octocat" })));
  expect(knownAccount()).toEqual({ setUp: true, connected: true, login: "octocat" });
});

test("a code the clipboard refuses is told with the copy key of the system", async () => {
  for (const [which, key] of [["macos", "⌘C"], ["windows", "Ctrl+C"], ["linux", "Ctrl+C"]] as const) {
    setOsForTests(which);
    try {
      notices.errors = [];
      vi.useFakeTimers({ shouldAdvanceTime: true });
      vi.stubGlobal("navigator", { clipboard: { writeText: vi.fn(() => Promise.reject(new Error("denied"))) } });
      commands.githubConnectStatus.mockResolvedValueOnce("Starting").mockResolvedValueOnce({ Waiting: { user_code: "WDJB-MJHT" } });
      await openDialog();
      await settle();
      await act(async () => void (await vi.advanceTimersByTimeAsync(POLL_MS)));
      fireEvent.click(screen.getByRole("button", { name: "Copy" }));
      await settle();
      expect(notices.errors).toEqual([{ kind: "Internal", message: `Could not copy the code. Select it and press ${key}.`, detail: null }]);
      cleanup();
      vi.useRealTimers();
    } finally {
      setOsForTests("macos");
    }
  }
});
