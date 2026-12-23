import { afterEach, describe, expect, it, vi } from "vitest";
import type { AgentView } from "./format";
import { chooseHideRead, loadHideRead } from "./hideread";
import { nudgeNotice } from "./notify";
import { attentionCount, dismissWaitingFor, getHideRead, getWaitingList, initSeen, onError, setAgents, setHideRead, setTaskFile } from "./store";

afterEach(() => vi.unstubAllGlobals());

describe("the switch that hides the conversations that were read", () => {
  it("is off until turned on, applies at once to the list, the badge and the daily nudge, and is remembered", () => {
    const saved = new Map<string, string>();
    vi.stubGlobal("localStorage", { getItem: (k: string) => saved.get(k) ?? null, setItem: (k: string, v: string) => void saved.set(k, v) });
    initSeen({});
    setTaskFile({ current: null, tasks: [{ id: "t", project: "/w", name: "T", auto_name: false, created_at: 1, agents: ["a"] }] });
    setAgents([{ name: "a", kind: "claude", status: "needs_reply", status_since: 1, wait_id: "A", last_message: "Which branch?" } as AgentView]);
    dismissWaitingFor("a");
    const counted = () => [getWaitingList().length, attentionCount(), nudgeNotice(getWaitingList(), 1e6) !== null];
    loadHideRead();
    expect(counted()).toEqual([1, 1, true]);
    chooseHideRead(true);
    expect(counted()).toEqual([0, 0, false]);
    // The next start.
    setHideRead(false);
    loadHideRead();
    expect(counted()).toEqual([0, 0, false]);
    chooseHideRead(false);
    loadHideRead();
    expect(counted()).toEqual([1, 1, true]);
  });

  it("applies when it cannot be saved, and says so", () => {
    vi.stubGlobal("localStorage", { getItem: () => null, setItem: () => { throw new Error("full"); } });
    const said: string[] = [];
    onError((message) => said.push(message));
    chooseHideRead(true);
    expect([getHideRead(), said.length]).toEqual([true, 1]);
  });
});
