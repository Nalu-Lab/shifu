import { describe, expect, it } from "vitest";
import { decodeOsc52, OSC52_MAX_PAYLOAD, OSC52_USER_MS, osc52Allowed } from "./clipboard";

// What tmux sends after a mouse selection: `ESC ] 52 ; c ; <base64 of UTF-8> BEL`; xterm.js hands us the part after `52;`.
describe("decodeOsc52", () => {
  it("decodes ASCII", () => {
    expect(decodeOsc52("c;aGVsbG8gc2hpZnU=")).toBe("hello shifu");
  });

  it("decodes Chinese as UTF-8, not Latin-1", () => {
    expect(decodeOsc52("c;5L2g5aW9IHNoaWZ1")).toBe("你好 shifu");
  });

  it("accepts an empty or multi-letter selection field", () => {
    expect(decodeOsc52(";aGk=")).toBe("hi");
    expect(decodeOsc52("pc;aGk=")).toBe("hi");
  });

  it("ignores clipboard queries and garbage", () => {
    expect(decodeOsc52("c;?")).toBeNull();
    expect(decodeOsc52("c;")).toBeNull();
    expect(decodeOsc52("c;not base64!")).toBeNull();
  });
});

describe("decodeOsc52 bounds", () => {
  it("ignores a payload with no selection field", () => {
    expect(decodeOsc52("aGVsbG8=")).toBeNull();
  });

  it("ignores a payload over the size cap instead of decoding it", () => {
    const big = btoa("a".repeat(OSC52_MAX_PAYLOAD));
    expect(big.length).toBeGreaterThan(OSC52_MAX_PAYLOAD);
    expect(decodeOsc52(`c;${big}`)).toBeNull();
    expect(decodeOsc52(`c;${btoa("a".repeat(1000))}`)).toBe("a".repeat(1000));
  });

  it("ignores base64 with stray characters or bytes that are not UTF-8", () => {
    expect(decodeOsc52("c;aGk= ")).toBeNull();
    expect(decodeOsc52("c;aG\nk=")).toBeNull();
    expect(decodeOsc52(`c;${btoa("\xff\xfe")}`)).toBeNull();
  });
});

describe("osc52Allowed", () => {
  it("lets the terminal the user is in write the clipboard", () => {
    expect(osc52Allowed(true, true, Infinity)).toBe(true);
    expect(osc52Allowed(true, false, 100)).toBe(true);
  });

  it("keeps a background or parked terminal from overwriting it", () => {
    expect(osc52Allowed(true, false, OSC52_USER_MS + 1)).toBe(false);
    expect(osc52Allowed(false, true, 0)).toBe(false);
  });
});
