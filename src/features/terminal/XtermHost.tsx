/**
 * The terminal's screen: xterm.js. This is the only file that imports xterm.js; it is
 * loaded through `xtermChunk.ts` the first time the terminal panel is shown.
 *
 * Each tab has one xterm.js instance, kept here while the tab is open, so hiding the
 * panel or switching tabs keeps its scrollback ({@link SCROLLBACK} lines), and keeps it
 * processing output: xterm.js parses writes on timers, not animation frames, so a
 * hidden terminal still finishes its writes and they are acknowledged. Output is
 * written as bytes (xterm.js decodes UTF-8 across chunk boundaries) and drawn by
 * xterm.js as text; nothing from the terminal becomes HTML, and links it prints
 * (OSC 8) open nothing.
 *
 * Keyboard (`keys.ts` says which key does what on each system): while the terminal has
 * focus, a key goes to xterm.js and on to the shell (Ctrl-C, Escape, Tab, arrows included)
 * and stops at the screen's element, so no shortcut of the app that listens as it bubbles
 * sees it; listeners in the capture phase still do. The leave key (⌘ Esc on macOS,
 * Ctrl+Shift+E elsewhere) and the palette's key (⌘K; Ctrl+Shift+K) are held back from
 * xterm.js and never reach the shell: the first focuses the terminal's panel, the second
 * goes on to the window. On macOS every other ⌘ key goes to xterm.js and on to the
 * window. For most of them (⌘ with a letter, a digit or an arrow) xterm.js sends nothing;
 * ⌘ Backspace, ⌘ Return, and ⌘ with Delete, Home, End or a function key, among others,
 * still send bytes to the shell. Text pasted with ⌘V reaches the shell as input. On
 * Windows and Linux Ctrl+Shift+C copies the selection, and Ctrl+Shift+V and Shift+Insert
 * paste the clipboard's text as input; the web engine's own paste is cancelled.
 */
import { useEffect, useRef } from "react";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal, type ITheme } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import type { RepoId } from "../../ipc/bindings";
import { copyText, readClipboard } from "../clipboard/copy";
import { reachesWindow, terminalKey } from "./keys";
import type { Sink } from "./sessions";

/** Lines kept above the screen, per tab: about 12 bytes a cell, so ~3 MB at 120 columns. */
export const SCROLLBACK = 2000;

/** What the screen tells its session. */
export type TerminalIo = {
  /** The screen is laid out at `cols` × `rows`; output goes to `sink`. */
  ready: (cols: number, rows: number, sink: Sink) => void;
  /** Bytes for the shell: typed keys and pastes as UTF-8, mouse reports, and xterm.js's replies to the program's own queries. */
  input: (bytes: Uint8Array) => void;
  /** The screen now has `cols` × `rows` (the panel was resized). */
  resize: (cols: number, rows: number) => void;
  /** The leave key was pressed: move focus out of the terminal. */
  leave: () => void;
};

/** One tab's screen, kept while the tab is open: the instance, its fit add-on, its element, whether it was opened, and the session callbacks it uses now. */
type Live = {
  term: Terminal;
  fit: FitAddon;
  element: HTMLDivElement;
  opened: boolean;
  io: TerminalIo;
};

/** Each open tab's screen. */
const live = new Map<RepoId, Live>();
/** Re-themes every screen when `data-theme` changes; made with the first screen. */
let themeWatch: MutationObserver | null = null;

/** The value of CSS variable `name` on the document element. */
function cssVar(name: string): string {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
}

/** The app's theme tokens as terminal colours; light and dark follow the system. */
function theme(): ITheme {
  const dark = document.documentElement.dataset.theme === "dark";
  const lane = (n: number) => cssVar(`--mg-lane-${n}`);
  const [red, green, yellow, blue, magenta, cyan] = [lane(5), lane(6), lane(3), lane(4), lane(2), lane(1)];
  return {
    background: cssVar("--mg-bg"),
    foreground: cssVar("--mg-fg"),
    cursor: cssVar("--mg-accent"),
    cursorAccent: cssVar("--mg-bg"),
    selectionBackground: cssVar("--mg-selection"),
    black: dark ? cssVar("--mg-border") : cssVar("--mg-fg"),
    brightBlack: cssVar("--mg-fg-muted"),
    white: dark ? cssVar("--mg-fg-muted") : cssVar("--mg-border"),
    brightWhite: dark ? cssVar("--mg-fg") : cssVar("--mg-surface"),
    red,
    green,
    yellow,
    blue,
    magenta,
    cyan,
    brightRed: red,
    brightGreen: green,
    brightYellow: yellow,
    brightBlue: blue,
    brightMagenta: magenta,
    brightCyan: cyan,
  };
}

/**
 * Makes tab `repoId`'s screen. Keys go to xterm.js and on to `io.input`, except the leave
 * key (`io.leave`), the palette's key (left to the window) and, on Windows and Linux, the
 * copy and paste keys; a keydown that `reachesWindow` does not pass stops at the screen's
 * element, so the app's shortcuts that listen as it bubbles do not see it.
 */
function create(repoId: RepoId, io: TerminalIo): Live {
  const term = new Terminal({
    scrollback: SCROLLBACK,
    fontFamily: cssVar("--mg-font-mono") || "monospace",
    fontSize: 12,
    theme: theme(),
    // OSC 8 links open nothing: no link leaves the terminal.
    linkHandler: { activate: () => {} },
  });
  const fit = new FitAddon();
  term.loadAddon(fit);
  const element = document.createElement("div");
  element.className = "h-full w-full";
  const entry: Live = { term, fit, element, opened: false, io };
  const encoder = new TextEncoder();
  term.onData((data) => entry.io.input(encoder.encode(data)));
  // Mouse reports in legacy modes: one byte per character.
  term.onBinary((data) => entry.io.input(Uint8Array.from(data, (c) => c.charCodeAt(0) & 0xff)));
  term.onResize(({ cols, rows }) => entry.io.resize(cols, rows));
  term.attachCustomKeyEventHandler((e) => {
    const what = terminalKey(e);
    // The palette's key is the window's: the shell never receives it.
    if (what === "shell" || what === "palette") return what === "shell";
    const down = e.type === "keydown";
    // Off macOS the web engine's own action for the chord (a paste, among others) is cancelled.
    if (down && what !== "leave") e.preventDefault();
    if (down && what === "leave") entry.io.leave();
    if (down && what === "copy") {
      const selected = term.getSelection();
      if (selected !== "") void copyText(selected);
    }
    if (down && what === "paste") {
      void readClipboard().then((text) => {
        if (text !== null) term.paste(text);
      });
    }
    return false;
  });
  // Keys typed in the terminal are the shell's: they never reach the app's shortcuts.
  element.addEventListener("keydown", (e) => {
    if (!reachesWindow(e)) e.stopPropagation();
  });
  themeWatch ??= watchTheme();
  live.set(repoId, entry);
  return entry;
}

/** Watches the document's `data-theme` and gives every screen the theme's colours. */
function watchTheme(): MutationObserver {
  const observer = new MutationObserver(() => {
    for (const t of live.values()) t.term.options.theme = theme();
  });
  observer.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
  return observer;
}

/** Fits the screen to its panel, when the panel is on screen. */
function fitNow(t: Live) {
  if (t.element.isConnected && t.element.clientWidth > 0 && t.element.clientHeight > 0) t.fit.fit();
}

/** Frees tab `repoId`'s instance and its scrollback (the tab closed). */
export function disposeTerminal(repoId: RepoId): void {
  const t = live.get(repoId);
  if (!t) return;
  live.delete(repoId);
  t.term.dispose();
  t.element.remove();
}

/** `repoId`: the tab whose screen is shown; `io`: its session's callbacks. */
type Props = { repoId: RepoId; io: TerminalIo };

/**
 * Shows tab `repoId`'s screen in the panel, making it the first time, reports it ready to
 * its session, fits it to the panel as the panel resizes, and focuses it when it was shown
 * from its toggle or nothing had focus. Unmounted, the screen is detached and kept.
 */
export default function XtermHost({ repoId, io }: Props) {
  const host = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const container = host.current;
    if (!container) return;
    const t = live.get(repoId) ?? create(repoId, io);
    t.io = io;
    container.appendChild(t.element);
    if (!t.opened) {
      t.term.open(t.element);
      t.opened = true;
    }
    fitNow(t);
    io.ready(t.term.cols, t.term.rows, { write: (bytes, done) => t.term.write(bytes, done) });
    // Shown from its toggle (or nothing else has focus): type straight away.
    const active = document.activeElement;
    if (!active || active === document.body || active.hasAttribute("data-terminal-toggle")) t.term.focus();
    let frame = 0;
    const observer = new ResizeObserver(() => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => fitNow(t));
    });
    observer.observe(container);
    return () => {
      observer.disconnect();
      cancelAnimationFrame(frame);
      t.element.remove();
    };
  }, [repoId, io]);

  return <div ref={host} className="min-h-0 flex-1 overflow-hidden px-1 pt-1" />;
}
