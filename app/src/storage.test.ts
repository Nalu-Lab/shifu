import { describe, expect, it, vi } from "vitest";
import { StorageScan, comparable, sameScope, diskBytes, loadSummary, saveSummary, issueLabel, type StorageReading } from "./storage";
import { setChinese } from "./i18n";

const keys = ["sessions", "archived_sessions", "databases", "attachments", "drops", "screenshots"];
const reading = (over: Partial<StorageReading> = {}): StorageReading => ({
  machine: "mac-one", measured_at: 100, roots: Object.fromEntries(keys.map(key => [key, `/test/${key}`])), unit: "bytes-decimal", complete: true,
  totals: Object.fromEntries(keys.map(key => [key, { allocated: 100_000_000, file_bytes: 100_000_000, files: 3 }])),
  linked: { allocated: 30_000_000, file_bytes: 30_000_000, files: 2 }, linked_sessions: 2, linked_key: "opaque-set-fingerprint", issues: {}, ...over,
});

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>(done => { resolve = done; });
  return { promise, resolve };
}

describe("on-demand storage inspection", () => {
  it("coalesces repeated open requests and rejects a late result after closing", async () => {
    const response = deferred<StorageReading>();
    const fetch = vi.fn((_id: string) => response.promise);
    const cancel = vi.fn(async () => {});
    const accept = vi.fn();
    const scan = new StorageScan(fetch, cancel, accept, vi.fn());
    const first = scan.open();
    expect(scan.open()).toBe(first);
    expect(fetch).toHaveBeenCalledTimes(1);
    scan.close();
    expect(cancel).toHaveBeenCalledWith(fetch.mock.calls[0][0]);
    response.resolve(reading());
    await first;
    expect(accept).not.toHaveBeenCalled();
  });

  it("waits for a cancelled worker to end before reopening", async () => {
    const old = deferred<StorageReading>();
    const fresh = deferred<StorageReading>();
    const fetch = vi.fn<(id: string) => Promise<StorageReading>>().mockImplementationOnce(() => old.promise).mockImplementationOnce(() => fresh.promise);
    const accept = vi.fn();
    const scan = new StorageScan(fetch, async () => {}, accept, vi.fn());
    const first = scan.open();
    scan.close();
    const second = scan.open();
    expect(fetch).toHaveBeenCalledTimes(1);
    old.resolve(reading({ measured_at: 101 }));
    await first;
    await Promise.resolve();
    expect(fetch).toHaveBeenCalledTimes(2);
    fresh.resolve(reading({ measured_at: 102 }));
    await second;
    expect(accept).toHaveBeenCalledTimes(1);
    expect(accept.mock.calls[0][0].measured_at).toBe(102);
  });

  it("keeps at most one native worker through a seeded walk of opens, closes and late replies", async () => {
    let seed = 41;
    let live = 0;
    let maximum = 0;
    let reply: (() => void) | null = null;
    let shown = false;
    let acceptedWhileClosed = 0;
    const scan = new StorageScan(async () => {
      live++; maximum = Math.max(maximum, live);
      await new Promise<void>(resolve => { reply = () => { live--; resolve(); }; });
      return reading();
    }, async () => {}, () => { if (!shown) acceptedWhileClosed++; }, () => {});
    const visited = new Set<string>();
    for (let step = 0; step < 200; step++) {
      seed = (seed * 1664525 + 1013904223) >>> 0;
      const action = seed % 3;
      if (action === 0) { shown = true; void scan.open(); }
      else if (action === 1) { shown = false; scan.close(); }
      else { const current = reply as (() => void) | null; reply = null; current?.(); }
      for (let tick = 0; tick < 6; tick++) await Promise.resolve();
      visited.add(`${shown}:${live}:${action}`);
      expect(live).toBeLessThanOrEqual(1);
    }
    shown = false; scan.close();
    (reply as (() => void) | null)?.();
    expect(maximum).toBe(1);
    expect(acceptedWhileClosed).toBe(0);
    expect(visited.size).toBe(6);
  });

  it("persists one complete aggregate only and preserves it after a partial scan", () => {
    let saved = "";
    const store = { setItem: (_: string, value: string) => { saved = value; }, getItem: () => saved };
    saveSummary(Object.assign(reading(), { file_list: ["private transcript"], preview: "customer text" }), store);
    const complete = saved;
    expect(saved).not.toContain("private transcript");
    expect(saved).not.toContain("customer text");
    saveSummary(reading({ complete: false, issues: { changed: 1 } }), store);
    expect(saved).toBe(complete);
    expect(loadSummary(store)?.linked.allocated).toBe(30_000_000);
    expect(loadSummary({ getItem: () => '{"complete":true}' })).toBeNull();
  });

  it("compares only complete readings with the same Mac, roots and units", () => {
    const original = reading();
    expect(comparable(original, reading())).toBe(true);
    expect(sameScope(original, reading({ complete: false }))).toBe(true);
    expect(sameScope(original, reading({ roots: { ...original.roots, sessions: "/other" } }))).toBe(false);
    for (const changed of [reading({ machine: "mac-two" }), reading({ machine: "" }), reading({ unit: "KiB" }), reading({ roots: { ...original.roots, sessions: "/elsewhere" } }), reading({ complete: false })]) expect(comparable(original, changed)).toBe(false);
    // Total-root comparisons are still possible; linked-subset differences require the separate set key.
    expect(comparable(original, reading({ linked_key: "different-set" }))).toBe(true);
  });

  it("uses the glossary's decimal byte units and both languages for exclusions", () => {
    expect(diskBytes(100_000_000)).toBe("100.00 MB");
    expect(diskBytes(30_000_000)).toBe("30.00 MB");
    expect(diskBytes(1_000)).toBe("1.0 kB");
    setChinese(false);
    expect(issueLabel("cloud_placeholder")).toContain("not downloaded");
    setChinese(true);
    expect(issueLabel("cloud_placeholder")).toContain("未下载");
  });
});
