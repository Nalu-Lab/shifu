import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Terminal } from "@xterm/xterm";
import { register, startPtyBus, unregister } from "./ptybus";
import { PAGE_OWNER, termAttach } from "./api";

type Batch = ArrayBuffer | number[] | { code: number | null } | null;
const ipc = vi.hoisted(() => ({
  listen: new Map<string, (e: {payload: number}) => void>(),
  read: vi.fn<(id: number, written: number) => Promise<Batch>>(),
  attach: vi.fn(),
}));
vi.mock("@tauri-apps/api/event", () => ({
  listen: async (name: string, fn: (e: {payload: number}) => void) => ipc.listen.set(name, fn),
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (cmd: string, args: {id: number; written: number}) => {
    if (cmd === "pty_read") return ipc.read(args.id, args.written);
    if (cmd === "term_attach") return ipc.attach(args);
    if (cmd !== "pty_claim") throw new Error(cmd);
  },
}));

const bytes = (s: string) => new TextEncoder().encode(s).buffer;
const ready = (id: number) => ipc.listen.get("pty-ready")!({payload: id});
const tick = (ms = 0) => vi.advanceTimersByTimeAsync(ms);
const terminals = new Set<number>();
function open(id: number, immediate = false) {
  const output: (string | number | null)[] = [];
  const pending: (() => void)[] = [];
  terminals.add(id);
  register(id, {
    data: (data, done) => {
      output.push(new TextDecoder("utf-8", { ignoreBOM: true, fatal: true }).decode(data));
      if (immediate) done(); else pending.push(done);
    },
    exit: (code) => output.push(code),
  });
  return { output, written: () => pending.shift()!() };
}

beforeEach(async () => {
  vi.useFakeTimers();
  ipc.read.mockReset().mockResolvedValue(null);
  await startPtyBus();
});
afterEach(() => {
  for (const id of terminals) unregister(id);
  terminals.clear();
  vi.useRealTimers();
});

it("reads an early burst after registration and waits for the terminal before acknowledging bytes or exit", async () => {
  const text = "\uFEFF中文\x1b[31m😀\x1b[m";
  ipc.read.mockResolvedValueOnce(bytes(text)).mockResolvedValueOnce(bytes("last")).mockResolvedValueOnce({code: 7});
  const panel = open(1);
  await tick(5000);
  expect(panel.output).toEqual([text]);
  expect(ipc.read.mock.calls).toEqual([[1, 0]]);
  for (let i = 0; i < 500; i++) ready(1);
  await tick(5000);
  expect(ipc.read).toHaveBeenCalledTimes(1);
  panel.written();
  await tick();
  const n = bytes(text).byteLength;
  expect(ipc.read.mock.calls).toEqual([[1, 0], [1, n]]);
  expect(panel.output).toEqual([text, "last"]);
  panel.written();
  await tick();
  expect(panel.output).toEqual([text, "last", 7]);
  expect(ipc.read).toHaveBeenLastCalledWith(1, n + 4);
  ready(1);
  await tick();
  expect(ipc.read).toHaveBeenCalledTimes(3);
});

it("takes one follow-up when many notices beat an idle reply, then stays asleep", async () => {
  let quiet!: (batch: Batch) => void;
  ipc.read.mockImplementationOnce(() => new Promise((resolve) => { quiet = resolve; }))
    .mockResolvedValueOnce(bytes("burst"));
  const panel = open(2, true);
  for (let i = 0; i < 500; i++) ready(2);
  await tick(100);
  expect(ipc.read).toHaveBeenCalledTimes(1);
  quiet(null);
  await tick(60 * 60 * 1000);
  expect(panel.output).toEqual(["burst"]);
  expect(ipc.read.mock.calls).toEqual([[2, 0], [2, 0], [2, 5]]);
});

it("avoids an empty round trip for every small redraw, flushing once when both spinners stop", async () => {
  const a = open(11, true), b = open(12, true);
  await tick();
  const redraw = "\r⠋";
  for (let i = 0; i < 100; i++) {
    for (const id of [11, 12]) {
      ipc.read.mockResolvedValueOnce(bytes(redraw));
      ready(id);
      await tick();
    }
    await tick(100);
  }
  for (const panel of [a, b]) expect(panel.output).toEqual(Array(100).fill(redraw));
  expect(ipc.read).toHaveBeenCalledTimes(202); // One initial read per panel, then just the redraws.
  await tick(60 * 60 * 1000);
  expect(ipc.read).toHaveBeenCalledTimes(204);
  expect(ipc.read.mock.calls.slice(-2)).toEqual([[11, 400], [12, 400]]);
});

it("keeps a Chinese full stop that straddles xterm's 128 KiB binary parser boundary", async () => {
  const term = new Terminal({ cols: 80, rows: 3, scrollback: 0 });
  const text = "x".repeat(131070) + "。Z";
  ipc.read.mockResolvedValueOnce(bytes(text)).mockResolvedValueOnce({code: 0});
  const exit = vi.fn();
  terminals.add(13);
  try {
    register(13, { data: (data, done) => term.write(data, done), exit });
    await tick(2000);
    const buffer = term.buffer.active;
    expect(buffer.getLine(buffer.cursorY)!.translateToString(true).endsWith("。Z")).toBe(true);
    expect(buffer.cursorX).toBe(33);
    expect(ipc.read.mock.calls).toEqual([[13, 0], [13, bytes(text).byteLength]]);
    expect(exit).toHaveBeenCalledWith(0);
  } finally {
    term.dispose();
  }
});

it("takes the next small redraw at once and cancels a held acknowledgement or split write on close", async () => {
  const panel = open(14);
  await tick();
  ipc.read.mockResolvedValueOnce(bytes("a")).mockResolvedValueOnce(bytes("b"));
  ready(14);
  await tick();
  ready(14);
  panel.written();
  await tick();
  expect(panel.output).toEqual(["a", "b"]);
  panel.written();
  unregister(14);

  ipc.read.mockResolvedValueOnce(bytes("x".repeat(200000)));
  const burst = open(15);
  await tick();
  unregister(15);
  burst.written();
  await tick(5000);
  expect(burst.output).toHaveLength(1);
  expect(ipc.read.mock.calls).toEqual([[14, 0], [14, 0], [14, 1], [15, 0]]);
});

it("pulls again without a notice after a native full batch, even after a quiet read", async () => {
  const panel = open(16, true);
  await tick();
  const full = "z".repeat(64 * 1024);
  ipc.read.mockResolvedValueOnce(bytes(full)).mockResolvedValueOnce(bytes("done"));
  ready(16);
  await tick();
  expect(panel.output).toEqual([full, "done"]);
  expect(ipc.read.mock.calls).toEqual([[16, 0], [16, 0], [16, 65536]]);
});

it("reads early data and exit independently when attaches resolve in reverse order", async () => {
  const streams = new Map<number, Batch[]>([[3, [bytes("早到"), {code: null}]], [4, [bytes("live"), null]]]);
  ipc.read.mockImplementation(async id => streams.get(id)?.shift() ?? null);
  ready(3);
  ready(4);
  ready(99); // No panel ever registered this one.
  expect(ipc.read).not.toHaveBeenCalled();
  const b = open(4);
  const a = open(3, true);
  await tick();
  expect(a.output).toEqual(["早到", null]);
  expect(b.output).toEqual(["live"]);
  expect(ipc.read.mock.calls).toEqual([[4, 0], [3, 0], [3, 6]]);
  streams.get(4)!.push(bytes("again"));
  b.written();
  await tick();
  ready(4);
  await tick();
  expect(b.output).toEqual(["live", "again"]);
});

it("retries from the same byte boundary even if the reply to an acknowledgement was lost", async () => {
  ipc.read.mockResolvedValueOnce(bytes("中文")).mockRejectedValueOnce(new Error("reply lost"))
    .mockResolvedValueOnce(bytes("😀")).mockResolvedValueOnce({code: 0});
  const panel = open(5, true);
  await tick(5000);
  expect(ipc.read.mock.calls).toEqual([[5, 0], [5, 6], [5, 6], [5, 10]]);
  expect(panel.output).toEqual(["中文", "😀", 0]);
});

it("backs off separately, never queues retries per notice, and stops on disposal", async () => {
  let slow = 0;
  ipc.read.mockImplementation(async id => {
    if (id === 6) { slow++; throw new Error("offline"); }
    return null;
  });
  open(6);
  open(7);
  for (let i = 0; i < 100; i++) {
    ready(6);
    ready(7);
    await tick(50);
  }
  expect(slow).toBeGreaterThan(1);
  expect(slow).toBeLessThan(12);
  expect(ipc.read.mock.calls.filter(([id]) => id === 7).length).toBeGreaterThanOrEqual(100);
  unregister(6);
  const calls = slow;
  ready(6);
  await tick(60000);
  expect(slow).toBe(calls);
});

it("ignores reads, write callbacks and exits from disposed panels", async () => {
  for (const late of [bytes("old"), {code: 9}, null]) {
    let finish!: (batch: Batch) => void;
    ipc.read.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    const a = open(8);
    unregister(8);
    ipc.read.mockResolvedValueOnce(bytes("new"));
    const b = open(8);
    finish(late);
    await tick();
    expect(a.output).toEqual([]);
    expect(b.output).toEqual(["new"]);
    unregister(8);
    const count = ipc.read.mock.calls.length;
    b.written();
    ready(8);
    await tick(5000);
    expect(ipc.read).toHaveBeenCalledTimes(count);
  }
});

it("acknowledges the whole burst only from the write callback, without dropping or splitting text", async () => {
  const text = "😀".repeat(160 * 1024);
  const chunks = [text, "abc", "☃", "👩🏽‍💻", "\x1b[0m\uFEFF"];
  let offset = 0, index = 0;
  ipc.read.mockImplementation(async () => index < chunks.length ? bytes(chunks[index++]) : {code: 3});
  const panel = open(9);
  for (const chunk of chunks) {
    let received = "";
    while (received.length < chunk.length) {
      await tick();
      const part = panel.output.at(-1);
      expect(typeof part).toBe("string");
      expect(ipc.read).toHaveBeenLastCalledWith(9, offset);
      received += part;
      panel.written();
    }
    expect(received).toBe(chunk);
    offset += bytes(chunk).byteLength;
  }
  await tick();
  expect(ipc.read).toHaveBeenLastCalledWith(9, offset);
  expect(panel.output.slice(0, -1).join("")).toBe(chunks.join(""));
  expect(panel.output.at(-1)).toBe(3);
});

it("attaches under the same page owner", async () => {
  await termAttach("claude-a", 80, 24);
  expect(ipc.attach).toHaveBeenCalledWith({ name: "claude-a", cols: 80, rows: 24, owner: PAGE_OWNER });
  expect(PAGE_OWNER).toMatch(/\S{8,}/);
});

it("writes a byte array from Tauri's postMessage fallback as terminal data", async () => {
  const text = "中文\x1b[0m";
  const data = Array.from(new TextEncoder().encode(text));
  ipc.read.mockResolvedValueOnce(data).mockResolvedValueOnce({code: 0});
  const panel = open(10, true);
  await tick();
  expect(panel.output).toEqual([text, 0]);
  expect(ipc.read.mock.calls).toEqual([[10, 0], [10, data.length]]);
});

it("never reads past a completed terminal write across a walk of notices, replies, retries and reconnects", async () => {
  type Read = { written: number; reply: (batch: Batch) => void; fail: () => void };
  const pending: Read[] = [];
  ipc.read.mockImplementation((_, written) => new Promise((reply, fail) => pending.push({ written, reply, fail })));
  let seed = 617, id = 100;
  let panel = open(id);
  let written = 0, writing = 0;
  const states = new Set<string>();
  const received: (string | number | null)[] = [];
  for (let step = 0; step < 600; step++) {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    const action = seed >>> 28;
    if (action < 5) {
      ready(id);
    } else if (action === 5) {
      unregister(id);
      pending.shift()?.reply(bytes("stale"));
      if (writing) panel.written();
      await tick();
      expect(panel.output).toEqual(received);
      panel = open(++id);
      written = writing = received.length = 0;
    } else if (writing) {
      written += writing;
      writing = 0;
      panel.written();
    } else if (pending.length) {
      const read = pending.shift()!;
      if (action === 6) read.fail();
      else if (action < 9) read.reply(null);
      else {
        const text = "中😀" + step;
        received.push(text);
        writing = bytes(text).byteLength;
        read.reply(bytes(text));
      }
    }
    await tick(action === 15 ? 2500 : 3);
    expect(panel.output, "step " + step).toEqual(received);
    expect(pending.length).toBeLessThanOrEqual(writing ? 0 : 1);
    if (pending.length) expect(pending[0].written).toBe(written);
    states.add(writing ? "writing" : pending.length ? "reading" : vi.getTimerCount() ? "retry" : "idle");
  }
  expect([...states].sort()).toEqual(["idle", "reading", "retry", "writing"]);
});
