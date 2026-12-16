import { describe, expect, it } from "vitest";
import { PERSON_INPUT_MS, answerKind, picksOption, sentByPerson } from "./personinput";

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

describe("answerKind (#393)", () => {
  it("a message sent with Enter submits; a key or click that is no navigation acts", () => {
    expect(answerKind("yes\r", 5)).toBe("submit");
    expect(answerKind("\r", 5)).toBe("submit");
    // A bracketed paste of several lines is a draft; Enter after it (in the same write or later) sends it.
    expect(answerKind("\x1b[200~one\rtwo\x1b[201~", 5)).toBe("act");
    expect(answerKind("\x1b[200~one\rtwo", 5)).toBe("act");
    expect(answerKind("\x1b[200~one\rtwo\x1b[201~\r", 5)).toBe("submit");
    for (const data of ["y", "1", "\x1b", "\x7f", "\x1b[<0;10;5M"]) expect(answerKind(data, 5), JSON.stringify(data)).toBe("act");
  });
  it("moving through the screen answers nothing: arrows, Home/End, Ctrl+End (back to latest), Page Up/Down", () => {
    for (const data of ["\x1b[A", "\x1b[B", "\x1bOA", "\x1b[H", "\x1b[F", "\x1b[1;5F", "\x1b[1;5H", "\x1b[5~", "\x1b[6~", "\x1b[A\x1b[A"]) {
      expect(answerKind(data, 5), JSON.stringify(data)).toBe("none");
    }
  });
  it("what the terminal sends by itself, or input with no key or click just before, answers nothing", () => {
    expect(answerKind("\x1b[?1;2c", 5)).toBe("none");
    expect(answerKind("yes\r", PERSON_INPUT_MS + 1)).toBe("none");
  });
});

describe("picksOption (#457)", () => {
  it("an option's number or Space chooses in a question tool's picker", () => {
    for (const data of ["1", "4", "9", " "]) expect(picksOption(data), JSON.stringify(data)).toBe(true);
  });
  it("arrows, letters typed into its free-text field, Backspace, Esc and longer text choose nothing", () => {
    for (const data of ["\x1b[A", "\x1b[B", "0", "a", "12", "\x7f", "\x1b", "main", "1 ", ""]) {
      expect(picksOption(data), JSON.stringify(data)).toBe(false);
    }
  });
});
