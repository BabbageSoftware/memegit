/**
 * Tests of the terminal's sessions (`sessions.ts`) through the panel, with a mocked core
 * and a stand-in screen: a session starts on first show only, closing a tab with a live
 * shell asks first, exit and failed starts, input order, resizes joined, and
 * acknowledgements batched, also while the panel is hidden.
 */
import { headOidFromRefs } from "../../test/headOid";
import { useEffect } from "react";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { resetViews } from "../layout/viewState";
import type { RepoInfo_Serialize as RepoInfo, SessionState_Serialize as SessionState } from "../../ipc/bindings";
import type { TerminalIo } from "./XtermHost";

const commands = await vi.hoisted(async () => ({
  // The steps store: no steps, nothing to undo; every write can be undone.
  ...(await import("../../test/steps")).stepsStandIns(),
  appVersion: vi.fn(),
  startupCheck: vi.fn(),
  sessionRestore: vi.fn(),
  repoOpenDialog: vi.fn(),
  repoOpenRecent: vi.fn(),
  repoInitDialog: vi.fn(),
  repoClose: vi.fn(),
  tabActivate: vi.fn(),
  termOpen: vi.fn(),
  termWrite: vi.fn(),
  termResize: vi.fn(),
  termClose: vi.fn(),
  termAck: vi.fn(),
  promptCurrent: vi.fn(() => Promise.resolve([])),
  shellEnvFallback: vi.fn(() => Promise.resolve(null)),
  promptHelperMissing: vi.fn(() => Promise.resolve(null)),
  // No new version of GitPerseus.
  updateCheck: vi.fn(() => Promise.resolve(null)),
  // The active tab's references, read for the header and the status bar; not answered here.
  refsList: vi.fn(() => new Promise(() => {})),
  // HEAD's id, as the references above say it (`useWorkingRow` asks for it when the tree goes clean).
  headOid: vi.fn(),
}));
vi.mock("../../ipc/bindings", () => ({
  commands,
  events: {
    stepsChanged: { listen: () => Promise.resolve(() => {}) },
    // The status bar listens for the receipt of the last Git command.
    opLogAdded: { listen: () => Promise.resolve(() => {}) },
    repoChanged: { listen: () => Promise.resolve(() => {}) },
    promptRequested: { listen: () => Promise.resolve(() => {}) },
    promptWithdrawn: { listen: () => Promise.resolve(() => {}) },
    githubSignInNeeded: { listen: () => Promise.resolve(() => {}) },
    githubSignInBlocked: { listen: () => Promise.resolve(() => {}) },
    githubSignInPushBlocked: { listen: () => Promise.resolve(() => {}) },
  },
}));

/** Every channel the interface made for a session's output. */
const channels = vi.hoisted(() => [] as { onmessage: (m: ArrayBuffer) => void }[]);
vi.mock("@tauri-apps/api/core", () => ({
  Channel: class {
    onmessage: (m: ArrayBuffer) => void = () => {};
    constructor() {
      channels.push(this);
    }
  },
}));

/**
 * Stands in for xterm.js (which needs a real browser): an 80×24 screen. Its writes
 * finish at once, unless `hold` is set: then their `done` callbacks wait in `held`.
 * `fail` makes the next write throw, as xterm.js does past its discard limit.
 */
const xterm = vi.hoisted(() => ({
  loaded: false,
  io: null as TerminalIo | null,
  written: [] as number[],
  hold: false,
  fail: false,
  held: [] as (() => void)[],
  disposeTerminal: (() => {}) as (id: number) => void,
}));
vi.mock("./XtermHost", () => {
  xterm.loaded = true;
  return {
    disposeTerminal: (id: number) => xterm.disposeTerminal(id),
    default: function FakeXterm({ io }: { io: TerminalIo }) {
      useEffect(() => {
        xterm.io = io;
        io.ready(80, 24, {
          write: (bytes, done) => {
            if (xterm.fail) {
              xterm.fail = false;
              throw new Error("write data discarded, use flow control to avoid losing data");
            }
            xterm.written.push(...bytes);
            if (xterm.hold) xterm.held.push(done);
            else done();
          },
        });
      }, [io]);
      return <div data-testid="screen" />;
    },
  };
});

// The workspace's other panes have their own tests: here only the bottom panel.
vi.mock("../layout/Workspace", async () => {
  const { BottomPanel } = await import("../layout/BottomPanel");
  return {
    Workspace: ({ repoId }: { repoId: number }) => <BottomPanel repoId={repoId} />,
  };
});

import { passArming } from "../../test/clock";
import App from "../../App";
import { resetBottomPanel } from "../layout/panelState";
import { clearNotices } from "../oplog/Notice";
import { MARKER_WAIT_MS } from "./sessions";

const tab = (id: number, name: string): RepoInfo => ({ id, name, path: `/work/${name}`, head: { Branch: "main" } });

function restoring(tabs: RepoInfo[], active = 0) {
  const s: SessionState = { tabs, active, recent: [], dropped: [], notices: [], seq: 0 };
  commands.sessionRestore.mockResolvedValue(s);
}

const toggle = () => screen.getByRole("button", { name: "Terminal" });

afterEach(() => {
  resetViews();
  cleanup();
  vi.useRealTimers();
});

commands.headOid.mockImplementation(headOidFromRefs(commands.refsList));

beforeEach(() => {
  vi.clearAllMocks();
  clearNotices();
  resetBottomPanel();
  channels.length = 0;
  xterm.written = [];
  xterm.io = null;
  xterm.disposeTerminal = vi.fn();
  xterm.hold = false;
  xterm.fail = false;
  xterm.held = [];
  commands.appVersion.mockResolvedValue("0.1.0");
  commands.startupCheck.mockResolvedValue(null);
  commands.repoClose.mockResolvedValue(null);
  commands.tabActivate.mockResolvedValue(null);
  commands.termWrite.mockResolvedValue(true);
  commands.termResize.mockResolvedValue(true);
  commands.termClose.mockResolvedValue(null);
  commands.termAck.mockResolvedValue(null);
});

const bytes = (...b: number[]) => new Uint8Array(b).buffer;

/** Renders the app with tab `id` and shows its terminal, whose session is `term`. */
async function showTerminal(id: number, term: number) {
  restoring([tab(id, `repo${id}`)]);
  commands.termOpen.mockResolvedValue(term);
  render(<App />);
  await screen.findByRole("tab", { name: `repo${id}` });
  fireEvent.click(toggle());
  await waitFor(() => expect(commands.termOpen).toHaveBeenCalledTimes(1));
  await act(async () => {}); // the session id is in
}

test("panel opens a session on first show only", async () => {
  restoring([tab(1, "alpha")]);
  commands.termOpen.mockResolvedValue(11);
  render(<App />);
  await screen.findByRole("tab", { name: "alpha" });
  expect(commands.termOpen).not.toHaveBeenCalled();
  expect(xterm.loaded).toBe(false);

  fireEvent.click(toggle());
  await screen.findByTestId("screen");
  expect(xterm.loaded).toBe(true);
  await waitFor(() => expect(commands.termOpen).toHaveBeenCalledTimes(1));
  expect(commands.termOpen).toHaveBeenCalledWith(1, 80, 24, channels[0]);

  // Output arrives as bytes and is written as bytes.
  act(() => channels[0].onmessage(bytes(104, 105)));
  expect(xterm.written).toEqual([104, 105]);

  // Hidden and shown again: the same session goes on.
  fireEvent.click(toggle());
  expect(screen.queryByTestId("screen")).toBeNull();
  fireEvent.click(toggle());
  await screen.findByTestId("screen");
  expect(commands.termOpen).toHaveBeenCalledTimes(1);
  expect(commands.termClose).not.toHaveBeenCalled();
});

test("closing the tab with a live shell asks first, then closes the session once the core closed the tab", async () => {
  restoring([tab(2, "beta"), tab(3, "gamma")]);
  commands.termOpen.mockResolvedValue(22);
  render(<App />);
  await screen.findByRole("tab", { name: "beta" });
  fireEvent.click(toggle());
  await waitFor(() => expect(commands.termOpen).toHaveBeenCalledWith(2, 80, 24, expect.anything()));
  await act(async () => {}); // the session id is in

  restoring([tab(3, "gamma")]);
  fireEvent.click(screen.getByTitle("Close beta"));
  await act(async () => {});
  expect(screen.getByRole("alertdialog").textContent).toContain("shell");
  expect(commands.repoClose).not.toHaveBeenCalled();
  passArming();
  fireEvent.click(screen.getByRole("button", { name: "Close tab" }));
  await waitFor(() => expect(commands.termClose).toHaveBeenCalledWith(22));
  expect(xterm.disposeTerminal).toHaveBeenCalledWith(2);
  expect(commands.repoClose).toHaveBeenCalledWith(2);
  expect(commands.repoClose.mock.invocationCallOrder[0]).toBeLessThan(commands.termClose.mock.invocationCallOrder[0]);
  await screen.findByRole("tab", { name: "gamma", selected: true });
});

test("a tab that leaves the session without being closed has its terminal closed", async () => {
  restoring([tab(2, "beta"), tab(3, "gamma")]);
  commands.termOpen.mockResolvedValue(23);
  render(<App />);
  await screen.findByRole("tab", { name: "beta" });
  fireEvent.click(toggle());
  await waitFor(() => expect(commands.termOpen).toHaveBeenCalledWith(2, 80, 24, expect.anything()));
  await act(async () => {}); // the session id is in

  // Another window, or the folder going, drops it from the session.
  restoring([tab(3, "gamma")]);
  fireEvent.click(screen.getByRole("tab", { name: "gamma" }));
  await screen.findByRole("tab", { name: "gamma", selected: true });
  expect(commands.repoClose).not.toHaveBeenCalled();
  expect(commands.termClose).toHaveBeenCalledWith(23);
  expect(xterm.disposeTerminal).toHaveBeenCalledWith(2);
});

test("an exited shell is reported and a new session starts only when asked", async () => {
  restoring([tab(4, "delta")]);
  commands.termOpen.mockResolvedValueOnce(41).mockResolvedValueOnce(42);
  render(<App />);
  await screen.findByRole("tab", { name: "delta" });
  fireEvent.click(toggle());
  await waitFor(() => expect(commands.termOpen).toHaveBeenCalledTimes(1));
  await act(async () => {});

  act(() => channels[0].onmessage(new ArrayBuffer(0)));
  expect(screen.getByRole("status").textContent).toBe("The shell has exited.");
  await act(async () => {});
  expect(commands.termOpen).toHaveBeenCalledTimes(1);

  fireEvent.click(screen.getByRole("button", { name: "Start a new session" }));
  await waitFor(() => expect(commands.termOpen).toHaveBeenCalledTimes(2));
  await waitFor(() => expect(screen.queryByRole("status")).toBeNull());
});

test("input made while the session starts is sent once it is open", async () => {
  restoring([tab(18, "sigma")]);
  let answer = (_id: number) => {};
  commands.termOpen.mockImplementationOnce(() => new Promise<number>((resolve) => (answer = resolve)));
  render(<App />);
  await screen.findByRole("tab", { name: "sigma" });
  fireEvent.click(toggle());
  await waitFor(() => expect(commands.termOpen).toHaveBeenCalledTimes(1));

  // Windows' pseudo console asks for the cursor position before `termOpen` answers, and
  // shows nothing until the screen replies.
  act(() => channels[0].onmessage(bytes(27, 91, 54, 110)));
  xterm.io!.input(new TextEncoder().encode("\x1b[1;1R"));
  await act(async () => {});
  expect(commands.termWrite).not.toHaveBeenCalled();

  await act(async () => answer(181));
  expect(commands.termWrite).toHaveBeenCalledTimes(1);
  expect(commands.termWrite).toHaveBeenCalledWith(181, [...new TextEncoder().encode("\x1b[1;1R")]);
});

test("after the exit marker, typing sends nothing and shows no error", async () => {
  restoring([tab(12, "iota")]);
  commands.termOpen.mockResolvedValueOnce(121);
  render(<App />);
  await screen.findByRole("tab", { name: "iota" });
  fireEvent.click(toggle());
  await waitFor(() => expect(commands.termOpen).toHaveBeenCalledTimes(1));
  await act(async () => {});

  // A keystroke in flight as the shell exits fails.
  let refuse = () => {};
  commands.termWrite.mockImplementationOnce(
    () =>
      new Promise<null>((_, reject) => {
        refuse = () => reject({ kind: "Io", message: "That terminal is no longer open.", detail: null });
      }),
  );
  const io = xterm.io!;
  io.input(new TextEncoder().encode("x"));
  act(() => channels[0].onmessage(new ArrayBuffer(0)));
  await act(async () => refuse());
  expect(screen.getByRole("status").textContent).toBe("The shell has exited.");

  io.input(new TextEncoder().encode("y"));
  await act(async () => {});
  expect(commands.termWrite).toHaveBeenCalledTimes(1);
  expect(screen.queryByRole("alert")).toBeNull();
});

test("a session the core says has ended takes no more input, without an error, until its marker", async () => {
  restoring([tab(13, "kappa")]);
  commands.termOpen.mockResolvedValueOnce(131);
  render(<App />);
  await screen.findByRole("tab", { name: "kappa" });
  fireEvent.click(toggle());
  await waitFor(() => expect(commands.termOpen).toHaveBeenCalledTimes(1));
  await act(async () => {});

  // The shell has exited; its last output and marker are still on their way.
  commands.termWrite.mockResolvedValueOnce(false);
  const io = xterm.io!;
  await act(async () => io.input(new TextEncoder().encode("a")));
  expect(screen.queryByRole("alert")).toBeNull();
  expect(screen.queryByRole("status")).toBeNull();

  await act(async () => io.input(new TextEncoder().encode("b")));
  expect(commands.termWrite).toHaveBeenCalledTimes(1);

  act(() => channels[0].onmessage(bytes(108, 97, 115, 116)));
  expect(xterm.written.slice(-4)).toEqual([108, 97, 115, 116]);
  act(() => channels[0].onmessage(new ArrayBuffer(0)));
  expect(screen.getByRole("status").textContent).toBe("The shell has exited.");
  expect(screen.queryByRole("alert")).toBeNull();
});

test("a session the core ended with no marker (its write refused) is said to have ended after a short wait (B42)", async () => {
  restoring([tab(15, "mu")]);
  commands.termOpen.mockResolvedValueOnce(151);
  render(<App />);
  await screen.findByRole("tab", { name: "mu" });
  fireEvent.click(toggle());
  await waitFor(() => expect(commands.termOpen).toHaveBeenCalledTimes(1));
  await act(async () => {});

  // The core ended the session itself: the write is refused and no marker ever comes.
  commands.termWrite.mockResolvedValueOnce(false);
  await act(async () => xterm.io!.input(new TextEncoder().encode("a")));
  expect(screen.queryByRole("status")).toBeNull();
  await act(async () => new Promise((r) => setTimeout(r, MARKER_WAIT_MS)));
  expect(screen.getByRole("status").textContent).toBe("The shell has exited.");
  expect(screen.getByRole("button", { name: "Start a new session" })).toBeTruthy();
  expect(screen.queryByRole("alert")).toBeNull();
});

test("any other failed write is reported", async () => {
  restoring([tab(14, "lambda")]);
  commands.termOpen.mockResolvedValueOnce(141);
  render(<App />);
  await screen.findByRole("tab", { name: "lambda" });
  fireEvent.click(toggle());
  await waitFor(() => expect(commands.termOpen).toHaveBeenCalledTimes(1));
  await act(async () => {});

  commands.termWrite.mockRejectedValueOnce({ kind: "Io", message: "Could not send input to the terminal.", detail: null });
  await act(async () => xterm.io!.input(new TextEncoder().encode("a")));
  expect((await screen.findByRole("alert")).textContent).toContain("Could not send input");
});

test("typed input is sent in order, one write at a time", async () => {
  restoring([tab(5, "epsilon")]);
  commands.termOpen.mockResolvedValue(51);
  render(<App />);
  await screen.findByRole("tab", { name: "epsilon" });
  fireEvent.click(toggle());
  await waitFor(() => expect(commands.termOpen).toHaveBeenCalledTimes(1));
  await act(async () => {});

  let finish = () => {};
  commands.termWrite.mockImplementationOnce(() => new Promise<boolean>((r) => (finish = () => r(true))));
  const io = xterm.io!;
  io.input(new TextEncoder().encode("a"));
  io.input(new TextEncoder().encode("b"));
  io.input(new TextEncoder().encode("c"));
  expect(commands.termWrite.mock.calls).toEqual([[51, [97]]]);
  await act(async () => finish());
  expect(commands.termWrite.mock.calls).toEqual([
    [51, [97]],
    [51, [98, 99]],
  ]);

  io.resize(100, 30);
  expect(commands.termResize).toHaveBeenCalledWith(51, 100, 30);
});

test("sizes told while a resize is on its way are joined: one at a time, ending at the last size (B268)", async () => {
  restoring([tab(16, "nu")]);
  commands.termOpen.mockResolvedValue(161);
  render(<App />);
  await screen.findByRole("tab", { name: "nu" });
  fireEvent.click(toggle());
  await waitFor(() => expect(commands.termOpen).toHaveBeenCalledTimes(1));
  await act(async () => {});
  commands.termResize.mockClear();

  let finish = () => {};
  commands.termResize.mockImplementationOnce(() => new Promise<boolean>((r) => (finish = () => r(true))));
  const io = xterm.io!;
  // A drag of the panel's edge: a new size every frame.
  for (let rows = 25; rows <= 40; rows++) io.resize(100, rows);
  expect(commands.termResize.mock.calls).toEqual([[161, 100, 25]]);
  await act(async () => finish());
  // The sizes in between are never sent; the last one is.
  expect(commands.termResize.mock.calls).toEqual([
    [161, 100, 25],
    [161, 100, 40],
  ]);
  await act(async () => {});
  expect(commands.termResize).toHaveBeenCalledTimes(2);
  // Alone, a resize goes at once.
  io.resize(90, 40);
  expect(commands.termResize).toHaveBeenLastCalledWith(161, 90, 40);
});

test("a size told while a new session starts reaches it, though the old session's resize is still on its way (B268 fix round 1)", async () => {
  restoring([tab(17, "xi")]);
  commands.termOpen.mockResolvedValueOnce(171);
  render(<App />);
  await screen.findByRole("tab", { name: "xi" });
  fireEvent.click(toggle());
  await waitFor(() => expect(commands.termOpen).toHaveBeenCalledTimes(1));
  await act(async () => {});
  commands.termResize.mockClear();
  // A resize of the first session, never answered.
  commands.termResize.mockImplementationOnce(() => new Promise<boolean>(() => {}));
  const io = xterm.io!;
  io.resize(100, 25);
  expect(commands.termResize.mock.calls).toEqual([[171, 100, 25]]);
  // Its shell exits; a new session is started, and the panel is resized while it starts.
  await act(async () => channels[channels.length - 1].onmessage(new ArrayBuffer(0)));
  let opened = (_id: number) => {};
  commands.termOpen.mockImplementationOnce(() => new Promise<number>((r) => (opened = r)));
  fireEvent.click(await screen.findByRole("button", { name: "Start a new session" }));
  await waitFor(() => expect(commands.termOpen).toHaveBeenCalledTimes(2));
  io.resize(100, 40);
  await act(async () => opened(172));
  // The new session gets the last size at once.
  expect(commands.termResize).toHaveBeenLastCalledWith(172, 100, 40);
});

test("a session that cannot start is reported, and can be tried again", async () => {
  restoring([tab(6, "zeta")]);
  commands.termOpen
    .mockRejectedValueOnce({ kind: "Io", message: "The terminal could not start the shell /bin/nope.", detail: null })
    .mockResolvedValueOnce(61);
  render(<App />);
  await screen.findByRole("tab", { name: "zeta" });
  fireEvent.click(toggle());

  expect((await screen.findByRole("alert")).textContent).toContain("could not start the shell");
  expect(screen.getByText("The terminal did not start.")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Start a new session" }));
  await waitFor(() => expect(commands.termOpen).toHaveBeenCalledTimes(2));
});

test("acknowledgements are sent as xterm finishes, coalesced", async () => {
  await showTerminal(7, 71);
  xterm.hold = true;
  act(() => {
    channels[0].onmessage(bytes(1, 2, 3));
    channels[0].onmessage(bytes(4, 5));
    channels[0].onmessage(bytes(6));
  });
  await new Promise((r) => setTimeout(r, 40));
  expect(commands.termAck).not.toHaveBeenCalled(); // nothing processed yet

  // Only what xterm.js has processed is acknowledged, so it never holds more than the
  // core lets out unacknowledged (the window).
  xterm.held.splice(0, 2).forEach((done) => done());
  await waitFor(() => expect(commands.termAck).toHaveBeenCalledTimes(1));
  expect(commands.termAck).toHaveBeenCalledWith(71, 5);
  xterm.held.splice(0).forEach((done) => done());
  await waitFor(() => expect(commands.termAck).toHaveBeenCalledTimes(2));
  expect(commands.termAck).toHaveBeenLastCalledWith(71, 1);

  // A full batch goes at once, without waiting for the timer.
  xterm.hold = false;
  act(() => channels[0].onmessage(new Uint8Array(64 * 1024).buffer));
  expect(commands.termAck).toHaveBeenCalledTimes(3);
  expect(commands.termAck).toHaveBeenLastCalledWith(71, 64 * 1024);
});

test("a hidden panel keeps acknowledging", async () => {
  await showTerminal(8, 81);
  fireEvent.click(toggle());
  expect(screen.queryByTestId("screen")).toBeNull();

  act(() => channels[0].onmessage(bytes(98, 117, 105, 108, 100)));
  expect(xterm.written).toEqual([98, 117, 105, 108, 100]);
  await waitFor(() => expect(commands.termAck).toHaveBeenCalledWith(81, 5));
});

test("a write xterm refuses is not an uncaught exception, and is acknowledged", async () => {
  await showTerminal(9, 91);
  const logged = vi.spyOn(console, "error").mockImplementation(() => {});
  xterm.fail = true;
  expect(() => channels[0].onmessage(bytes(1, 2, 3, 4))).not.toThrow();
  await waitFor(() => expect(commands.termAck).toHaveBeenCalledWith(91, 4));
  expect(logged).toHaveBeenCalledTimes(1);
  logged.mockRestore();
});
