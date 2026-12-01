import { describe, expect, it } from "vitest";
import { DEFAULT_SIZES, clampSidebarWidth, readSizes } from "./fontsize";

describe("readSizes", () => {
  it("falls back to the defaults for nothing or nonsense", () => {
    expect(readSizes(null)).toEqual(DEFAULT_SIZES);
    expect(readSizes("not json")).toEqual(DEFAULT_SIZES);
    expect(readSizes('{"terminal":"big","sidebar":null}')).toEqual(DEFAULT_SIZES);
  });

  it("keeps sizes in range and whole", () => {
    expect(readSizes('{"terminal":40,"sidebar":10,"sidebarWidth":2000}')).toEqual({ terminal: 24, sidebar: 80, sidebarWidth: 520 });
    expect(readSizes('{"terminal":15.6,"sidebar":120,"sidebarWidth":301.4}')).toEqual({ terminal: 16, sidebar: 120, sidebarWidth: 301 });
  });

  it("keeps settings saved before the width existed, with the default width", () => {
    expect(readSizes('{"terminal":16,"sidebar":120}')).toEqual({ terminal: 16, sidebar: 120, sidebarWidth: 248 });
    expect(clampSidebarWidth(100)).toBe(180);
    expect(clampSidebarWidth(Number.NaN)).toBe(248);
  });
});
