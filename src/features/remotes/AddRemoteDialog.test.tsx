/**
 * `Add a remote`: the `URL` tab (its fields, the address check 150 ms after the last change,
 * the remembered Enter, the write's label, refusals under their field, a password pasted in
 * Name reaching nothing), the fetch after an add, the tabs, and the `GitHub` tab (status
 * reads, the list, the name it suggests, a choice kept across tabs, a disconnect).
 */
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);
const notices = vi.hoisted(() => ({ notifyError: vi.fn() }));
vi.mock("../oplog/Notice", async (actual) => ({ ...(await actual<typeof import("../oplog/Notice")>()), notifyError: notices.notifyError }));
// The connect dialog is a stand-in: approving or stopping is a press here.
vi.mock("../github/ConnectDialog", () => ({
  ConnectDialog: ({ onConnected, onClose }: { onConnected: () => void; onClose: () => void }) => (
    <div role="dialog" aria-label="Connect to GitHub">
      <button type="button" onClick={onConnected}>
        Approved
      </button>
      <button type="button" onClick={onClose}>
        Stopped
      </button>
    </div>
  ),
}));

import type { Refs_Serialize } from "../../ipc/bindings";
import { commands, resetBindings } from "../../test/bindings";
import { accountSignedOut, resetAccountForTests, tellAccount } from "../github/account";
import { runWrite } from "../layout/writeGate";
import { clearAll, notifications } from "../notify/store";
import type { Workbench } from "../refs/actions";
import { AddRemoteDialog } from "./AddRemoteDialog";

const REPO = 7;
const bench: Workbench = {
  repoId: REPO,
  refs: () => null,
  watch: () => ({ signal: new AbortController().signal, stop: () => {} }),
  openDialog: () => {},
};
const EMPTY_HINT = "Only GitHub addresses for now: https://github.com/… or git@github.com:…";
const REFUSED = "This address cannot be added: only addresses on github.com can be added for now.";

const refusal = (message: string) => ({ kind: "GitFailed", message, detail: null });
const nameField = () => screen.getByRole("textbox", { name: "Name" }) as HTMLInputElement;
const addressField = () => screen.getByRole("textbox", { name: "GitHub address" }) as HTMLInputElement;
const addButton = () => screen.getByRole("button", { name: "Add remote" }) as HTMLButtonElement;
const hint = () => document.getElementById(addressField().getAttribute("aria-describedby")!)!;
const flush = () => act(async () => {});
/** Types `value` into the address and lets the check's 150 ms pass and its answer arrive. */
async function typeAddress(value: string) {
  fireEvent.change(addressField(), { target: { value } });
  await act(async () => vi.advanceTimersByTime(150));
  await flush();
}

beforeEach(() => {
  vi.useFakeTimers();
  resetBindings();
  resetAccountForTests();
  notices.notifyError.mockReset();
  commands.githubRemoteCheck.mockImplementation((url: string) =>
    url.startsWith("https://github.com/") ? Promise.resolve({ owner: "o", repo: "r" }) : Promise.reject(refusal(REFUSED)),
  );
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

test("its title, its fields, and Name prefilled origin with focus in the address", () => {
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} onFork={() => {}} />);
  expect(screen.getByRole("dialog", { name: "Add a remote" })).toBeTruthy();
  expect(nameField().value).toBe("origin");
  expect(addressField().value).toBe("");
  expect(addressField().placeholder).toBe("https://github.com/owner/repository.git");
  expect(document.activeElement).toBe(addressField());
  expect(screen.getByRole("button", { name: "Cancel" })).toBeTruthy();
});

test("Name is empty, with focus in it, when origin is taken", () => {
  render(<AddRemoteDialog bench={bench} taken={["origin"]} onClose={() => {}} onFork={() => {}} />);
  expect(nameField().value).toBe("");
  expect(document.activeElement).toBe(nameField());
});

test("the hint: empty, then accepted, then refused in the danger colour", async () => {
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} onFork={() => {}} />);
  expect(hint().textContent).toBe(EMPTY_HINT);
  expect(hint().className).not.toContain("text-danger");
  await typeAddress("https://github.com/o/r.git");
  expect(commands.githubRemoteCheck).toHaveBeenCalledWith("https://github.com/o/r.git");
  expect(hint().textContent).toBe("o/r on GitHub");
  expect(hint().className).not.toContain("text-danger");
  await typeAddress("https://gitlab.com/o/r");
  expect(hint().textContent).toBe(REFUSED);
  expect(hint().className).toContain("text-danger");
  expect(addButton().disabled).toBe(true);
  fireEvent.change(addressField(), { target: { value: "" } });
  expect(hint().textContent).toBe(EMPTY_HINT);
});

test("the check is asked 150 ms after the last change, and a late answer for an older value is ignored", async () => {
  const answers: Record<string, (v: unknown) => void> = {};
  commands.githubRemoteCheck.mockImplementation((url: string) => new Promise((resolve) => (answers[url] = resolve)));
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} onFork={() => {}} />);
  fireEvent.change(addressField(), { target: { value: "https://github.com/o/r" } });
  await act(async () => vi.advanceTimersByTime(100));
  fireEvent.change(addressField(), { target: { value: "https://github.com/o/r2" } });
  await act(async () => vi.advanceTimersByTime(149));
  expect(commands.githubRemoteCheck).not.toHaveBeenCalled();
  await act(async () => vi.advanceTimersByTime(1));
  expect(commands.githubRemoteCheck.mock.calls).toEqual([["https://github.com/o/r2"]]);
  fireEvent.change(addressField(), { target: { value: "https://github.com/o/r3" } });
  await act(async () => vi.advanceTimersByTime(150));
  // The answer for the older value comes last: it is not shown and accepts nothing.
  await act(async () => answers["https://github.com/o/r3"]({ owner: "o", repo: "r3" }));
  await act(async () => answers["https://github.com/o/r2"]({ owner: "o", repo: "r2" }));
  expect(hint().textContent).toBe("o/r3 on GitHub");
  fireEvent.change(addressField(), { target: { value: "https://github.com/o/r4" } });
  await act(async () => vi.advanceTimersByTime(150));
  await act(async () => answers["https://github.com/o/r3"]({ owner: "o", repo: "r3" }));
  expect(addButton().disabled).toBe(true);
});

test("Add remote is disabled while the name is empty or the address is not accepted", async () => {
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} onFork={() => {}} />);
  expect(addButton().disabled).toBe(true);
  await typeAddress("https://github.com/o/r.git");
  expect(addButton().disabled).toBe(false);
  fireEvent.change(nameField(), { target: { value: "  " } });
  expect(addButton().disabled).toBe(true);
  fireEvent.change(nameField(), { target: { value: "upstream" } });
  expect(addButton().disabled).toBe(false);
  // A changed address is not accepted until its own answer comes.
  fireEvent.change(addressField(), { target: { value: "https://github.com/o/r2" } });
  expect(addButton().disabled).toBe(true);
});

test("Add remote is disabled while a write runs, and says which", async () => {
  let finish = () => {};
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} onFork={() => {}} />);
  await typeAddress("https://github.com/o/r.git");
  act(() => void runWrite(REPO, "Fetching app", () => new Promise<void>((r) => (finish = r))));
  expect(addButton().disabled).toBe(true);
  expect(screen.getByText("Wait for “Fetching app” to finish.")).toBeTruthy();
  await act(async () => finish());
  expect(addButton().disabled).toBe(false);
  expect(screen.queryByText(/Wait for/)).toBeNull();
});

test("sending adds the remote as a write labelled Adding remote NAME, and success closes", async () => {
  const onClose = vi.fn();
  let label: string | null = null;
  commands.remoteAdd.mockImplementation(async () => {
    label = (await import("../layout/writeGate")).writeInFlight(REPO);
    return null;
  });
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={onClose} onFork={() => {}} />);
  await typeAddress(" https://github.com/o/r.git ");
  expect(commands.githubRemoteCheck).toHaveBeenCalledWith("https://github.com/o/r.git");
  fireEvent.click(addButton());
  await flush();
  await flush();
  expect(commands.remoteAdd).toHaveBeenCalledWith(REPO, "origin", "https://github.com/o/r.git", expect.any(String));
  expect(label).toBe("Adding remote origin");
  expect(onClose).toHaveBeenCalledTimes(1);
  expect(notices.notifyError).not.toHaveBeenCalled();
});

test("once the add succeeded, the dialog closes and the remote is fetched, as Fetch NAME, its own operation", async () => {
  const order: string[] = [];
  const onClose = vi.fn(() => order.push("closed"));
  commands.remoteAdd.mockImplementation(async () => {
    order.push("added");
    return null;
  });
  let fetchLabel: string | null = null;
  commands.fetchAddedRemote.mockImplementation(async () => {
    order.push("fetched");
    fetchLabel = (await import("../layout/writeGate")).writeInFlight(REPO);
    return { matched: 0, unmatched: null };
  });
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={onClose} onFork={() => {}} />);
  await typeAddress("https://github.com/o/r.git");
  fireEvent.click(addButton());
  await flush();
  await flush();
  await flush();
  expect(order).toEqual(["added", "closed", "fetched"]);
  expect(commands.fetchAddedRemote).toHaveBeenCalledWith(REPO, "origin", expect.any(String));
  // Its own operation id, not the add's.
  expect(commands.fetchAddedRemote.mock.calls[0][2]).not.toBe(commands.remoteAdd.mock.calls[0][3]);
  expect(fetchLabel).toBe("Fetching origin");
  expect(notices.notifyError).not.toHaveBeenCalled();
});

test("a failed fetch after the add says what a failed Fetch NAME says; the remote stays added", async () => {
  commands.remoteAdd.mockResolvedValue(null);
  const failed = { kind: "GitFailed", message: "git fetch failed: could not reach the server.", detail: null };
  commands.fetchAddedRemote.mockRejectedValue(failed);
  const onClose = vi.fn();
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={onClose} onFork={() => {}} />);
  await typeAddress("https://github.com/o/r.git");
  fireEvent.click(addButton());
  for (let i = 0; i < 4; i++) await flush();
  expect(onClose).toHaveBeenCalledTimes(1);
  expect(notices.notifyError.mock.calls).toEqual([[failed]]);
  expect(commands.remoteRemove).not.toHaveBeenCalled();
});

test.each([
  [2, ["Matched 2 branches with origin by name."]],
  [1, ["Matched 1 branch with origin by name."]],
  [0, []],
])("the fetch after the add matched %i branches: one notice when at least one was", async (n, said) => {
  clearAll();
  commands.remoteAdd.mockResolvedValue(null);
  commands.fetchAddedRemote.mockResolvedValue({ matched: n, unmatched: null });
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} onFork={() => {}} />);
  await typeAddress("https://github.com/o/r.git");
  fireEvent.click(addButton());
  for (let i = 0; i < 4; i++) await flush();
  expect(notifications().map((x) => x.message)).toEqual(said);
});

test("the notice shows the remote's name on one line", async () => {
  clearAll();
  commands.remoteAdd.mockResolvedValue(null);
  commands.fetchAddedRemote.mockResolvedValue({ matched: 3, unmatched: null });
  render(<AddRemoteDialog bench={bench} taken={["origin"]} onClose={() => {}} onFork={() => {}} />);
  fireEvent.change(nameField(), { target: { value: "up\u202Estream" } });
  await typeAddress("https://github.com/o/r.git");
  fireEvent.click(addButton());
  for (let i = 0; i < 4; i++) await flush();
  expect(notifications().map((x) => x.message)).toEqual(["Matched 3 branches with up[U+202E]stream by name."]);
});

test("a match that failed after the fetch ended well is its own notice, not a failed fetch", async () => {
  clearAll();
  commands.remoteAdd.mockResolvedValue(null);
  const unmatched = {
    kind: "GitFailed",
    message: "Fetched origin, but could not match its branches by name.",
    detail: "git branch failed: error: could not lock config file .git/config: File exists",
    log_entry: 15,
  };
  commands.fetchAddedRemote.mockResolvedValue({ matched: 0, unmatched });
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} onFork={() => {}} />);
  await typeAddress("https://github.com/o/r.git");
  fireEvent.click(addButton());
  for (let i = 0; i < 4; i++) await flush();
  expect(notices.notifyError.mock.calls).toEqual([[unmatched]]);
  // No "Matched" notice beside it.
  expect(notifications()).toEqual([]);
});

test("a refused add fetches nothing", async () => {
  commands.remoteAdd.mockRejectedValue(refusal("A remote named \"origin\" already exists."));
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} onFork={() => {}} />);
  await typeAddress("https://github.com/o/r.git");
  fireEvent.click(addButton());
  for (let i = 0; i < 4; i++) await flush();
  expect(commands.fetchAddedRemote).not.toHaveBeenCalled();
});

test("the write's label names the remote only when the name is letters, digits, \".\", \"_\" and \"-\"", async () => {
  const labels: (string | null)[] = [];
  commands.remoteAdd.mockImplementation(async () => {
    labels.push((await import("../layout/writeGate")).writeInFlight(REPO));
    return null;
  });
  const names = ["my-fork.2_x", "a".repeat(255), "a".repeat(256), "a b", "é"];
  for (const name of names) {
    render(<AddRemoteDialog bench={bench} taken={["origin"]} onClose={() => {}} onFork={() => {}} />);
    fireEvent.change(nameField(), { target: { value: name } });
    await typeAddress("https://github.com/o/r.git");
    fireEvent.click(addButton());
    await flush();
    await flush();
    cleanup();
  }
  expect(labels).toEqual([`Adding remote my-fork.2_x`, `Adding remote ${"a".repeat(255)}`, "Adding remote", "Adding remote", "Adding remote"]);
});

test("a password or token pasted into Name reaches no label, no notice, no console line, and only the core's sentence is shown", async () => {
  const UNQUOTED = 'That is not a valid remote name: use letters, digits, ".", "_" and "-".';
  const secrets = ["ghp_abc", "u:p", "p@", "s3cret"];
  const console_ = [vi.spyOn(console, "error"), vi.spyOn(console, "warn"), vi.spyOn(console, "log"), vi.spyOn(console, "info")];
  const labels: (string | null)[] = [];
  commands.remoteAdd.mockImplementation(async () => {
    labels.push((await import("../layout/writeGate")).writeInFlight(REPO));
    throw refusal(UNQUOTED);
  });
  for (const name of [
    "https://ghp_abc@github.com/o/r",
    "https://u:p@github.com/o/r",
    "https://u@github.com/o/r",
    "ssh://git:s3cret@github.com/o/r",
    "git@github.com:o/r@s3cret",
  ]) {
    render(<AddRemoteDialog bench={bench} taken={["origin"]} onClose={() => {}} onFork={() => {}} />);
    fireEvent.change(nameField(), { target: { value: name } });
    await typeAddress("https://github.com/o/r.git");
    fireEvent.click(addButton());
    await flush();
    await flush();
    // The refusal is under Name; the page's text holds no part of the name.
    expect(screen.getByText(UNQUOTED).id).toBe(nameField().getAttribute("aria-describedby"));
    const text = document.body.textContent ?? "";
    for (const secret of secrets) expect(text, name).not.toContain(secret);
    cleanup();
  }
  expect(labels).toEqual(Array(5).fill("Adding remote"));
  expect(notices.notifyError).not.toHaveBeenCalled();
  for (const spy of console_) {
    const said = JSON.stringify(spy.mock.calls);
    for (const secret of secrets) expect(said).not.toContain(secret);
    spy.mockRestore();
  }
});

test.each([
  ["A remote named \"origin\" already exists.", "Name"],
  ["A remote named \"Origin\" already exists; names that differ only in letter case would share its branches.", "Name"],
  ["\"a..b\" is not a valid remote name: use letters, digits, \".\", \"_\" and \"-\".", "Name"],
  ["\"\" is not a valid remote name: use letters, digits, \".\", \"_\" and \"-\".", "Name"],
  // Any other refusal is about the name.
  ["The remote could not be added: its settings are locked by another Git command.", "Name"],
  // An address refusal whose reason mentions a remote name still goes under the address.
  ["This address cannot be added: \"a remote named\" is not a valid remote name.", "GitHub address"],
  ["This address cannot be added: a user name or token is not accepted in an https:// address. Git asks for it when it is needed.", "GitHub address"],
])("a refusal on sending stays open and is shown under the field it is about: %s", async (message, field) => {
  const onClose = vi.fn();
  commands.remoteAdd.mockRejectedValue(refusal(message));
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={onClose} onFork={() => {}} />);
  await typeAddress("https://github.com/o/r.git");
  fireEvent.click(addButton());
  await flush();
  await flush();
  expect(onClose).not.toHaveBeenCalled();
  expect(notices.notifyError).not.toHaveBeenCalled();
  const shown = screen.getByText(message);
  expect(shown.className).toContain("text-danger");
  expect(shown.classList).toContain("select-text");
  const input = screen.getByRole("textbox", { name: field });
  expect(input.getAttribute("aria-describedby")?.split(" ")).toContain(shown.id);
  const other = field === "Name" ? addressField() : nameField();
  expect(other.getAttribute("aria-describedby")?.split(" ") ?? []).not.toContain(shown.id);
  // Changing the field it is about takes it away.
  fireEvent.change(input, { target: { value: field === "Name" ? "upstream" : "https://github.com/o/r" } });
  expect(screen.queryByText(message)).toBeNull();
});

test("Escape and Cancel close", () => {
  const onClose = vi.fn();
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={onClose} onFork={() => {}} />);
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  expect(onClose).toHaveBeenCalledTimes(1);
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  expect(onClose).toHaveBeenCalledTimes(2);
});

test.each([
  ["an I/O error", { kind: "Io", message: "The repository's settings could not be read.", detail: null }],
  ["an internal error", { kind: "Internal", message: "Something went wrong.", detail: null }],
  ["a failed Git command, with its log entry", { kind: "GitFailed", message: "git remote add failed: error: could not lock config file .git/config", detail: "x", log_entry: 12 }],
  ["an address-like sentence with a log entry", { kind: "GitFailed", message: "This address cannot be added: x.", detail: null, log_entry: 3 }],
])("a failure that is not a refusal (%s) is left to the notice, and the dialog stays open", async (_, error) => {
  const onClose = vi.fn();
  commands.remoteAdd.mockRejectedValue(error);
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={onClose} onFork={() => {}} />);
  await typeAddress("https://github.com/o/r.git");
  fireEvent.click(addButton());
  await flush();
  await flush();
  expect(notices.notifyError).toHaveBeenCalledTimes(1);
  expect(notices.notifyError.mock.calls[0][0]).toMatchObject(error);
  expect(onClose).not.toHaveBeenCalled();
  expect(screen.queryByText(error.message)).toBeNull();
  expect(nameField().getAttribute("aria-describedby")).toBeNull();
  expect(hint().textContent).toBe("o/r on GitHub");
  // It can be sent again.
  expect(addButton().disabled).toBe(false);
});

test("a refusal that arrives after the dialog was closed is left to the usual notice", async () => {
  let refuse!: () => void;
  commands.remoteAdd.mockImplementation(() => new Promise((_, reject) => (refuse = () => reject(refusal("A remote named \"origin\" already exists.")))));
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} onFork={() => {}} />);
  await typeAddress("https://github.com/o/r.git");
  fireEvent.click(addButton());
  await flush();
  cleanup();
  await act(async () => refuse());
  await flush();
  expect(notices.notifyError).toHaveBeenCalledTimes(1);
  expect(notices.notifyError.mock.calls[0][0]).toMatchObject({ message: "A remote named \"origin\" already exists." });
});

/** An address check that answers only when told. */
function heldChecks() {
  const answers: Record<string, { accept: () => void; refuse: () => void }> = {};
  commands.githubRemoteCheck.mockImplementation(
    (url: string) =>
      new Promise((resolve, reject) => (answers[url] = { accept: () => resolve({ owner: "o", repo: "r" }), refuse: () => reject(refusal(REFUSED)) })),
  );
  return answers;
}

test("Enter before the check has answered is remembered and sent when the answer for that address is accepted", async () => {
  const answers = heldChecks();
  commands.remoteAdd.mockResolvedValue(null);
  const onClose = vi.fn();
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={onClose} onFork={() => {}} />);
  fireEvent.change(addressField(), { target: { value: "https://github.com/o/r.git" } });
  fireEvent.keyDown(addressField(), { key: "Enter" });
  await act(async () => vi.advanceTimersByTime(150));
  expect(commands.remoteAdd).not.toHaveBeenCalled();
  await act(async () => answers["https://github.com/o/r.git"].accept());
  await flush();
  await flush();
  expect(commands.remoteAdd).toHaveBeenCalledTimes(1);
  expect(commands.remoteAdd).toHaveBeenCalledWith(REPO, "origin", "https://github.com/o/r.git", expect.any(String));
  expect(onClose).toHaveBeenCalledTimes(1);
});

test("a remembered Enter waits while another write runs, and is sent once it ends", async () => {
  const answers = heldChecks();
  commands.remoteAdd.mockResolvedValue(null);
  const onClose = vi.fn();
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={onClose} onFork={() => {}} />);
  fireEvent.change(addressField(), { target: { value: "https://github.com/o/r.git" } });
  fireEvent.keyDown(addressField(), { key: "Enter" });
  await act(async () => vi.advanceTimersByTime(150));
  let finish = () => {};
  act(() => void runWrite(REPO, "Fetching app", () => new Promise<void>((r) => (finish = r))));
  await act(async () => answers["https://github.com/o/r.git"].accept());
  await flush();
  expect(commands.remoteAdd).not.toHaveBeenCalled();
  expect(screen.getByText("Wait for “Fetching app” to finish.")).toBeTruthy();
  await act(async () => finish());
  await flush();
  await flush();
  expect(commands.remoteAdd).toHaveBeenCalledTimes(1);
  expect(commands.remoteAdd).toHaveBeenCalledWith(REPO, "origin", "https://github.com/o/r.git", expect.any(String));
  expect(onClose).toHaveBeenCalledTimes(1);
});

test("a remembered Enter waiting for another write is dropped when the GitHub tab is shown or a field changes", async () => {
  for (const change of ["tab", "name", "address"] as const) {
    const answers = heldChecks();
    commands.remoteAdd.mockResolvedValue(null);
    render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} onFork={() => {}} />);
    fireEvent.change(addressField(), { target: { value: "https://github.com/o/r.git" } });
    fireEvent.keyDown(addressField(), { key: "Enter" });
    await act(async () => vi.advanceTimersByTime(150));
    let finish = () => {};
    act(() => void runWrite(REPO, "Fetching app", () => new Promise<void>((r) => (finish = r))));
    await act(async () => answers["https://github.com/o/r.git"].accept());
    await flush();
    if (change === "tab") fireEvent.click(screen.getByRole("tab", { name: "GitHub" }));
    else if (change === "name") fireEvent.change(nameField(), { target: { value: "up" } });
    else {
      // Changed and changed back: still a change since Enter.
      fireEvent.change(addressField(), { target: { value: "https://github.com/o/r2.git" } });
      fireEvent.change(addressField(), { target: { value: "https://github.com/o/r.git" } });
    }
    await act(async () => finish());
    await flush();
    await flush();
    expect(commands.remoteAdd).not.toHaveBeenCalled();
    cleanup();
  }
});

test("a remembered Enter is dropped when the address changes, and when the answer is a refusal, which is shown", async () => {
  const answers = heldChecks();
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} onFork={() => {}} />);
  fireEvent.change(addressField(), { target: { value: "https://github.com/o/r.git" } });
  await act(async () => vi.advanceTimersByTime(150));
  fireEvent.keyDown(addressField(), { key: "Enter" });
  // Changed before the answer: the Enter was for the other address.
  fireEvent.change(addressField(), { target: { value: "https://github.com/o/r2.git" } });
  await act(async () => vi.advanceTimersByTime(150));
  await act(async () => answers["https://github.com/o/r2.git"].accept());
  await flush();
  expect(commands.remoteAdd).not.toHaveBeenCalled();
  // Refused: nothing is sent, and the refusal is the hint.
  fireEvent.change(addressField(), { target: { value: "https://gitlab.com/o/r" } });
  fireEvent.keyDown(addressField(), { key: "Enter" });
  await act(async () => vi.advanceTimersByTime(150));
  await act(async () => answers["https://gitlab.com/o/r"].refuse());
  await flush();
  expect(commands.remoteAdd).not.toHaveBeenCalled();
  expect(hint().textContent).toBe(REFUSED);
  // A later accepted answer for the same address sends nothing either.
  fireEvent.change(addressField(), { target: { value: "https://github.com/o/r3.git" } });
  await act(async () => vi.advanceTimersByTime(150));
  await act(async () => answers["https://github.com/o/r3.git"].accept());
  await flush();
  expect(commands.remoteAdd).not.toHaveBeenCalled();
});

test("while the check for a new address is pending the hint is the neutral one", async () => {
  const answers = heldChecks();
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} onFork={() => {}} />);
  fireEvent.change(addressField(), { target: { value: "https://gitlab.com/o/r" } });
  await act(async () => vi.advanceTimersByTime(150));
  await act(async () => answers["https://gitlab.com/o/r"].refuse());
  expect(hint().textContent).toBe(REFUSED);
  fireEvent.change(addressField(), { target: { value: "https://github.com/o/r.git" } });
  expect(hint().textContent).toBe(EMPTY_HINT);
  expect(hint().className).not.toContain("text-danger");
  await act(async () => vi.advanceTimersByTime(150));
  expect(hint().textContent).toBe(EMPTY_HINT);
  await act(async () => answers["https://github.com/o/r.git"].accept());
  expect(hint().textContent).toBe("o/r on GitHub");
});


describe("the tabs", () => {
  const CONNECTED = { set_up: true, connected: true, login: "octocat", key_fingerprint: null, notice: null, can_list: true };
  const listed = { listing: 1, repos: [{ owner: "octocat", name: "app", private: true }], total: 1, state: { Done: { truncated: false } } };
  const tab = (name: string) => screen.getByRole("tab", { name }) as HTMLButtonElement;

  beforeEach(() => {
    commands.githubStatus.mockResolvedValue(CONNECTED);
    commands.githubReposStart.mockResolvedValue(1);
    commands.githubReposRead.mockResolvedValue(listed);
  });

  test("URL and GitHub, in a tab list; it opens on URL while the account is not known to be connected", async () => {
    render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} onFork={() => {}} />);
    const list = screen.getByRole("tablist");
    expect(within(list).getAllByRole("tab").map((t) => t.textContent)).toEqual(["URL", "GitHub"]);
    expect(tab("URL").getAttribute("aria-selected")).toBe("true");
    expect(tab("GitHub").getAttribute("aria-selected")).toBe("false");
    const panel = screen.getByRole("tabpanel");
    expect(panel.getAttribute("aria-labelledby")).toBe(tab("URL").id);
    expect(within(panel).getByRole("textbox", { name: "GitHub address" })).toBeTruthy();
    // Nothing is read while only URL has been shown: no status read (the session's
    // first Keychain read), no listing.
    await flush();
    await flush();
    expect(commands.githubStatus).not.toHaveBeenCalled();
    expect(tab("URL").getAttribute("aria-selected")).toBe("true");
    expect(commands.githubReposStart).not.toHaveBeenCalled();
    expect(commands.githubRelated).not.toHaveBeenCalled();
    // The GitHub tab shown: the status is read then, once.
    fireEvent.click(tab("GitHub"));
    await flush();
    await flush();
    fireEvent.click(tab("URL"));
    fireEvent.click(tab("GitHub"));
    await flush();
    expect(commands.githubStatus).toHaveBeenCalledTimes(1);
  });

  test("it opens on GitHub when the account is known to be connected", async () => {
    tellAccount(CONNECTED);
    render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} onFork={() => {}} />);
    expect(tab("GitHub").getAttribute("aria-selected")).toBe("true");
    expect(document.activeElement).toBe(tab("GitHub"));
    await flush();
    await flush();
    expect(screen.getByRole("textbox", { name: "Filter repositories" })).toBeTruthy();
    expect(commands.githubReposStart).toHaveBeenCalledTimes(1);
  });

  test("Left and Right move between the tabs; what was typed in URL is kept", async () => {
    render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} onFork={() => {}} />);
    await typeAddress("https://github.com/o/r.git");
    tab("URL").focus();
    fireEvent.keyDown(tab("URL"), { key: "ArrowRight" });
    expect(tab("GitHub").getAttribute("aria-selected")).toBe("true");
    expect(document.activeElement).toBe(tab("GitHub"));
    expect(screen.queryByRole("textbox", { name: "GitHub address" })).toBeNull();
    fireEvent.keyDown(tab("GitHub"), { key: "ArrowLeft" });
    expect(tab("URL").getAttribute("aria-selected")).toBe("true");
    expect(document.activeElement).toBe(tab("URL"));
    expect(addressField().value).toBe("https://github.com/o/r.git");
    expect(hint().textContent).toBe("o/r on GitHub");
    // Past either end it comes round.
    fireEvent.keyDown(tab("URL"), { key: "ArrowLeft" });
    expect(tab("GitHub").getAttribute("aria-selected")).toBe("true");
    fireEvent.keyDown(tab("GitHub"), { key: "ArrowRight" });
    expect(tab("URL").getAttribute("aria-selected")).toBe("true");
  });

  test("URL has no Choose from GitHub…, even when connected with the permission", async () => {
    render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} onFork={() => {}} />);
    await flush();
    await flush();
    expect(screen.queryByRole("button", { name: "Choose from GitHub…" })).toBeNull();
  });
});

describe("the GitHub tab", () => {
  const CONNECTED = { set_up: true, connected: true, login: "octocat", key_fingerprint: null, notice: null, can_list: true };
  const repo = (owner: string, name: string, priv = false) => ({ owner, name, private: priv });
  const page = (repos: ReturnType<typeof repo>[], state: unknown = { Done: { truncated: false } }) => ({ listing: 1, repos, total: repos.length, state });
  const MINE = [repo("octocat", "app", true), repo("octocat", "dotfiles"), repo("some-org", "service")];
  const tab = (name: string) => screen.getByRole("tab", { name }) as HTMLButtonElement;
  const lines = () => screen.queryAllByTestId("github-repo");
  const line = (text: string) => lines().find((l) => l.textContent?.startsWith(text))!;
  const ghName = () => screen.getByRole("textbox", { name: "Name" }) as HTMLInputElement;
  const chosenLine = () => screen.getByTestId("github-chosen");
  const FORK_LINE = /^Fork .* on GitHub and add your fork as a remote\.$/;

  type Remote = { name: string; address: string };
  function benchWith(remotes: Remote[], active: string | null = remotes[0]?.name ?? null): Workbench {
    const refs = {
      head: { Branch: "main" },
      locals: [],
      remotes: [],
      tags: [],
      stashes: [],
      remote_names: remotes.map((r) => r.name),
      active_remote: active,
      unborn_upstream: null,
      worktrees: [],
      remote_addresses: remotes.map((r) => ({ name: r.name, address: r.address, separate_push: false, holds_secret: false })),
    } as unknown as Refs_Serialize;
    return { ...bench, refs: () => refs };
  }

  /** Opens the dialog on GitHub (the account known to be connected) and lets the list come. */
  async function openGithub(props: { b?: Workbench; taken?: string[]; onClose?: () => void; onFork?: (r: string) => void } = {}) {
    tellAccount(CONNECTED);
    render(<AddRemoteDialog bench={props.b ?? bench} taken={props.taken ?? []} onClose={props.onClose ?? (() => {})} onFork={props.onFork ?? (() => {})} />);
    await flush();
    await flush();
    await flush();
  }

  beforeEach(() => {
    commands.githubStatus.mockResolvedValue(CONNECTED);
    commands.githubReposStart.mockResolvedValue(1);
    commands.githubReposCancel.mockResolvedValue(null);
    commands.githubReposRead.mockResolvedValue(page(MINE));
    commands.githubRemoteCheck.mockImplementation((url: string) => {
      const m = /github\.com[:/]([^/]+)\/([^/]+?)(\.git)?$/.exec(url);
      return m ? Promise.resolve({ owner: m[1], repo: m[2] }) : Promise.reject(refusal(REFUSED));
    });
  });

  test.each([
    ["not set up in this build", { ...CONNECTED, set_up: false, connected: false, login: null, can_list: false }, "GitHub sign-in is not set up in this build.", null],
    ["not connected", { ...CONNECTED, connected: false, login: null, can_list: false }, "Connect to GitHub to choose from your repositories.", "Connect…"],
    ["connected but unable to list", { ...CONNECTED, can_list: false }, "GitPerseus cannot list your repositories yet.", "Connect again"],
  ])("%s: its sentence, and GitHub is asked for nothing", async (_, status, sentence, button) => {
    commands.githubStatus.mockResolvedValue(status);
    render(<AddRemoteDialog bench={benchWith([{ name: "origin", address: "https://github.com/up/app.git" }])} taken={["origin"]} onClose={() => {}} onFork={() => {}} />);
    fireEvent.click(tab("GitHub"));
    await flush();
    await flush();
    const panel = screen.getByRole("tabpanel");
    expect(within(panel).getByText(sentence)).toBeTruthy();
    if (button) expect(within(panel).getByRole("button", { name: button })).toBeTruthy();
    expect(within(panel).queryByRole("textbox", { name: "Filter repositories" })).toBeNull();
    expect(within(panel).queryByText(FORK_LINE)).toBeNull();
    expect(commands.githubReposStart).not.toHaveBeenCalled();
    expect(commands.githubRelated).not.toHaveBeenCalled();
  });

  test("not connected: Connect… opens the connect dialog; once connected the tab shows the list", async () => {
    commands.githubStatus.mockResolvedValue({ ...CONNECTED, connected: false, login: null, can_list: false });
    render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} onFork={() => {}} />);
    fireEvent.click(tab("GitHub"));
    await flush();
    await flush();
    fireEvent.click(screen.getByRole("button", { name: "Connect…" }));
    await flush();
    await flush();
    commands.githubStatus.mockResolvedValue(CONNECTED);
    fireEvent.click(screen.getByRole("button", { name: "Approved" }));
    await flush();
    await flush();
    await flush();
    expect(screen.queryByRole("dialog", { name: "Connect to GitHub" })).toBeNull();
    expect(commands.githubStatus).toHaveBeenCalledTimes(2);
    expect(lines().map((l) => l.textContent)).toEqual(["octocat/appprivate", "octocat/dotfiles", "some-org/service"]);
  });

  test("connected while the tab shows: no list until the status read again says the account can list", async () => {
    commands.githubStatus.mockResolvedValue({ ...CONNECTED, connected: false, login: null, can_list: false });
    render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} onFork={() => {}} />);
    fireEvent.click(tab("GitHub"));
    await flush();
    await flush();
    expect(screen.getByText("Connect to GitHub to choose from your repositories.")).toBeTruthy();
    // Connected (from Settings, or the connect dialog's own read of the account) without the permission to list.
    let answer = (_: unknown) => {};
    commands.githubStatus.mockImplementation(() => new Promise((r) => (answer = r)));
    act(() => tellAccount({ ...CONNECTED, can_list: false }));
    await flush();
    expect(commands.githubStatus).toHaveBeenCalledTimes(2);
    expect(commands.githubReposStart).not.toHaveBeenCalled();
    expect(screen.queryByRole("textbox", { name: "Filter repositories" })).toBeNull();
    await act(async () => answer({ ...CONNECTED, can_list: false }));
    await flush();
    expect(screen.getByText("GitPerseus cannot list your repositories yet.")).toBeTruthy();
    expect(commands.githubReposStart).not.toHaveBeenCalled();
  });

  test("two status reads answering out of order: the one started last is taken", async () => {
    // Each failed listing reads the status again.
    commands.githubReposRead.mockResolvedValue(page([], { Failed: { problem: "Network", message: "No network." } }));
    await openGithub();
    expect(commands.githubStatus).toHaveBeenCalledTimes(2);
    const answers: ((s: unknown) => void)[] = [];
    commands.githubStatus.mockImplementation(() => new Promise((r) => answers.push(r)));
    fireEvent.click(screen.getByRole("button", { name: "Refresh" }));
    await flush();
    await flush();
    expect(answers).toHaveLength(1);
    fireEvent.click(screen.getByRole("button", { name: "Refresh" }));
    await flush();
    await flush();
    expect(answers).toHaveLength(2);
    // The later read says the account cannot list; the earlier one, answering after it, said it could.
    await act(async () => answers[1]({ ...CONNECTED, can_list: false }));
    await act(async () => answers[0](CONNECTED));
    await flush();
    expect(screen.getByText("GitPerseus cannot list your repositories yet.")).toBeTruthy();
  });

  test("connected: Repository, the filter and the list; asked once, and kept while the tabs change", async () => {
    render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} onFork={() => {}} />);
    fireEvent.click(tab("GitHub"));
    await flush();
    await flush();
    await flush();
    const panel = screen.getByRole("tabpanel");
    expect(within(panel).getByText("Repository")).toBeTruthy();
    expect(within(panel).getByRole("textbox", { name: "Filter repositories" })).toBeTruthy();
    expect(lines().map((l) => l.textContent)).toEqual(["octocat/appprivate", "octocat/dotfiles", "some-org/service"]);
    // No GitHub remote: no Related group asked for.
    expect(commands.githubRelated).not.toHaveBeenCalled();
    fireEvent.click(tab("URL"));
    fireEvent.click(tab("GitHub"));
    await flush();
    expect(commands.githubReposStart).toHaveBeenCalledTimes(1);
    expect(lines()).toHaveLength(3);
  });

  test("Related first when the repository has a GitHub remote", async () => {
    commands.githubRelated.mockResolvedValue({ parent: repo("up", "app"), forks: [] });
    await openGithub({ b: benchWith([{ name: "origin", address: "https://github.com/up/app.git" }]), taken: ["origin"] });
    expect(commands.githubRelated).toHaveBeenCalledWith(REPO);
    expect(screen.getAllByTestId("github-group").map((e) => e.textContent)).toEqual(["Related"]);
    expect(lines().map((l) => l.textContent)).toEqual(["up/appparent", "octocat/appprivate", "octocat/dotfiles", "some-org/service"]);
  });

  test("nothing chosen at first: Add remote is disabled, and Enter in Name sends nothing", async () => {
    await openGithub();
    expect(lines().every((l) => l.getAttribute("aria-current") === null)).toBe(true);
    const add = screen.getByRole("button", { name: "Add remote" }) as HTMLButtonElement;
    expect(add.disabled).toBe(true);
    expect(ghName().value).toBe("origin");
    fireEvent.keyDown(ghName(), { key: "Enter" });
    fireEvent.submit(ghName().form!);
    await flush();
    expect(commands.remoteAdd).not.toHaveBeenCalled();
  });

  test("choosing a line shows it chosen; Add remote adds with the address the app builds, as a write, and closes", async () => {
    const onClose = vi.fn();
    let label: string | null = null;
    commands.remoteAdd.mockImplementation(async () => {
      label = (await import("../layout/writeGate")).writeInFlight(REPO);
      return null;
    });
    await openGithub({ onClose });
    fireEvent.click(line("octocat/app"));
    expect(line("octocat/app").getAttribute("aria-current")).toBe("true");
    expect(chosenLine().textContent).toBe("octocat/app on GitHub");
    expect(ghName().value).toBe("origin");
    const add = screen.getByRole("button", { name: "Add remote" }) as HTMLButtonElement;
    expect(add.disabled).toBe(false);
    fireEvent.click(add);
    await flush();
    await flush();
    expect(commands.remoteAdd).toHaveBeenCalledWith(REPO, "origin", "git@github.com:octocat/app.git", expect.any(String));
    expect(label).toBe("Adding remote origin");
    expect(onClose).toHaveBeenCalledTimes(1);
    await flush();
    expect(commands.fetchAddedRemote).toHaveBeenCalledWith(REPO, "origin", expect.any(String));
  });

  test("the arrow keys in the filter choose; the address form switch changes the address of the one chosen", async () => {
    commands.remoteAdd.mockResolvedValue(null);
    await openGithub();
    const filter = screen.getByRole("textbox", { name: "Filter repositories" });
    fireEvent.keyDown(filter, { key: "ArrowDown" });
    expect(chosenLine().textContent).toBe("octocat/app on GitHub");
    fireEvent.keyDown(filter, { key: "ArrowDown" });
    expect(chosenLine().textContent).toBe("octocat/dotfiles on GitHub");
    // A filter that still shows it keeps it chosen.
    fireEvent.change(filter, { target: { value: "dot" } });
    expect(chosenLine().textContent).toBe("octocat/dotfiles on GitHub");
    fireEvent.change(screen.getByRole("combobox", { name: "Address form" }), { target: { value: "HTTPS" } });
    fireEvent.click(screen.getByRole("button", { name: "Add remote" }));
    await flush();
    await flush();
    expect(commands.remoteAdd).toHaveBeenCalledWith(REPO, "origin", "https://github.com/octocat/dotfiles.git", expect.any(String));
    fireEvent.change(screen.getByRole("combobox", { name: "Address form" }), { target: { value: "SSH" } });
  });

  test("a filter that hides the chosen line drops the choice, as the picker does: Enter then adds nothing", async () => {
    commands.remoteAdd.mockResolvedValue(null);
    await openGithub();
    fireEvent.click(line("octocat/app"));
    expect((screen.getByRole("button", { name: "Add remote" }) as HTMLButtonElement).disabled).toBe(false);
    const filter = screen.getByRole("textbox", { name: "Filter repositories" });
    fireEvent.change(filter, { target: { value: "service" } });
    expect(screen.queryByTestId("github-chosen")).toBeNull();
    expect((screen.getByRole("button", { name: "Add remote" }) as HTMLButtonElement).disabled).toBe(true);
    fireEvent.keyDown(filter, { key: "Enter" });
    fireEvent.submit((filter as HTMLInputElement).form!);
    await flush();
    await flush();
    expect(commands.remoteAdd).not.toHaveBeenCalled();
    // Cleared again, nothing comes back chosen.
    fireEvent.change(filter, { target: { value: "" } });
    expect(lines().every((l) => l.getAttribute("aria-current") === null)).toBe(true);
  });

  test("Name: origin when free; else the owner's login when valid and free; else empty; a typed name is kept", async () => {
    await openGithub({ taken: ["origin"] });
    expect(ghName().value).toBe("");
    fireEvent.click(line("some-org/service"));
    expect(ghName().value).toBe("some-org");
    fireEvent.click(line("octocat/app"));
    expect(ghName().value).toBe("octocat");
    cleanup();

    await openGithub({ taken: ["origin", "Octocat"] });
    fireEvent.click(line("octocat/app"));
    expect(ghName().value).toBe("");
    fireEvent.click(line("some-org/service"));
    expect(ghName().value).toBe("some-org");
    fireEvent.change(ghName(), { target: { value: "mine" } });
    fireEvent.click(line("octocat/dotfiles"));
    expect(ghName().value).toBe("mine");
    fireEvent.change(ghName(), { target: { value: "" } });
    fireEvent.click(line("some-org/service"));
    expect(ghName().value).toBe("");
  });

  test("an owner's name that would not show as it is never fills Name, and is shown marked", async () => {
    commands.githubReposRead.mockResolvedValue(page([repo("evil\u202e", "app"), repo("bad.lock", "x")]));
    await openGithub({ taken: ["origin"] });
    fireEvent.click(lines()[0]);
    expect(ghName().value).toBe("");
    expect(chosenLine().textContent).not.toContain("\u202e");
    expect(chosenLine().textContent).toBe("evil[U+202E]/app on GitHub");
    // Not a valid remote name: left empty too.
    fireEvent.click(lines()[1]);
    expect(ghName().value).toBe("");
  });

  test.each([
    ["A remote named \"origin\" already exists.", "name"],
    ["This address cannot be added: a user name or token is not accepted in an https:// address. Git asks for it when it is needed.", "address"],
  ])("a refusal stays open and is shown under what it is about: %s", async (message, about) => {
    const onClose = vi.fn();
    commands.remoteAdd.mockRejectedValue(refusal(message));
    await openGithub({ onClose });
    fireEvent.click(line("octocat/app"));
    fireEvent.click(screen.getByRole("button", { name: "Add remote" }));
    await flush();
    await flush();
    expect(onClose).not.toHaveBeenCalled();
    expect(notices.notifyError).not.toHaveBeenCalled();
    const shown = screen.getByText(message);
    expect(shown.className).toContain("text-danger");
    if (about === "name") {
      expect(ghName().getAttribute("aria-describedby")).toBe(shown.id);
      fireEvent.change(ghName(), { target: { value: "upstream" } });
    } else {
      expect(shown).toBe(chosenLine());
      expect(ghName().getAttribute("aria-describedby")).toBeNull();
      fireEvent.click(line("octocat/dotfiles"));
    }
    expect(screen.queryByText(message)).toBeNull();
  });

  test("a choice and a typed name survive changing tab and coming back", async () => {
    await openGithub({ taken: ["origin"] });
    fireEvent.click(line("octocat/dotfiles"));
    fireEvent.change(ghName(), { target: { value: "mine" } });
    fireEvent.click(tab("URL"));
    // Hidden while URL is shown, and kept.
    expect((chosenLine().closest("[role=tabpanel]") as HTMLElement).hidden).toBe(true);
    expect(screen.queryByRole("textbox", { name: "Filter repositories" })).toBeNull();
    fireEvent.click(tab("GitHub"));
    expect(chosenLine().textContent).toBe("octocat/dotfiles on GitHub");
    expect(line("octocat/dotfiles").getAttribute("aria-current")).toBe("true");
    expect(ghName().value).toBe("mine");
  });

  test("the account disconnecting while the tab is shown: the list goes, and nothing can be added", async () => {
    await openGithub();
    fireEvent.click(line("octocat/app"));
    act(() => accountSignedOut());
    expect(screen.queryByRole("textbox", { name: "Filter repositories" })).toBeNull();
    expect(screen.getByText("Connect to GitHub to choose from your repositories.")).toBeTruthy();
    expect(commands.githubReposCancel).toHaveBeenCalledWith(1);
    expect((screen.getByRole("button", { name: "Add remote" }) as HTMLButtonElement).disabled).toBe(true);
    // Connected again: nothing is chosen from before.
    act(() => tellAccount(CONNECTED));
    await flush();
    await flush();
    expect(lines().every((l) => l.getAttribute("aria-current") === null)).toBe(true);
    expect((screen.getByRole("button", { name: "Add remote" }) as HTMLButtonElement).disabled).toBe(true);
  });

  test("GitHub refusing the listing: its sentence in the list, and the status read again", async () => {
    const message = "GitHub no longer accepts this sign-in. Connect again.";
    commands.githubReposRead.mockResolvedValue(page([], { Failed: { problem: "SignedOut", message } }));
    await openGithub();
    expect(screen.getByRole("alert").textContent).toBe(message);
    expect(commands.githubStatus).toHaveBeenCalledTimes(2);
    expect((screen.getByRole("button", { name: "Add remote" }) as HTMLButtonElement).disabled).toBe(true);
  });

  test.each([
    ["SignedOut", "GitHub no longer accepts this sign-in. Connect again.", { ...CONNECTED, connected: false, login: null, can_list: false }, "Connect to GitHub to choose from your repositories.", "Connect…"],
    ["NoPermission", "GitPerseus cannot list your repositories yet. Connect again in the GitHub section of Settings.", { ...CONNECTED, can_list: false }, "GitPerseus cannot list your repositories yet.", "Connect again"],
  ])("GitHub refusing the listing (%s): the status read again moves the tab to its sentence", async (problem, message, after, sentence, button) => {
    commands.githubReposRead.mockResolvedValue(page([], { Failed: { problem, message } }));
    commands.githubStatus.mockResolvedValueOnce(CONNECTED).mockResolvedValue(after);
    await openGithub();
    await flush();
    expect(commands.githubStatus).toHaveBeenCalledTimes(2);
    const panel = screen.getByRole("tabpanel");
    expect(within(panel).getByText(sentence)).toBeTruthy();
    expect(within(panel).getByRole("button", { name: button })).toBeTruthy();
    expect(within(panel).queryByRole("textbox", { name: "Filter repositories" })).toBeNull();
    expect((within(panel).getByRole("button", { name: "Add remote" }) as HTMLButtonElement).disabled).toBe(true);
  });

  describe("the fork box", () => {
    test("with a GitHub remote and none of the login's: the sentence names OWNER/REPO, and Fork and add remote… closes and asks for the fork dialog for that remote", async () => {
      const onClose = vi.fn();
      const onFork = vi.fn();
      await openGithub({ b: benchWith([{ name: "origin", address: "https://github.com/up/app.git" }]), taken: ["origin"], onClose, onFork });
      expect(commands.githubRemoteCheck).toHaveBeenCalledWith("https://github.com/up/app.git");
      expect(screen.getByText("Fork up/app on GitHub and add your fork as a remote.")).toBeTruthy();
      fireEvent.click(screen.getByRole("button", { name: "Fork and add remote…" }));
      expect(onClose).toHaveBeenCalledTimes(1);
      expect(onFork).toHaveBeenCalledWith("origin");
    });

    test("not shown with no GitHub remote, nor when a remote already points at the login's repository", async () => {
      await openGithub({ b: benchWith([{ name: "origin", address: "https://gitlab.com/up/app.git" }]), taken: ["origin"] });
      expect(screen.queryByText(FORK_LINE)).toBeNull();
      expect(commands.githubRemoteCheck).not.toHaveBeenCalled();
      cleanup();
      await openGithub({
        b: benchWith([
          { name: "origin", address: "https://github.com/up/app.git" },
          { name: "mine", address: "git@github.com:OctoCat/app.git" },
        ]),
        taken: ["origin", "mine"],
      });
      expect(screen.queryByText(FORK_LINE)).toBeNull();
    });

    test("for the active remote when it is on GitHub, else the first GitHub remote", async () => {
      const onFork = vi.fn();
      const remotes = [
        { name: "a", address: "https://gitlab.com/x/y.git" },
        { name: "b", address: "https://github.com/bee/app.git" },
        { name: "c", address: "https://github.com/sea/app.git" },
      ];
      await openGithub({ b: benchWith(remotes, "c"), taken: ["a", "b", "c"], onFork });
      expect(screen.getByText("Fork sea/app on GitHub and add your fork as a remote.")).toBeTruthy();
      fireEvent.click(screen.getByRole("button", { name: "Fork and add remote…" }));
      expect(onFork).toHaveBeenLastCalledWith("c");
      cleanup();
      await openGithub({ b: benchWith(remotes, "a"), taken: ["a", "b", "c"], onFork });
      expect(screen.getByText("Fork bee/app on GitHub and add your fork as a remote.")).toBeTruthy();
      fireEvent.click(screen.getByRole("button", { name: "Fork and add remote…" }));
      expect(onFork).toHaveBeenLastCalledWith("b");
    });

    test("when the remote it would be for names no repository the app can read, the next GitHub remote that does", async () => {
      const onFork = vi.fn();
      const remotes = [
        { name: "a", address: "https://github.com/only-owner" },
        { name: "b", address: "https://github.com/bee/app.git" },
      ];
      await openGithub({ b: benchWith(remotes, "a"), taken: ["a", "b"], onFork });
      expect(screen.getByText("Fork bee/app on GitHub and add your fork as a remote.")).toBeTruthy();
      fireEvent.click(screen.getByRole("button", { name: "Fork and add remote…" }));
      expect(onFork).toHaveBeenLastCalledWith("b");
    });

    test("Fork and add remote… is disabled while a write runs, and the tab says which", async () => {
      let finish = () => {};
      const onFork = vi.fn();
      await openGithub({ b: benchWith([{ name: "origin", address: "https://github.com/up/app.git" }]), taken: ["origin"], onFork });
      const fork = screen.getByRole("button", { name: "Fork and add remote…" }) as HTMLButtonElement;
      expect(fork.disabled).toBe(false);
      act(() => void runWrite(REPO, "Fetching app", () => new Promise<void>((r) => (finish = r))));
      expect(fork.disabled).toBe(true);
      expect(within(screen.getByRole("tabpanel")).getByText("Wait for “Fetching app” to finish.")).toBeTruthy();
      fireEvent.click(fork);
      expect(onFork).not.toHaveBeenCalled();
      await act(async () => finish());
      expect(fork.disabled).toBe(false);
    });

    test("names in the sentence go through oneLine", async () => {
      commands.githubRemoteCheck.mockResolvedValue({ owner: "up", repo: "app\u202e" });
      await openGithub({ b: benchWith([{ name: "origin", address: "https://github.com/up/app.git" }]), taken: ["origin"] });
      expect(screen.getByText("Fork up/app[U+202E] on GitHub and add your fork as a remote.")).toBeTruthy();
    });

    test("not shown in the URL tab, and no address asked of the core while only URL was shown", async () => {
      render(<AddRemoteDialog bench={benchWith([{ name: "origin", address: "https://github.com/up/app.git" }])} taken={["origin"]} onClose={() => {}} onFork={() => {}} />);
      await flush();
      await flush();
      expect(screen.queryByText(FORK_LINE)).toBeNull();
      expect(commands.githubRemoteCheck).not.toHaveBeenCalled();
    });
  });
});
