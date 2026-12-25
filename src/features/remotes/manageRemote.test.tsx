/**
 * Managing a remote: Rename, Change address (the stored-secret and sign-in-name lines, the
 * push line, `Choose from GitHub…`) and Remove (the lines from the core's look, the look sent
 * back, refusals); labels never show a name outside the rule.
 */
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeAll, beforeEach, describe, expect, test, vi } from "vitest";
import type { Refs_Serialize, RemoteLook_Serialize } from "../../ipc/bindings";

vi.mock("../../ipc/bindings", async () => (await import("../../test/bindings")).bindingsModule);
const notices = vi.hoisted(() => ({ notifyError: vi.fn() }));
vi.mock("../oplog/Notice", async (actual) => ({ ...(await actual<typeof import("../oplog/Notice")>()), notifyError: notices.notifyError }));

import { commands, resetBindings } from "../../test/bindings";
import { resetAccountForTests, tellAccount } from "../github/account";
import { runWrite, writeInFlight } from "../layout/writeGate";
import type { Workbench } from "../refs/actions";
import { RemoteFieldDialog } from "./RemoteFieldDialog";
import { activeLine, branchesLine, RemoveRemoteDialog, trackingLine } from "./RemoveRemoteDialog";

// The repository picker loads when first opened: loaded here once, so opening it takes no
// longer than a render.
beforeAll(async () => {
  await import("../github/RepoPicker");
});

const REPO = 7;
const refs = {
  head: { Branch: "main" },
  locals: [],
  remotes: [],
  tags: [],
  stashes: [],
  remote_names: ["origin", "upstream"],
  active_remote: "origin",
  unborn_upstream: null,
  worktrees: [],
  remote_addresses: [
    { name: "origin", address: "git@github.com:o/app.git", separate_push: false, holds_secret: false },
    { name: "upstream", address: "https://github.com/up/app.git", separate_push: true, holds_secret: false },
    { name: "tokened", address: "https://github.com/o/tok.git", separate_push: false, holds_secret: true },
    { name: "deployed", address: "ssh://host/o/app.git", separate_push: false, holds_secret: false, drops_user: true },
  ],
} as Refs_Serialize;
const bench: Workbench = {
  repoId: REPO,
  refs: () => refs,
  watch: () => ({ signal: new AbortController().signal, stop: () => {} }),
  openDialog: () => {},
};
const refusal = (message: string) => ({ kind: "GitFailed", message, detail: null });
const flush = () => act(async () => {});
const field = (name: string) => screen.getByRole("textbox", { name }) as HTMLInputElement;
const button = (name: string) => screen.getByRole("button", { name }) as HTMLButtonElement;

beforeEach(() => {
  resetBindings();
  resetAccountForTests();
  notices.notifyError.mockReset();
});
afterEach(async () => {
  cleanup();
  await flush();
});

describe("Rename", () => {
  test("the field is filled with the name and has the focus", () => {
    render(<RemoteFieldDialog bench={bench} name="upstream" what="Rename" onClose={() => {}} />);
    expect(screen.getByRole("dialog", { name: "Rename the remote upstream" })).toBeTruthy();
    expect(field("Name").value).toBe("upstream");
    expect(document.activeElement).toBe(field("Name"));
  });

  test("renames as a write labelled with both names; success closes", async () => {
    const onClose = vi.fn();
    let label: string | null = null;
    commands.remoteRename.mockImplementation(async () => {
      label = writeInFlight(REPO);
      return null;
    });
    render(<RemoteFieldDialog bench={bench} name="upstream" what="Rename" onClose={onClose} />);
    fireEvent.change(field("Name"), { target: { value: " up " } });
    fireEvent.click(button("Rename remote"));
    await flush();
    await flush();
    expect(commands.remoteRename).toHaveBeenCalledExactlyOnceWith(REPO, "upstream", "up", expect.any(String));
    expect(label).toBe("Renaming remote upstream to up");
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(notices.notifyError).not.toHaveBeenCalled();
  });

  test.each(["The name is unchanged.", 'A remote named "origin" already exists.'])("the core's refusal %s is shown under the field; the dialog stays", async (message) => {
    const onClose = vi.fn();
    commands.remoteRename.mockRejectedValue(refusal(message));
    render(<RemoteFieldDialog bench={bench} name="upstream" what="Rename" onClose={onClose} />);
    fireEvent.change(field("Name"), { target: { value: "origin" } });
    fireEvent.click(button("Rename remote"));
    await flush();
    await flush();
    const under = document.getElementById(field("Name").getAttribute("aria-describedby")!)!;
    expect(under.textContent).toBe(message);
    expect(under.className).toContain("text-danger");
    expect(under.classList).toContain("select-text");
    expect(onClose).not.toHaveBeenCalled();
    expect(notices.notifyError).not.toHaveBeenCalled();
    // Typing takes it away.
    fireEvent.change(field("Name"), { target: { value: "other" } });
    expect(screen.queryByText(message)).toBeNull();
  });

  test("a failure that is not a refusal is the usual notice, and the dialog stays", async () => {
    const onClose = vi.fn();
    const error = { kind: "GitFailed", message: "git remote rename failed", detail: "x", log_entry: 4 };
    commands.remoteRename.mockRejectedValue(error);
    render(<RemoteFieldDialog bench={bench} name="upstream" what="Rename" onClose={onClose} />);
    fireEvent.change(field("Name"), { target: { value: "up" } });
    fireEvent.click(button("Rename remote"));
    await flush();
    await flush();
    expect(notices.notifyError).toHaveBeenCalledTimes(1);
    expect(onClose).not.toHaveBeenCalled();
  });

  test("a label never shows a name outside letters, digits, \".\", \"_\" and \"-\"", async () => {
    const labels: (string | null)[] = [];
    commands.remoteRename.mockImplementation(async () => {
      labels.push(writeInFlight(REPO));
      return null;
    });
    render(<RemoteFieldDialog bench={bench} name="upstream" what="Rename" onClose={() => {}} />);
    fireEvent.change(field("Name"), { target: { value: "https://tok@x" } });
    fireEvent.click(button("Rename remote"));
    await flush();
    await flush();
    expect(labels).toEqual(["Renaming remote upstream"]);
  });

  test("while another write runs, it says which and cannot be sent", async () => {
    let finish!: () => void;
    runWrite(REPO, "Pushing main", () => new Promise<void>((r) => (finish = r)));
    render(<RemoteFieldDialog bench={bench} name="upstream" what="Rename" onClose={() => {}} />);
    expect(button("Rename remote").disabled).toBe(true);
    expect(screen.getByText("Wait for “Pushing main” to finish.")).toBeTruthy();
    await act(async () => finish());
    expect(button("Rename remote").disabled).toBe(false);
  });
});

describe("Change address", () => {
  test("the field is filled with the address the core gives; no push line for one address", () => {
    render(<RemoteFieldDialog bench={bench} name="origin" what="Address" onClose={() => {}} />);
    expect(screen.getByRole("dialog", { name: "Change the address of origin" })).toBeTruthy();
    expect(field("GitHub address").value).toBe("git@github.com:o/app.git");
    expect(screen.queryByText(/pushes to a different address/)).toBeNull();
  });

  test("a stored address that holds a password says, above the buttons, that saving removes it", () => {
    const SAID = "The stored address holds a password. Saving removes it, and this cannot be undone.";
    render(<RemoteFieldDialog bench={bench} name="tokened" what="Address" onClose={() => {}} />);
    expect(field("GitHub address").value).toBe("https://github.com/o/tok.git");
    const line = screen.getByText(SAID);
    // Above the buttons: it comes before Cancel in the dialog.
    expect(line.compareDocumentPosition(button("Cancel")) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    cleanup();
    render(<RemoteFieldDialog bench={bench} name="origin" what="Address" onClose={() => {}} />);
    expect(screen.queryByText(SAID)).toBeNull();
    cleanup();
    // Not in the rename dialog.
    render(<RemoteFieldDialog bench={bench} name="tokened" what="Rename" onClose={() => {}} />);
    expect(screen.queryByText(SAID)).toBeNull();
  });

  test("a stored address whose sign-in name the field leaves out says, above the buttons, that saving drops it (B179)", () => {
    const SAID = "The stored address has a sign-in name that is not shown here. Saving drops it.";
    render(<RemoteFieldDialog bench={bench} name="deployed" what="Address" onClose={() => {}} />);
    const line = screen.getByText(SAID);
    expect(line.compareDocumentPosition(button("Cancel")) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
    cleanup();
    render(<RemoteFieldDialog bench={bench} name="origin" what="Address" onClose={() => {}} />);
    expect(screen.queryByText(SAID)).toBeNull();
    cleanup();
    render(<RemoteFieldDialog bench={bench} name="deployed" what="Rename" onClose={() => {}} />);
    expect(screen.queryByText(SAID)).toBeNull();
  });

  test("the password warning follows the stored address as each references read gives it, not only as it was at open (B179)", async () => {
    const SAID = "The stored address holds a password. Saving removes it, and this cannot be undone.";
    const watchers: ((r: Refs_Serialize) => boolean)[] = [];
    const live: Workbench = {
      ...bench,
      watch: (still) => {
        watchers.push(still);
        return { signal: new AbortController().signal, stop: () => watchers.splice(watchers.indexOf(still), 1) };
      },
    };
    const read = (holds: boolean) =>
      act(() => {
        const now = { ...refs, remote_addresses: refs.remote_addresses!.map((a) => (a.name === "origin" ? { ...a, holds_secret: holds } : a)) };
        for (const w of [...watchers]) w(now);
      });
    const { unmount } = render(<RemoteFieldDialog bench={live} name="origin" what="Address" onClose={() => {}} />);
    expect(screen.queryByText(SAID)).toBeNull();
    // A token written into the stored address from a terminal while the dialog is open.
    read(true);
    expect(screen.getByText(SAID)).toBeTruthy();
    // Taken out again: the warning goes; the field the person may have typed in is kept.
    fireEvent.change(field("GitHub address"), { target: { value: "git@github.com:o/typed.git" } });
    read(false);
    expect(screen.queryByText(SAID)).toBeNull();
    expect(field("GitHub address").value).toBe("git@github.com:o/typed.git");
    unmount();
    // Nothing is left listening once the dialog closes.
    expect(watchers).toEqual([]);
  });

  test("a separate push address is said in one line", () => {
    render(<RemoteFieldDialog bench={bench} name="upstream" what="Address" onClose={() => {}} />);
    expect(screen.getByText("upstream pushes to a different address. It is not changed.")).toBeTruthy();
  });

  test("sends the trimmed address as a write; success closes", async () => {
    const onClose = vi.fn();
    let label: string | null = null;
    commands.remoteSetAddress.mockImplementation(async () => {
      label = writeInFlight(REPO);
      return null;
    });
    render(<RemoteFieldDialog bench={bench} name="origin" what="Address" onClose={onClose} />);
    fireEvent.change(field("GitHub address"), { target: { value: " https://github.com/o/new.git " } });
    fireEvent.click(button("Change address"));
    await flush();
    await flush();
    expect(commands.remoteSetAddress).toHaveBeenCalledExactlyOnceWith(REPO, "origin", "https://github.com/o/new.git", expect.any(String));
    expect(label).toBe("Changing the address of origin");
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  test("the parser's refusal is shown under the field", async () => {
    const message = "This address cannot be added: only addresses on github.com can be added for now.";
    commands.remoteSetAddress.mockRejectedValue(refusal(message));
    render(<RemoteFieldDialog bench={bench} name="origin" what="Address" onClose={() => {}} />);
    fireEvent.change(field("GitHub address"), { target: { value: "https://gitlab.com/o/r" } });
    fireEvent.click(button("Change address"));
    await flush();
    await flush();
    expect(document.getElementById(field("GitHub address").getAttribute("aria-describedby")!)!.textContent).toBe(message);
    expect(notices.notifyError).not.toHaveBeenCalled();
  });
});

describe("Remove", () => {
  const look = (over: Partial<RemoteLook_Serialize> = {}): RemoteLook_Serialize => ({
    branches: 4,
    tracking: ["main", "feature/login"],
    active: false,
    next_active: null,
    undoable: true,
    digest: "2:abc",
    ...over,
  });

  test("the lines, singular and plural", () => {
    expect(branchesLine(4)).toBe("Its 4 branches leave the list. Nothing on the server is touched.");
    expect(branchesLine(1)).toBe("Its 1 branch leaves the list. Nothing on the server is touched.");
    expect(branchesLine(0)).toBe("It has no branches in the list. Nothing on the server is touched.");
    expect(trackingLine([])).toBeNull();
    expect(trackingLine(["main"])).toBe("1 local branch loses its upstream: main.");
    expect(trackingLine(["main", "feature/login"])).toBe("2 local branches lose their upstream: main, feature/login.");
    expect(trackingLine(["a", "b", "c", "d", "e", "f", "g", "h"])).toBe("8 local branches lose their upstream: a, b, c, d, e and 3 more.");
    expect(trackingLine(["a\nb"])).toBe("1 local branch loses its upstream: a[U+000A]b.");
    expect(activeLine({ active: false, next_active: null })).toBeNull();
    expect(activeLine({ active: true, next_active: "origin" })).toBe("origin becomes the active remote.");
    expect(activeLine({ active: true, next_active: null })).toBe("No remote is left. Push, Pull and Fetch will have nowhere to go.");
  });

  test("says what goes from the core's look; Cancel has the focus; Remove remote is the danger button", async () => {
    commands.remoteLook.mockResolvedValue(look());
    render(<RemoveRemoteDialog bench={bench} name="upstream" onClose={() => {}} />);
    const dialog = screen.getByRole("alertdialog", { name: "Remove the remote upstream?" });
    expect(button("Remove remote").disabled).toBe(true);
    await flush();
    expect(commands.remoteLook).toHaveBeenCalledExactlyOnceWith(REPO, "upstream");
    expect([...dialog.querySelectorAll(`#${CSS.escape(dialog.getAttribute("aria-describedby")!)} p`)].map((p) => p.textContent)).toEqual([
      "Its 4 branches leave the list. Nothing on the server is touched.",
      "2 local branches lose their upstream: main, feature/login.",
      "An undo puts its branches back, but not their reflogs.",
    ]);
    expect(document.getElementById(dialog.getAttribute("aria-describedby")!)!.classList).toContain("select-text");
    expect(document.activeElement).toBe(button("Cancel"));
    expect(button("Remove remote").className).toContain("text-danger");
    expect(button("Remove remote").type).toBe("button");
  });

  test("a removal that cannot be undone says so as its last line before the buttons", async () => {
    commands.remoteLook.mockResolvedValue(look({ undoable: false, active: true, next_active: "origin" }));
    render(<RemoveRemoteDialog bench={bench} name="upstream" onClose={() => {}} />);
    await flush();
    const dialog = screen.getByRole("alertdialog", { name: "Remove the remote upstream?" });
    const said = [...dialog.querySelectorAll(`#${CSS.escape(dialog.getAttribute("aria-describedby")!)} p`)].map((p) => p.textContent);
    expect(said.at(-1)).toBe("This cannot be undone.");
    expect(screen.getByText("This cannot be undone.").className).toContain("text-danger");
    cleanup();
    commands.remoteLook.mockResolvedValue(look());
    render(<RemoveRemoteDialog bench={bench} name="upstream" onClose={() => {}} />);
    await flush();
    expect(screen.queryByText("This cannot be undone.")).toBeNull();
  });

  test("the reflogs line: only with branches and when it can be undone (B178)", async () => {
    const REFLOGS = "An undo puts its branches back, but not their reflogs.";
    for (const [over, shown] of [
      [{}, true],
      [{ branches: 0 }, false],
      [{ undoable: false }, false],
    ] as const) {
      commands.remoteLook.mockResolvedValue(look(over));
      render(<RemoveRemoteDialog bench={bench} name="upstream" onClose={() => {}} />);
      await flush();
      expect(screen.queryByText(REFLOGS) !== null).toBe(shown);
      cleanup();
    }
  });

  test("a remote remote.pushDefault names: the dialog says Git removes that setting with it (B178)", async () => {
    const PUSH_DEFAULT = "Pushes go to this remote by default (remote.pushDefault). Git removes that setting with it.";
    for (const [over, shown] of [
      [{ push_default: true }, true],
      [{ push_default: false }, false],
      [{}, false],
    ] as const) {
      commands.remoteLook.mockResolvedValue(look(over));
      render(<RemoveRemoteDialog bench={bench} name="upstream" onClose={() => {}} />);
      await flush();
      expect(screen.queryByText(PUSH_DEFAULT) !== null).toBe(shown);
      cleanup();
    }
  });

  test("the active remote's removal names the next one, or says none is left", async () => {
    commands.remoteLook.mockResolvedValue(look({ active: true, next_active: "origin", tracking: [] }));
    render(<RemoveRemoteDialog bench={bench} name="upstream" onClose={() => {}} />);
    await flush();
    expect(screen.getByText("origin becomes the active remote.")).toBeTruthy();
    expect(screen.queryByText(/lose their upstream/)).toBeNull();
    cleanup();
    commands.remoteLook.mockResolvedValue(look({ active: true, next_active: null }));
    render(<RemoveRemoteDialog bench={bench} name="upstream" onClose={() => {}} />);
    await flush();
    expect(screen.getByText("No remote is left. Push, Pull and Fetch will have nowhere to go.")).toBeTruthy();
  });

  test("pressing it removes with the look it showed, as a write, and closes", async () => {
    const onClose = vi.fn();
    const seen = look();
    let label: string | null = null;
    commands.remoteLook.mockResolvedValue(seen);
    commands.remoteRemove.mockImplementation(async () => {
      label = writeInFlight(REPO);
      return null;
    });
    render(<RemoveRemoteDialog bench={bench} name="upstream" onClose={onClose} />);
    await flush();
    fireEvent.click(button("Remove remote"));
    await flush();
    await flush();
    expect(commands.remoteRemove).toHaveBeenCalledExactlyOnceWith(REPO, "upstream", seen, expect.any(String));
    expect(label).toBe("Removing remote upstream");
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  test("the core's refusal of an out-of-date look is the usual notice, and the dialog closes", async () => {
    const onClose = vi.fn();
    const STALE = "The remote changed since you confirmed. Open the dialog again.";
    commands.remoteLook.mockResolvedValue(look());
    commands.remoteRemove.mockRejectedValue(refusal(STALE));
    render(<RemoveRemoteDialog bench={bench} name="upstream" onClose={onClose} />);
    await flush();
    fireEvent.click(button("Remove remote"));
    await flush();
    await flush();
    expect(notices.notifyError).toHaveBeenCalledTimes(1);
    expect(notices.notifyError.mock.calls[0][0]).toMatchObject({ message: STALE });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  test("a look that fails is the usual notice, and the dialog closes", async () => {
    const onClose = vi.fn();
    commands.remoteLook.mockRejectedValue({ kind: "Io", message: "Could not read the remote branches.", detail: null });
    render(<RemoveRemoteDialog bench={bench} name="upstream" onClose={onClose} />);
    await flush();
    expect(notices.notifyError).toHaveBeenCalledTimes(1);
    expect(onClose).toHaveBeenCalledTimes(1);
  });
});

describe("Choose from GitHub… in Change address", () => {
  const CONNECTED = { set_up: true, connected: true, login: "octocat", key_fingerprint: null, notice: null, can_list: true };
  beforeEach(() => {
    commands.githubStatus.mockResolvedValue(CONNECTED);
    // The button follows the account already known: the dialog reads nothing when it opens.
    tellAccount(CONNECTED);
    commands.githubReposStart.mockResolvedValue(1);
    commands.githubReposRead.mockResolvedValue({
      listing: 1,
      repos: [{ owner: "octocat", name: "app", private: false }],
      total: 1,
      state: { Done: { truncated: false } },
    });
  });

  test("picking only fills the field; the stored-password line stays", async () => {
    render(<RemoteFieldDialog bench={bench} name="tokened" what="Address" onClose={() => {}} />);
    await flush();
    fireEvent.click(button("Choose from GitHub…"));
    await flush();
    await flush();
    fireEvent.doubleClick(screen.getByTestId("github-repo"));
    await flush();
    expect(field("GitHub address").value).toBe("git@github.com:octocat/app.git");
    expect(screen.getByText("The stored address holds a password. Saving removes it, and this cannot be undone.")).toBeTruthy();
    expect(commands.remoteSetAddress).not.toHaveBeenCalled();
  });

  test("Rename has no such button", async () => {
    render(<RemoteFieldDialog bench={bench} name="origin" what="Rename" onClose={() => {}} />);
    await flush();
    expect(screen.queryByRole("button", { name: "Choose from GitHub…" })).toBeNull();
  });
});
