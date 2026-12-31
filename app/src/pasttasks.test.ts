import { describe, expect, it, vi } from "vitest";
import nativeCheck from "../../src/app_session/past.rs?raw";
import { setChinese } from "./i18n";
import { pastTaskError, deliverableLinks, PastTasks, PAST_TASKS_KEY, taskView, type PastCheck } from "./pasttasks";
import type { AgentView } from "./format";
import type { Task } from "./tasks";
import type { Draft } from "./store";

const member = (name: string): AgentView => ({ name, kind: "codex", cwd: "/fixture/project", dir_name: "project", branch: null, title: name,
  status: "needs_reply", status_since: 1, last_message: "Finished", exited: false, session_id: `session-${name}`, rev: 1, turn_done: true });
const task = (id = "t-1"): Task => ({ id, project: "/fixture/project", name: "Same task", auto_name: false, created_at: 1, agents: ["manager", "librarian", "mentor", "business", "data"], mode: "team" });
function storage() {
  const data = new Map<string, string>();
  return { data, getItem: (key: string) => data.get(key) ?? null, setItem: (key: string, value: string) => { data.set(key, value); } };
}
function scene() {
  const disk = storage();
  let tasks = [task(), task("t-2")];
  let agents = tasks[0].agents.map(member);
  let drafts: Draft[] = [];
  let fingerprint = "local-mac-original";
  let reasons: string[] = [];
  let unclear: string[] = [];
  const check = vi.fn(async (_id: string, _kept: string | null): Promise<PastCheck> => ({ fingerprint, reasons, unclear }));
  const changed = vi.fn();
  const past = new PastTasks(disk, check, changed);
  return { disk, past, check, changed, current: () => ({ tasks, agents, drafts }),
    setTasks: (value: Task[]) => { tasks = value; }, setAgents: (value: AgentView[]) => { agents = value; },
    setDrafts: (value: Draft[]) => { drafts = value; }, setFingerprint: (value: string) => { fingerprint = value; }, setReasons: (value: string[]) => { reasons = value; },
    setUnclear: (value: string[]) => { unclear = value; }, saved: () => JSON.parse(disk.getItem(PAST_TASKS_KEY) ?? '{"entries":[]}').entries.map((entry: { id: string }) => entry.id),
    move: () => past.move(tasks[0], agents, drafts, () => ({ tasks, agents, drafts })), reconcile: () => past.reconcile(tasks, agents, drafts) };
}

describe("local Past Tasks", () => {
  it("B1/B2 keeps one original task, order, pin/layout inputs, current task and all members through five cycles", async () => {
    const s = scene();
    const before = JSON.stringify(s.current());
    const startIds = s.current().tasks.map(task => task.id);
    for (let round = 0; round < 5; round++) {
      await s.move();
      expect(s.past.has("t-1")).toBe(true);
      expect(s.past.has("t-2")).toBe(false);
      expect(JSON.stringify(s.current())).toBe(before);
      expect(JSON.parse(s.disk.getItem(PAST_TASKS_KEY)!).entries).toHaveLength(1);
      s.past.returnToList("t-1");
      expect(s.past.has("t-1")).toBe(false);
      expect(JSON.parse(s.disk.getItem(PAST_TASKS_KEY)!).entries).toHaveLength(0);
    }
    expect(s.current().tasks.map(task => task.id)).toEqual(startIds);
    expect(s.disk.data.size).toBe(1);
  });
  it("B3 blocks drafts and reports the specific member before any backend check", async () => {
    const s = scene();
    s.setDrafts([{ of: "data", field: "reply", label: "Data Analyst", text: "do not lose this" }]);
    await expect(s.move()).rejects.toThrow("Data Analyst: unsent draft");
    expect(s.check).not.toHaveBeenCalled();
    expect(s.past.has("t-1")).toBe(false);
  });
  it.each(["working", "draft or input unknown", "question", "approval", "awaiting sign-off", "delivery unconfirmed", "background state unknown"])("B3 preserves a task blocked by %s", async reason => {
    const s = scene();
    s.setReasons([`data: ${reason}`]);
    await expect(s.move()).rejects.toThrow(`data: ${reason}`);
    expect(s.past.has("t-1")).toBe(false);
  });
  it("B6 lets a new event overtake an in-flight move", async () => {
    const s = scene();
    let finish!: (value: PastCheck) => void;
    s.check.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
    const moving = s.move();
    await Promise.resolve();
    s.setAgents(s.current().agents.map(agent => agent.name === "data" ? { ...agent, rev: 2, status: "needs_approval" } : agent));
    finish({ fingerprint: "old", reasons: [], unclear: [] });
    await expect(moving).rejects.toThrow("changed");
    expect(s.past.has("t-1")).toBe(false);
  });
  it.each(["approval", "membership", "session"])("B6 asks once when a member changes and restores the task on what the check finds: %s", async kind => {
    const s = scene(); await s.move(); s.check.mockClear();
    if (kind === "membership") s.setTasks([{ ...s.current().tasks[0], agents: ["data"] }]);
    else s.setAgents(s.current().agents.map(agent => agent.name === "data" ? { ...agent, rev: 2, ...(kind === "session" ? { session_id: "new-session" } : { status: "needs_approval" as const }) } : agent));
    if (kind === "approval") s.setReasons(["data: work or approval is pending"]); else s.setFingerprint("someone-else");
    const expected = JSON.stringify(s.current());
    await s.reconcile();
    expect(s.check).toHaveBeenCalledExactlyOnceWith("t-1", "local-mac-original");
    expect(s.past.has("t-1")).toBe(false);
    expect(s.saved()).toEqual([]);
    expect(JSON.stringify(s.current())).toBe(expected);
  });
  it("B6 restores at once on a draft in one of its members, and asks nothing", async () => {
    const s = scene(); await s.move(); s.check.mockClear();
    s.setDrafts([{ of: "data", field: "reply", label: "Data", text: "new draft" }]);
    s.past.drafted(s.current().tasks, s.current().drafts);
    expect(s.past.has("t-1")).toBe(false);
    expect(s.saved()).toEqual([]);
    expect(s.check).not.toHaveBeenCalled();
  });
  it("B6 restores for inbox/sign-off changes without waking any member", async () => {
    const s = scene(); await s.move();
    s.setFingerprint("new-message-or-signoff"); await s.past.recheck(["t-1"]);
    expect(s.past.has("t-1")).toBe(false);
    expect(s.current().agents.every(agent => agent.rev === 1)).toBe(true);
  });
  // #636: a member that slept, woke by itself or lost its pane. The check finds nothing against it.
  it.each(["asleep", "awake again", "ended"])("keeps a task whose member is %s, hidden the whole time", async how => {
    const s = scene(); await s.move(); s.changed.mockClear();
    s.setAgents(s.current().agents.map(agent => agent.name === "data" ? { ...agent, rev: 5, status_since: 9, turn_done: false,
      ...(how === "awake again" ? { status: "idle" as const } : { status: "exited" as const, exited: true, asleep: how === "asleep" }) } : agent));
    await s.reconcile();
    expect(s.past.has("t-1")).toBe(true);
    expect(s.saved()).toEqual(["t-1"]);
    expect(s.changed).not.toHaveBeenCalled();
  });
  it("asks nothing about a past task when something happens in another one", async () => {
    const s = scene(); await s.move(); s.check.mockClear();
    s.setAgents([...s.current().agents, member("elsewhere")]);
    s.setFingerprint("not to be read");
    await s.reconcile();
    await s.past.recheck(["t-2"]);
    s.past.typed("t-2");
    s.setDrafts([{ of: "elsewhere", field: "reply", label: "Elsewhere", text: "a draft" }]);
    s.past.drafted(s.current().tasks, s.current().drafts);
    expect(s.check).not.toHaveBeenCalled();
    expect(s.past.has("t-1")).toBe(true);
  });
  it.each(["throws", "unclear"])("shows a task whose state cannot be read (%s) and keeps its choice, which holds again once it can", async how => {
    const s = scene(); await s.move();
    if (how === "throws") s.check.mockRejectedValueOnce(new Error("unreadable")); else s.setUnclear(["data: background state is not confirmed"]);
    await s.past.recheck(["t-1"]);
    expect(s.past.has("t-1")).toBe(false);
    expect(s.saved()).toEqual(["t-1"]);
    s.setUnclear([]);
    await s.past.recheck(["t-1"]);
    expect(s.past.has("t-1")).toBe(true);
  });
  it("does not move a task with something unclear in it", async () => {
    const s = scene(); s.setUnclear(["data: the last turn is not confirmed finished"]);
    await expect(s.move()).rejects.toThrow("data: the last turn is not confirmed finished");
    expect(s.saved()).toEqual([]);
  });
  it("returns only the task that is typed into, also one shown because it could not be read", async () => {
    const s = scene(); await s.move();
    s.setUnclear(["data: unknown"]); await s.past.recheck(["t-1"]); s.check.mockClear();
    s.past.typed("t-1");
    expect(s.saved()).toEqual([]);
    expect(s.check).not.toHaveBeenCalled();
  });
  it("looks again when something comes to a task while it is being looked at, and only once however much does", async () => {
    const s = scene(); await s.move(); s.check.mockClear();
    let finish!: (value: PastCheck) => void;
    s.check.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
    const first = s.past.recheck(["t-1"]);
    await Promise.resolve();
    void s.past.recheck(["t-1"]); void s.past.recheck(["t-1", "t-1"]);
    s.setReasons(["data: messages are pending"]);
    finish({ fingerprint: "local-mac-original", reasons: [], unclear: [] });
    await first;
    expect(s.check).toHaveBeenCalledTimes(2);
    expect(s.past.has("t-1")).toBe(false);
  });
  it("never hides a task, not for a moment, on a look that something has overtaken", async () => {
    const s = scene(); await s.move();
    const hidden: boolean[] = [];
    const opened: PastTasks = new PastTasks(s.disk, s.check, () => hidden.push(opened.has("t-1")));
    let finish!: (value: PastCheck) => void;
    s.check.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
    const first = opened.reconcile(s.current().tasks, s.current().agents, []);
    await Promise.resolve();
    void opened.recheck(["t-1"]);
    s.setReasons(["data: messages are pending"]);
    finish({ fingerprint: "local-mac-original", reasons: [], unclear: [] });
    await first;
    expect(hidden).toEqual([false]);
  });
  it("looks again at whatever moment of a look something comes to the task", async () => {
    // Each moment a promise can settle in, from before the look begins to well after it ended.
    for (let moment = 0; moment < 24; moment++) {
      const s = scene(); await s.move(); s.check.mockClear();
      const first = s.past.recheck(["t-1"]);
      for (let tick = 0; tick < moment; tick++) await Promise.resolve();
      s.setReasons(["data: messages are pending"]);
      await Promise.all([first, s.past.recheck(["t-1"])]);
      expect(s.past.has("t-1"), `after ${moment} ticks`).toBe(false);
      expect(s.check.mock.calls.length, `after ${moment} ticks`).toBeLessThanOrEqual(2);
    }
  });
  it("forgets the choice of a task that is gone, and of none when the list could not be read", async () => {
    const s = scene(); await s.move();
    await s.past.reconcile([], [], []);
    expect(s.saved()).toEqual(["t-1"]);
    await s.past.reconcile([task("t-2")], s.current().agents, []);
    expect(s.saved()).toEqual([]);
  });
  it("B7 validates a restart against this Mac and never hides a same-name task by name", async () => {
    const s = scene(); await s.move();
    const restarted = () => new PastTasks(s.disk, s.check, () => {});
    const same = restarted();
    expect(same.has("t-1")).toBe(false);
    await same.reconcile(...[s.current().tasks, s.current().agents, []] as const);
    expect(same.has("t-1")).toBe(true);
    expect(same.has("t-2")).toBe(false);
    s.setFingerprint("another-mac");
    const other = restarted();
    await other.reconcile(s.current().tasks, s.current().agents, []);
    expect(other.has("t-1")).toBe(false);
    expect(s.saved()).toEqual([]);
  });
  it.each(["{", "null", '{"version":2,"entries":[]}', '{"version":1,"entries":[{},{}]}'])("B7 fails open on damaged preferences: %s", async saved => {
    const s = scene(); s.disk.setItem(PAST_TASKS_KEY, saved);
    const past = new PastTasks(s.disk, s.check, () => {});
    await past.reconcile(s.current().tasks, s.current().agents, []);
    expect(past.has("t-1")).toBe(false);
  });
  it("does not store task records, message bodies, questions, drafts or deliverable copies", async () => {
    const s = scene();
    s.setAgents(s.current().agents.map(agent => ({ ...agent, last_message: "PRIVATE MESSAGE BODY" })));
    await s.move();
    const saved = s.disk.getItem(PAST_TASKS_KEY)!;
    expect(saved).not.toContain("PRIVATE MESSAGE BODY");
    expect(saved.length).toBeLessThan(2000);
    s.past.setEnabled(false);
    expect(s.past.has("t-1")).toBe(false);
  });
  it("fails open on storage failures", async () => {
    const s = scene();
    const bad = new PastTasks({ getItem: () => null, setItem: () => { throw Error("quota"); } }, s.check, () => {});
    await expect(bad.move(s.current().tasks[0], s.current().agents, [], s.current)).rejects.toThrow("quota");
    expect(bad.has("t-1")).toBe(false);
  });
  it("read marks do not change the saved identity", () => {
    const s = scene(); const t = s.current().tasks[0];
    expect(taskView(t, s.current().agents)).toBe(taskView(t, s.current().agents.map(agent => ({ ...agent, mark: "parked" }))));
  });
  it("asks the backend nothing for sixty keys and once for one member's change, with a hundred past tasks", async () => {
    const tasks = Array.from({ length: 101 }, (_, n) => ({ ...task(`t-${n}`), agents: [`m-${n}`] }));
    let agents = tasks.map(task => member(task.agents[0]));
    const check = vi.fn(async (_id: string, _kept: string | null): Promise<PastCheck> => ({ fingerprint: "mark", reasons: [], unclear: [] }));
    const disk = storage();
    disk.setItem(PAST_TASKS_KEY, JSON.stringify({ version: 1, entries: tasks.slice(1).map(task => ({ id: task.id, fingerprint: "mark" })) }));
    const past = new PastTasks(disk, check, () => {});
    await past.reconcile(tasks, agents, []);
    expect(check).toHaveBeenCalledTimes(100);
    check.mockClear();
    const change = async (name: string, status: AgentView["status"]) => {
      agents = agents.map(agent => agent.name === name ? { ...agent, status, status_since: agent.status_since + 1 } : agent);
      await past.reconcile(tasks, agents, []);
    };
    // Every key goes to the terminal of the one task in the list, and is an input event in the page as well.
    for (let key = 0; key < 60; key++) { past.typed("t-0"); past.drafted(tasks, []); await past.reconcile(tasks, agents, []); }
    expect(check).toHaveBeenCalledTimes(0);
    await change("m-0", "running");
    expect(check).toHaveBeenCalledTimes(0);
    await change("m-7", "exited");
    expect(check.mock.calls).toEqual([["t-7", "mark"]]);
    expect(tasks.filter(task => past.has(task.id))).toHaveLength(100);
  });
  /** The backend's side of the rule is walked in `src/app_session/past_tests.rs`, over real records. Here it is a table:
   *  a task's mark counts what came to it, `asks` holds what each conversation asked its person and has no answer to,
   *  whatever its record says by now, and `unread` what cannot be read. */
  it("seeded random walk: a past task stays without a cause, comes back with one, and nothing else is touched", async () => {
    let seed = 0x636;
    const below = (end: number) => { seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0; return Math.floor(seed / 2 ** 32 * end); };
    const ids = ["t-1", "t-2", "t-3"];
    const names = ids.flatMap(id => [`${id}-a`, `${id}-b`]);
    const reached = new Map<string, number>();
    const note = (what: string) => reached.set(what, (reached.get(what) ?? 0) + 1);
    let steps = 0, checks = 0;
    for (let round = 0; round < 400; round++) {
      const disk = storage();
      const broken = { writes: false };
      const kept = { getItem: disk.getItem, setItem: (key: string, value: string) => { if (broken.writes) throw Error("quota"); disk.setItem(key, value); } };
      let tasks = ids.map(id => ({ ...task(id), agents: names.filter(name => name.startsWith(id)) }));
      let agents = names.map(member);
      let drafts: Draft[] = [];
      const came = new Map(ids.map(id => [id, 0]));
      const asks = new Map<string, string>(), damaged = new Set<string>(), boxes = new Set<string>();
      /** Something about this task cannot be told: a record, or a draft in a member's box. */
      const unread = { has: (id: string) => damaged.has(id) || tasks.find(task => task.id === id)!.agents.some(name => boxes.has(name)) };
      const waits = (id: string) => tasks.find(task => task.id === id)!.agents.filter(name => asks.has(name));
      /** The tasks in Past Tasks as the person sees it: moved there, and nothing has come to them since. */
      const there = new Set<string>();
      const asked: string[] = [];
      const check = async (id: string): Promise<PastCheck> => {
        checks++; asked.push(id);
        const answer = { fingerprint: `${id}:${came.get(id)}:${tasks.find(task => task.id === id)!.agents}`, reasons: waits(id).map(name => `${name}: ${asks.get(name)}`), unclear: unread.has(id) ? ["unclear"] : [] };
        for (let tick = below(3); tick >= 0; tick--) await Promise.resolve();
        if (damaged.has(id) && below(2)) throw Error("unreadable");
        return answer;
      };
      let past = new PastTasks(kept, check, () => {});
      const see = () => past.reconcile(tasks, agents, drafts);
      const owner = (name: string) => tasks.find(task => task.agents.includes(name))!.id;
      const change = (name: string, to: Partial<AgentView>) => { agents = agents.map(agent => agent.name === name ? { ...agent, rev: agent.rev! + 1, status_since: agent.status_since + 1, ...to } : agent); };
      /** Something that asks for the person came to this task. */
      const cause = (id: string) => { came.set(id, came.get(id)! + 1); there.delete(id); };
      for (let step = 0; step < 60; step++, steps++) {
        const name = names[below(names.length)], id = owner(name);
        const saved = disk.getItem(PAST_TASKS_KEY);
        asked.length = 0;
        // Written past Shifu's own fields, a recalled line say: only the member's input box tells of it.
        const what = ["clicked", "recalled", "recalled", "cleared", "slept", "slept", "ended", "woke", "lost panes", "restarted", "asked elsewhere", "went to work", "messaged", "messaged", "wants approval",
          "asks in words", "asks by tool", "asks in its transcript", "answered", "answered", "drafted", "sent", "typed", "moved a member", "damaged preference",
          "unreadable", "unreadable", "readable", "moved", "moved", "moved", "moved", "returned", "showed all"][below(34)];
        const ended = agents.find(agent => agent.name === name)!.exited;
        // Now and then the preference cannot be written; what the person sees is the same.
        broken.writes = !below(10);
        let own: string[] = [];
        switch (what) {
          case "slept": change(name, { status: "exited", exited: true, asleep: true, turn_done: false }); own = [id]; await see(); break;
          case "woke": change(name, { status: "starting", exited: false, asleep: false }); own = [id]; void see(); change(name, { status: "idle" }); await see(); break;
          case "lost panes": for (const one of names) change(one, { status: "exited", exited: true, asleep: false }); own = ids; await see(); break;
          case "restarted": past = new PastTasks(kept, check, () => {}); own = ids;
            expect(ids.some(id => past.has(id)), "nothing is hidden before it was looked at").toBe(false);
            await see(); break;
          case "asked elsewhere": {
            const other = ids[(ids.indexOf(id) + 1) % 3];
            cause(other); own = [other]; await past.recheck([other]); break;
          }
          case "ended": change(name, { status: "exited", exited: true, asleep: false }); own = [id]; await see(); break;
          case "went to work": change(name, { status: "running", exited: false }); asks.delete(name); cause(id); own = [id]; await see(); break;
          // Something else is looked at, and the message comes at any moment of that look, or just after it.
          case "messaged": {
            own = [id];
            const first = past.recheck([id]);
            for (let tick = below(16); tick > 0; tick--) await Promise.resolve();
            cause(id);
            await Promise.all([first, past.recheck([id])]); break;
          }
          case "wants approval": change(name, { status: "needs_approval", exited: false }); asks.set(name, "an approval"); cause(id); own = [id]; await see(); break;
          // Its record says so for as long as it is awake; asleep or ended, only the backend can tell.
          case "asks in words": change(name, { status: "needs_reply", exited: false, turn_done: true, wait_kind: "turn_question" }); asks.set(name, "a question in words"); cause(id); own = [id]; await see(); break;
          case "asks by tool": change(name, { status: "needs_reply", exited: false, turn_done: false, wait_kind: "question_tool" }); asks.set(name, "a question by tool"); cause(id); own = [id]; await see(); break;
          // No hook and no mark: the app's own reading of a live transcript tells, or the end of its conversation does.
          case "asks in its transcript":
            if (ended) break;
            if (below(2)) change(name, { status: "exited", exited: true }); else agents = agents.map(agent => agent.name === name ? { ...agent, pending_question_ids: [`q-${step}`] } : agent);
            asks.set(name, "a question in its transcript"); there.delete(id); own = [id]; await see(); break;
          case "answered": {
            const waiting = [...asks.keys()][0] ?? name, its = owner(waiting);
            asks.delete(waiting); change(waiting, { status: "needs_reply", exited: false, turn_done: true, wait_kind: "turn_done", pending_question_ids: [] }); cause(its); own = [its]; await see(); break;
          }
          case "drafted": drafts = [{ of: name, field: "reply", label: name, text: "half a reply" }]; there.delete(id); past.drafted(tasks, drafts); await see(); break;
          case "sent": drafts = []; await see(); break;
          // Any other key or click in its terminal: one look at that one task, or the one already due.
          case "clicked": case "recalled": case "cleared": {
            const before = checks, running = below(2) > 0;
            if (running) void past.recheck([id]);
            if (what === "recalled") boxes.add(name); else if (what === "cleared") boxes.delete(name);
            own = [id]; await past.recheck([id]);
            expect(checks - before, `${what}: looks`).toBeLessThanOrEqual(running ? 2 : 1); break;
          }
          case "typed": there.delete(id); try { past.typed(id); } catch (error) { expect(String(error)).toContain("quota"); } break;
          case "moved a member": {
            const to = ids[below(3)];
            if (to !== id) {
              tasks = tasks.map(task => ({ ...task, agents: task.id === to ? [...task.agents, name] : task.agents.filter(one => one !== name) }));
              there.delete(id); there.delete(to); own = [id, to];
            }
            await see(); break;
          }
          case "damaged preference":
            disk.setItem(PAST_TASKS_KEY, ["{", "null", '{"version":2,"entries":[]}', '{"version":1,"entries":[{}]}'][below(4)]); there.clear();
            past = new PastTasks(kept, check, () => {}); own = ids; await see(); break;
          case "unreadable": damaged.add(id); own = [id]; await past.recheck([id]); break;
          case "readable": damaged.clear(); boxes.clear(); own = ids; await past.recheck(ids); break;
          case "moved": {
            const against = waits(id).length > 0 || unread.has(id) || drafts.some(draft => owner(draft.of) === id) || broken.writes;
            const moving = past.move(tasks.find(task => task.id === id)!, agents, drafts, () => ({ tasks, agents, drafts }));
            own = [id];
            if (!against && !below(4)) { cause(id); void past.recheck([id]); await expect(moving).rejects.toThrow("changed"); note("overtaken"); }
            else if (against) {
              await expect(moving).rejects.toThrow(); note("move refused");
              for (const one of waits(id)) note(`refused with ${asks.get(one)}, ${agents.find(agent => agent.name === one)!.status}`);
            }
            else { await moving; there.add(id); }
            break;
          }
          case "returned": there.delete(id); try { past.returnToList(id); } catch (error) { expect(String(error)).toContain("quota"); } break;
          case "showed all": past.setEnabled(false); expect(ids.some(id => past.has(id))).toBe(false); past.setEnabled(true); break;
        }
        // Nothing here asks for another look: one that is left waiting now would wait until something else happens.
        expect(asked.every(id => own.includes(id)), `${what} ${id} asked about ${asked}`).toBe(true);
        for (const id of ids) {
          expect(past.has(id), `${what} ${name}: ${id}`).toBe(there.has(id) && !unread.has(id));
          note(`${what}: ${there.has(id) ? unread.has(id) ? "shown for now" : "stays" : "in the list"}`);
        }
        if (broken.writes) {
          if (what !== "damaged preference") expect(disk.getItem(PAST_TASKS_KEY)).toBe(saved);
          note("not written");
          broken.writes = false;
          past.returnToList("none");
        }
        // The choices themselves. One of a task that cannot be read may stand until it can, whatever came to it.
        const choices = (() => {
          try { return (JSON.parse(disk.getItem(PAST_TASKS_KEY)!).entries as { id: string }[]).flatMap(entry => entry.id ?? []); } catch { return []; }
        })();
        expect([...there].filter(id => !choices.includes(id)), `${what}: a choice was lost`).toEqual([]);
        expect(choices.filter(id => !there.has(id) && !unread.has(id)), `${what}: a choice outlived its task's place`).toEqual([]);
      }
    }
    expect(steps).toBe(24000);
    for (const what of ["slept", "ended", "woke", "lost panes", "restarted", "asked elsewhere", "went to work", "messaged", "wants approval", "asks in words", "asks by tool",
      "asks in its transcript", "answered", "drafted", "sent", "typed", "clicked", "recalled", "cleared", "moved a member", "unreadable", "readable", "returned", "showed all"]) {
      expect(reached.get(`${what}: stays`) ?? 0, `${what}: stays`).toBeGreaterThan(5);
      expect(reached.get(`${what}: in the list`) ?? 0, `${what}: in the list`).toBeGreaterThan(5);
    }
    for (const how of ["needs_reply", "exited"]) for (const what of ["words", "tool", "transcript"]) {
      const said = `refused with a question ${what === "words" ? "in words" : what === "tool" ? "by tool" : "in its transcript"}, ${how}`;
      expect(reached.get(said) ?? 0, said).toBeGreaterThan(5);
    }
    for (const what of ["slept: shown for now", "restarted: shown for now", "overtaken", "move refused", "not written"]) expect(reached.get(what) ?? 0, what).toBeGreaterThan(5);
    console.info(`Past Tasks page walk: ${steps} steps, ${checks} checks, ${reached.size} states, seed 0x636`);
  });
});

it("B4 finds only existing local file links, de-duplicates and strips source line labels", () => {
  expect(deliverableLinks("[Result](/fixture/report.csv) [Again](/fixture/report.csv) [Handoff](</fixture/HANDOFF.md:12>) [Unsafe](javascript:alert) [Web](https://example.com) [Relative](report.csv)"))
    .toEqual([{ label: "Again", path: "/fixture/report.csv" }, { label: "Handoff", path: "/fixture/HANDOFF.md" }]);
});

import { resumeOriginal } from "./pasttasks";
describe("B5 Resume Original Conversation", () => {
  function hooks() {
    const s = scene();
    const order: string[] = [];
    return { s, order, hooks: { returnToList: vi.fn((id: string) => { order.push(`return:${id}`); }),
      resume: vi.fn(async (...args: string[]) => { order.push(`resume:${args.join(":")}`); }),
      refresh: vi.fn(async () => { order.push("refresh"); }), current: s.current,
      open: vi.fn(async (task: string, name: string) => { order.push(`open:${task}:${name}`); }) } };
  }
  it("returns first, invokes one exact identity command, then opens only the requested member", async () => {
    const f = hooks();
    await resumeOriginal(f.s.current().tasks[0], f.s.current().agents[4], f.hooks);
    expect(f.hooks.resume).toHaveBeenCalledExactlyOnceWith("t-1", "data", "session-data", "/fixture/project", "codex");
    expect(f.hooks.open).toHaveBeenCalledExactlyOnceWith("t-1", "data");
    expect(f.order[0]).toBe("return:t-1"); expect(f.order.at(-1)).toBe("open:t-1:data");
    expect(f.s.current().agents.slice(0, 4).map(agent => agent.name)).toEqual(["manager", "librarian", "mentor", "business"]);
  });
  it("never opens or falls back to name-only launch when exact resume fails", async () => {
    const f = hooks(); f.hooks.resume.mockRejectedValueOnce(new Error("Original session not ready"));
    await expect(resumeOriginal(f.s.current().tasks[0], f.s.current().agents[4], f.hooks)).rejects.toThrow("not ready");
    expect(f.hooks.returnToList).toHaveBeenCalled(); expect(f.hooks.open).not.toHaveBeenCalled(); expect(f.hooks.refresh).not.toHaveBeenCalled();
  });
  it("does not open a changed member even after a successful command", async () => {
    const f = hooks();
    f.hooks.refresh.mockImplementationOnce(async () => { f.s.setAgents(f.s.current().agents.map(agent => ({ ...agent, session_id: "other" }))); });
    await expect(resumeOriginal(f.s.current().tasks[0], f.s.current().agents[4], f.hooks)).rejects.toThrow("identity changed");
    expect(f.hooks.open).not.toHaveBeenCalled();
  });
});

import { originalResumeOffered, ORIGINAL_RESUME_KINDS_KEY } from "./pasttasks";
/** Every text in the native check's source that has two words is one a person can be shown, with or without the name before it. */
const nativeReasons = () => [...new Set([...nativeCheck.replace(/^\s*\/\/.*$/gm, "")
  .matchAll(/"((?:[^"\\]|\\.)*)"/g)].map(([, text]) => text.replace(/^\{\w*\}: /, "")).filter(text => /[a-z] [a-z]/i.test(text)))];
it("has a text of its own in both languages for every reason of the native check", () => {
  const reasons = nativeReasons();
  for (const known of ["it ended without going to sleep: open it again and let it finish a turn first", "unanswered questions cannot be verified", "conversation record is unavailable",
    "Changes requested at sign-off", "a computer-use approval is still live"]) expect(reasons).toContain(known);
  try {
    for (const chinese of [true, false]) {
      setChinese(chinese);
      const unknown = pastTaskError("something new").split(":")[0];
      for (const reason of reasons) {
        const shown = pastTaskError(new Error(reason));
        expect(shown, reason).not.toContain(unknown);
        if (chinese) {
          expect(shown, reason).toMatch(/\p{Script=Han}/u);
          expect(shown, reason).not.toContain(reason.split(": ")[0]);
        } else if (reason === "unanswered questions cannot be verified") expect(shown).toMatch(/^its Codex transcript is missing or cannot be read, /);
        else expect(shown).toBe(reason);
        expect(pastTaskError(new Error(`data: ${reason}`)), reason).toBe(`data: ${shown}`);
      }
    }
  } finally { setChinese(true); }
});
it("keeps Resume Original Conversation off until that local kind is explicitly opted in", () => {
  const disk = storage();
  expect(originalResumeOffered("codex", disk)).toBe(false);
  disk.setItem(ORIGINAL_RESUME_KINDS_KEY, '["codex"]');
  expect(originalResumeOffered("codex", disk)).toBe(true);
  expect(originalResumeOffered("claude", disk)).toBe(false);
  disk.setItem(ORIGINAL_RESUME_KINDS_KEY, "{");
  expect(originalResumeOffered("codex", disk)).toBe(false);
});

import { pastTaskOrder } from "./pasttasks";
it("preserves historical order slots while active task rows are reordered", () => {
  expect(pastTaskOrder(["a", "past", "b", "c"], ["c", "a", "b"])).toEqual(["c", "past", "a", "b"]);
});
it("rejects an in-flight move overtaken by a pending-state reconciliation", async () => {
  const s = scene(); let finish!: (value: PastCheck) => void;
  s.check.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
  const moving = s.move(); await Promise.resolve(); await s.past.recheck(["t-1"]); finish({ fingerprint: "old", reasons: [], unclear: [] });
  await expect(moving).rejects.toThrow("changed"); expect(s.past.has("t-1")).toBe(false);
});
it("keeps a returned task visible in this window after preference writing fails", async () => {
  const s = scene(); await s.move();
  s.disk.setItem = () => { throw Error("quota"); };
  expect(() => s.past.returnToList("t-1")).toThrow("quota");
  await s.reconcile(); expect(s.past.has("t-1")).toBe(false);
});
it("uses the existing balanced file-link parser for parentheses and source anchors", () => {
  expect(deliverableLinks("[Result](/fixture/result(v2).csv#L12) [Handoff](</fixture/HANDOFF.md:12>)"))
    .toEqual([{ label: "Result", path: "/fixture/result(v2).csv" }, { label: "Handoff", path: "/fixture/HANDOFF.md" }]);
});
