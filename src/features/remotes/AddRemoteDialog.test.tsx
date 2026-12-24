import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, describe, expect, test, vi } from "vitest";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);
const notices = vi.hoisted(() => ({ notifyError: vi.fn() }));
vi.mock("../oplog/Notice", async (actual) => ({ ...(await actual<typeof import("../oplog/Notice")>()), notifyError: notices.notifyError }));

import { commands, resetBindings } from "../../test/bindings";
import { runWrite } from "../layout/writeGate";
import type { Workbench } from "../refs/actions";
import { AddRemoteDialog } from "./AddRemoteDialog";

// The repository picker loads when first opened: loaded here once, so opening it takes no
// longer than a render.
beforeAll(async () => {
  await import("../github/RepoPicker");
});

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
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} />);
  expect(screen.getByRole("dialog", { name: "Add a remote" })).toBeTruthy();
  expect(nameField().value).toBe("origin");
  expect(addressField().value).toBe("");
  expect(addressField().placeholder).toBe("https://github.com/owner/repository.git");
  expect(document.activeElement).toBe(addressField());
  expect(screen.getByRole("button", { name: "Cancel" })).toBeTruthy();
});

test("Name is empty, with focus in it, when origin is taken", () => {
  render(<AddRemoteDialog bench={bench} taken={["origin"]} onClose={() => {}} />);
  expect(nameField().value).toBe("");
  expect(document.activeElement).toBe(nameField());
});

test("the hint: empty, then accepted, then refused in the danger colour", async () => {
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} />);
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
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} />);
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
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} />);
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
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} />);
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
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={onClose} />);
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

test("the write's label names the remote only when the name is letters, digits, \".\", \"_\" and \"-\"", async () => {
  const labels: (string | null)[] = [];
  commands.remoteAdd.mockImplementation(async () => {
    labels.push((await import("../layout/writeGate")).writeInFlight(REPO));
    return null;
  });
  const names = ["my-fork.2_x", "a".repeat(255), "a".repeat(256), "a b", "é"];
  for (const name of names) {
    render(<AddRemoteDialog bench={bench} taken={["origin"]} onClose={() => {}} />);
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
    render(<AddRemoteDialog bench={bench} taken={["origin"]} onClose={() => {}} />);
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
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={onClose} />);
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
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={onClose} />);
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
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={onClose} />);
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
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} />);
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
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={onClose} />);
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

test("a remembered Enter is dropped when the address changes, and when the answer is a refusal, which is shown", async () => {
  const answers = heldChecks();
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} />);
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
  render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} />);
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

describe("Choose from GitHub…", () => {
  const CONNECTED = { set_up: true, connected: true, login: "octocat", key_fingerprint: null, notice: null, can_list: true };
  const listed = { listing: 1, repos: [{ owner: "octocat", name: "app", private: true }], total: 1, state: { Done: { truncated: false } } };

  async function pickApp() {
    fireEvent.click(screen.getByRole("button", { name: "Choose from GitHub…" }));
    await flush();
    await flush();
    fireEvent.doubleClick(screen.getByTestId("github-repo"));
    await act(async () => vi.advanceTimersByTime(150));
    await flush();
  }

  beforeEach(() => {
    commands.githubStatus.mockResolvedValue(CONNECTED);
    commands.githubReposStart.mockResolvedValue(1);
    commands.githubReposRead.mockResolvedValue(listed);
  });

  test("not shown unless connected with the permission", async () => {
    commands.githubStatus.mockResolvedValue({ ...CONNECTED, can_list: false });
    render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} />);
    await flush();
    expect(screen.queryByRole("button", { name: "Choose from GitHub…" })).toBeNull();
  });

  test("picking fills the address as typing would, and nothing else runs", async () => {
    render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} />);
    await flush();
    await pickApp();
    expect(addressField().value).toBe("git@github.com:octocat/app.git");
    expect(nameField().value).toBe("origin");
    expect(commands.githubRemoteCheck).toHaveBeenLastCalledWith("git@github.com:octocat/app.git");
    expect(commands.remoteAdd).not.toHaveBeenCalled();
    expect(screen.getByRole("dialog", { name: "Add a remote" })).toBeTruthy();
  });

  test("Enter in the picker picks and never reaches Add remote beneath it", async () => {
    render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} />);
    await flush();
    // The address typed is the one the pick gives, and its check has not answered yet:
    // an Enter reaching the dialog would be remembered and sent once it does.
    commands.githubRemoteCheck.mockResolvedValue({ owner: "octocat", repo: "app" });
    fireEvent.change(addressField(), { target: { value: "git@github.com:octocat/app.git" } });
    fireEvent.click(screen.getByRole("button", { name: "Choose from GitHub…" }));
    await flush();
    await flush();
    fireEvent.keyDown(screen.getByRole("textbox", { name: "Filter repositories" }), { key: "Enter" });
    await flush();
    expect(screen.queryByRole("dialog", { name: "Choose a repository" })).toBeNull();
    await act(async () => vi.advanceTimersByTime(150));
    await flush();
    await flush();
    expect(addressField().value).toBe("git@github.com:octocat/app.git");
    expect(commands.remoteAdd).not.toHaveBeenCalled();
    expect(screen.getByRole("dialog", { name: "Add a remote" })).toBeTruthy();
  });

  test("Escape closes only the picker", async () => {
    render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} />);
    await flush();
    fireEvent.click(screen.getByRole("button", { name: "Choose from GitHub…" }));
    await flush();
    await flush();
    fireEvent.keyDown(screen.getByRole("textbox", { name: "Filter repositories" }), { key: "Escape" });
    await flush();
    expect(screen.queryByRole("dialog", { name: "Choose a repository" })).toBeNull();
    expect(screen.getByRole("dialog", { name: "Add a remote" })).toBeTruthy();
    expect(commands.githubReposCancel).toHaveBeenCalledWith(1);
  });

  test("an empty name is filled by the rule for a new remote: origin when it is free", async () => {
    render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} />);
    await flush();
    fireEvent.change(nameField(), { target: { value: "" } });
    await pickApp();
    expect(nameField().value).toBe("origin");

    cleanup();
    render(<AddRemoteDialog bench={bench} taken={["origin"]} onClose={() => {}} />);
    await flush();
    await pickApp();
    expect(nameField().value).toBe("");

    cleanup();
    render(<AddRemoteDialog bench={bench} taken={[]} onClose={() => {}} />);
    await flush();
    fireEvent.change(nameField(), { target: { value: "mine" } });
    await pickApp();
    expect(nameField().value).toBe("mine");
  });
});
