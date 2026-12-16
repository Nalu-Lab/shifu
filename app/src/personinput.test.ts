import { describe, expect, it } from "vitest";
import { PERSON_INPUT_MS, sentByPerson } from "./personinput";

describe("sentByPerson (#393)", () => {
  it("counts keys, text, Enter and a click the program takes, right after the person's own input", () => {
    for (const data of ["y", "yes\r", "\r", "\x1b[A", "你好", "\x1b[<0;10;5M", "\x1b[<0;10;5m"]) {
      expect(sentByPerson(data, 5), JSON.stringify(data)).toBe(true);
    }
  });
  it("does not count what the terminal answers by itself, even right after a key", () => {
    for (const data of ["\x1b[?1;2c", "\x1b[>0;276;0c", "\x1b[12;40R", "\x1b[0n", "\x1b[I", "\x1b[O", "\x1b]11;rgb:0000/0000/0000\x07",
      "\x1b]10;rgb:ffff/ffff/ffff\x1b\\", "\x1bP1+r544e\x1b\\", "\x1b[?2026;2$y", "\x1b[4;2$y", "\x1b[?1;2c\x1b[>0;276;0c"]) {
      expect(sentByPerson(data, 5), JSON.stringify(data)).toBe(false);
    }
  });
  it("does not count a wheel turn or the mouse moving", () => {
    expect(sentByPerson("\x1b[<64;10;5M", 5)).toBe(false);
    expect(sentByPerson("\x1b[<35;10;5M", 5)).toBe(false);
    expect(sentByPerson("\x1b[<32;10;5M", 5)).toBe(false);
  });
  it("does not count anything with no key, click, paste or input-method text from the person just before", () => {
    expect(sentByPerson("y", PERSON_INPUT_MS + 1)).toBe(false);
    expect(sentByPerson("y", Infinity)).toBe(false);
  });
});
