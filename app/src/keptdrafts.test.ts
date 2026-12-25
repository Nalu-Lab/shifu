import { afterEach, beforeEach, expect, it, vi } from "vitest";

const listeners = new Map<string, () => void>();

/** A fresh window over `store`, with its notices and the drafts in it. */
async function start(store: Map<string, string>, setItem = (key: string, value: string) => void store.set(key, value)) {
  // The window before it has ended.
  vi.clearAllTimers();
  vi.resetModules();
  listeners.clear();
  const { addDraftSource, onError } = await import("./store");
  const { keepDrafts } = await import("./keptdrafts");
  const typed: { field: string; of: string; label: string; text: string }[] = [], notices: string[] = [], errors: string[] = [];
  onError((message, keep) => void (keep ? notices : errors).push(message));
  addDraftSource(() => typed);
  addDraftSource(() => notices.map((text, i) => ({ field: "notice", of: String(i), label: "a notice", text })));
  keepDrafts({ getItem: (key) => store.get(key) ?? null, setItem, removeItem: (key) => void store.delete(key) });
  return { typed, notices, errors };
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("window", globalThis);
  vi.stubGlobal("document", { addEventListener: (kind: string, run: () => void) => listeners.set(kind, run) });
});
afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); });

it("shows at the next start what was typed and not sent, and again until its notice is closed", async () => {
  const store = new Map<string, string>();
  const first = await start(store);
  first.typed.push({ field: "reply", of: "a", label: "Login", text: "wait for CI" });
  listeners.get("input")!();
  vi.advanceTimersByTime(500);
  const second = await start(store);
  expect(second.notices).toHaveLength(1);
  expect(second.notices[0]).toContain("Login");
  expect(second.notices[0]).toContain("wait for CI");
  vi.advanceTimersByTime(5000);
  const third = await start(store);
  expect(third.notices).toEqual(second.notices);
  third.notices.length = 0;
  vi.advanceTimersByTime(500);
  expect([store.size, vi.getTimerCount()]).toEqual([0, 0]);
});

it("forgets a text the moment it is sent, and rests while nothing is typed", async () => {
  const store = new Map<string, string>();
  const { typed } = await start(store);
  expect(vi.getTimerCount()).toBe(0);
  typed.push({ field: "reply", of: "a", label: "Login", text: "go" });
  listeners.get("input")!();
  vi.advanceTimersByTime(500);
  expect(store.size).toBe(1);
  typed.length = 0;
  listeners.get("submit")!();
  vi.advanceTimersByTime(0);
  expect([store.size, vi.getTimerCount()]).toEqual([0, 0]);
});

it("says once when it cannot write, and starts over whatever is stored", async () => {
  for (const raw of ["{", "null", "{}", "[1]"]) expect((await start(new Map([["shifu.unsentDrafts", raw]]))).notices).toEqual([]);
  const { typed, errors, notices } = await start(new Map(), () => { throw new Error("full"); });
  typed.push({ field: "reply", of: "a", label: "Login", text: "go" });
  listeners.get("input")!();
  vi.advanceTimersByTime(3000);
  expect(errors).toHaveLength(1);
  expect(errors[0]).toContain("full");
  expect(notices).toEqual([]);
});
