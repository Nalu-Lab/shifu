import { describe, expect, it } from "vitest";
import { type HostFigures, type Resources, ResourceFeed, closeEach, onScreenReporter, freeze, hostHint, idleToClose, loadSleepAfter, pressureWord, recheck, summary, toSleep, warningNotice, formatBytes, formatCpu } from "./memory";
import { setChinese } from "./i18n";
import type { Status } from "./format";

const GB = 1024 ** 3;
const mem = (name: string, bytes: number, resumable = true) => ({ name, bytes, processes: 2, cpu: 0, resumable });
const res = (over: Partial<Resources> = {}): Resources => ({
  agents: [],
  shifu: { app: 1, web: 1, tmux: 1, cpu: 0 },
  strays: [],
  host_total: 24 * GB,
  host_used_percent: 70,
  pressure: 1,
  swap_used: 5.7 * GB,
  swap_total: 7 * GB,
  warn: false,
  ...over,
});
type Seen = {
  name: string; label: string | null; title: string | null; status: Status; status_since: number; exited: boolean;
  rev: number; session_id: string | null; turn_done?: boolean; pending_questions?: string[];
  snoozed_until?: number;
};
const lookup = (agents: Seen[]) => (name: string) => agents.find((a) => a.name === name);
/** As the new hook writes it: waiting on a reply after a finished turn. */
const seen = (name: string, status: Status, label: string | null = null, more: Partial<Seen> = {}): Seen =>
  ({ name, label, title: null, status, status_since: 1000, exited: status === "exited", rev: 7, session_id: `s-${name}`, turn_done: status === "needs_reply", ...more });

describe("memory line", () => {
  it("shows GB from one binary gigabyte up, MB below", () => {
    expect(formatBytes(1.5 * 1024 ** 3)).toBe("1.5 GB");
    expect(formatBytes(480 * 1024 ** 2)).toBe("480 MB");
    expect(formatBytes(0)).toBe("0 MB");
    expect(formatBytes(1001 * 1024 ** 2)).toBe("1.0 GB");
  });

  it("counts the open agents and adds up their memory", () => {
    const r = {
      agents: [mem("a", 1024 ** 3), mem("b", 1024 ** 3 / 2)],
      shifu: { app: 1, web: 1, tmux: 1, cpu: 0 },
      strays: [],
      host_total: 1,
      host_used_percent: 25,
      pressure: 1,
      swap_used: 0,
      swap_total: 0,
      warn: false,
    };
    expect(summary(r)).toBe("2 个对话 · 1.5 GB");
  });

  it("leaves idle CPU blank and rounds the busy ones", () => {
    expect(formatCpu(0.4)).toBe("");
    expect(formatCpu(12.6)).toBe("13%");
    expect(formatCpu(180)).toBe("180%");
  });

  it("names the Mac's pressure only when it is not normal, with swap in the hint", () => {
    expect(pressureWord(1)).toBe("");
    expect(pressureWord(2)).toBe("内存紧张");
    expect(pressureWord(4)).toBe("内存告急");
    expect(hostHint(res())).toBe("本机 24.0 GB 内存用了 70%，交换 5.7 GB / 7.0 GB");
    expect(hostHint(res({ pressure: 2, swap_total: 0 }))).toBe("内存紧张：本机 24.0 GB 内存用了 70%");
    setChinese(false);
    try {
      expect(pressureWord(4)).toBe("Memory critical");
      expect(hostHint(res({ pressure: 2 }))).toBe("Memory tight: 70% of this Mac's 24.0 GB memory in use, swap 5.7 GB of 7.0 GB");
    } finally {
      setChinese(true);
    }
  });

  it("warns with the three biggest conversations and what can be done", () => {
    const r = res({ pressure: 2, agents: [mem("c-1", 2 * GB), mem("c-2", GB), mem("c-3", 512 * 1024 ** 2), mem("c-4", 1)] });
    const n = warningNotice(r, lookup([seen("c-1", "running", "大重构")]));
    expect(n.title).toBe("Mac 内存紧张");
    expect(n.body).toBe("最占内存：大重构 2.0 GB、c-2 1.0 GB、c-3 512 MB。点这条通知打开进程监控，看每个对话占多少。");
    setChinese(false);
    try {
      const en = warningNotice({ ...r, pressure: 4 }, lookup([]));
      expect(en.title).toBe("Mac memory is critical");
      expect(en.body).toBe("Biggest: c-1 2.0 GB, c-2 1.0 GB, c-3 512 MB. Click to open Process Monitor and see what each conversation uses.");
    } finally {
      setChinese(true);
    }
  });

  it("offers to close only finished, exactly resumable conversations that are not on screen", () => {
    const r = res({ agents: [
      mem("waiting", 3 * GB), mem("working", 2 * GB), mem("approve", GB), mem("front", GB), mem("split", GB),
      mem("question", GB), mem("older", GB), mem("codex-question", GB), mem("no-id", GB, false), mem("idle", 1), mem("gone", 1),
    ] });
    const find = lookup([
      seen("waiting", "needs_reply"),
      seen("working", "running"),
      seen("approve", "needs_approval"),
      seen("front", "needs_reply"),
      seen("split", "needs_reply"),
      // Waiting on an answer to its question: no finished turn on record.
      seen("question", "needs_reply", null, { turn_done: false }),
      // From before the marker existed: not offered until its next turn ends.
      seen("older", "needs_reply", null, { turn_done: undefined, rev: 0 }),
      seen("codex-question", "needs_reply", null, { pending_questions: ["Which branch?"] }),
      seen("no-id", "needs_reply"),
      seen("idle", "idle"),
      seen("gone", "exited"),
    ]);
    expect(idleToClose(r, find, new Set(["front", "split"])).map((a) => a.name)).toEqual(["waiting"]);
    expect(idleToClose(r, lookup([]), new Set())).toEqual([]);
  });

  it("puts to sleep only what the close offers, once it has waited the set hours, and not one refused as it is", () => {
    const r = res({ agents: [mem("old", 3 * GB), mem("new", 2 * GB), mem("shown", GB), mem("asking", GB)] });
    const now = 1000 + 5 * 3600;
    const find = lookup([
      seen("old", "needs_reply"),
      seen("new", "needs_reply", null, { status_since: now - 600 }),
      seen("shown", "needs_reply"),
      seen("asking", "needs_reply", null, { turn_done: false }),
    ]);
    const names = (hours: number, refused = new Map<string, number>()) =>
      toSleep(r, find, new Set(["shown"]), now, hours, refused).map((a) => a.name);
    expect(names(4)).toEqual(["old"]);
    expect(names(1)).toEqual(["old"]);
    expect(names(24)).toEqual([]);
    expect(names(0)).toEqual([]);
    // Refused at revision 7 (a dev server, say): left alone until its record changes.
    expect(names(4, new Map([["old", 7]]))).toEqual([]);
    expect(names(4, new Map([["old", 6]]))).toEqual(["old"]);
  });

  it("does not put a snoozed wait to sleep: asleep it would show no wait, and Not now would never bring it back", () => {
    const r = res({ agents: [mem("old", 3 * GB)] });
    const now = 1000 + 5 * 3600;
    const names = (until?: number) => toSleep(r, lookup([seen("old", "needs_reply", null, { snoozed_until: until })]), new Set(), now, 4).map((a) => a.name);
    expect(names(now + 3600)).toEqual([]);
    // Its time has come: it has been waiting since then, so it sleeps once that is the set hours ago.
    expect(names(now)).toEqual([]);
    expect(names(now - 4 * 3600 + 1)).toEqual([]);
    expect(names(now - 4 * 3600)).toEqual(["old"]);
    expect(names()).toEqual(["old"]);
    // Nor offered when the person frees memory by hand.
    expect(idleToClose(r, lookup([seen("old", "needs_reply", null, { snoozed_until: now + 60 })]), new Set(), now)).toEqual([]);
    // Snoozed after it was offered (the revision stays the same): left open when its turn to close comes.
    const before = lookup([seen("old", "needs_reply")]);
    const frozen = freeze(toSleep(r, before, new Set(), now, 4), before);
    const snoozed = lookup([seen("old", "needs_reply", null, { snoozed_until: Date.now() / 1000 + 3600 })]);
    expect(recheck(frozen, snoozed, new Set())).toEqual({ keep: [], skipped: ["old"] });
  });

  it("reads the sleep setting, four hours unless one of the choices was saved", () => {
    const store = (v: string | null) => ({ getItem: () => v });
    expect([null, "0", "1", "24", "3", "x"].map((v) => loadSleepAfter(store(v)))).toEqual([4, 0, 1, 24, 4, 4]);
  });

  it("closes exactly the conversations confirmed, skipping any that changed since", () => {
    const r = res({ agents: [mem("a", 2 * GB), mem("b", GB), mem("c", GB), mem("d", GB)] });
    const before = lookup([seen("a", "needs_reply", "甲"), seen("b", "needs_reply"), seen("c", "needs_reply"), seen("d", "needs_reply")]);
    const frozen = freeze(idleToClose(r, before, new Set()), before);
    expect(frozen.map((f) => [f.name, f.label, f.session_id, f.rev])).toEqual([
      ["a", "甲", "s-a", 7], ["b", "b", "s-b", 7], ["c", "c", "s-c", 7], ["d", "d", "s-d", 7],
    ]);
    // Meanwhile: b's record was saved again (same status, same second), c asked a question, d is now on screen.
    const after = lookup([
      seen("a", "needs_reply", "甲"),
      seen("b", "needs_reply", null, { rev: 8 }),
      seen("c", "needs_reply", null, { turn_done: false, rev: 8 }),
      seen("d", "needs_reply"),
      seen("e", "needs_reply"),
    ]);
    const { keep, skipped } = recheck(frozen, after, new Set(["d"]));
    expect(keep).toEqual([{ name: "a", session_id: "s-a", rev: 7 }]);
    expect(skipped).toEqual(["b", "c", "d"]);
  });

  it("closes one at a time, checking each right before it", async () => {
    const r = res({ agents: [mem("a", 3 * GB), mem("b", 2 * GB), mem("c", GB)] });
    let agents = [seen("a", "needs_reply"), seen("b", "needs_reply"), seen("c", "needs_reply")];
    let visible = new Set<string>();
    const find = (name: string) => agents.find((a) => a.name === name);
    const frozen = freeze(idleToClose(r, find, visible), find);
    const sent: string[] = [];
    const outcome = await closeEach(frozen, find, () => visible, async (s) => {
      sent.push(s.name);
      // While a is being closed, the user opens b in a split pane, and c fails in the backend.
      if (s.name === "a") visible = new Set(["b"]);
      if (s.name === "c") throw new Error("c is waiting on an answer to its question");
    });
    expect(sent).toEqual(["a", "c"]);
    expect(outcome.closed).toEqual(["a"]);
    expect(outcome.left).toEqual([
      { name: "b", why: "changed" },
      { name: "c", why: "Error: c is waiting on an answer to its question" },
    ]);
    agents = [];
  });

  it("tells the backend what is on screen whenever it changes, so an in-flight close can stop", () => {
    const sent: string[][] = [];
    const report = onScreenReporter((names) => sent.push(names));
    report(["a"]);
    report(["a"]);
    report(["b", "a"]);
    report(["a", "b"]);
    report([]);
    expect(sent).toEqual([["a"], ["a", "b"], []]);
  });

  it("hands every refresh's warning to the notification, the one after a close too", async () => {
    const answers = [res({ pressure: 1 }), res({ pressure: 2, warn: true, agents: [mem("a", GB)] })];
    const warned: string[] = [];
    const seenFigures: number[] = [];
    const feed = new ResourceFeed(
      async () => answers.shift() ?? res(),
      (r) => seenFigures.push(r.pressure),
      (title) => warned.push(title),
      lookup([]),
      async () => res(),
    );
    await feed.refresh();
    expect(warned).toEqual([]);
    // The refresh that follows closing conversations is where the warning arrives.
    await feed.refresh();
    expect(warned).toEqual(["Mac 内存紧张"]);
    expect(seenFigures).toEqual([1, 2]);
    expect(feed.latest?.pressure).toBe(2);
  });

  it("does not let an older poll's answer overwrite a newer one", async () => {
    const pending: ((r: Resources) => void)[] = [];
    const shown: number[] = [];
    const warned: string[] = [];
    const feed = new ResourceFeed(
      () => new Promise<Resources>((resolve) => pending.push(resolve)),
      (r) => shown.push(r.agents.length),
      (title) => warned.push(title),
      lookup([]),
      async () => res(),
    );
    // A slow poll from before a close, then the refresh after the close, which answers first.
    const beforeClose = feed.refresh();
    const afterClose = feed.refresh();
    pending[1](res({ agents: [] }));
    await afterClose;
    pending[0](res({ agents: [mem("closed", GB)], pressure: 2, warn: true }));
    await beforeClose;
    expect(shown).toEqual([0]);
    expect(feed.latest?.agents).toEqual([]);
    // The backend hands its one warning out once: it is delivered even from an answer that is not shown.
    expect(warned).toEqual(["Mac 内存紧张"]);
    // Polls that answer in order are all shown.
    const next = feed.refresh();
    pending[2](res({ agents: [mem("a", GB), mem("b", GB)] }));
    await next;
    expect(shown).toEqual([0, 2]);
  });

  it("puts the Mac's figures alone over the latest full ones, each part from the newest fetch that brought it", async () => {
    const full: ((r: Resources) => void)[] = [];
    const alone: ((h: HostFigures) => void)[] = [];
    const shown: Resources[] = [];
    const warned: string[] = [];
    const feed = new ResourceFeed(
      () => new Promise<Resources>((resolve) => full.push(resolve)),
      (r) => shown.push(r),
      (title, body) => warned.push(`${title} ${body}`),
      lookup([]),
      () => new Promise<HostFigures>((resolve) => alone.push(resolve)),
    );
    const host = (over: Partial<HostFigures>): HostFigures => ({ host_total: 24 * GB, host_used_percent: 70, pressure: 1, swap_used: 0, swap_total: 0, warn: false, ...over });
    const seenNow = () => shown.map((r) => [r.agents.length, r.host_used_percent, r.pressure]);
    // Before any full answer there is nothing to put them on; the warning is delivered all the same.
    const early = feed.refreshHost();
    alone[0](host({ pressure: 2, warn: true }));
    await early;
    expect(shown).toEqual([]);
    expect(warned).toEqual(["Mac 内存紧张 点这条通知打开进程监控，看每个对话占多少。"]);
    const first = feed.refresh();
    full[0](res({ agents: [mem("a", GB)] }));
    await first;
    // A slow scan is out; the Mac's figures read after it started are shown at once, and name the conversations as
    // last measured in the warning.
    const slow = feed.refresh();
    const between = feed.refreshHost();
    alone[1](host({ host_used_percent: 93, pressure: 4, warn: true }));
    await between;
    expect(warned[1]).toContain("a 1.0 GB");
    // The slow scan's conversations are shown; its Mac's figures, older than the read's, are not.
    full[1](res({ agents: [], host_used_percent: 60 }));
    await slow;
    // A read that a later scan overtook is not shown over it.
    const late = feed.refreshHost();
    const overtaking = feed.refresh();
    full[2](res({ agents: [], host_used_percent: 50 }));
    await overtaking;
    alone[2](host({ host_used_percent: 99 }));
    await late;
    expect(seenNow()).toEqual([[1, 70, 1], [1, 93, 4], [0, 93, 4], [0, 50, 1]]);
    expect(feed.latest?.host_used_percent).toBe(50);
  });
});
