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

/** Row 13's candidates: loaded only when their feature is opened. */
const candidates = {
  "markdown (preview only)": ["markdown-it", "entities", "linkify-it", "uc.micro", "mdurl", "punycode.js"],
  "remote control": ["app/src/remotecontrol.ts", "app/src/remote.ts", "app/src/remoteagents.ts", "app/src/remotenames.ts", "app/remote/channel.ts", "remote/crypto/pkg/shifu_channel.js"],
  "computer use": ["app/src/computerwatch.ts", "app/src/computerfeed.ts", "app/src/motes.ts"],
  "onboarding and setup": ["app/src/onboarding.ts", "app/src/teamintro.ts", "app/src/setupcheck.ts"],
  "progress panel": ["app/src/progress.ts"],
  "bot picker and portraits": ["app/src/botpicker.ts", "app/src/catart.ts"],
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
  console.log("\nlazy-loading candidates (row 13):");
  for (const [label, keys] of Object.entries(candidates)) {
    const n = keys.reduce((s, k) => s + (group.get(k) ?? 0), 0);
    const missing = keys.filter((k) => !group.has(k));
    sum += n;
    console.log(`${String(n).padStart(9)} ${pct(n)}  ${label}${missing.length ? `  (not in the chunk: ${missing.join(", ")})` : ""}`);
  }
  console.log(`${String(sum).padStart(9)} ${pct(sum)}  all candidates (estimate of the first-chunk reduction)`);
} finally {
  fs.rmSync(out, { recursive: true, force: true });
}
