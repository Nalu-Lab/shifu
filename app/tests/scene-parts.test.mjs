// The parts CI runs the desktop scene files in (#501): every scene file is in exactly one part, CI runs as many parts
// as are listed, and no part is so long that the "shifu web runtime" check goes back to taking 12-15 minutes.
import { execFileSync, spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { expect, it } from "vitest";
import { BUDGET, parts, problems, sceneFiles } from "./scene-parts.mjs";

const app = fileURLToPath(new URL("..", import.meta.url));
const workflow = readFileSync(new URL("../../.github/workflows/checks.yml", import.meta.url), "utf8");

it("puts every scene file in exactly one part", () => {
  expect(problems(parts, sceneFiles(), parts.length)).toEqual([]);
});

// This file must not name the connector's variable: a test file that does is a scene file.
it("finds the scene files by the variable they read, wherever Vitest would run them", () => {
  const found = sceneFiles();
  expect(found).toContain("tests/team-bar.test.mjs");
  expect(found).toContain("tests/new-task-agent.test.mjs");
  expect(found).not.toContain("tests/cat-portraits.test.mjs");
  expect(found).not.toContain("tests/scene-parts.test.mjs");
  expect(found.every((file) => !file.startsWith("node_modules/"))).toBe(true);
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
