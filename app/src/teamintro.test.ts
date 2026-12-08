import { afterEach, describe, expect, it } from "vitest";
import type { AgentView } from "./format";
import { setChinese } from "./i18n";
import { isTeam, type Task } from "./tasks";
import { leadChoices, leadExplanation, teamExplanation, teamIntroAtStart, teamPlan } from "./teamintro";

const agent = (name: string, kind: string, title: string): AgentView =>
  ({ name, kind, cwd: "/w", dir_name: "w", branch: null, title, status: "idle", status_since: 1, last_message: null, exited: false });
const task = (id: string, agents: string[], extra: Partial<Task> = {}): Task =>
  ({ id, project: "/w", name: id, auto_name: false, created_at: 1, agents, ...extra });

const agents = [agent("c1", "claude", "Plan"), agent("x1", "codex", "Review"), agent("k1", "kimi", "Review"), agent("s1", "claude", "Solo"), agent("i1", "terminal", "Install")];
const names: Record<string, string> = { claude: "Claude", codex: "Codex", kimi: "Kimi", terminal: "Terminal" };

describe("Team mode", () => {
  afterEach(() => setChinese(true));

  it("is on only where a task says team: a task with no mode recorded is Simple", () => {
    expect(isTeam(task("t", []))).toBe(false);
    expect(isTeam(task("t", [], { mode: "simple" }))).toBe(false);
    expect(isTeam(task("t", [], { mode: "Team" }))).toBe(false);
    expect(isTeam(task("t", [], { mode: "team" }))).toBe(true);
  });

  it("lists each task of several conversations with its stored lead first, naming the agent beside the title", () => {
    const tasks = [task("many", ["c1", "x1", "k1"]), task("one", ["s1"])];
    const got = leadChoices(tasks, agents, { many: ["k1", "c1", "x1"] }, (kind) => names[kind]);
    expect(got).toEqual([{
      task: "many",
      label: "many",
      lead: "k1",
      options: [{ name: "k1", label: "Review · Kimi" }, { name: "c1", label: "Plan · Claude" }, { name: "x1", label: "Review · Codex" }],
    }]);
  });

  it("tells apart two conversations with the same title and agent by their own names", () => {
    const twins = [agent("x1", "codex", "Review"), agent("x2", "codex", "Review"), agent("c1", "claude", "Plan")];
    const got = leadChoices([task("t", ["x1", "x2", "c1"])], twins, {}, (kind) => names[kind]);
    expect(got[0].options.map((o) => o.label)).toEqual(["Review · Codex (x1)", "Plan · Claude", "Review · Codex (x2)"]);
  });

  it("without a stored order the first conversation the task started leads, as since 0.4.17", () => {
    expect(leadChoices([task("many", ["x1", "c1"])], agents, {}, (kind) => kind)[0].lead).toBe("x1");
  });

  it("leaves out a setup checklist's task and conversations that are gone", () => {
    expect(leadChoices([task("setup", ["i1", "s1"], { setup: true }), task("gone", ["c1", "ghost"])], agents, {})).toEqual([]);
  });

  it("shows the pop-up once, to someone updating with tasks", () => {
    expect(teamIntroAtStart(false, false, 2)).toBe("show");
    // Nothing made yet: saved as seen, so it does not turn up later as news.
    expect(teamIntroAtStart(false, false, 0)).toBe("settle");
    // A new person chooses the mode in the welcome guide.
    expect(teamIntroAtStart(false, true, 2)).toBe("settle");
    expect(teamIntroAtStart(true, false, 2)).toBe("none");
    // A preview with no backend, or a failed read, is not "not seen".
    expect(teamIntroAtStart(null, false, 2)).toBe("none");
  });

  it("turns Team on for the ticked tasks, keeping a picked lead only where it changed", () => {
    const rows = [
      { task: "a", on: true, lead: "c1", stored: "c1" },
      { task: "b", on: true, lead: "k1", stored: "x1" },
      { task: "c", on: false, lead: "s1", stored: "c1" },
    ];
    expect(teamPlan(rows, false, ["a", "b", "c", "d"])).toEqual({ tasks: ["a", "b"], leads: { b: "k1" }, all: false });
    // All tasks, and new ones: every task, ticked or not; a pick in an unticked row counts too.
    expect(teamPlan(rows, true, ["a", "b", "c", "d"])).toEqual({ tasks: ["a", "b", "c", "d"], leads: { b: "k1", c: "s1" }, all: true });
  });

  it("says in plain lines what a lead is and what Team mode adds", () => {
    setChinese(false);
    expect(leadExplanation()).toBe("The lead is the conversation the others report to, and where the task opens.");
    expect(teamExplanation()).toMatch(/lead the others report to, whose tab is marked Lead, a team bar listing the conversations that have no tab, results that come back .* drawer/);
    // The bar lists only the conversations without a tab of their own (#391), in both languages.
    setChinese(true);
    expect(teamExplanation()).toContain("团队栏列出没开成标签页的对话");
  });
});
