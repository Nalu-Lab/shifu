import { describe, expect, it } from "vitest";
import type { AgentView, Mark, Status } from "./format";
import { setChinese } from "./i18n";
import { inDraggedOrder, isOwnedDir, setupOnlyDirs, newTaskFolders, newTaskPreselect, ownershipKnown, ownTasks, pickFolder, projectsOf, type Task, folded, leadFirst, leadOrder, rowKey, rowSaid, runningMember, taskDoor, taskLead, taskLabel, taskStatus, waitingList, waitingPresentation, withPickedFolders } from "./tasks";

function agent(name: string, status: Status, since = 1, mark?: Mark, title: string | null = null): AgentView {
  return { name, kind: "claude", cwd: "/w", dir_name: "w", branch: null, title, status, status_since: since, last_message: null, exited: status === "exited", mark };
}

function task(id: string, project: string, created_at: number, agents: string[] = [], auto_name = true): Task {
  return { id, project, name: id, auto_name, created_at, agents };
}

describe("projectsOf", () => {
  it("groups by folder, newest task first inside, project with the newest task first", () => {
    const got = projectsOf([task("t1", "/w/a", 10), task("t2", "/w/b", 20), task("t3", "/w/a", 30), task("t4", "/w/b", 5)]);
    expect(got.map((p) => [p.name, p.tasks.map((t) => t.id)])).toEqual([
      ["a", ["t3", "t1"]],
      ["b", ["t2", "t4"]],
    ]);
  });

  it("is empty without tasks", () => {
    expect(projectsOf([])).toEqual([]);
  });

  it("puts pinned tasks first in their project, keeping the dragged order among the rest", () => {
    const tasks = [task("t1", "/w/a", 10), task("t2", "/w/a", 20), task("t3", "/w/a", 30)];
    const got = projectsOf(tasks, [], { "/w/a": ["t3", "t2", "t1"] }, new Set(["t1"]));
    expect(got[0].tasks.map((t) => t.id)).toEqual(["t1", "t3", "t2"]);
  });

  it("a dragged order comes first, and folders it does not name follow newest-first", () => {
    const tasks = [task("t1", "/w/a", 10), task("t2", "/w/b", 20), task("t3", "/w/c", 30)];
    expect(projectsOf(tasks, ["/w/a", "/w/b"]).map((p) => p.path)).toEqual(["/w/a", "/w/b", "/w/c"]);
    // A folder made after the last drag is not named yet, and still shows up instead of disappearing.
    expect(projectsOf(tasks, ["/w/c"]).map((p) => p.path)).toEqual(["/w/c", "/w/b", "/w/a"]);
  });

  it("an order naming a folder with no tasks left is ignored", () => {
    const tasks = [task("t1", "/w/a", 10), task("t2", "/w/b", 20)];
    expect(projectsOf(tasks, ["/w/gone", "/w/a"]).map((p) => p.path)).toEqual(["/w/a", "/w/b"]);
  });

  it("without an order the newest task's folder still comes first", () => {
    const tasks = [task("t1", "/w/a", 10), task("t2", "/w/b", 20)];
    expect(projectsOf(tasks, []).map((p) => p.path)).toEqual(["/w/b", "/w/a"]);
  });

  it("only changes task order within its own folder and still shows new tasks", () => {
    const tasks = [task("t1", "/w/a", 10), task("t2", "/w/b", 40), task("t3", "/w/a", 50), task("t4", "/w/a", 30)];
    const got = projectsOf(tasks, [], { "/w/a": ["t1", "t3", "t-gone"] });
    expect(got.map((p) => [p.name, p.tasks.map((t) => t.id)])).toEqual([
      ["a", ["t1", "t3", "t4"]],
      ["b", ["t2"]],
    ]);
  });
});

describe("taskLead", () => {
  const trip = task("trip", "/w", 1, ["codex-trip", "claude-trip", "kimi-trip"]);
  const members = [agent("outside", "running"), agent("kimi-trip", "needs_reply", 1, "new"), agent("claude-trip", "running", 2), agent("codex-trip", "idle")];

  it("is the first conversation the task started, whatever their states", () => {
    expect(taskLead(trip, members)?.name).toBe("codex-trip");
    // Not the status-first order the sidebar used before (#355): the lead does not move when a state changes.
    expect(taskLead(trip, [...members].reverse())?.name).toBe("codex-trip");
  });

  it("is the first of the dragged order, which may name only some of them", () => {
    expect(taskLead(trip, members, ["claude-trip", "codex-trip"])?.name).toBe("claude-trip");
    expect(taskLead(trip, members, ["gone", "outside", "kimi-trip"])?.name).toBe("kimi-trip");
  });

  it("skips a conversation that no longer exists, and is undefined for an empty task", () => {
    expect(taskLead(trip, members.filter((a) => a.name !== "codex-trip"))?.name).toBe("claude-trip");
    expect(taskLead(task("empty", "/w", 1), members)).toBeUndefined();
  });

  it("lists the lead first, then the dragged order", () => {
    expect(leadFirst(trip, members, ["kimi-trip", "claude-trip", "codex-trip"]).map((a) => a.name)).toEqual(["kimi-trip", "claude-trip", "codex-trip"]);
    // Without an order the lead still comes first, the rest by status.
    expect(leadFirst(trip, members).map((a) => a.name)).toEqual(["codex-trip", "kimi-trip", "claude-trip"]);
  });

  it("makes a conversation the lead by putting it first and keeping the rest as shown", () => {
    expect(leadOrder(trip, members, undefined, "claude-trip")).toEqual(["claude-trip", "codex-trip", "kimi-trip"]);
    expect(taskLead(trip, members, leadOrder(trip, members, undefined, "claude-trip"))?.name).toBe("claude-trip");
  });
});

describe("taskDoor", () => {
  const trip = task("trip", "/w", 1, ["codex-trip", "claude-trip", "kimi-trip"]);

  it("opens on the lead, even when another conversation is working", () => {
    const busy = [agent("codex-trip", "idle"), agent("claude-trip", "running"), agent("kimi-trip", "running")];
    expect(taskDoor(trip, busy)?.name).toBe("codex-trip");
    expect(taskDoor(trip, busy, ["kimi-trip"])?.name).toBe("kimi-trip");
  });

  it("opens on a conversation that needs the user first, an approval before a reply", () => {
    const waiting = [agent("codex-trip", "running"), agent("claude-trip", "needs_reply", 1, "new"), agent("kimi-trip", "needs_approval", 5)];
    expect(taskDoor(trip, waiting)?.name).toBe("kimi-trip");
    expect(taskDoor(trip, waiting.slice(0, 2))?.name).toBe("claude-trip");
  });

  it("opens an exited lead too: opening it is what resumes it", () => {
    expect(taskDoor(trip, [agent("codex-trip", "exited"), agent("claude-trip", "idle")])?.name).toBe("codex-trip");
  });
});

describe("folded", () => {
  const simple = task("trip", "/w", 1, ["codex-trip", "claude-trip", "kimi-trip", "qwen-trip"]);
  const trip: Task = { ...simple, mode: "team" };

  it("speaks of who asks in a Simple task, else of who works; when nobody does, of the first, whom a click does not open", () => {
    const of = (over: Record<string, AgentView>, order?: string[]) => {
      const got = folded(simple, simple.agents.map((name) => over[name] ?? agent(name, "idle")), order, 10)!;
      return [got.lead.name, got.opens, got.text];
    };
    // Read, and not answered yet.
    const asks = (name: string) => ({ ...agent(name, "needs_reply", 1, "parked"), last_message: "继续吗？", wait_kind: "turn_question" as const });
    expect(of({ "claude-trip": agent("claude-trip", "running"), "kimi-trip": asks("kimi-trip") })).toEqual(["kimi-trip", true, "待回复  +3：1 运行中，2 空闲"]);
    expect(of({ "claude-trip": asks("claude-trip"), "kimi-trip": agent("kimi-trip", "needs_approval") }, ["kimi-trip"])[0]).toBe("kimi-trip");
    expect(of({ "claude-trip": agent("claude-trip", "running"), "qwen-trip": agent("qwen-trip", "running") })).toEqual(["claude-trip", true, "运行中  +3：1 运行中，2 空闲"]);
    expect(of({ "claude-trip": agent("claude-trip", "needs_reply", 1, "new") })).toEqual(["codex-trip", false, "空闲  +3：1 做完了，2 空闲"]);
    // Not now: until its time comes, or for good without anyone at work.
    const later = (over: AgentView, snoozed_until = 11) => ({ ...over, snoozed_until });
    for (const wait of [agent("kimi-trip", "needs_approval"), asks("kimi-trip")]) {
      expect(of({ "claude-trip": agent("claude-trip", "running"), "kimi-trip": later(wait) }).slice(0, 2)).toEqual(["claude-trip", true]);
      expect(of({ "claude-trip": agent("claude-trip", "running"), "kimi-trip": later(wait, 10) }).slice(0, 2)).toEqual(["kimi-trip", true]);
      expect(of({ "kimi-trip": later(wait) }).slice(0, 2)).toEqual(["codex-trip", false]);
    }
  });

  it("says a Team task's lead's state and counts the others, most urgent first", () => {
    const members = [agent("codex-trip", "running"), agent("claude-trip", "needs_reply", 1, "new"), agent("kimi-trip", "needs_approval"), agent("qwen-trip", "needs_reply", 1, "new")];
    const got = folded(trip, members, undefined, 10);
    expect([got?.lead.name, got?.opens, got?.leadKey, got?.counts]).toEqual(["codex-trip", true, "running", [["needs_approval", 1], ["new", 2]]]);
    expect(folded(trip, members, undefined, 10)?.text).toBe("运行中  +3：1 等你批准，2 做完了");
    setChinese(false);
    try {
      expect(folded(trip, members, undefined, 10)?.text).toBe("Running  +3: 1 needs your approval, 2 done");
    } finally {
      setChinese(true);
    }
  });

  it("is null for a task of one conversation, or none", () => {
    expect(folded(trip, [agent("codex-trip", "running")], undefined, 10)).toBeNull();
    expect(folded(trip, [], undefined, 10)).toBeNull();
  });
});

describe("taskStatus", () => {
  const t = task("t", "/w", 1, ["a", "b", "c", "gone"]);
  it("shows active work first, otherwise the most urgent remaining status", () => {
    expect(taskStatus(t, [agent("a", "idle"), agent("b", "needs_reply", 1, "new"), agent("c", "running")])).toBe("running");
    expect(taskStatus(t, [agent("a", "exited"), agent("b", "idle")])).toBe("idle");
    expect(taskStatus(t, [agent("a", "needs_reply", 1, "new"), agent("b", "needs_approval", 99)])).toBe("needs_approval");
    // a parked reply ranks below a running agent
    expect(taskStatus(t, [agent("a", "needs_reply", 1, "parked"), agent("b", "running")])).toBe("running");
    expect(taskStatus(t, [agent("a", "needs_reply", 1, "parked"), agent("b", "idle")])).toBe("parked");
  });
  it("ignores other tasks' agents and is null with none of its own", () => {
    expect(taskStatus(t, [agent("x", "needs_approval")])).toBeNull();
    expect(taskStatus(task("e", "/w", 1), [agent("a", "running")])).toBeNull();
  });

  it("keeps the parent running even when another child is done, asking, or awaiting approval", () => {
    for (const waiting of [agent("a", "needs_reply", 1, "new"), agent("a", "needs_approval"),
      { ...agent("a", "needs_reply", 1, "new"), last_message: "继续吗？" }]) {
      expect(taskStatus(t, [waiting, agent("b", "running")])).toBe("running");
      expect(waitingList([t], [waiting, agent("b", "running")]).map(w => w.agent.name)).toEqual(["a"]);
    }
  });

  it("does not show a completion check while a child is still starting", () => {
    expect(taskStatus(t, [agent("a", "needs_reply", 1, "new"), agent("b", "starting")], 30)).toBe("starting");
    expect(taskStatus(t, [agent("a", "starting"), agent("b", "running")])).toBe("running");
  });

  it("shows a startup check only when every starting child has passed the deadline", () => {
    const blocked = agent("a", "starting", 1000);
    expect(taskStatus(t, [blocked], 1059)).toBe("starting");
    expect(taskStatus(t, [blocked], 1060)).toBe("unready");
    expect(taskStatus(t, [blocked, agent("b", "starting", 1050)], 1060)).toBe("starting");
    expect(taskStatus(t, [blocked, agent("b", "starting", 1050)], 1110)).toBe("unready");
    expect(taskStatus(t, [blocked, agent("b", "running")], 1110)).toBe("running");
    expect(taskStatus(t, [agent("a", "idle"), agent("b", "needs_approval")], 1110)).toBe("needs_approval");
    expect(waitingList([t], [blocked])).toEqual([]);
  });

  it("keeps a read follow-up in the waiting area without adding unread attention", () => {
    const followup = { ...agent("a", "needs_reply", 1, "parked"), last_message: "继续吗？" };
    expect(taskStatus(t, [followup])).toBe("asked");
    expect(rowKey(followup)).toBe("asked");
    expect(waitingList([t], [followup]).map(w => w.agent.name)).toEqual(["a"]);
    expect(taskStatus(t, [followup, agent("b", "running")])).toBe("running");
    expect(taskStatus(t, [followup, agent("b", "needs_approval")])).toBe("needs_approval");
  });

  it("keeps a pending follow-up visible when another member has finished, regardless of read order", () => {
    const followup = { ...agent("a", "needs_reply", 20, "parked"), last_message: "继续吗？" };
    for (const mark of ["new", "parked"] as const) {
      for (const since of [1, 30]) {
        const completed = { ...agent("b", "needs_reply", since, mark), last_message: "已经完成。" };
        for (const members of [[completed, followup], [followup, completed]]) {
          expect(taskStatus(t, members)).toBe("asked");
          // The question comes first whichever waited longer: it blocks on the user, the result can wait.
          const expected = mark === "new" ? [followup, completed] : [followup];
          expect(waitingList([t], members).map(w => w.agent.name)).toEqual(expected.map(a => a.name));
        }
      }
    }
  });

  it("still prioritizes work, startup and approval over a follow-up mixed with completion", () => {
    const followup = { ...agent("a", "needs_reply", 20, "parked"), last_message: "继续吗？" };
    const completed = agent("b", "needs_reply", 1, "new");
    for (const status of ["running", "starting", "needs_approval"] as const) {
      expect(taskStatus(t, [followup, completed, agent("c", status, 1000)], 1059)).toBe(status);
    }
  });
});

describe("waitingList", () => {
  const tasks = [task("t1", "/w/a", 1, ["a1", "a2"]), task("t2", "/w/b", 2, ["b1", "b2", "b3"])];
  it("lists approvals first, then new replies, the longest wait first in each; parked ones stay out", () => {
    const got = waitingList(tasks, [
      agent("a1", "needs_reply", 50, "new"),
      agent("a2", "running", 1),
      agent("b1", "needs_approval", 90),
      agent("b2", "needs_reply", 20, "new"),
      agent("b3", "needs_reply", 1, "parked"),
      agent("orphan", "needs_reply", 1, "new"),
    ]);
    expect(got.map((w) => [w.agent.name, w.task.id])).toEqual([["b1", "t2"], ["b2", "t2"], ["a1", "t1"]]);
  });

  it("puts a longer-waiting approval above a newer one", () => {
    const got = waitingList(tasks, [agent("a1", "needs_approval", 80), agent("b1", "needs_approval", 30)]);
    expect(got.map((w) => w.agent.name)).toEqual(["b1", "a1"]);
  });

  it("keeps a question after it is read and removes it once the user answers", () => {
    const question = { ...agent("a1", "needs_reply", 30, "new"), waiting_for: "选 A 还是 B？" };
    expect(waitingList(tasks, [question]).map(w => w.agent.name)).toEqual(["a1"]);
    const read = { ...question, mark: "parked" as const };
    expect(waitingList(tasks, [read]).map(w => w.agent.name)).toEqual(["a1"]);
    expect(waitingList(tasks, [{ ...read, status: "running" as const, waiting_for: null }])).toEqual([]);
    expect(waitingList(tasks, [{ ...read, last_message: "完成了。", waiting_for: "完成了。" }])).toEqual([]);
  });

  it("keeps read questions from any local agent while excluding read completions and sample questions", () => {
    for (const kind of ["codex", "claude", "kimi"]) {
      const question = { ...agent("a1", "needs_reply", 30, "parked"), kind, waiting_for: "请回答“要用哪份？”" };
      const completed = { ...agent("a2", "needs_reply", 1, "parked"), kind, last_message: "完成了。" };
      const example = { ...agent("b1", "needs_reply", 1, "parked"), kind, last_message: "可以这样问：\n“设备编号是多少？”" };
      expect(waitingList(tasks, [example, completed, question]).map(w => w.agent.name)).toEqual(["a1"]);
    }
  });

  it("shows a running Codex conversation's explicit questions once and removes each as it is answered", () => {
    const running = { ...agent("a1", "running", 30), kind: "codex", pending_questions: ["先做哪个版本？", "要合并吗？"] };
    expect(waitingList(tasks, [running]).map(w => w.agent.name)).toEqual(["a1"]);
    expect(waitingPresentation(running)).toEqual({ status: "asked", text: "先做哪个版本？\n要合并吗？" });
    expect(taskStatus(tasks[0], [running])).toBe("running");
    expect(rowKey(running)).toBe("asked");
    const partlyAnswered = { ...running, pending_questions: ["要合并吗？"] };
    expect(waitingPresentation(partlyAnswered)).toEqual({ status: "asked", text: "要合并吗？" });
    expect(waitingList(tasks, [partlyAnswered])).toHaveLength(1);
    const answered = { ...running, pending_questions: [] };
    expect(waitingList(tasks, [answered])).toEqual([]);
    expect(waitingPresentation(answered)).toEqual({ status: "running", text: "" });
  });

  it("keeps approval priority while also displaying the unanswered question", () => {
    const approval = { ...agent("a1", "needs_approval", 50), kind: "codex", waiting_for: "运行检查", pending_questions: ["选哪个分支？"] };
    const running = { ...agent("b1", "running", 1), kind: "codex", pending_questions: ["确认范围吗？"] };
    expect(waitingList(tasks, [running, approval]).map(w => w.agent.name)).toEqual(["a1", "b1"]);
    expect(waitingPresentation(approval)).toEqual({ status: "needs_approval", text: "运行检查\n选哪个分支？" });
  });

  it("ignores pending-question hints for exited or non-Codex conversations and supports older records", () => {
    const pending = { ...agent("a1", "running"), kind: "codex", pending_questions: ["确认吗？"] };
    for (const record of [{ ...pending, kind: "claude" }, { ...pending, exited: true }, { ...pending, status: "exited" as const }])
      expect(waitingList(tasks, [record])).toEqual([]);
    expect(waitingPresentation(agent("a1", "running"))).toEqual({ status: "running", text: "" });
  });
});

describe("rowSaid", () => {
  const t = task("t", "/w", 1, ["a"]);
  const said = (view: Partial<AgentView>, listed = true) => {
    const a = { ...agent("a", "needs_reply"), ...view };
    const wait = waitingList([t], [a])[0];
    // The list is what decides: the case says whether it is on it.
    expect(!!wait).toBe(listed);
    return rowSaid(a, wait);
  };
  const reply = "## **Done.** See `notes.md`\n\nThe queue survives a restart.\n41 tests pass.";
  it("says what it waits for while it is in Waiting for you: the approval in words, the question, the closing line", () => {
    setChinese(false);
    expect(said({ status: "needs_approval", waiting_for: "Bash：git push `origin` **main**" })).toBe("Run: git push `origin` **main**");
    expect(said({ status: "needs_approval", waiting_for: null })).toBe("Needs your approval for an action");
    expect(said({ last_message: reply, waiting_for: "Merge it now?" })).toBe("Merge it now?");
    expect(said({ last_message: reply, waiting_for: "41 tests pass." })).toBe("41 tests pass.");
    expect(said({ status: "running", last_message: reply, ask: { id: "q", question: "Which\nregion?", options: [] } })).toBe("Which region?");
    expect(said({ kind: "codex", status: "running", last_message: reply, pending_questions: ["Which branch?", "Squash?"], pending_question_ids: ["1", "2"] })).toBe("Which branch?");
    // A question that is not worded as one, and a turn that was cut short: never the reply of the turn before.
    for (const waiting_for of ["Pick one:", "请选择分支："])
      expect(said({ last_message: reply, wait_kind: "question_tool", waiting_for })).toBe(waiting_for);
    // Nor when the tool did not say its question, in a record from before `silent` too.
    for (const over of [{}, { silent: true }]) expect(said({ last_message: "Deployed.", wait_kind: "question_tool", waiting_for: null, ...over })).toBe("");
    expect(said({ last_message: reply, silent: true })).toBe("");
    setChinese(true);
    expect(said({ status: "needs_approval", waiting_for: "Bash：git push" })).toBe("要运行：git push");
  });
  it("then the first line of its reply that says something, without Markdown marks", () => {
    const read = { mark: "parked" as const, waiting_for: "41 tests pass." };
    expect(said({ ...read, last_message: reply }, false)).toBe("Done. See notes.md");
    expect(said({ ...read, last_message: "\n---\n> 已经完成。\n下一步？\n好" }, false)).toBe("已经完成。");
    for (const last_message of [null, "", " \n"]) expect(said({ ...read, waiting_for: null, last_message }, false)).toBe("");
    expect(said({ ...read, waiting_for: null, last_message: reply, silent: true }, false)).toBe("");
  });
  it("keeps the sign, the flag or the issue number a reply begins with: only a mark with a space after it is Markdown", () => {
    const read = (last_message: string) => said({ mark: "parked", waiting_for: "More.", last_message: `${last_message}\nMore.` }, false);
    for (const line of ["-17% vs. yesterday.", "--dry-run is on.", "#587 is ready.", "+3 tests", ">=90% coverage", "__init__.py is gone"]) expect(read(line)).toBe(line);
    // "__" is bold around words, and part of a name. As in src/hook.rs.
    for (const [line, plain] of [["__Sources:__", "Sources:"], ["- __Next step:__ proceed?", "Next step: proceed?"], ["__init__.py and `__main__` are gone", "__init__.py and __main__ are gone"],
      ["See __one__, (__two words__) and __**three**__.", "See __one__, (two words) and three."], ["请看__来源：__第 2 条", "请看来源：第 2 条"], ["a__b c__d", "a__b c__d"],
      ["__ spaced __", "__ spaced __"], ["one __open and __two", "one __open and __two"], ["___x y___", "_x y_"], ["____", "____"]]) expect(read(line)).toBe(plain);
    for (const line of ["- Ready", "* Ready", "### Ready", "> Ready", ">Ready", ">- **Ready**", "---\nReady", "* * *\nReady"]) expect(read(line)).toBe("Ready");
  });
  it("shows a question that is read and still open, not the reply of the turn before", () => {
    const read = { ...agent("a", "needs_reply"), mark: "parked" as const, last_message: reply, waiting_for: "region?" };
    expect(rowSaid({ ...read, wait_kind: "question_tool", waiting_for: "Pick one:" }, undefined)).toBe("Pick one:");
    // The turn ended on the question itself, without a word of its own (#459).
    expect(rowSaid({ ...read, ask: { id: "q", question: "Which\nregion?", options: [] } }, undefined)).toBe("Which region?");
    expect(rowSaid({ ...read, kind: "codex", pending_questions: ["Which branch?", "Squash?"] }, undefined)).toBe("Which branch?");
  });
  it("is empty in every other state: the last message is the turn before", () => {
    for (const status of ["running", "starting", "idle", "exited"] as const) expect(said({ status, last_message: reply }, false)).toBe("");
    expect(rowSaid({ ...agent("a", "needs_approval"), last_message: reply }, undefined)).toBe("");
  });

  it("says that the beginning is missing when the hooks kept only the end of a line", () => {
    const line = `Do not deploy the build to production ${"or to the test machines ".repeat(60)}yet. Keep the earlier release.`;
    for (const limit of [200, 1000]) {
      const kept = line.slice(-limit);
      const old = { ...agent("a", "needs_reply", 1, "new"), last_message: line.slice(0, 300), waiting_for: kept };
      const [wait] = waitingList([task("t", "/w", 1, ["a"])], [old]);
      expect(rowSaid(old, wait)).toBe(`…${kept.trim()}`);
      expect(rowSaid(old, { ...wait, agent: { ...wait.agent, waiting_for: line.slice(0, limit - 1).trim() } })).toBe(line.slice(0, limit - 1).trim());
      // A question tool's words are cut at their end.
      expect(rowSaid({ ...old, wait_kind: "question_tool" }, undefined)).toBe(kept.trim());
    }
  });
});

describe("taskLabel", () => {
  const agents = [agent("a", "idle", 1, undefined, null), agent("b", "idle", 1, undefined, "修仙模拟器"), agent("c", "idle", 1, undefined, "别的话题")];
  it("a name the user typed always wins", () => {
    expect(taskLabel(task("手起的", "/w", 1, ["b"], false), agents)).toBe("手起的");
  });
  it("an auto name gives way to the first agent's topic", () => {
    expect(taskLabel(task("任务 3", "/w", 1, ["b", "c"]), agents)).toBe("修仙模拟器");
  });
  it("an auto name follows the first agent's tab name too", () => {
    const renamed = agents.map((a) => (a.name === "a" ? { ...a, label: "排版" } : a));
    expect(taskLabel(task("任务 3", "/w", 1, ["a", "c"]), renamed)).toBe("排版");
  });
  it("skips an agent without a topic, and falls back to the original name when none has one", () => {
    expect(taskLabel(task("任务 3", "/w", 1, ["a", "c"]), agents)).toBe("别的话题");
    expect(taskLabel(task("任务 3", "/w", 1, ["a"]), agents)).toBe("任务 3");
    expect(taskLabel(task("任务 3", "/w", 1, []), agents)).toBe("任务 3");
  });
});

describe("inDraggedOrder", () => {
  it("puts dragged conversations first in that order and keeps the rest in their given order", () => {
    const list = [agent("a", "running"), agent("b", "idle"), agent("c", "idle"), agent("d", "idle")];
    expect(inDraggedOrder(list, ["c", "gone", "a"]).map((x) => x.name)).toEqual(["c", "a", "b", "d"]);
    expect(inDraggedOrder(list, undefined).map((x) => x.name)).toEqual(["a", "b", "c", "d"]);
  });
});

describe("a folder picked for a new task", () => {
  it("becomes the selected folder, first in the list, without a second copy", () => {
    expect(pickFolder(["/w/old", "/w/new", "/w/other"], "/w/new")).toEqual({ folders: ["/w/new", "/w/old", "/w/other"], selected: "/w/new" });
    expect(pickFolder(["/w/old"], "/w/fresh")).toEqual({ folders: ["/w/fresh", "/w/old"], selected: "/w/fresh" });
  });

  it("shows in the sidebar as an empty project after the ones with tasks", () => {
    const projects = projectsOf([task("t1", "/w/a", 10)]);
    const got = withPickedFolders(projects, ["/w/fresh", "/w/a", "/w/fresh"]);
    expect(got.map((p) => [p.path, p.name, p.tasks.length])).toEqual([
      ["/w/a", "a", 1],
      ["/w/fresh", "fresh", 0],
    ]);
  });

  it("leaves out the pinned role folders and changes nothing when none was picked", () => {
    const projects = projectsOf([task("t1", "/w/a", 10)]);
    expect(withPickedFolders(projects, ["/w/pm"], new Set(["/w/pm", null]))).toEqual(projects);
    expect(withPickedFolders(projects, [])).toEqual(projects);
  });
});

describe("New Task outside the pinned roles' folders (#313)", () => {
  const owned = { roles: ["/h/pm", "/h/daily"], botsRoot: "/h/bots" };
  const tasks = [task("pm", "/h/pm", 30), task("old", "/w/old", 10), task("new", "/w/new", 20), task("cat", "/h/bots/tabby", 40)];

  it("tells Shifu's own folders by path, bots included whether or not their profiles could be read", () => {
    for (const path of ["/h/pm", "/h/daily", "/h/bots/tabby", "/h/bots/my-cat"]) expect(isOwnedDir(path, owned)).toBe(true);
    for (const path of ["/w/old", "/h/bots", "/h/bots/tabby/src", "/h/botsy/x", "/h/pm2"]) expect(isOwnedDir(path, owned)).toBe(false);
  });

  it("counts only the user's own tasks", () => {
    expect(ownTasks(tasks, owned).map((t) => t.id)).toEqual(["old", "new"]);
    expect(ownTasks([task("pm", "/h/pm", 1)], owned)).toEqual([]);
  });

  it("keeps the current task's folder while it is the user's own", () => {
    expect(newTaskPreselect("/w/old", tasks, owned)).toBe("/w/old");
  });

  it("falls back to the newest own project after the Project Manager or a bot was opened", () => {
    expect(newTaskPreselect("/h/pm", tasks, owned)).toBe("/w/new");
    expect(newTaskPreselect("/h/bots/tabby", tasks, owned)).toBe("/w/new");
    expect(newTaskPreselect(undefined, tasks, owned)).toBe("/w/new");
  });

  it("selects nothing when the user has no project yet, or while Shifu's folders are not known", () => {
    expect(newTaskPreselect("/h/pm", [task("pm", "/h/pm", 1)], owned)).toBeUndefined();
    expect(newTaskPreselect(undefined, [], owned)).toBeUndefined();
    expect(ownershipKnown({ roles: ["/h/pm", null], botsRoot: "/h/bots" })).toBe(false);
    expect(newTaskPreselect("/w/old", tasks, { roles: ["/h/pm", "/h/daily"], botsRoot: null })).toBeUndefined();
    // A project row's "+" names its folder; a role's or bot's never becomes the suggestion.
    expect(newTaskPreselect("/h/bots/cheddar", tasks, owned)).toBe("/w/new");
    expect(newTaskPreselect("/h/bots/cheddar", tasks, { roles: [null, "/h/daily"], botsRoot: null })).toBeUndefined();
  });

  it("leaves the setup checklist's install task out, unless the user works in that folder too", () => {
    const install = { ...task("setup", "/Users/me", 50), setup: true };
    expect(ownTasks([install], owned)).toEqual([]);
    expect(newTaskPreselect("/Users/me", [install], owned)).toBeUndefined();
    expect(newTaskPreselect("/Users/me", [install, ...tasks], owned)).toBe("/w/new");
    expect(newTaskFolders([install], [], [], owned)).toEqual([]);
    expect([...setupOnlyDirs([install], owned)]).toEqual(["/Users/me"]);
    // Chosen on purpose: a task of their own there, or a picked folder.
    const mine = task("mine", "/Users/me", 60);
    expect(newTaskPreselect("/Users/me", [install, mine], owned)).toBe("/Users/me");
    expect([...setupOnlyDirs([install, mine], owned)]).toEqual([]);
    expect([...setupOnlyDirs([install], owned, ["/Users/me"])]).toEqual([]);
    expect(newTaskFolders([install], [], ["/Users/me"], owned)).toEqual(["/Users/me"]);
  });

  it("never lists a role's or bot's folder, picked or not", () => {
    expect(newTaskFolders(tasks, [], ["/w/fresh", "/h/daily", "/h/bots/calico"], owned)).toEqual(["/w/new", "/w/old", "/w/fresh"]);
    expect(newTaskFolders([task("pm", "/h/pm", 1)], [], [], owned)).toEqual([]);
  });
});

describe("runningMember (opening a Simple task, as before #355)", () => {
  const trip = task("trip", "/w", 1, ["claude-trip", "codex-trip", "idle"]);
  const working = [agent("claude-trip", "idle"), agent("codex-trip", "running"), agent("idle", "idle")];
  it("keeps the active conversation while it works, else takes the first one working in sidebar order", () => {
    expect(runningMember(trip, working, null)?.name).toBe("codex-trip");
    expect(runningMember(trip, working, "idle")?.name).toBe("codex-trip");
    const both = [agent("claude-trip", "running"), agent("codex-trip", "running")];
    expect(runningMember(trip, both, null, ["codex-trip", "claude-trip"])?.name).toBe("codex-trip");
    expect(runningMember(trip, both, "claude-trip", ["codex-trip"])?.name).toBe("claude-trip");
    expect(runningMember(trip, [agent("claude-trip", "idle")], null)).toBeUndefined();
  });
});
