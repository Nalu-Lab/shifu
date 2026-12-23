import { afterEach, describe, expect, it, vi } from "vitest";
import { chooseKeepReadQuestions, loadKeepReadQuestions } from "./readquestions";
import { getKeepReadQuestions, onError } from "./store";

afterEach(() => vi.unstubAllGlobals());

describe("the switch that keeps read questions", () => {
  it("is off until turned on, and remembered", () => {
    const saved = new Map<string, string>();
    vi.stubGlobal("localStorage", { getItem: (k: string) => saved.get(k) ?? null, setItem: (k: string, v: string) => void saved.set(k, v) });
    loadKeepReadQuestions();
    expect(getKeepReadQuestions()).toBe(false);
    chooseKeepReadQuestions(true);
    expect(getKeepReadQuestions()).toBe(true);
    loadKeepReadQuestions();
    expect(getKeepReadQuestions()).toBe(true);
    chooseKeepReadQuestions(false);
    loadKeepReadQuestions();
    expect(getKeepReadQuestions()).toBe(false);
  });

  it("applies when it cannot be saved, and says so", () => {
    vi.stubGlobal("localStorage", { getItem: () => null, setItem: () => { throw new Error("full"); } });
    const said: string[] = [];
    onError((message) => said.push(message));
    chooseKeepReadQuestions(true);
    expect(getKeepReadQuestions()).toBe(true);
    expect(said).toHaveLength(1);
    chooseKeepReadQuestions(false);
  });
});
