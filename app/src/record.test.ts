import { describe, expect, it, vi } from "vitest";
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
import { recordHead } from "./record";
import { tr } from "./i18n";

describe("record heads", () => {
  it("names the person in a question asked of them and in its answer", () => {
    const base = { at: 1, text: "Merge it?" };
    expect(recordHead({ ...base, kind: "asked", from: "claude-a", to: null })).toBe(tr("claude-a 问 你", "claude-a asked you"));
    expect(recordHead({ ...base, kind: "answered", from: null, to: "claude-a" })).toBe(tr("你 回答 claude-a", "you answered claude-a"));
    expect(recordHead({ ...base, kind: "withdrawn", from: "claude-a", to: null })).toBe(tr("claude-a 撤回问你的问题", "claude-a withdrew its question to you"));
    // Between conversations nothing changes, and a message whose sender is unknown stays unnamed.
    expect(recordHead({ ...base, kind: "asked", from: "claude-a", to: "codex-b" })).toBe(tr("claude-a 问 codex-b", "claude-a asked codex-b"));
    expect(recordHead({ ...base, kind: "told", from: null, to: "codex-b" })).toBe(tr("（未注明） → codex-b", "(unnamed) → codex-b"));
  });
});
