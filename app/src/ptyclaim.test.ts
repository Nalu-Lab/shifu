import { afterEach, beforeEach, expect, it, vi } from "vitest";

const calls = vi.hoisted(() => ({ log: [] as [string, unknown][], claimFailures: 0 }));
vi.mock("@tauri-apps/api/event", () => ({ listen: async () => () => undefined }));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: async (cmd: string, args: unknown) => {
    calls.log.push([cmd, args]);
    if (cmd === "pty_claim" && calls.claimFailures > 0) {
      calls.claimFailures--;
      throw new Error("claim lost");
    }
    return cmd === "term_attach" ? 7 : undefined;
  },
}));

beforeEach(() => {
  vi.resetModules();
  calls.log.length = 0;
  vi.useFakeTimers();
});
afterEach(() => {
  vi.runOnlyPendingTimers();
  vi.useRealTimers();
});

const claims = () => calls.log.filter(([cmd]) => cmd === "pty_claim");

it("retries a rejected startup claim, then attaches", async () => {
  calls.claimFailures = 1;
  const { ensurePtyClaim, startPtyBus } = await import("./ptybus");
  const { PAGE_OWNER, PAGE_STARTED, termAttach } = await import("./api");
  await startPtyBus();
  const attached = ensurePtyClaim().then(() => termAttach("claude-a", 80, 24));
  await vi.advanceTimersByTimeAsync(1000);
  await expect(attached).resolves.toBe(7);
  expect(claims()).toEqual([
    ["pty_claim", { owner: PAGE_OWNER, navigatedAt: PAGE_STARTED }],
    ["pty_claim", { owner: PAGE_OWNER, navigatedAt: PAGE_STARTED }],
  ]);
  expect(calls.log.at(-1)?.[0]).toBe("term_attach");
});

it("after a round of failed claims, the next attach claims again instead of staying dead", async () => {
  const { CLAIM_TRIES, ensurePtyClaim } = await import("./ptybus");
  calls.claimFailures = CLAIM_TRIES;
  const first = ensurePtyClaim();
  const failed = expect(first).rejects.toThrow("claim lost");
  await vi.advanceTimersByTimeAsync(10_000);
  await failed;
  expect(claims()).toHaveLength(CLAIM_TRIES);
  // The tab is closed and reopened (or the terminal reconnects): a new round, which succeeds.
  await expect(ensurePtyClaim()).resolves.toBeUndefined();
  expect(claims()).toHaveLength(CLAIM_TRIES + 1);
});
