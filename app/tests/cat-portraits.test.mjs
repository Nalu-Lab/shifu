import { readdirSync, readFileSync } from "node:fs";
import { expect, it } from "vitest";
import { catOptions } from "../src/cattraits";

// The painted portraits are embedded in the app binary, so their bytes are the app's bytes. They are stored at twice
// the largest size they are drawn at (scripts/encode-portraits.py says where), as lossy WebP: 29.3 MB as lossless
// 384x432 / 256x256 files, 4.5 MB now. Re-encode with that script rather than raising these numbers.
const dir = new URL("../src/assets/cats/painted/", import.meta.url);
const FULL = { width: 272, height: 306 };
const FACE = { width: 96, height: 96 };
const BUDGET = 4_800_000;

/** The RIFF chunks of a WebP file, and its canvas size from the VP8X header. */
function webp(bytes) {
  expect(bytes.toString("latin1", 0, 4)).toBe("RIFF");
  expect(bytes.toString("latin1", 8, 12)).toBe("WEBP");
  const chunks = new Map();
  for (let at = 12; at + 8 <= bytes.length;) {
    const size = bytes.readUInt32LE(at + 4);
    chunks.set(bytes.toString("latin1", at, at + 4), bytes.subarray(at + 8, at + 8 + size));
    at += 8 + size + (size & 1);
  }
  const x = chunks.get("VP8X");
  const canvas = x && { width: 1 + x.readUIntLE(4, 3), height: 1 + x.readUIntLE(7, 3), alpha: (x[0] & 0x10) !== 0 };
  return { chunks, canvas };
}

const expected = () => {
  const names = [];
  for (const { value: coat } of catOptions.coat) {
    for (const { value: ears } of catOptions.ears) {
      for (const { value: eyes } of catOptions.eyes) {
        names.push(`${coat}-${ears}-${eyes}-face.webp`);
        for (const { value: tail } of catOptions.tail) names.push(`${coat}-${ears}-${tail}-${eyes}.webp`);
      }
    }
  }
  return names.sort();
};

it("has one portrait and one face for every appearance, and nothing else", () => {
  expect(readdirSync(dir).sort()).toEqual(expected());
});

it("stores each portrait as lossy WebP with alpha at twice its largest drawn size", () => {
  for (const name of readdirSync(dir)) {
    const { chunks, canvas } = webp(readFileSync(new URL(name, dir)));
    const want = name.endsWith("-face.webp") ? FACE : FULL;
    expect({ name, ...canvas }).toEqual({ name, ...want, alpha: true });
    expect({ name, lossy: chunks.has("VP8 "), alpha: chunks.has("ALPH"), lossless: chunks.has("VP8L") })
      .toEqual({ name, lossy: true, alpha: true, lossless: false });
  }
});

it("keeps the portraits within their byte budget", () => {
  const total = readdirSync(dir).reduce((sum, name) => sum + readFileSync(new URL(name, dir)).length, 0);
  expect(total).toBeLessThanOrEqual(BUDGET);
});
