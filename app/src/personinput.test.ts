import { describe, expect, it } from "vitest";
import { PERSON_INPUT_MS, answerKind, inputKind, logInput, onlyAnswered, picksOption, sentByPerson } from "./personinput";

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

describe("inputKind (#636)", () => {
  it("text: whatever writes characters, also from an input method, a paste or a dropped file", () => {
    for (const data of ["y", "1", " ", "你好", "yes\r", "\x1b[200~one\rtwo\x1b[201~", "\x1b[200~\x1b[201~a", "'/tmp/a b.csv' ", "\x1b[Aa"]) {
      expect(inputKind(data), JSON.stringify(data)).toBe("text");
    }
  });
  it("other: a click, a key that moves, recalls, erases, sends or completes, and a paste with no text (an image)", () => {
    for (const data of ["\x1b[<0;10;5M", "\x1b[<0;10;5m", "\x1b[<2;10;5M", "\x1b[A", "\x1bOA", "\x1b[B", "\x1b[1;5F", "\x1b[5~", "\x1b[3~", "\x10", "\x12", "\x16", "\r", "\n",
      "\t", "\x7f", "\x1b", "\x1b\x7f", "\x1bb", "\x1b\x1b[A", "\x1b[Z", "\x1b[200~\x1b[201~", "\x1b[A\x1b[A"]) {
      expect(inputKind(data), JSON.stringify(data)).toBe("other");
    }
  });
  it("nothing: a focus report, what else the terminal answers by itself, a wheel turn, the pointer moving", () => {
    for (const data of ["", "\x1b[I", "\x1b[O", "\x1b[?1;2c", "\x1b[12;40R", "\x1b]11;rgb:0000/0000/0000\x07", "\x1bP1+r544e\x1b\\", "\x1b[<64;10;5M", "\x1b[<65;10;5M", "\x1b[<35;10;5M", "\x1b[<32;10;5M"]) {
      expect(inputKind(data), JSON.stringify(data)).toBe(null);
    }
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

describe("onlyAnswered (#654)", () => {
  const log = (...keys: string[]) => keys.reduce((log, data) => logInput(log, data, answerKind(data, 5), inputKind(data)), "");
  const [UP, DOWN, ESC, TAB, CLICK] = ["\x1b[A", "\x1b[B", "\x1b", "\t", "\x1b[<0;10;5M"];
  const typed = (text: string) => [...text];
  it("is so for an answer alone", () => {
    for (const keys of [["y"], ["2"], ["\r"], [ESC], [CLICK], [TAB, "y"], [DOWN, DOWN, "\r"], ["y", "\r"], [CLICK, "\r"]]) expect(onlyAnswered(log(...keys), "approval"), JSON.stringify(keys)).toBe(true);
    for (const keys of [["1"], [" "], ["\r"], [CLICK], [DOWN, "\r"], ["1", "3", "\r"], [...typed("release 2"), "\r"], [CLICK, ...typed("main"), "\r"]]) expect(onlyAnswered(log(...keys), "picker"), JSON.stringify(keys)).toBe(true);
    for (const keys of [["\r"], [...typed("yes"), "\r"], [CLICK, ...typed("yes"), "\r"], ["好的", "\r"], [UP, "\r"], ["\x1b[200~a\rb\x1b[201~", "\r"], ["yes\r"]]) expect(onlyAnswered(log(...keys), "message"), JSON.stringify(keys)).toBe(true);
    for (const keys of [[], [CLICK], [DOWN], [DOWN, CLICK]]) expect(onlyAnswered(log(...keys), "button"), JSON.stringify(keys)).toBe(true);
  });
  it("is not once a next message may have begun, sent or not", () => {
    for (const keys of [["y", "k"], ["\r", "k"], [ESC, "k"], [CLICK, "/"], ["2", ..."654"], ["\r", UP], ["\r", TAB], ["y", "\x10"], ["y", "继续"], ["y", ...typed("and"), "\r"]]) expect(onlyAnswered(log(...keys), "approval"), JSON.stringify(keys)).toBe(false);
    for (const keys of [["\r", "6"], ["\r", ...typed("v2")], ["1", "6", "5"], [CLICK, "/"], ["\r", UP]]) expect(onlyAnswered(log(...keys), "picker"), JSON.stringify(keys)).toBe(false);
    for (const keys of [[...typed("yes"), "\r", "k"], [...typed("yes"), "\r", ...typed("654"), "\r"], [...typed("yes"), "\r", UP], ["one\rtwo"], [...typed("yes"), "\x1b\r"]]) expect(onlyAnswered(log(...keys), "message"), JSON.stringify(keys)).toBe(false);
    for (const keys of [["k"], [CLICK, UP], [...typed("yes"), "\r"]]) expect(onlyAnswered(log(...keys), "button"), JSON.stringify(keys)).toBe(false);
  });
  it("does not count what the terminal sends by itself, and stays short", () => {
    expect(log("\x1b[I", "\x1b[12;40R", "\x1b[<64;10;5M")).toBe("");
    expect(log(...typed("a long message, written one key at a time"), "\r", "\r", UP, UP)).toBe("tten");
  });
});
