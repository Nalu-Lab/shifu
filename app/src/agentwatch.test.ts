import { expect, it, vi } from "vitest";
import type { AgentView, Status } from "./format";
import { watchAgents } from "./agentwatch";

const agent = (status: Status): AgentView => ({
  name: "codex-trip", kind: "codex", cwd: "/trip", dir_name: "trip", branch: null,
  title: null, status, status_since: 1, last_message: null, exited: false,
});

it("catches up when the only stop event happened while restoring the first layout", async () => {
  let current = [agent("running")];
  const finished = [agent("idle")];
  await watchAgents(async () => {}, async () => finished, agents => { current = agents; });
  expect(current).toEqual(finished);
});

it("keeps a live stop event when an earlier catch-up read completes afterward", async () => {
  let emit!: (agents: AgentView[]) => void;
  let finish!: (agents: AgentView[]) => void;
  const read = new Promise<AgentView[]>(resolve => { finish = resolve; });
  const show = vi.fn();
  const ready = watchAgents(async listener => { emit = listener; }, () => read, show);
  await Promise.resolve();
  emit([agent("idle")]);
  finish([agent("running")]);
  await ready;
  expect(show.mock.calls).toEqual([[[agent("idle")]]]);
  emit([agent("running")]);
  expect(show).toHaveBeenLastCalledWith([agent("running")]);
});
