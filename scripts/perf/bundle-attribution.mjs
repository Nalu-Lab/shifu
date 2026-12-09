// Which modules make up the desktop app's JS chunk, and how much of it the lazy-loading candidates of row 13 in
// docs/design/performance.md are. Builds app/ with a source map into a temporary folder it creates (and removes),
// attributes every byte of the minified chunk to its source module through the map, and prints per-package /
// per-file bytes and the candidates' sum. The sum is an upper-bound estimate of what splitting would move out of the
// first chunk: a real split build adds loader glue and may keep shared code in the first chunk.
//   node scripts/perf/bundle-attribution.mjs        (needs `npm ci` in app/ and scripts/build-remote-crypto.sh once)
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../..", import.meta.url));
const appDir = path.join(root, "app");
const { build } = await import(createRequire(path.join(appDir, "package.json")).resolve("vite"));

/** Row 13's candidates. `defer`: files that can load on first use, counted in the estimate. `stays`: what must still
 *  run at start-up, so it stays in the first chunk and is not counted (a file is counted only if all of it can wait). */
const candidates = {
  "markdown": {
    defer: ["markdown-it", "entities", "linkify-it", "uc.micro", "mdurl", "punycode.js"],
    stays: "preview.ts (file panels restored from a saved layout, openFile); markdown-it loads on the first render, also at start when a restored panel shows markdown",
  },
  "remote control": {
    defer: ["app/src/remotecontrol.ts", "app/src/remoteagents.ts", "app/src/remotenames.ts", "app/remote/channel.ts", "remote/crypto/pkg/shifu_channel.js"],
    stays: "remote.ts (the status-bar button); handleRemoteControlMenu and leaveRemoteController as small stubs that answer synchronously while no controller is loaded",
  },
  "computer use": {
    defer: [],
    stays: "computerwatch.ts's chip, its initial state read and its subscriptions to activity and Stop events (computer-watch.test.mjs:200, :399), computerfeed.ts and motes.ts (the chip draws motes); only the panel's contents may wait, and they share computerwatch.ts with the chip, so nothing is counted",
  },
  "onboarding": {
    defer: ["app/src/onboarding.ts", "app/src/teamintro.ts"],
    stays: "the start-up decisions shouldShowGuide and teamIntroAtStart (moved to a small module; their few hundred bytes are counted here, so the estimate is slightly high) and all of setupcheck.ts (setupReady and setupNotes run at start)",
  },
  "progress page": {
    defer: ["app/src/progress.ts"],
    stays: "the sidebar's Progress row; the page loads on its first show (main.ts:674), and its per-snapshot setAgents (main.ts:806) starts then",
  },
  "bot picker": {
    defer: ["app/src/botpicker.ts"],
    stays: "catart.ts (the face portraits in the sidebar and header, through botportraits.ts) and botKindKey (moved out of botpicker.ts)",
  },
};

const out = fs.mkdtempSync(path.join(os.tmpdir(), "shifu-bundle-"));
try {
  await build({
    root: appDir, configFile: path.join(appDir, "vite.config.ts"), logLevel: "warn", cacheDir: path.join(out, ".vite"),
    build: { outDir: path.join(out, "dist"), emptyOutDir: false, sourcemap: true },
  });
  const assets = path.join(out, "dist", "assets");
  const js = fs.readdirSync(assets).filter((f) => f.endsWith(".js"));
  if (js.length !== 1) throw new Error(`expected one JS chunk, found ${js.join(", ")}`);
  const code = fs.readFileSync(path.join(assets, js[0]), "utf8");
  const map = JSON.parse(fs.readFileSync(path.join(assets, js[0] + ".map"), "utf8"));

  // Decode the VLQ mappings: each generated segment runs to the next one on its line.
  const B64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  const lines = code.split("\n");
  const bytes = new Map();
  let source = 0;
  map.mappings.split(";").forEach((line, li) => {
    let col = 0;
    const segs = [];
    for (const seg of line.split(",")) {
      if (!seg) continue;
      const vals = [];
      let v = 0, shift = 0;
      for (const ch of seg) {
        const d = B64.indexOf(ch);
        v += (d & 31) << shift;
        if (d & 32) shift += 5; else { vals.push(v & 1 ? -(v >>> 1) : v >>> 1); v = 0; shift = 0; }
      }
      col += vals[0];
      if (vals.length > 1) source += vals[1];
      segs.push([col, vals.length > 1 ? source : -1]);
    }
    const text = lines[li] ?? "";
    segs.forEach(([start, src], i) => {
      const end = i + 1 < segs.length ? segs[i + 1][0] : text.length;
      const name = src >= 0 ? map.sources[src] : "(unmapped)";
      bytes.set(name, (bytes.get(name) ?? 0) + Buffer.byteLength(text.slice(start, end)));
    });
  });

  // Group: a package under node_modules, else the file relative to the repository.
  const group = new Map();
  for (const [name, n] of bytes) {
    const abs = path.resolve(assets, name);
    const pkg = abs.match(/node_modules\/((?:@[^/]+\/)?[^/]+)/);
    const key = pkg ? pkg[1] : path.relative(root, abs);
    group.set(key, (group.get(key) ?? 0) + n);
  }
  const total = Buffer.byteLength(code);
  const pct = (n) => (100 * n / total).toFixed(1).padStart(5) + "%";
  console.log(`chunk\t${js[0]}\t${total} bytes`);
  for (const [k, n] of [...group].sort((a, b) => b[1] - a[1]).slice(0, 30)) console.log(`${String(n).padStart(9)} ${pct(n)}  ${k}`);
  let sum = 0;
  console.log("\nlazy-loading candidates (row 13): bytes that can wait, and what stays at start-up");
  for (const [label, { defer, stays }] of Object.entries(candidates)) {
    const n = defer.reduce((s, k) => s + (group.get(k) ?? 0), 0);
    const missing = defer.filter((k) => !group.has(k));
    sum += n;
    console.log(`${String(n).padStart(9)} ${pct(n)}  ${label}${missing.length ? `  (not in the chunk: ${missing.join(", ")})` : ""}`);
    console.log(`                   stays: ${stays}`);
  }
  console.log(`${String(sum).padStart(9)} ${pct(sum)}  all candidates (estimate of the first-chunk reduction)`);
} finally {
  fs.rmSync(out, { recursive: true, force: true });
}
