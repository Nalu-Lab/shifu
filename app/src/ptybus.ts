import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { ptyClaim } from "./api";

export interface PtyHandler {
  /** Call `done` once the terminal has taken `data` in (xterm's write callback): that is the acknowledgement. */
  data(data: Uint8Array, done: () => void): void;
  exit(code: number | null): void;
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
  await listen<number>("pty-ready", ({ payload: id }) => readers.get(id)?.wake());
}

/** A read returns the next UTF-8 batch, null while quiet, or a final exit after all output was written. */
type Batch = ArrayBuffer | number[] | null | { code: number | null };
const readers = new Map<number, { wake(): void; stop(): void }>();
const EAGER_BYTES = 16 * 1024;
const MAX_WRITE = 128 * 1024;

/** The native buffer holds early output until registration. Just one read or terminal write per attachment
 *  may be in flight. Asking again with the same byte count replays a lost response without advancing the pump. */
export function register(id: number, handler: PtyHandler): void {
  unregister(id);
  let written = 0;
  let busy = false;
  let again = false;
  let caughtUp = false;
  let stopped = false;
  let delay = 25;
  let timer: ReturnType<typeof setTimeout> | undefined;

  // xterm 6 splits larger binary writes at 128 KiB and can lose a character spanning that
  // boundary. Keep one write outstanding and acknowledge the full batch only after the last part.
  function write(data: Uint8Array, done: () => void): void {
    if (stopped) return;
    if (data.length <= MAX_WRITE) {
      handler.data(data, done);
      return;
    }
    let end = MAX_WRITE;
    while ((data[end] & 0xc0) === 0x80) end--;
    handler.data(data.subarray(0, end), () => write(data.subarray(end), done));
  }

  function wake(): void {
    if (stopped) return;
    if (busy) {
      // A notification can beat a reply saying the terminal was quiet.
      again = true;
      return;
    }
    busy = true;
    again = false;
    clearTimeout(timer);
    invoke<Batch>("pty_read", { id, written }).then((batch) => {
      if (stopped) return;
      delay = 25;
      if (batch instanceof ArrayBuffer || Array.isArray(batch)) {
        // When the custom protocol fails Tauri can fall back to postMessage and a JSON byte array.
        const bytes = Array.isArray(batch) ? Uint8Array.from(batch) : new Uint8Array(batch);
        write(bytes, () => {
          if (stopped) return;
          written += bytes.byteLength;
          busy = false;
          // Drain the initial backlog and large batches right away. Once caught up, let the next
          // redraw carry a small acknowledgement. If it never comes, release the batch after 1 s.
          if (again || !caughtUp || bytes.byteLength >= EAGER_BYTES) wake();
          else timer = setTimeout(wake, 1000);
        });
      } else if (batch) {
        unregister(id);
        handler.exit(batch.code);
      } else {
        caughtUp = true;
        busy = false;
        if (again) wake();
      }
    }, () => {
      if (stopped) return;
      timer = setTimeout(() => {
        busy = false;
        wake();
      }, delay);
      delay = Math.min(delay * 2, 2000);
    });
  }

  readers.set(id, { wake, stop() { stopped = true; clearTimeout(timer); } });
  wake();
}

export function unregister(id: number): void {
  readers.get(id)?.stop();
  readers.delete(id);
}
