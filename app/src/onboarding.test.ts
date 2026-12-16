import { afterEach, describe, expect, it } from "vitest";
import type { CliReport } from "./api";
import { setChinese } from "./i18n";
import { AGENTS } from "./models";
import {
  PRESELECT,
  canStart,
  emptyProjectsText,
  guideAgents,
  guideKind,
  guideLead,
  agentStepTitle,
  guideModes,
  leadStepNote,
  mergeProjects,
  partialNote,
  preselected,
  recordedTag,
  searchLabel,
  shouldShowGuide,
  startBlocker,
} from "./onboarding";

const report = (found: string[]): CliReport => ({
  agents: AGENTS.filter((a) => a.kind !== "terminal").map(({ kind }) => ({
    kind,
    name: kind,
    path: found.includes(kind) ? `/bin/${kind}` : null,
    install_url: `https://example.com/${kind}`,
  })),
  tmux: "/bin/tmux",
  shell_read: true,
});

describe("first-run guide", () => {
  afterEach(() => setChinese(true));

  it("shows only on a fresh start that was neither finished nor skipped", () => {
    expect(shouldShowGuide(0, false)).toBe(true);
    expect(shouldShowGuide(0, true)).toBe(false);
    expect(shouldShowGuide(1, false)).toBe(false);
  });

  it("offers the installed agents but not the plain terminal", () => {
    expect(guideAgents(report(["codex", "kimi"])).map((a) => a.kind)).toEqual(["codex", "kimi"]);
    expect(guideAgents(report([]))).toEqual([]);
  });

  it("keeps the default while it is installed, else takes the first found", () => {
    const agents = guideAgents(report(["codex", "kimi"]));
    expect(guideKind(agents, "kimi")).toBe("kimi");
    expect(guideKind(agents, "claude")).toBe("codex");
    expect(guideKind([], "claude")).toBeNull();
  });

  it("starts only with a ticked project, an agent and tmux", () => {
    const agents = guideAgents(report(["claude"]));
    expect(canStart(0, agents, report(["claude"]))).toBe(false);
    expect(canStart(1, [], report([]))).toBe(false);
    expect(canStart(1, agents, null)).toBe(false);
    expect(canStart(1, agents, { ...report(["claude"]), tmux: null })).toBe(false);
    expect(canStart(2, agents, report(["claude"]))).toBe(true);
  });

  it("ticks only the most recently changed project, so 开始 starts one agent", () => {
    const found = Array.from({ length: 8 }, (_, i) => ({ path: `/p${i}`, name: `p${i}`, git: true, modified: i }));
    expect(PRESELECT).toBe(1);
    expect(preselected(found)).toEqual(["/p7"]);
    expect(preselected([])).toEqual([]);
  });

  it("says why 开始 is greyed, in the order it is fixed", () => {
    setChinese(false);
    const agents = guideAgents(report(["claude"]));
    expect(startBlocker(1, agents, null)).toBe("Looking for agents…");
    expect(startBlocker(1, agents, { ...report(["claude"]), tmux: null })).toBe("Install tmux first");
    expect(startBlocker(1, [], report([]))).toBe("Install an agent first");
    expect(startBlocker(0, agents, report(["claude"]))).toBe("Tick a project first");
    expect(startBlocker(1, agents, report(["claude"]))).toBeNull();
    setChinese(true);
    expect(startBlocker(0, [], report([]))).toBe("需要先装一个 Agent");
    expect(startBlocker(0, agents, report(["claude"]))).toBe("勾选一个项目");
  });

  it("greys 开始 exactly when there is a reason", () => {
    const cases: [number, string[], boolean][] = [
      [0, ["claude"], true],
      [1, [], true],
      [1, ["claude"], true],
      [1, ["claude"], false],
    ];
    for (const [n, have, tmux] of cases) {
      const r = { ...report(have), tmux: tmux ? "/bin/tmux" : null };
      expect(canStart(n, guideAgents(r), r)).toBe(startBlocker(n, guideAgents(r), r) === null);
    }
  });

  it("names every guarded folder the search button opens, Downloads included", () => {
    setChinese(false);
    expect(searchLabel(["Desktop", "Documents", "Downloads"])).toBe("Search Desktop, Documents & Downloads");
    expect(searchLabel(["Desktop", "Downloads"])).toBe("Search Desktop & Downloads");
    expect(searchLabel(["Documents"])).toBe("Search Documents");
    setChinese(true);
    expect(searchLabel(["Desktop", "Documents", "Downloads"])).toBe("查找桌面、文稿和下载");
  });

  it("says nothing was found and what to do next", () => {
    setChinese(false);
    expect(emptyProjectsText(["Desktop", "Documents", "Downloads"])).toBe(
      "No projects in the usual code folders. Search Desktop, Documents & Downloads, or choose a folder.",
    );
    expect(emptyProjectsText([])).toBe("No projects found. Choose a folder to start.");
    setChinese(true);
    expect(emptyProjectsText(["Desktop"])).toBe("常用代码文件夹里没找到项目。可以查找桌面，或选一个文件夹。");
  });

  it("does not call a scan that ran out of time empty", () => {
    setChinese(false);
    expect(emptyProjectsText(["Desktop", "Documents", "Downloads"], true)).toBe(
      "The search stopped before it finished, with no projects found yet. Search Desktop, Documents & Downloads, or choose a folder.",
    );
    // After the guarded folders were searched too (nothing left), it still points at the folder picker.
    expect(emptyProjectsText([], true)).toBe("The search stopped before it finished, with no projects found yet. Choose a folder to start.");
    for (const left of [[], ["Desktop"]]) expect(emptyProjectsText(left, true)).not.toMatch(/No projects/);
    expect(partialNote()).toBe("The search stopped early; some projects may not be listed.");
    setChinese(true);
    expect(emptyProjectsText([], true)).toBe("查找没找完就停了，还没找到项目。选一个文件夹开始。");
    expect(emptyProjectsText([], true)).not.toBe(emptyProjectsText([]));
  });

  it("does not promise that agents ask before acting: their own settings decide", () => {
    setChinese(false);
    expect(guideLead()).toContain("each agent's own settings decide when it asks");
    expect(guideLead()).not.toMatch(/asks before/);
    setChinese(true);
    expect(guideLead()).toContain("由各 Agent 自己的设置决定");
    expect(guideLead()).not.toContain("先问你");
  });

  it("offers Simple and Team, Simple first, and calls the agent step the lead only in Team", () => {
    setChinese(false);
    expect(guideModes().map((m) => [m.mode, m.name])).toEqual([["simple", "Simple"], ["team", "Team"]]);
    expect(guideModes()[1].line).toBe("One lead; the others report to it, and with Reports back on in the team bar, finished work comes back by itself.");
    expect(agentStepTitle("simple")).toBe("Agent");
    expect(agentStepTitle("team")).toBe("Lead");
    expect(leadStepNote()).toBe("Each task starts with it: the other conversations report to it, and the task opens on it.");
    setChinese(true);
    expect(agentStepTitle("team")).toBe("组长");
  });

  it("lists a folder found twice once", () => {
    const a = { path: "/a", name: "a", git: true, modified: 1 };
    const b = { path: "/b", name: "b", git: false, modified: 2 };
    expect(mergeProjects([a], [{ ...a, modified: 9 }, b])).toEqual([a, b]);
  });

  it("lets a checked listing replace a recorded one, and drops a recorded one a check did not find", () => {
    const desk = { path: "/u/Desktop/Workspace/app", name: "app", git: false, modified: 9, from: "claude" as const, unverified: true };
    const gone = { path: "/u/Documents/old", name: "old", git: false, modified: 8, from: "codex" as const, unverified: true };
    const code = { path: "/u/code/x", name: "x", git: true, modified: 1 };
    const picked = { path: "/u/picked", name: "picked", git: false, modified: 5 };
    // The first scan, then the same again: nothing changes.
    expect(mergeProjects([picked], [desk, gone, code])).toEqual([picked, desk, gone, code]);
    expect(mergeProjects([picked, desk, gone, code], [desk, gone, code])).toEqual([picked, desk, gone, code]);
    // The tap's scan checked them: Desktop's is found (in place), Documents' is gone; what was picked stays.
    const found = { ...desk, unverified: undefined, git: true, modified: 10 };
    expect(mergeProjects([picked, desk, gone, code], [found, code], true)).toEqual([picked, found, code]);
  });

  it("ticks a checked folder before a recorded one, and a recorded one when it is all there is", () => {
    const desk = { path: "/u/Desktop/w", name: "w", git: false, modified: 9, from: "claude" as const, unverified: true };
    const code = { path: "/u/code/x", name: "x", git: true, modified: 1 };
    expect(preselected([desk, code])).toEqual(["/u/code/x"]);
    expect(preselected([desk])).toEqual(["/u/Desktop/w"]);
  });

  it("marks a recorded folder with the CLI that used it", () => {
    setChinese(false);
    const desk = { path: "/u/Desktop/w", name: "w", git: false, modified: 9, from: "codex" as const, unverified: true };
    expect(recordedTag(desk)?.text).toBe("used in Codex");
    expect(recordedTag({ ...desk, from: "claude" })?.text).toBe("used in Claude Code");
    expect(recordedTag({ ...desk, unverified: false })).toBeNull();
    setChinese(true);
    expect(recordedTag(desk)?.text).toBe("Codex 用过");
  });
});
