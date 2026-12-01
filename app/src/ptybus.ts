import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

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
 * batched: the highest `seq` written per PTY goes back at most once per `ACK_MS`.
 */
const ACK_MS = 5;
const acks = new Map<number, number>();
let ackTimer: ReturnType<typeof setTimeout> | null = null;

function ack(id: number, seq: number): void {
  if ((acks.get(id) ?? -1) >= seq) return;
  acks.set(id, seq);
  ackTimer ??= setTimeout(flushAcks, ACK_MS);
}

function flushAcks(): void {
  ackTimer = null;
  for (const [id, seq] of acks) void invoke("pty_ack", { id, seq }).catch(() => undefined);
  acks.clear();
}
// A detached client can still emit output before the native pump's final exit event.
const handlers = new Map<number, PtyHandler | null>();
const early = new Map<number, PtyEvent[]>();
let pendingAttaches = 0;

/** The native pump can emit before term_attach returns its id. Release unused events when all requests settle. */
export function beginPtyAttach(): () => void {
  pendingAttaches++;
  return () => { if (--pendingAttaches === 0) early.clear(); };
}

function deliver(id: number, item: PtyEvent): void {
  const h = handlers.get(id);
  // Output no terminal will write (dropped, held for an attach, or for a detached panel) is acknowledged at once,
  // so it never holds the PTY back.
  if ("data" in item && !h) ack(id, item.seq);
  if (h === undefined) {
    if (!pendingAttaches) return;
    const queued = early.get(id);
    if (queued) queued.push(item);
    else early.set(id, [item]);
  } else if ("data" in item) {
    h?.data(item.data, () => ack(id, item.seq));
  } else {
    handlers.delete(id);
    h?.exit(item.exit);
  }
}

export async function startPtyBus(): Promise<void> {
  await listen<PtyData>("pty-data", ({ payload }) => deliver(payload.id, { data: payload.data, seq: payload.seq }));
  await listen<PtyExit>("pty-exit", ({ payload }) => deliver(payload.id, { exit: payload.code }));
}

export function register(id: number, h: PtyHandler): void {
  handlers.set(id, h);
  const queued = early.get(id);
  early.delete(id);
  if (queued) for (const item of queued) deliver(id, item);
}

/** Called when a panel disposes its client. An exit already buffered before the attach reply is final. */
export function unregister(id: number): void {
  const last = early.get(id)?.at(-1);
  if (last && "exit" in last) handlers.delete(id);
  else handlers.set(id, null);
  early.delete(id);
}
