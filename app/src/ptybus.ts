import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { ptyClaim } from "./api";

/** `seq` counts the bytes the native side has emitted for this PTY, this event included. */
type PtyData = { id: number; data: string; seq: number };
type PtyExit = { id: number; code: number | null };
export interface PtyHandler {
  /** Call `done` once the terminal has taken `data` in (xterm's write callback): that is the acknowledgement. */
  data(data: string, done: () => void): void;
  exit(code: number | null): void;
}

type PtyEvent = { data: string; seq: number } | { exit: number | null };

/**
 * Flow control: the native pump stops reading a PTY while too much of its output is unacknowledged, so a flood
 * waits in the program writing it instead of piling up between the main thread and this page. Acknowledgements are
 * batched, the highest `seq` written per PTY: at once (`ACK_MS`) when `ACK_BYTES` of a PTY are unacknowledged, a
 * tenth of what the native side lets out (`IN_FLIGHT`, pty.rs), so a flood is never held up by one; otherwise once
 * per `ACK_LAZY_MS`. Each is a request to the app that costs about as much as the output event it answers, and a
 * working conversation sends about ten small ones a second. An acknowledgement stays pending until the native side
 * confirms it; a failed call is retried with backoff while the PTY is still attached here, since one lost
 * acknowledgement would otherwise leave a full window, and the terminal, stalled for good.
 */
const ACK_MS = 5;
export const ACK_LAZY_MS = 1000;
export const ACK_BYTES = 64 * 1024;
const ACK_RETRY_MAX_MS = 2000;
const acks = new Map<number, number>();
/** The highest `seq` the native side has confirmed, per PTY attached here. */
const confirmed = new Map<number, number>();
const sending = new Set<number>();
/** When each PTY's pending acknowledgement goes out (`performance.now()`): a busy one does not hurry the others. */
const due = new Map<number, number>();
/** Calls that failed in a row, per PTY: one that keeps failing does not slow the others down. */
const failures = new Map<number, number>();
let ackTimer: ReturnType<typeof setTimeout> | null = null;
/** When `ackTimer` fires (`performance.now()`). */
let ackAt = 0;

/** `soon`: do not wait for more to acknowledge with it (flow control being turned on, output no terminal takes). */
function ack(id: number, seq: number, soon = false): void {
  if ((acks.get(id) ?? -1) >= seq) return;
  acks.set(id, seq);
  scheduleAck(id, soon || seq - (confirmed.get(id) ?? 0) >= ACK_BYTES ? retryMs(id) : ACK_LAZY_MS);
}

/** `ACK_MS`, or longer after calls for this PTY that failed. */
function retryMs(id: number): number {
  const failed = failures.get(id);
  return failed ? Math.min(ACK_RETRY_MAX_MS, ACK_MS * 2 ** failed) : ACK_MS;
}

/** Sends what is pending for this PTY in `ms`, or sooner if that is already due. */
function scheduleAck(id: number, ms: number): void {
  const at = Math.min(performance.now() + ms, due.get(id) ?? Infinity);
  due.set(id, at);
  wakeAt(at);
}

function wakeAt(at: number): void {
  if (ackTimer !== null) {
    if (ackAt <= at) return;
    clearTimeout(ackTimer);
  }
  ackAt = at;
  ackTimer = setTimeout(flushAcks, Math.max(0, at - performance.now()));
}

/** Still worth retrying: a live panel shows it. A disposed panel's PTY is being killed, which releases its pump. */
function attachedHere(id: number): boolean {
  return !!handlers.get(id);
}

function flushAcks(): void {
  ackTimer = null;
  // Timers may fire a little early: what is due within a millisecond goes now.
  const now = performance.now() + 1;
  let next = Infinity;
  for (const [id, at] of due) {
    if (at > now) next = Math.min(next, at);
    else {
      due.delete(id);
      sendAck(id);
    }
  }
  if (next < Infinity) wakeAt(next);
}

function sendAck(id: number): void {
  const seq = acks.get(id);
  // One call at a time per PTY: its answer schedules whatever came meanwhile.
  if (seq === undefined || sending.has(id)) return;
  sending.add(id);
  invoke("pty_ack", { id, seq }).then(
    () => {
      sending.delete(id);
      failures.delete(id);
      if (attachedHere(id)) confirmed.set(id, seq);
      const latest = acks.get(id);
      if (latest === undefined || latest === seq) acks.delete(id);
      else scheduleAck(id, latest - seq >= ACK_BYTES ? ACK_MS : ACK_LAZY_MS);
    },
    () => {
      sending.delete(id);
      if (!attachedHere(id)) {
        failures.delete(id);
        if (acks.get(id) === seq) acks.delete(id);
        return;
      }
      failures.set(id, (failures.get(id) ?? 0) + 1);
      scheduleAck(id, retryMs(id));
    },
  );
}
// A detached client can still emit output before the native pump's final exit event.
const handlers = new Map<number, PtyHandler | null>();
const early = new Map<number, PtyEvent[]>();
let pendingAttaches = 0;

/**
 * Output held for an attach that has not answered yet, per PTY. It is not acknowledged until the terminal writes
 * it, so the native side stops after its in-flight window; past this many characters the oldest is dropped anyway.
 */
export const EARLY_LIMIT = 1 << 20;

/** Output no terminal will write is acknowledged at once, so it never holds the PTY back. */
function discard(id: number, items: PtyEvent[] | undefined): void {
  for (const item of items ?? []) if ("data" in item) ack(id, item.seq, true);
}

/** The native pump can emit before term_attach returns its id. Release unused events when all requests settle. */
export function beginPtyAttach(): () => void {
  pendingAttaches++;
  return () => {
    if (--pendingAttaches !== 0) return;
    for (const [id, items] of early) discard(id, items);
    early.clear();
  };
}

function hold(id: number, item: PtyEvent): void {
  const queued = early.get(id) ?? [];
  if (!early.has(id)) {
    early.set(id, queued);
    // Turn on flow control for this PTY now (nothing written yet): its pump then waits for the terminal instead of
    // filling this queue while the attach is slow.
    if ("data" in item) ack(id, 0, true);
  }
  queued.push(item);
  let size = queued.reduce((n, q) => n + ("data" in q ? q.data.length : 0), 0);
  while (size > EARLY_LIMIT) {
    const oldest = queued.findIndex((q) => "data" in q);
    const [gone] = queued.splice(oldest, 1);
    if ("data" in gone) {
      size -= gone.data.length;
      ack(id, gone.seq);
    }
  }
}

function deliver(id: number, item: PtyEvent): void {
  const h = handlers.get(id);
  if (h === undefined) {
    if (pendingAttaches) hold(id, item);
    else discard(id, [item]);
  } else if ("data" in item) {
    if (h) h.data(item.data, () => ack(id, item.seq));
    else discard(id, [item]);
  } else {
    handlers.delete(id);
    confirmed.delete(id);
    h?.exit(item.exit);
  }
}

/** Claim attempts per round, and the first pause between them (doubling). */
export const CLAIM_TRIES = 5;
const CLAIM_RETRY_MS = 100;
let claiming: Promise<void> | null = null;

/**
 * This document's claim on the window's terminals (a reload retires what an earlier document attached; attaches are
 * refused until it is made). Retried with backoff; when a round runs out the promise rejects and the next call
 * starts a new round, so every attach (a reopened tab, a reconnect) tries again instead of staying dead.
 */
export function ensurePtyClaim(): Promise<void> {
  claiming ??= (async () => {
    for (let attempt = 1; ; attempt++) {
      try {
        await ptyClaim();
        return;
      } catch (e) {
        if (attempt >= CLAIM_TRIES) throw e;
        await new Promise((r) => setTimeout(r, CLAIM_RETRY_MS * 2 ** (attempt - 1)));
      }
    }
  })().catch((e: unknown) => {
    claiming = null;
    throw e;
  });
  return claiming;
}

export async function startPtyBus(): Promise<void> {
  // A reload: whatever an earlier document of this window attached is retired before anything attaches again.
  // Not awaited: attaches wait for it themselves, and a failure shows on the terminal that needed it.
  ensurePtyClaim().catch((e: unknown) => console.error("shifu: claiming the terminals failed", e));
  await listen<PtyData>("pty-data", ({ payload }) => deliver(payload.id, { data: payload.data, seq: payload.seq }));
  await listen<PtyExit>("pty-exit", ({ payload }) => deliver(payload.id, { exit: payload.code }));
}

export function register(id: number, h: PtyHandler): void {
  handlers.set(id, h);
  // This page owns the PTY now, output or not: flow control is on before its first write (the native side starts
  // that way too; this says so for a PTY that has been quiet).
  ack(id, 0, true);
  const queued = early.get(id);
  early.delete(id);
  if (queued) for (const item of queued) deliver(id, item);
}

/** Called when a panel disposes its client. An exit already buffered before the attach reply is final. */
export function unregister(id: number): void {
  const last = early.get(id)?.at(-1);
  if (last && "exit" in last) handlers.delete(id);
  else handlers.set(id, null);
  confirmed.delete(id);
  discard(id, early.get(id));
  early.delete(id);
}
