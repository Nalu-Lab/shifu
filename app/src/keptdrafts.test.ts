import { afterEach, beforeEach, expect, it, vi } from "vitest";

const listeners = new Map<string, (e: unknown) => void>();
const reply = (text: string, of = text) => ({ field: "reply", of, label: "Login", text });

/** A fresh window over `store`, with its notices and the drafts in it. */
async function start(store: Map<string, string>, setItem: (key: string, value: string) => void = (key, value) => { store.set(key, value); }, ended = true) {
  // The window before it has ended, unless a second copy of the app is started.
  if (ended) vi.clearAllTimers();
  vi.resetModules();
  listeners.clear();
  const { addDraftSource, onError } = await import("./store");
  const { keepDrafts, keepWhileSent, leaveInNotice, saveDrafts } = await import("./keptdrafts");
  const typed: ReturnType<typeof reply>[] = [], notices: string[] = [], errors: string[] = [];
  onError((message, keep) => void (keep ? notices : errors).push(message));
  addDraftSource(() => typed.map((draft) => ({ ...draft })));
  addDraftSource(() => notices.map((text, i) => ({ field: "notice", of: String(i), label: "a notice", text })));
  expect(saveDrafts()).toBe(false);
  keepDrafts({ get length() { return store.size; }, key: (i) => [...store.keys()][i] ?? null,
    getItem: (key) => store.get(key) ?? null, setItem, removeItem: (key) => void store.delete(key) });
  return { typed, notices, errors, keepWhileSent, leaveInNotice, saveDrafts };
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

it("keeps what was sent until something took it: the next start shows it, and says that it may not have gone", async () => {
  const store = new Map<string, string>();
  const first = await start(store);
  first.typed.push(reply("wait for CI", "a"));
  happens("input");
  // Sent: no draft any more, and nothing has answered yet.
  first.typed.length = 0;
  const heard = [first.keepWhileSent("a", "Login", "wait for CI"), first.keepWhileSent("a", "Login", "ship it")];
  // At once: no timer has run.
  expect([...store.values()].map((text) => /wait for CI|ship it/.exec(text)?.[0])).toEqual(["wait for CI", "ship it"]);
  // Taken: nothing is left of that one.
  heard[1]();
  expect(first.saveDrafts()).toBe(true);
  expect(store.size).toBe(1);
  const second = await start(store);
  expect(second.notices).toEqual([expect.stringMatching(/Login.*wait for CI/)]);
  expect(second.notices[0]).toMatch(/可能没有发出去|may not have been sent/);
});

it("an answer that was refused keeps its entry while the storage takes nothing longer, whatever another one on its way does", async () => {
  const store = new Map<string, string>();
  let room = Infinity;
  const { keepWhileSent, notices, saveDrafts } = await start(store, (key, value) => {
    if (value.length > room) throw new Error("full");
    store.set(key, value);
  });
  const long = "wait for CI, and then for the review of the head that is there by then";
  const heard = [keepWhileSent("a", "Login", long), keepWhileSent("a", "Login", "ship it")];
  // Enough for the short one, not for the notice that quotes the long one.
  room = Math.min(...[...store.values()].map((text) => text.length));
  notices.push(`Your answer “${long}” to “a” was not sent.`);
  heard[0]();
  expect(saveDrafts()).toBe(false);
  heard[1]();
  expect(saveDrafts()).toBe(false);
  const after = await start(store);
  expect(after.notices.some((text) => text.includes(long))).toBe(true);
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
  expect([...store.values()]).toEqual(notices);
});

it("puts what the window is about to drop in a notice, once", async () => {
  const { notices, leaveInNotice } = await start(new Map());
  leaveInNotice([reply("go")]);
  expect(notices).toHaveLength(1);
  expect(notices[0]).toContain("go");
});

it("says once, and to who asks, that it cannot write", async () => {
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
  // Typed on in a: b's notice still says what it said.
  a.typed[0].text = "from a, and more";
  expect(a.saveDrafts()).toBe(true);
  for (const copy of [b, a, b]) {
    expect(copy.saveDrafts()).toBe(true);
    expect([...store.values()].map((text) => text.split(/: |：/)[1]).sort()).toEqual(["from a", "from a, and more"]);
  }
  a.typed[0].text = "from a";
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

it("writes what fits when one text is too long, and forgets what was sent once that one has gone", async () => {
  const store = new Map<string, string>(), all = () => [...store.values()].join();
  const { typed, saveDrafts, errors } = await start(store, (key, value) => { if (value.length > 200) throw new Error("full"); store.set(key, value); });
  typed.push(reply("sent soon"), reply("stays"));
  expect(saveDrafts()).toBe(true);
  typed[0] = reply("x".repeat(300));
  typed.push(reply("new"));
  expect([saveDrafts(), errors.length]).toEqual([false, 1]);
  expect([all().includes("stays"), all().includes("new")]).toEqual([true, true]);
  typed.shift();
  expect(saveDrafts()).toBe(true);
  expect([all().includes("stays"), all().includes("new"), all().includes("sent soon")]).toEqual([true, true, false]);
});

it("loses nothing that was written, whatever the storage refuses later", async () => {
  const store = new Map<string, string>(), full = () => { throw new Error("full"); };
  const first = await start(store);
  first.typed.push(reply("an old goal"));
  happens("input");
  // A window that can write nothing still leaves it for the next one.
  const second = await start(store, full);
  expect([second.saveDrafts(), second.errors]).toEqual([true, []]);
  second.typed.push(reply("\\".repeat(90)));
  expect(second.saveDrafts()).toBe(false);
  vi.advanceTimersByTime(5000);
  const third = await start(store);
  expect(third.notices).toEqual(second.notices);
  // Closed, it is gone, also while nothing can be written.
  const fourth = await start(store, full);
  fourth.notices.length = 0;
  happens("click");
  expect(store.size).toBe(0);
});

it("shows one text that two copies of the app left once, and forgets both with it", async () => {
  const store = new Map([["shifu.unsentDrafts:1", "go"], ["shifu.unsentDrafts:2", "go"], ["shifu.other", "stays"]]);
  const { notices } = await start(store);
  expect(notices).toEqual(["go"]);
  notices.length = 0;
  happens("click");
  expect([...store.keys()]).toEqual(["shifu.other"]);
});

it("leaves alone what the other copy of the app has written since over an entry it took over", async () => {
  const store = new Map<string, string>();
  const a = await start(store);
  a.typed.push(reply("from a", "a"));
  expect(a.saveDrafts()).toBe(true);
  const b = await start(store, undefined, false);
  a.typed[0].text = "from a, and more";
  expect(a.saveDrafts()).toBe(true);
  // Closed in b before it has looked again.
  b.notices.length = 0;
  expect(b.saveDrafts()).toBe(true);
  expect([...store.values()].join()).toContain("from a, and more");
});

it("keeps two texts of one field apart", async () => {
  const store = new Map<string, string>();
  const { typed, saveDrafts } = await start(store);
  typed.push(reply("one", "a"), reply("two", "a"));
  expect([saveDrafts(), store.size]).toEqual([true, 2]);
});

it("writes a field over in place, and nothing while nothing changes", async () => {
  const store = new Map<string, string>(), setItem = vi.fn((key: string, value: string) => { store.set(key, value); });
  const { typed } = await start(store, setItem);
  typed.push(reply("go", "a"));
  happens("input");
  const [key] = store.keys();
  typed[0].text = "go on";
  happens("input");
  vi.advanceTimersByTime(5000);
  expect([setItem.mock.calls.length, [...store.keys()], [...store.values()].join().includes("go on")]).toEqual([2, [key], true]);
});

/** The same numbers for the same seed (mulberry32). */
const random = (seed: number) => () => {
  seed = (seed + 0x6d2b79f5) | 0;
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};

it("never loses a text it has written, whatever happens to it, in whatever order, with whatever room", async () => {
  // A text, from when it is typed to when the person sends, erases or closes it: every way it was ever told in.
  type Text = { told: string[]; draft?: ReturnType<typeof reply>; notice?: string };
  let restarts = 0, refusals = 0, moved = 0, again = 0;
  for (let seed = 1; seed <= 150; seed++) {
    const next = random(seed), pick = (n: number) => Math.floor(next() * n);
    const store = new Map<string, string>(), size = () => [...store.values()].reduce((sum, text) => sum + text.length, 0);
    let room = 1e6, serial = 0, went = 0, texts: Text[] = [], ops: string[] = [];
    const setItem = (key: string, value: string) => { if (size() + value.length > room) throw new Error("full"); store.set(key, value); };
    let window = await start(store, setItem);
    const told = (text: Text) => text.notice ?? `还没发送或保存（${text.draft!.label}）：${text.draft!.text}`;
    const drawn = () => {
      window.typed.splice(0, Infinity, ...texts.flatMap(({ draft }) => draft ? [draft] : []));
      window.notices.splice(0, Infinity, ...texts.flatMap(({ notice }) => notice ? [notice] : []));
      for (const text of texts) if (!text.told.includes(told(text))) text.told.push(told(text));
    };
    const isThere = (text: Text) => text.told.some((one) => [...store.values()].includes(one));
    for (let step = 0; step < 40; step++) {
      const there = new Set(texts.filter(isThere)), op = pick(9), text = texts[pick(texts.length || 1)], draft = text?.draft;
      // Three fields, each used again once its text has gone.
      const free = ["a", "b", "c"].filter((of) => !texts.some((one) => one.draft?.of === of));
      if (op <= 1 && free.length) { texts.push({ told: [], draft: reply(`text ${++serial}`, free[pick(free.length)]) }); if (texts.at(-2)?.notice) again++; }
      else if (op === 2 && draft) { const at = pick(draft.text.length); draft.text = draft.text.slice(0, at) + "abcdefgh".slice(0, 1 + pick(8)) + draft.text.slice(at + pick(2)); }
      else if (op === 3 && draft) draft.label = "a title".repeat(1 + pick(3)) + pick(9);
      else if (op === 4 && draft) { text.notice = `Your reply “${draft.text}” to conversation ${draft.of} was cancelled.`; text.draft = undefined; moved++; went++; }
      else if (op === 5 && text) { texts = texts.filter((one) => one !== text); went++; }
      else if (op === 6) room = pick(3) ? size() + pick(60) : 1e6;
      ops.push(`${op}`);
      drawn();
      const saved = window.saveDrafts(), values = [...store.values()].sort(), where = `seed ${seed}, steps ${ops.join(" ")}`;
      if (!saved) refusals++;
      // One that was there still is, in some way it was told; and all is there as it is now when that is what it says.
      for (const one of texts) if (there.has(one)) expect([where, one.told, isThere(one)]).toEqual([where, one.told, true]);
      if (saved) expect([where, ...values]).toEqual([where, ...new Set(texts.map(told).sort())]);
      // However often a field is typed in: one entry for each text there is, and for each that went while something is refused.
      if (saved) went = 0;
      expect([where, store.size <= texts.length + went]).toEqual([where, true]);
      if (op === 7) {
        const before = texts.filter(isThere);
        window = await start(store, setItem);
        restarts++;
        for (const one of before) expect([where, one.told, one.told.some((way) => window.notices.includes(way))]).toEqual([where, one.told, true]);
        texts = window.notices.map((notice) => ({ told: [notice], notice }));
        // Nothing had to be written for them to be there at the next start too.
        for (const one of texts) expect([where, one.told, isThere(one)]).toEqual([where, one.told, true]);
      }
    }
  }
  // It went where it was meant to go.
  expect([restarts > 300, refusals > 300, moved > 100, again > 50]).toEqual([true, true, true, true]);
}, 30000);
