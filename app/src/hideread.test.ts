import { afterEach, describe, expect, it, vi } from "vitest";
import type { AgentView } from "./format";
import { chooseHideRead, loadHideRead } from "./hideread";
import { nudgeNotice } from "./notify";
import { attentionCount, dismissWaitingFor, findAgent, getHideRead, getWaitingList, initSeen, initWaitingOpened, onError, setActiveAgent, setAgents, setHideRead, setTaskFile, setWindowFocused } from "./store";

afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe("the switch that hides the conversations that were read", () => {
  it("is on unless turned off, applies at once to the list, the badge and the daily nudge, and is remembered", () => {
    const saved = new Map<string, string>();
    vi.stubGlobal("localStorage", { getItem: (k: string) => saved.get(k) ?? null, setItem: (k: string, v: string) => void saved.set(k, v) });
    initSeen({});
    setTaskFile({ current: null, tasks: [{ id: "t", project: "/w", name: "T", auto_name: false, created_at: 1, agents: ["a"] }] });
    setAgents([{ name: "a", kind: "claude", status: "needs_reply", status_since: 1, wait_id: "A", last_message: "Which branch?" } as AgentView]);
    dismissWaitingFor("a");
    const counted = () => [getWaitingList().length, attentionCount(), nudgeNotice(getWaitingList(), 1e6) !== null];
    // Never touched, and nothing is written for it.
    setHideRead(false);
    loadHideRead();
    expect([counted(), saved.size]).toEqual([[0, 0, false], 0]);
    for (const [hide, stored, rows] of [[false, "0", [1, 1, true]], [true, "1", [0, 0, false]]] as const) {
      chooseHideRead(hide);
      expect(counted()).toEqual(rows);
      expect([...saved.values()]).toEqual([stored]);
      // The next start.
      setHideRead(!hide);
      loadHideRead();
      expect(counted()).toEqual(rows);
    }
  });

  it("a question in front stays until the person opens it, and a new one is listed again; an approval stays, opened too", () => {
    vi.useFakeTimers();
    initSeen({});
    initWaitingOpened({});
    setWindowFocused(true);
    setActiveAgent("a");
    setHideRead(true);
    // In front for five seconds, which reads it as far as its name in the sidebar goes.
    const waits = (wait_id: string, over: Partial<AgentView> = {}) => {
      setAgents([{ name: "a", kind: "claude", status: "needs_reply", status_since: 1, wait_id, last_message: "Which branch?", ...over } as AgentView]);
      vi.advanceTimersByTime(5000);
    };
    const listed = () => getWaitingList().map((w) => w.agent.wait_id);
    waits("A");
    expect([findAgent("a")?.mark, listed(), attentionCount()]).toEqual(["parked", ["A"], 1]);
    dismissWaitingFor("a");
    expect([listed(), attentionCount()]).toEqual([[], 0]);
    waits("B");
    expect(listed()).toEqual(["B"]);
    waits("C", { status: "needs_approval", waiting_for: "Bash：git push" });
    dismissWaitingFor("a");
    expect(listed()).toEqual(["C"]);
    setActiveAgent(null);
  });

  it("applies when it cannot be saved, and says so", () => {
    vi.stubGlobal("localStorage", { getItem: () => null, setItem: () => { throw new Error("full"); } });
    const said: string[] = [];
    onError((message) => said.push(message));
    chooseHideRead(true);
    expect([getHideRead(), said.length]).toEqual([true, 1]);
  });
});
