import { describe, expect, it } from "vitest";
import type { AgentView, Mark, Status } from "./format";
import { setChinese } from "./i18n";
import type { Task } from "./tasks";
import { teamChips } from "./teambar";

setChinese(false);

function agent(name: string, status: Status, title: string, mark?: Mark): AgentView {
  return { name, kind: "claude", cwd: "/w", dir_name: "w", branch: null, title, status, status_since: 100, last_message: null, exited: status === "exited", mark };
}
const task: Task = { id: "t", project: "/w", name: "t", auto_name: false, created_at: 1, agents: ["a", "b", "c"], mode: "team" };
const agents = [agent("a", "running", "Plan"), agent("b", "needs_approval", "Review"), agent("c", "idle", "Docs")];

describe("teamChips", () => {
  it("lists the task's conversations, the lead first, then the dragged order", () => {
    const chips = teamChips(task, agents, ["c", "a", "b"], ["a"], 160)!;
    expect(chips.map((c) => [c.name, c.lead, c.onScreen])).toEqual([["c", true, false], ["a", false, true], ["b", false, false]]);
    expect(chips.map((c) => c.label)).toEqual(["Docs", "Plan", "Review"]);
  });

  it("says which have a tab, so the bar lists only the others and each conversation has one place (#386)", () => {
    const chips = teamChips(task, agents, undefined, ["a"], 160, ["a", "c"])!;
    expect(chips.map((c) => [c.name, c.tab])).toEqual([["a", true], ["b", false], ["c", true]]);
    expect(chips.filter((c) => !c.tab).map((c) => c.name)).toEqual(["b"]);
    expect(teamChips(task, agents, undefined, [], 160)!.every((c) => !c.tab)).toBe(true);
  });

  it("marks who needs you and says their state as the sidebar does", () => {
    const chips = teamChips(task, agents, undefined, [], 160)!;
    const review = chips.find((c) => c.name === "b")!;
    expect(review.needsYou).toBe(true);
    expect(review.key).toBe("needs_approval");
    expect(review.line).toMatch(/^Needs your approval /);
    expect(chips.filter((c) => c.needsYou).map((c) => c.name)).toEqual(["b"]);
  });

  it("has no bar for a task of one conversation, or one whose others are gone", () => {
    expect(teamChips({ ...task, agents: ["a"] }, agents, undefined, [], 160)).toBeNull();
    expect(teamChips(task, [agents[0]], undefined, [], 160)).toBeNull();
  });

  it("has no bar for a Simple task: no mode recorded, as every task before Team mode existed", () => {
    expect(teamChips({ ...task, mode: undefined }, agents, ["c"], [], 160)).toBeNull();
    expect(teamChips({ ...task, mode: "simple" }, agents, ["c"], [], 160)).toBeNull();
  });
});
