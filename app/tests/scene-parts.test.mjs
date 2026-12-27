// The parts CI runs the desktop scene files in (#501): every scene file is in exactly one part, CI runs as many parts
// as are listed, and no part is so long that the "shifu web runtime" check goes back to taking 12-15 minutes.
import { execFileSync, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, it } from "vitest";
import { BUDGET, parts, problems, sceneFiles, testFiles } from "./scene-parts.mjs";

const app = fileURLToPath(new URL("..", import.meta.url));
const workflow = readFileSync(new URL("../../.github/workflows/checks.yml", import.meta.url), "utf8");

it("puts every scene file in exactly one part", () => {
  const tests = testFiles();
  expect(problems(parts, sceneFiles(undefined, tests), parts.length, tests)).toEqual([]);
});

// This file must not name the connector's variable, nor import the module that reads it for the scenes of Waiting for you
// and the team bar: a test file that does is a scene file.
it("finds the scene files by the variable they read, wherever Vitest would run them", () => {
  const found = sceneFiles();
  expect(found).toContain("tests/team-bar.test.mjs");
  expect(found).toContain("tests/new-task-agent.test.mjs");
  expect(found).not.toContain("tests/cat-portraits.test.mjs");
  expect(found).not.toContain("tests/scene-parts.test.mjs");
  expect(found.every((file) => !file.startsWith("node_modules/"))).toBe(true);
});

it("looks where Vitest looks: hidden folders too, but not node_modules or .git", () => {
  const app = mkdtempSync(join(tmpdir(), "scene-parts-")) + "/";
  try {
    const scene = `const connector = process.env.${["SHIFU", "TEST", "CONNECTOR"].join("_")};\n`;
    const files = {
      "tests/.browser/hidden.test.mjs": scene,
      "src/deep/inline.spec.ts": scene,
      "tests/plain.test.mjs": "it('adds', () => {});\n",
      "tests/shares.test.mjs": `import { scene } from "./${"team-app"}.mjs";\n`,
      "tests/helper.mjs": scene,
      "node_modules/pkg/dep.test.mjs": scene,
      ".git/hooks/hook.test.mjs": scene,
    };
    for (const [path, text] of Object.entries(files)) {
      mkdirSync(join(app, path, ".."), { recursive: true });
      writeFileSync(join(app, path), text);
    }
    expect(testFiles(app)).toEqual(["src/deep/inline.spec.ts", "tests/.browser/hidden.test.mjs", "tests/plain.test.mjs", "tests/shares.test.mjs"]);
    expect(sceneFiles(app)).toEqual(["src/deep/inline.spec.ts", "tests/.browser/hidden.test.mjs", "tests/shares.test.mjs"]);
  } finally {
    rmSync(app, { recursive: true });
  }
});

it("names each way the list can be wrong", () => {
  const scenes = ["tests/a.test.mjs", "tests/b.test.mjs", "tests/c.test.mjs"];
  expect(problems([{ "tests/a.test.mjs": 1 }, { "tests/b.test.mjs": 1, "tests/c.test.mjs": 1 }], scenes, 2)).toEqual([]);
  expect(problems([{ "tests/a.test.mjs": 1 }, { "tests/b.test.mjs": 1 }], scenes, 2)).toEqual([
    "tests/c.test.mjs is a scene file that no part runs: add it to the part with the fewest seconds",
  ]);
  expect(problems([{ "tests/a.test.mjs": 1, "tests/c.test.mjs": 1 }, { "tests/b.test.mjs": 1, "tests/c.test.mjs": 1 }], scenes, 2))
    .toEqual(["tests/c.test.mjs is in parts 1 and 2: it belongs in one"]);
  expect(problems([{ "tests/a.test.mjs": 1, "tests/gone.test.mjs": 1 }, { "tests/b.test.mjs": 1, "tests/c.test.mjs": 1 }], scenes, 2))
    .toEqual([expect.stringMatching(/^tests\/gone\.test\.mjs is listed but is not a scene file \(/)]);
  expect(problems([{ "tests/a.test.mjs": 1 }, { "tests/b.test.mjs": 1, "tests/c.test.mjs": 1 }], scenes, 2,
    [...scenes, "remote/tests/a.test.mjs"]))
    .toEqual(["tests/a.test.mjs also makes Vitest run remote/tests/a.test.mjs, whose path contains it: rename one"]);
  for (const name of ["tests/team draft.test.mjs", "tests/a*.test.mjs", "tests/a:12.test.mjs"]) {
    expect(problems([{ [name]: 1, "tests/a.test.mjs": 1 }, { "tests/b.test.mjs": 1, "tests/c.test.mjs": 1 }], [...scenes, name], 2))
      .toEqual([`${name}: a listed path may hold only letters, digits, ".", "_", "-" and "/": rename the file`]);
  }
  expect(problems([{ "tests/a.test.mjs": 1, "tests/b.test.mjs": 1, "tests/c.test.mjs": 1 }, {}], scenes, 2))
    .toEqual(["part 2 has no files"]);
  expect(problems([{ "tests/a.test.mjs": 1, "tests/b.test.mjs": 1, "tests/c.test.mjs": 1 }], scenes, 3))
    .toEqual(["app/tests/scene-parts.mjs lists 1 parts and CI runs 3: make them the same"]);
});

it("keeps each part within the budget, so the parts still run side by side", () => {
  expect(parts.length).toBeGreaterThanOrEqual(3);
  for (const part of parts) {
    expect(Object.values(part).reduce((sum, seconds) => sum + seconds, 0)).toBeLessThanOrEqual(BUDGET);
  }
});

it("is run by CI as many times as there are parts", () => {
  const matrix = workflow.match(/^ {8}part: \[([\d, ]+)\]$/m);
  expect(matrix, "no `part: [...]` matrix in checks.yml").not.toBeNull();
  expect(matrix[1].split(",").map(Number)).toEqual(parts.map((_, i) => i + 1));
});

it("prints a part's files for CI, and refuses when the parts do not match", () => {
  const run = (...args) => spawnSync(process.execPath, ["tests/scene-parts.mjs", ...args], { cwd: app, encoding: "utf8" });
  expect(execFileSync(process.execPath, ["tests/scene-parts.mjs", "3", String(parts.length)], { cwd: app, encoding: "utf8" }).trim())
    .toBe(Object.keys(parts[2]).join(" "));
  const fewer = run("1", String(parts.length - 1));
  expect(fewer.status).toBe(1);
  expect(fewer.stdout).toBe("");
  expect(fewer.stderr).toContain(`lists ${parts.length} parts and CI runs ${parts.length - 1}`);
  const none = run(String(parts.length + 1), String(parts.length));
  expect(none.status).toBe(1);
  expect(none.stderr).toContain(`there is no part ${parts.length + 1}`);
  expect(run().status).toBe(2);
});
