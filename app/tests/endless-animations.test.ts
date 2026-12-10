// Endless animations stay cheap (docs/design/performance.md, row 3). One that changes a colour, a shadow or a size
// makes the page restyle 60 times a second as long as it runs (measured in headless Chromium: ~60 style recalcs/s and
// 6–18 ms/s of main-thread work); one that moves only `transform`, `opacity` or `filter` runs off the main thread in
// WebKit and Chromium alike. And each endless animation is either decoration, which holds still while the window is in
// the background, or a signal someone may watch from another app, which keeps going while the window is shown.
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const sheet = (name: string) => readFileSync(new URL(`../src/${name}`, import.meta.url), "utf8");
const style = sheet("style.css");
const SHEETS: Record<string, string> = { "style.css": style, "botpicker.css": sheet("botpicker.css"), "remote.css": sheet("remote.css") };
/** What an endless animation may change. `filter` is composited too (measured: no style recalcs in Chromium, the same
 *  CPU as `transform` in WebKit); the orb's breathing brightens with it. */
const CHEAP = new Set(["transform", "opacity", "filter"]);
/** The signals: the approval pulse, and the computer-use orb (docs/COMPUTER-USE.md: it moves whenever the window is
 *  visible). Every other endless animation is decoration. */
const SIGNALS = ["dot-pulse", "watch-breathe"];

interface Rule { selector: string; body: string }

/** Every innermost `selector { body }` of a sheet, inside @media blocks too, without comments. */
function rules(css: string): Rule[] {
  const out: Rule[] = [];
  const text = css.replace(/\/\*[\s\S]*?\*\//g, "");
  const re = /([^{}]+)\{([^{}]*)\}/g;
  for (let m; (m = re.exec(text));) out.push({ selector: m[1].trim(), body: m[2] });
  return out;
}

/** `@keyframes name { … }` bodies by name, nested braces included. */
function keyframes(css: string): Map<string, string> {
  const found = new Map<string, string>();
  const re = /@keyframes\s+([\w-]+)\s*\{/g;
  for (let m; (m = re.exec(css));) {
    let depth = 1, i = re.lastIndex;
    for (; depth > 0 && i < css.length; i++) depth += css[i] === "{" ? 1 : css[i] === "}" ? -1 : 0;
    found.set(m[1], css.slice(re.lastIndex, i - 1));
  }
  return found;
}

const declarations = (body: string) => body.split(";").map((d) => d.trim()).filter(Boolean)
  .map((d) => [d.slice(0, d.indexOf(":")).trim().toLowerCase(), d.slice(d.indexOf(":") + 1).trim()] as const);

const KEYWORDS = /^(infinite|linear|ease|ease-in|ease-out|ease-in-out|step-start|step-end|alternate|alternate-reverse|normal|reverse|forwards|backwards|both|none|running|paused)$/;
/** The entries of a comma-separated list, split only outside parentheses (`steps(4, end)` stays whole). */
const entries = (list: string) => list.split(/,(?![^(]*\))/).map((e) => e.trim());
/** The keyframes name in one entry of an `animation` shorthand. */
const nameOf = (entry: string) => entry.trim().split(/\s+/).find((w) => /^[a-z][\w-]*$/i.test(w) && !KEYWORDS.test(w)) ?? "";

/** Rules that run an animation forever, with the keyframes of the endless ones only (a finite entry beside an endless
 *  one is not held to the rules). */
export function endless(css: string): { selector: string; body: string; names: string[] }[] {
  return rules(css).flatMap(({ selector, body }) => {
    const decls = declarations(body);
    const forever = decls.some(([p, v]) => (p === "animation" || p === "animation-iteration-count") && /\binfinite\b/.test(v));
    if (!forever) return [];
    const names = decls.flatMap(([p, v]) => {
      if (p === "animation") return entries(v).filter((entry) => /\binfinite\b/.test(entry)).map(nameOf);
      if (p !== "animation-name") return [];
      const counts = entries(decls.find(([q]) => q === "animation-iteration-count")?.[1] ?? "").filter(Boolean);
      return entries(v).filter((_, i) => counts.length > 0 && counts[i % counts.length] === "infinite");
    }).filter(Boolean);
    return [{ selector, body, names }];
  });
}

describe("endless animations", () => {
  const all = Object.entries(SHEETS).flatMap(([sheet, css]) => endless(css).map((rule) => ({ sheet, css, ...rule })));

  it("are told apart from finite animations in the same declaration", () => {
    expect(endless(".a { animation: appear 200ms ease-out, dot-spin 1s linear infinite; animation-play-state: var(--endless, running) }")[0].names)
      .toEqual(["dot-spin"]);
    expect(endless(".a { animation-name: appear, glow; animation-iteration-count: 1, infinite }")[0].names).toEqual(["glow"]);
    expect(endless(".a { animation: tick 1s steps(4, end) infinite, appear 200ms cubic-bezier(0.2, 0.8, 0.2, 1) }")[0].names).toEqual(["tick"]);
  });

  it("name their keyframes in the same rule, so the checks below can read them", () => {
    for (const { sheet, selector, names } of all) expect(names, `${sheet}: ${selector}`).not.toEqual([]);
  });

  it("are found (the check reads the sheets)", () => {
    expect(all.map((r) => r.names).flat()).toEqual(expect.arrayContaining(["dot-spin", "dot-pulse", "cat-nod", "cat-tilt", "watch-breathe"]));
  });

  it("change only transform, opacity or filter, so the page is not restyled every frame", () => {
    for (const { sheet, css, selector, names } of all) {
      const frames = keyframes(css);
      for (const name of names) {
        const body = frames.get(name);
        expect(body, `${sheet}: @keyframes ${name} (used by ${selector})`).toBeDefined();
        const changed = rules(body!).flatMap((r) => declarations(r.body).map(([p]) => p));
        expect(changed.filter((p) => !CHEAP.has(p)), `${sheet}: @keyframes ${name} (used by ${selector})`).toEqual([]);
      }
    }
  });

  it("hold still while the window is in the background unless they are signals", () => {
    for (const { sheet, selector, body, names } of all) {
      const stills = declarations(body).some(([p, v]) => p === "animation-play-state" && /var\(--endless\b/.test(v));
      const signal = names.every((n) => SIGNALS.includes(n));
      expect(stills, signal ? `${sheet}: ${selector} is a signal and keeps going while the window is shown`
        : `${sheet}: ${selector} needs animation-play-state: var(--endless, running), or to be a signal`).toBe(!signal);
    }
    expect(rules(style).some((r) => /\.window-away\b/.test(r.selector) && /--endless\s*:\s*paused/.test(r.body))).toBe(true);
  });
});
