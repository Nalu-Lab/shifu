import { expect, it } from "vitest";
import { draftFor, draftKeys, keepDraft, pruneDrafts, waitOf } from "./drafts";

const key = (name: string, wait: string, ...ask: string[]) => JSON.stringify([name, "s", "%1", wait, ...ask]);

it("keeps each draft under its own conversation, wait and question until it is emptied or its wait is over", () => {
  const a = key("a", "w1", "ask-1");
  keepDraft(a, "half an answer");
  keepDraft(key("b", "w2"), "a reply");
  expect(draftFor(a)).toBe("half an answer");
  for (const other of [key("a", "w1", "ask-2"), key("a", "w3", "ask-1"), key("a", "w1"), null]) expect(draftFor(other)).toBe("");
  // The question can leave the list for a moment while its wait goes on.
  pruneDrafts(new Set([waitOf(a)]));
  expect(draftKeys()).toEqual([a]);
  keepDraft(a, "  ");
  expect(draftKeys()).toEqual([]);
});
