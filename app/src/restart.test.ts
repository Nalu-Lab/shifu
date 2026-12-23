import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AgentView } from "./format";

// The menu's Restart and the guard it shares with Resume and Retry, without a window: the backend is a spy, the store
// a list set by each test.
const calls: string[] = [];
let agents: AgentView[] = [];
vi.mock("dockview", () => ({ createCloseButton: () => null, DefaultTab: class {} }));
vi.mock("./api", () => ({
  claudeReadFolders: async (name: string, review: boolean) => void calls.push("folders " + name + " " + review),
  agentRename: async () => undefined,
  agentsList: async () => [],
  agentRestart: async (name: string, confirmed: boolean) => void calls.push(`restart ${name}${confirmed ? " confirmed" : ""}`),
  agentResume: async (name: string) => void calls.push(`resume ${name}`),
  agentRetry: async (name: string) => void calls.push(`retry ${name}`),
  clipboardWrite: async () => undefined,
  pathOpen: async () => undefined,
}));
vi.mock("./store", () => ({
  findAgent: (name: string) => agents.find((a) => a.name === name),
  getAgents: () => agents,
  getAgentOrder: () => ({}),
  getTasks: () => [],
  getPinnedTasks: () => new Set(),
  markUnread: () => undefined,
  setTaskPinned: () => undefined,
  receiveAgents: () => undefined,
  reportError: () => undefined,
  subscribe: () => () => undefined,
}));

import { agentMenuItems, restartItem } from "./tab";
import { relaunchAllowed, restartConversation, setRelaunch } from "./launchfailure";

const view = (name: string, over: Partial<AgentView> = {}): AgentView => ({
  name, kind: "codex", cwd: "/w", dir_name: "w", branch: null, title: null, status: "needs_reply", status_since: 1,
  last_message: null, exited: false, session_id: "saved", restartable: true, ...over,
});
const hooks = { rename: () => undefined, end: () => undefined };
const labels = (name: string) => agentMenuItems(name, hooks).map((item) => item.label);

beforeEach(() => {
  calls.length = 0;
  agents = [];
});

describe("Ending a conversation", () => {
  it("checks for work again when End is clicked and keeps collapse separate", () => {
    const end = vi.fn();
    const putAway = vi.fn();
    agents = [view("a", { status: "idle" })];
    const items = agentMenuItems("a", { ...hooks, end, putAway });
    const ending = items.find(item => item.danger)!;
    expect(ending.confirmNow!()).toBe(false);
    for (const change of [{ status: "running" }, { status: "needs_approval" },
      { status: "needs_reply", turn_done: false }, { pending_questions: ["Which branch?"] }] as Partial<AgentView>[]) {
      agents = [view("a", change)];
      expect(ending.confirmNow!()).toBe(true);
    }
    items.find(item => item.run === putAway)!.run();
    expect(putAway).toHaveBeenCalledOnce();
    expect(end).not.toHaveBeenCalled();
  });

  it("is for the conversation the menu was opened for, whichever has its name by the click (#548)", () => {
    const end = vi.fn();
    agents = [view("a", { status: "running", created_at: 1 })];
    const ending = agentMenuItems("a", { ...hooks, end }).find(item => item.danger)!;
    const [opened] = agents;
    agents = [view("a", { created_at: 2, session_id: "another" })];
    ending.run();
    expect(end.mock.calls).toEqual([[opened]]);
  });
});

describe("Restart on a conversation's menu", () => {
  it("is offered for a running conversation its saved id brings back, Codex as much as Claude", () => {
    agents = [view("codex-a"), view("claude-b", { kind: "claude" })];
    expect(labels("codex-a")).toContain("重启");
    expect(labels("claude-b")).toContain("重启");
    // Before End, and its hint says what comes back and what is lost.
    expect(labels("codex-a").indexOf("重启")).toBeLessThan(labels("codex-a").findIndex((l) => l.startsWith("结束")));
    expect(restartItem(agents[0])[0].hint).toContain("同一个对话");
    expect(restartItem(agents[0])[0].hint).toContain("没发出的字");
  });

  it("is left out where it could lose the conversation, and where Resume already covers it", () => {
    agents = [
      view("no-id", { restartable: false, session_id: null }),
      view("older-shifu"),
      view("exited", { exited: true, status: "exited" }),
      view("asleep", { exited: true, status: "exited", asleep: true }),
    ];
    delete agents[1].restartable;
    for (const name of ["no-id", "older-shifu", "exited", "asleep"]) expect(labels(name), name).not.toContain("重启");
    expect(restartItem(undefined)).toEqual([]);
  });

  it("takes two clicks while the conversation works, one when it waits", () => {
    for (const status of ["running", "needs_approval"] as const) {
      agents = [view("busy", { status })];
      const [item] = restartItem(agents[0]);
      expect(item.hint).toBe("它还在干活");
      expect(item.confirmLabel).toBe("确认重启");
      expect(item.confirmNow?.()).toBe(true);
    }
    for (const status of ["needs_reply", "idle", "starting"] as const) {
      agents = [view("calm", { status })];
      const [item] = restartItem(agents[0]);
      expect(item.hint).not.toBe("它还在干活");
      expect(item.confirmNow?.()).toBe(false);
    }
  });

  it("asks first while a question it asked is open, not when its turn is simply over", () => {
    const asks = (over: Partial<AgentView>) => {
      agents = [view("q", over)];
      return restartItem(agents[0])[0].confirmNow?.();
    };
    expect(asks({ status: "needs_reply", turn_done: false })).toBe(true);
    expect(asks({ status: "needs_reply", pending_questions: ["Which branch?"] })).toBe(true);
    expect(asks({ status: "needs_reply", turn_done: true })).toBe(false);
    // A record from before the finished-turn marker says nothing either way.
    expect(asks({ status: "needs_reply" })).toBe(false);
  });

  it("asks for the confirmation after all when it started working while the menu was open", () => {
    agents = [view("calm", { status: "idle" })];
    const [item] = restartItem(agents[0]);
    agents = [view("calm", { status: "running" })];
    expect(item.confirmNow?.()).toBe(true);
  });

  it("asks the backend for a restart of that conversation, saying whether it was confirmed", async () => {
    agents = [view("codex-a")];
    const [calm] = restartItem(agents[0]);
    expect(calm.confirmNow?.()).toBe(false);
    calm.run();
    agents = [view("codex-a", { status: "running" })];
    const [busy] = restartItem(agents[0]);
    expect(busy.confirmNow?.()).toBe(true);
    busy.run();
    await Promise.resolve();
    expect(calls).toEqual(["restart codex-a", "restart codex-a confirmed"]);
  });
});

describe("the start guard Restart shares with Resume and Retry", () => {
  it("lets Restart through only for a running, restartable conversation, and Resume or Retry only for an exited one", () => {
    expect(relaunchAllowed(view("a"), "restart")).toBe(true);
    expect(relaunchAllowed(view("a", { restartable: false }), "restart")).toBe(false);
    expect(relaunchAllowed(view("a", { exited: true }), "restart")).toBe(false);
    expect(relaunchAllowed(view("a"), "resume")).toBe(false);
    expect(relaunchAllowed(view("a", { exited: true }), "resume")).toBe(true);
    expect(relaunchAllowed(view("a", { exited: true }), "retry")).toBe(true);
    expect(relaunchAllowed(undefined, "restart")).toBe(false);
  });

  it("goes through the relaunch main.ts installs, so a burst of clicks is one request", () => {
    const asked: string[] = [];
    const busy = new Set<string>();
    setRelaunch({
      run: (name, action) => {
        if (busy.has(name)) return;
        busy.add(name);
        asked.push(`${action} ${name}`);
      },
      busy: (name) => busy.has(name),
    });
    for (let i = 0; i < 3; i++) restartConversation("codex-a", false);
    expect(asked).toEqual(["restart codex-a"]);
  });
});

it("offers folder decisions only for the selected Claude chat", async () => {
  agents = [view("first", { kind: "claude" }), view("second")];
  const menu = agentMenuItems("first", hooks);
  for (const title of ["记住读取目录…", "管理只读目录…"]) {
    expect(labels("second")).not.toContain(title);
    await menu.find(item => item.label === title)!.run();
  }
  expect(calls).toEqual(["folders first false", "folders first true"]);
});
