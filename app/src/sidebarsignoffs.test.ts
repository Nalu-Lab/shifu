import { afterEach, expect, it, vi } from "vitest";
import { sidebarSignoffs } from "./sidebarsignoffs";
import type { AwaitingSignoff } from "./tasks";

const row: AwaitingSignoff = { task_id: "t", task: "Login", at: 1, by: "codex", checked: "Logged in" };
afterEach(() => vi.unstubAllGlobals());

it("starts quiet, remembers both choices across restarts, and reads the latest records when shown", async () => {
  const storage = new Map<string, string>();
  vi.stubGlobal("localStorage", { getItem: (k: string) => storage.get(k), setItem: (k: string, v: string) => storage.set(k, v) });
  const load = vi.fn(async () => [row]);
  const apply = vi.fn();
  const start = () => sidebarSignoffs(load, apply, vi.fn());
  const first = start();
  await first.refresh();
  expect(load).not.toHaveBeenCalled();
  await first.setVisible(true);
  expect(apply).toHaveBeenLastCalledWith([row]);
  const next = start();
  expect(next.visible).toBe(true);
  load.mockResolvedValueOnce([]);
  await next.refresh();
  expect(apply).toHaveBeenLastCalledWith([]);
  await next.setVisible(false);
  await start().refresh();
  expect(load).toHaveBeenCalledTimes(2);
});

it("hides immediately and discards an outstanding read and its queued refresh", async () => {
  let finish!: (rows: AwaitingSignoff[]) => void;
  const load = vi.fn(() => new Promise<AwaitingSignoff[]>((resolve) => { finish = resolve; }));
  const apply = vi.fn();
  vi.stubGlobal("localStorage", { getItem: () => "1", setItem: vi.fn() });
  const view = sidebarSignoffs(load, apply, vi.fn());
  const first = view.refresh();
  const queued = view.refresh();
  await view.setVisible(false);
  expect(apply).toHaveBeenCalledWith([]);
  finish([row]);
  await Promise.all([first, queued]);
  expect(load).toHaveBeenCalledTimes(1);
  expect(apply).toHaveBeenCalledTimes(1);
});

it("never flashes results from before the user hid and reopened the list", async () => {
  vi.stubGlobal("localStorage", { getItem: () => "1", setItem: vi.fn() });
  let finish!: (rows: AwaitingSignoff[]) => void;
  const fresh = { ...row, checked: "Checked again" };
  const load = vi.fn(async () => [fresh]).mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  const apply = vi.fn();
  const view = sidebarSignoffs(load, apply, vi.fn());
  const pending = view.refresh();
  view.setVisible(false);
  const reopened = view.setVisible(true);
  finish([row]);
  await Promise.all([pending, reopened]);
  expect(apply.mock.calls).toEqual([[[]], [[fresh]]]);
});

it("reports only errors from the current selection", async () => {
  vi.stubGlobal("localStorage", { getItem: () => "1", setItem: vi.fn() });
  const load = vi.fn(async () => [row]).mockRejectedValueOnce("old read");
  const failed = vi.fn();
  const view = sidebarSignoffs(load, vi.fn(), failed);
  const pending = view.refresh();
  view.setVisible(false);
  await view.setVisible(true);
  await pending;
  expect(failed).not.toHaveBeenCalled();
  load.mockRejectedValueOnce("current read");
  await view.refresh();
  expect(failed).toHaveBeenCalledWith("current read");
});
