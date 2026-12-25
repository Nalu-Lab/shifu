import { afterEach, beforeEach, expect, it, vi } from "vitest";

const listeners = new Map<string, (e: unknown) => void>();
const reply = (text: string) => ({ field: "reply", of: "a", label: "Login", text });

/** A fresh window over `store`, with its notices and the drafts in it. */
async function start(store: Map<string, string>, setItem = (key: string, value: string) => void store.set(key, value), ended = true) {
  // The window before it has ended, unless a second copy of the app is started.
  if (ended) vi.clearAllTimers();
  vi.resetModules();
  listeners.clear();
  const { addDraftSource, onError } = await import("./store");
  const { keepDrafts, leaveInNotice, saveDrafts } = await import("./keptdrafts");
  const typed: ReturnType<typeof reply>[] = [], notices: string[] = [], errors: string[] = [];
  onError((message, keep) => void (keep ? notices : errors).push(message));
  addDraftSource(() => typed);
  addDraftSource(() => notices.map((text, i) => ({ field: "notice", of: String(i), label: "a notice", text })));
  expect(saveDrafts()).toBe(false);
  keepDrafts({ get length() { return store.size; }, key: (i) => [...store.keys()][i] ?? null,
    getItem: (key) => store.get(key) ?? null, setItem, removeItem: (key) => void store.delete(key) });
  return { typed, notices, errors, leaveInNotice, saveDrafts };
}
/** An event in the window, and what is done once the fields have taken it: no time goes by. */
const happens = (kind: string, inTerminal = false) => {
  listeners.get(kind)!({ target: { closest: (at: string) => inTerminal && at === ".xterm" ? {} : null } });
  vi.advanceTimersByTime(0);
};

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("window", globalThis);
  vi.stubGlobal("document", { addEventListener: (kind: string, run: (e: unknown) => void) => listeners.set(kind, run) });
});
afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals(); });

it("shows at the next start what was typed and not sent, and again as it was until its notice is closed", async () => {
  const store = new Map<string, string>();
  const first = await start(store);
  first.typed.push(reply("wait for CI"));
  happens("input");
  const second = await start(store);
  expect(second.notices).toHaveLength(1);
  expect(second.notices[0]).toContain("Login");
  expect(second.notices[0]).toContain("wait for CI");
  vi.advanceTimersByTime(5000);
  const third = await start(store);
  expect(third.notices).toEqual(second.notices);
  third.notices.length = 0;
  happens("click");
  expect(store.size).toBe(0);
});

it("writes at once what is typed, and forgets at once what is erased or sent", async () => {
  const store = new Map<string, string>();
  const { typed } = await start(store);
  for (const goes of ["input", "submit"]) {
    typed.push(reply("go"));
    happens("input");
    expect(store.size).toBe(1);
    typed.length = 0;
    happens(goes);
    expect(store.size).toBe(0);
  }
  // Typing in a terminal reads nothing.
  typed.push(reply("go"));
  happens("input", true);
  expect(store.size).toBe(0);
});

it("writes down again what comes back by itself, with nothing else typed", async () => {
  const store = new Map<string, string>();
  const { typed, notices } = await start(store);
  typed.push(reply("go"));
  happens("input");
  typed.length = 0;
  happens("submit");
  vi.advanceTimersByTime(60_000);
  // The send was refused: the text is in its field again.
  typed.push(reply("go"));
  vi.advanceTimersByTime(1000);
  expect([...store.values()].join()).toContain("go");
  // Or it was cancelled later, and only a notice has it.
  typed.length = 0;
  notices.push("Your reply “go” was cancelled.");
  vi.advanceTimersByTime(1000);
  expect(JSON.parse([...store.values()].join())).toEqual(notices);
});

it("puts what the window is about to drop in a notice, once", async () => {
  const { notices, leaveInNotice } = await start(new Map());
  leaveInNotice([reply("go")]);
  expect(notices).toHaveLength(1);
  expect(notices[0]).toContain("go");
});

it("says once, and to who asks, that it cannot write; and starts over whatever is stored", async () => {
  for (const raw of ["{", "null", "{}", "[1]"]) expect((await start(new Map([["shifu.unsentDrafts", raw]]))).notices).toEqual([]);
  const { typed, errors, notices, saveDrafts } = await start(new Map(), () => { throw new Error("full"); });
  expect(saveDrafts()).toBe(true);
  typed.push(reply("go"));
  happens("input");
  vi.advanceTimersByTime(3000);
  expect([saveDrafts(), errors.length, notices]).toEqual([false, 1, []]);
  expect(errors[0]).toContain("full");
  typed.length = 0;
  expect(saveDrafts()).toBe(true);
});

it("keeps what each of two copies of the app holds, whatever the other sends, erases or takes over", async () => {
  const store = new Map<string, string>(), all = () => [...store.values()].join();
  const a = await start(store);
  a.typed.push(reply("from a"));
  happens("input");
  const b = await start(store, undefined, false);
  // It was there when b started: b shows it, and a, where it is still typed, writes it down again.
  expect(b.notices.join()).toContain("from a");
  b.notices.length = 0;
  b.typed.push(reply("from b"));
  happens("input");
  // Both at once, whoever wrote last.
  for (const copy of [a, b, a]) {
    expect(copy.saveDrafts()).toBe(true);
    expect([all().includes("from a"), all().includes("from b")]).toEqual([true, true]);
  }
  b.typed.length = 0;
  happens("input");
  expect(a.saveDrafts()).toBe(true);
  expect(all()).toContain("from a");
  expect(all()).not.toContain("from b");
  expect((await start(store)).notices.join()).toContain("from a");
  expect(store.size).toBe(1);
});

it("writes what fits when one text is too long, and does not tell what was sent since", async () => {
  const store = new Map<string, string>();
  const { typed, saveDrafts, errors } = await start(store, (key, value) => { if (value.length > 200) throw new Error("full"); store.set(key, value); });
  typed.push(reply("sent soon"), reply("stays"));
  expect(saveDrafts()).toBe(true);
  typed.shift();
  typed.push(reply("x".repeat(300)));
  expect([saveDrafts(), errors.length]).toEqual([false, 1]);
  expect([...store.values()].join()).toContain("stays");
  expect([...store.values()].join()).not.toContain("sent soon");
});
