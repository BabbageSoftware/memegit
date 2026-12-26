/**
 * Each tab's terminal session, as the interface knows it: the session id the core
 * issued and the queue of typed input. Whether it is shown is the bottom panel's
 * (`layout/panelState.ts`). Nothing here
 * loads xterm.js or starts a shell; a session starts only when `XtermHost` reports the
 * panel's size for the first time.
 *
 * The core owns the session: it ends it when the tab closes, the repository goes or the
 * app exits. Hiding the panel (or switching tabs) keeps it and its scrollback.
 */
import { useSyncExternalStore } from "react";
import { Channel } from "@tauri-apps/api/core";
import { commands, type RepoId } from "../../ipc/bindings";
import { toCoreError } from "../../ipc/errors";
import { notifyError } from "../oplog/Notice";
import { loadedXterm } from "./xtermChunk";

/**
 * Where a session's output goes: the tab's xterm.js instance. `done` is called once
 * xterm.js has processed `bytes`; only then are they acknowledged to the core.
 */
export type Sink = { write: (bytes: Uint8Array, done: () => void) => void };

/**
 * Acknowledgements are joined: sent once this many bytes are processed, or
 * {@link ACK_DELAY_MS} after the first unsent one, whichever comes first. A timer, not an
 * animation frame: a hidden panel or an occluded window gets no frames, and its shell
 * must not stall (xterm.js processes writes on timers too).
 */
export const ACK_BATCH = 64 * 1024;
/** How long, in milliseconds, processed bytes wait to be acknowledged when fewer than {@link ACK_BATCH} are unsent. */
export const ACK_DELAY_MS = 16;

/**
 * How long a session whose write the core refused (it has ended) waits for its exit
 * marker before the panel says it has ended: the core sends none when it ends a session
 * itself (the repository went, the tab was replaced).
 */
export const MARKER_WAIT_MS = 1000;

/**
 * A tab's session as the panel shows it: `idle` (none started yet), `starting` (`term_open`
 * asked), `open`, `exited` (the shell exited or the core ended the session) or `failed`
 * (`term_open` was refused).
 */
export type Status = "idle" | "starting" | "open" | "exited" | "failed";

/** What the interface keeps for one tab's session. */
type Entry = {
  /** Where the session is, as the panel shows it. */
  status: Status;
  /** The core's session id, while open. */
  term: number | null;
  /** Where output goes: the screen's, once it has reported ready. */
  sink: Sink | null;
  /** The screen's size as last reported; the session is started and resized to it. */
  size: { cols: number; rows: number };
  /** Typed input not yet sent; one write is in flight at a time, so input stays in order. */
  pending: number[];
  /** A `term_write` is on its way. */
  writing: boolean;
  /**
   * False once the core said the session has ended (its shell exited): typed input is
   * dropped from then on, while its last output and the exit marker still arrive.
   */
  accepting: boolean;
};

/** Each tab's entry, by repository; removed when the tab closes (`closeTerminal`). */
const entries = new Map<RepoId, Entry>();
/** The renders following the sessions' status. */
const listeners = new Set<() => void>();

/** Tab `repoId`'s entry, made idle at 80 × 24 the first time it is asked for. */
function entry(repoId: RepoId): Entry {
  let e = entries.get(repoId);
  if (!e) {
    e = { status: "idle", term: null, sink: null, size: { cols: 80, rows: 24 }, pending: [], writing: false, accepting: true };
    entries.set(repoId, e);
  }
  return e;
}

/** Replaces the entry (so `useSyncExternalStore` sees a change) and tells listeners. */
function update(repoId: RepoId, change: Partial<Entry>) {
  entries.set(repoId, { ...entry(repoId), ...change });
  for (const l of [...listeners]) l();
}

/** Adds a listener for `useSyncExternalStore`; returns the function that removes it. */
function subscribe(cb: () => void): () => void {
  listeners.add(cb);
  return () => listeners.delete(cb);
}

/** Shows a refusal of the core as an error notice. */
const report = (e: unknown) => notifyError(toCoreError(e));

/** Tab `repoId`'s session status. */
export function useTerminalStatus(repoId: RepoId): Status {
  return useSyncExternalStore(subscribe, () => entries.get(repoId)?.status ?? "idle");
}

/** Whether tab `repoId` has a shell that has not exited (starting or open). */
export function terminalRunning(repoId: RepoId): boolean {
  const status = entries.get(repoId)?.status;
  return status === "starting" || status === "open";
}

/**
 * The panel's terminal is ready at `cols` × `rows`, writing output to `sink`. Starts the
 * tab's session the first time; later calls (the panel shown again) only take the sink.
 */
export function terminalReady(repoId: RepoId, cols: number, rows: number, sink: Sink): void {
  const e = entry(repoId);
  update(repoId, { sink, size: { cols, rows } });
  if (e.status === "idle") open(repoId);
}

/** Starts a new session after the shell exited or failed to start. */
export function restartTerminal(repoId: RepoId): void {
  const e = entry(repoId);
  if (e.status === "exited" || e.status === "failed") open(repoId);
}

/**
 * Starts a session for tab `repoId` at its last size (`term_open`): output arrives on a
 * channel and is handed to the sink, then acknowledged in batches (`term_ack`); an empty
 * message is the exit marker. A refusal marks the session failed and is shown as a notice.
 */
function open(repoId: RepoId) {
  const { cols, rows } = entry(repoId).size;
  update(repoId, { status: "starting", term: null, pending: [], writing: false, accepting: true });
  const onData = new Channel<ArrayBuffer>();
  let term: number | null = null;
  let exited = false;
  // Processed bytes not yet acknowledged, and the timer that will send them.
  let unacked = 0;
  let timer: ReturnType<typeof setTimeout> | null = null;
  const sendAck = () => {
    if (timer !== null) clearTimeout(timer);
    timer = null;
    // Held until the session id is in: output can arrive before `termOpen` answers.
    if (term === null || unacked === 0) return;
    const bytes = unacked;
    unacked = 0;
    // Its only refusal is "no longer open": the session ended, and nothing waits.
    commands.termAck(term, bytes).then(undefined, () => {});
  };
  const processed = (n: number) => {
    unacked += n;
    if (unacked >= ACK_BATCH) sendAck();
    else timer ??= setTimeout(sendAck, ACK_DELAY_MS);
  };
  onData.onmessage = (buffer) => {
    // An empty message: the shell exited, and the core has ended its session.
    if (buffer.byteLength === 0) {
      exited = true;
      if (term !== null && entries.get(repoId)?.term === term) {
        update(repoId, { status: "exited", term: null });
        if (!sent.get(term)?.busy) sent.delete(term);
      }
      return;
    }
    const bytes = new Uint8Array(buffer);
    const sink = entries.get(repoId)?.sink;
    if (!sink) return; // the tab closed: its session is ended
    let acked = false;
    const done = () => {
      if (acked) return;
      acked = true;
      processed(bytes.length);
    };
    try {
      sink.write(bytes, done);
    } catch (e) {
      // xterm.js refuses input beyond its own limit by throwing; the window keeps it far
      // below that. Never an uncaught exception, and never a stalled shell.
      console.error("the terminal dropped output", e);
      done();
    }
  };
  commands.termOpen(repoId, cols, rows, onData).then(
    (id) => {
      term = id;
      const now = entries.get(repoId);
      // The tab closed meanwhile: its session is ended by the core already.
      if (!now || now.status !== "starting") return;
      if (exited) {
        update(repoId, { status: "exited" });
        return;
      }
      update(repoId, { status: "open", term: id });
      sent.set(id, { cols, rows, busy: false });
      sendAck();
      // Input that came while the session started, such as xterm.js's reply to the cursor
      // position query Windows' pseudo console sends first and waits on.
      flush(repoId);
      // The panel may have been resized while the session started.
      sendSize(repoId);
    },
    (e) => {
      if (entries.has(repoId)) update(repoId, { status: "failed" });
      report(e);
    },
  );
}

/**
 * Sends typed or pasted input; in order, joined while a write is in flight. What the screen
 * hands in is all the shell receives from the interface: what xterm.js produces for keys
 * and pastes (as UTF-8), its mouse reports, and its replies to the running program's own
 * queries (among them cursor position, device attributes and focus reports). Held while the
 * session starts (output, and the queries in it, can arrive before `termOpen` answers) and
 * sent once it is open; dropped while no session is starting or open, or after the core said
 * it has ended.
 */
export function sendInput(repoId: RepoId, bytes: Uint8Array): void {
  const e = entries.get(repoId);
  if (!e || !e.accepting) return;
  if (e.term === null && e.status !== "starting") return;
  for (const b of bytes) e.pending.push(b);
  flush(repoId);
}

/**
 * Sends the queued input as one `term_write` when none is on its way, then the next batch.
 * A write the core does not take means the session ended: input is dropped from then on.
 * A refusal is shown only while the session is open.
 */
function flush(repoId: RepoId) {
  const e = entries.get(repoId);
  if (!e || e.term === null || e.writing || e.pending.length === 0) return;
  const term = e.term;
  const data = e.pending;
  e.pending = [];
  e.writing = true;
  commands.termWrite(term, data).then(
    (taken) => {
      const now = entries.get(repoId);
      if (!now) return;
      now.writing = false;
      // The session has ended (the shell exited; its marker may still be on its way
      // behind its last output): not a failure, and nothing more is sent to it.
      if (!taken && now.term === term) {
        now.accepting = false;
        now.pending = [];
        // No marker after a while: the core ended it with none; the panel says it ended.
        setTimeout(() => {
          if (entries.get(repoId)?.term === term) {
            update(repoId, { status: "exited", term: null });
            if (!sent.get(term)?.busy) sent.delete(term);
          }
        }, MARKER_WAIT_MS);
        return;
      }
      flush(repoId);
    },
    (err) => {
      const now = entries.get(repoId);
      if (now) now.writing = false;
      // Input typed as the shell exits has nowhere to go; that is not a failure.
      if (now?.status === "open") report(err);
    },
  );
}

/**
 * Each live session's size as last sent to the core, and whether a resize is on its way:
 * a size told meanwhile waits for it, so a drag of the panel's edge sends one resize at a
 * time (not one a frame). The last size told always reaches the session that is live,
 * a session started meanwhile (a restart) included.
 */
const sent = new Map<number, { cols: number; rows: number; busy: boolean }>();

/** The panel's terminal now has `cols` × `rows`. */
export function resizeTerminal(repoId: RepoId, cols: number, rows: number): void {
  const e = entries.get(repoId);
  if (!e) return;
  e.size = { cols, rows };
  sendSize(repoId);
}

/** Sends the live session's size if it is not what it was last sent, unless a resize to it is on its way. */
function sendSize(repoId: RepoId) {
  const e = entries.get(repoId);
  if (!e || e.term === null) return;
  const term = e.term;
  const last = sent.get(term);
  const { cols, rows } = e.size;
  if (last?.busy || (last && last.cols === cols && last.rows === rows)) return;
  sent.set(term, { cols, rows, busy: true });
  commands
    .termResize(term, cols, rows)
    .then(undefined, (err) => {
      if (entries.get(repoId)?.status === "open") report(err);
    })
    .then(() => {
      const now = sent.get(term);
      if (now) now.busy = false;
      // A session no longer live keeps nothing; the live one gets the size told since.
      if (entries.get(repoId)?.term !== term) sent.delete(term);
      sendSize(repoId);
    });
}

/**
 * Tab `repoId` is closing: its session is ended and its xterm.js instance freed. The core
 * also ends the session when the tab closes; this frees the interface's side.
 */
export function closeTerminal(repoId: RepoId): void {
  const e = entries.get(repoId);
  if (!e) return;
  entries.delete(repoId);
  if (e.term !== null) sent.delete(e.term);
  for (const l of [...listeners]) l();
  // Its only refusal is "no longer open": the core ended the session already (the shell
  // exited, or the repository went), which is what was asked.
  if (e.term !== null) commands.termClose(e.term).then(undefined, () => {});
  loadedXterm()?.disposeTerminal(repoId);
}
