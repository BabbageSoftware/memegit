import { useEffect } from "react";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, test, vi } from "vitest";
import type { RepoInfo, SessionState } from "../../ipc/bindings";
import type { TerminalIo } from "./XtermHost";

const commands = vi.hoisted(() => ({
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
}));
vi.mock("../../ipc/bindings", () => ({
  commands,
  events: { repoChanged: { listen: () => Promise.resolve(() => {}) } },
}));

/** Every channel the interface made for a session's output. */
const channels = vi.hoisted(() => [] as { onmessage: (m: number[]) => void }[]);
vi.mock("@tauri-apps/api/core", () => ({
  Channel: class {
    onmessage: (m: number[]) => void = () => {};
    constructor() {
      channels.push(this);
    }
  },
}));

/** Stands in for xterm.js (which needs a real browser): an 80×24 screen. */
const xterm = vi.hoisted(() => ({
  loaded: false,
  io: null as TerminalIo | null,
  written: [] as number[],
  disposeTerminal: (() => {}) as (id: number) => void,
}));
vi.mock("./XtermHost", () => {
  xterm.loaded = true;
  return {
    disposeTerminal: (id: number) => xterm.disposeTerminal(id),
    default: function FakeXterm({ io }: { io: TerminalIo }) {
      useEffect(() => {
        xterm.io = io;
        io.ready(80, 24, { write: (bytes) => xterm.written.push(...bytes) });
      }, [io]);
      return <div data-testid="screen" />;
    },
  };
});

// The workspace's other panes have their own tests: here only the bottom panel.
vi.mock("../layout/Workspace", async () => {
  const { TerminalPanel, TerminalToggle, useTerminalShown } = await import("./TerminalPanel");
  return {
    Workspace: ({ repoId }: { repoId: number }) => {
      const shown = useTerminalShown(repoId);
      return (
        <>
          {shown && <TerminalPanel repoId={repoId} />}
          <TerminalToggle repoId={repoId} />
        </>
      );
    },
  };
});

import App from "../../App";

const tab = (id: number, name: string): RepoInfo => ({ id, name, path: `/work/${name}`, head: { Branch: "main" } });

function restoring(tabs: RepoInfo[], active = 0) {
  const s: SessionState = { tabs, active, recent: [], dropped: [] };
  commands.sessionRestore.mockResolvedValue(s);
}

const toggle = () => screen.getByRole("button", { name: "Terminal" });

afterEach(cleanup);

beforeEach(() => {
  vi.clearAllMocks();
  channels.length = 0;
  xterm.written = [];
  xterm.io = null;
  xterm.disposeTerminal = vi.fn();
  commands.appVersion.mockResolvedValue("0.1.0");
  commands.startupCheck.mockResolvedValue(null);
  commands.repoClose.mockResolvedValue(null);
  commands.tabActivate.mockResolvedValue(null);
  commands.termWrite.mockResolvedValue(null);
  commands.termResize.mockResolvedValue(null);
  commands.termClose.mockResolvedValue(null);
});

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
  act(() => channels[0].onmessage([104, 105]));
  expect(xterm.written).toEqual([104, 105]);

  // Hidden and shown again: the same session goes on.
  fireEvent.click(toggle());
  expect(screen.queryByTestId("screen")).toBeNull();
  fireEvent.click(toggle());
  await screen.findByTestId("screen");
  expect(commands.termOpen).toHaveBeenCalledTimes(1);
  expect(commands.termClose).not.toHaveBeenCalled();
});

test("closing the tab closes the session", async () => {
  restoring([tab(2, "beta"), tab(3, "gamma")]);
  commands.termOpen.mockResolvedValue(22);
  render(<App />);
  await screen.findByRole("tab", { name: "beta" });
  fireEvent.click(toggle());
  await waitFor(() => expect(commands.termOpen).toHaveBeenCalledWith(2, 80, 24, expect.anything()));
  await act(async () => {}); // the session id is in

  restoring([tab(3, "gamma")]);
  fireEvent.click(screen.getByRole("button", { name: "Close beta" }));
  expect(commands.termClose).toHaveBeenCalledWith(22);
  expect(xterm.disposeTerminal).toHaveBeenCalledWith(2);
  expect(commands.repoClose).toHaveBeenCalledWith(2);
  expect(commands.termClose.mock.invocationCallOrder[0]).toBeLessThan(commands.repoClose.mock.invocationCallOrder[0]);
  await screen.findByRole("tab", { name: "gamma", selected: true });
});

test("an exited shell is reported and a new session starts only when asked", async () => {
  restoring([tab(4, "delta")]);
  commands.termOpen.mockResolvedValueOnce(41).mockResolvedValueOnce(42);
  render(<App />);
  await screen.findByRole("tab", { name: "delta" });
  fireEvent.click(toggle());
  await waitFor(() => expect(commands.termOpen).toHaveBeenCalledTimes(1));
  await act(async () => {});

  act(() => channels[0].onmessage([]));
  expect(screen.getByRole("status").textContent).toBe("The shell has exited.");
  await act(async () => {});
  expect(commands.termOpen).toHaveBeenCalledTimes(1);

  fireEvent.click(screen.getByRole("button", { name: "Start a new session" }));
  await waitFor(() => expect(commands.termOpen).toHaveBeenCalledTimes(2));
  await waitFor(() => expect(screen.queryByRole("status")).toBeNull());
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
  commands.termWrite.mockImplementationOnce(() => new Promise<null>((r) => (finish = () => r(null))));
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
