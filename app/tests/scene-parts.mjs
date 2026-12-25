// The desktop scene files: tests that start Vite in app/ and drive the shared headless Chromium named by
// SHIFU_TEST_CONNECTOR. Without it they are skipped, so the "Desktop frontend" check does not run them: CI runs them
// in the parts of the "shifu web runtime" job (.github/workflows/checks.yml), each part on a runner of its own, the
// files of a part one at a time (they share app/'s Vite dependency cache).
//
// Each file is listed with the seconds it took on CI, the mean of six runs of 2026-12-18 (job "shifu web runtime",
// runs 50335310083, 50334983722, 50332468520, 50325576838, 50318196281, 50317901818). The parts are balanced by those
// seconds; team-bar has a part of its own, and has grown since (#575). The last part also runs web/'s own tests (about
// 25 s). A new scene file goes in the part with the fewest seconds, with its time from the CI log ("✓ tests/<file> (n
// tests) <ms>ms"); a part over BUDGET is split, and the matrix in checks.yml given one more part.
//
//   node tests/scene-parts.mjs <part> <parts>   prints the files of part <part> (from 1), after checking that every
//                                               scene file is in exactly one part and that there are <parts> parts.
import { readdirSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

export const parts = [
  {
    // The rows of Waiting for you: 110 in its pull request's run, and an estimate for the scene of 50 s on a Mac that came
    // after it.
    "tests/waiting-rows.test.mjs": 160,
    // With #406's scenes. An estimate: 33 of the 39 took 105 in that pull request's run, by the measure of the rest of
    // this part, and the others are added in proportion to a run on a Mac.
    "tests/computer-watch.test.mjs": 115,
    "tests/task-record.test.mjs": 3,
    "tests/large-drop.test.mjs": 2,
    "tests/composition-wrap.test.mjs": 2,
    "tests/update-card.test.mjs": 1,
    // Not in CI's list before #501, so not measured there; about a second on a Mac.
    "tests/new-task-agent.test.mjs": 1,
  },
  {
    "tests/sidebar-resize.test.mjs": 137,
    "tests/codex-title-real-bytes.test.mjs": 130,
    "tests/since-looked.test.mjs": 9,
    // The phone page's reply field (#602), an estimate from a Mac.
    "tests/phone-reply.test.mjs": 15,
  },
  {
    "tests/team-bar.test.mjs": 281,
  },
  {
    "tests/sidebar-current-row.test.mjs": 55,
    "tests/preview-sandbox.test.mjs": 31,
    "tests/task-lead.test.mjs": 20,
    "tests/sleep-idle.test.mjs": 15,
    "tests/idle-animations.test.mjs": 11,
    // The switch for Team mode and the daily analysis, from its pull request's run.
    "tests/team-daily-switch.test.mjs": 15,
    "tests/image-beside.test.mjs": 5,
    "tests/guide-recorded.test.mjs": 5,
    // New with #548: nineteen of its scenes took 57 s on CI, and the other three take 6 s on a Mac.
    "tests/end-command.test.mjs": 63,
    // New with #563, from its pull request's run.
    "tests/question-stays.test.mjs": 9,
    // The sidebar's two views and the icon strip, from its pull request's run.
    "tests/bell.test.mjs": 33,
    // The rows under the projects, from its pull request's run.
    "tests/project-rows.test.mjs": 32,
  },
];

/** Seconds of scene files one part may hold: with about a minute of setup, a part takes about six minutes. */
export const BUDGET = 300;

const APP = fileURLToPath(new URL("..", import.meta.url));
// The files Vitest runs: its default `include`, anywhere in app/ but in its default `exclude` (hidden folders too).
const TEST_FILE = /\.(test|spec)\.[cm]?[jt]sx?$/;
const NOT_SEARCHED = new Set(["node_modules", ".git"]);

/** Every file Vitest would run in `app`, as a path from it ("tests/x.test.mjs"). */
export function testFiles(app = APP) {
  const found = [];
  const walk = (dir) => {
    for (const entry of readdirSync(app + dir, { withFileTypes: true })) {
      if (NOT_SEARCHED.has(entry.name)) continue;
      const path = dir + entry.name;
      if (entry.isDirectory()) walk(path + "/");
      else if (entry.isFile() && TEST_FILE.test(entry.name)) found.push(path);
    }
  };
  walk("");
  return found.sort();
}

/** The scene files among `tests`: those that name SHIFU_TEST_CONNECTOR. */
export function sceneFiles(app = APP, tests = testFiles(app)) {
  return tests.filter((path) => readFileSync(app + path, "utf8").includes("SHIFU_TEST_CONNECTOR"));
}

/** What is wrong with `list` as the parts of `scenes`, run as `count` parts, when Vitest would run `tests`: one line
 *  each, none when it is right. */
export function problems(list, scenes, count, tests = scenes) {
  const out = [];
  if (list.length !== count) {
    out.push(`app/tests/scene-parts.mjs lists ${list.length} parts and CI runs ${count}: make them the same`);
  }
  const where = new Map();
  list.forEach((part, i) => {
    // An empty part would run `npm test` with no files: every test in app/, scenes included, in one part.
    if (Object.keys(part).length === 0) out.push(`part ${i + 1} has no files`);
    for (const file of Object.keys(part)) where.set(file, [...(where.get(file) ?? []), i + 1]);
  });
  for (const [file, in_] of where) {
    // CI hands the files to Vitest as words of one unquoted line: a space would split one, a `*` could expand, and
    // Vitest reads `name:12` as a line number.
    if (!/^[A-Za-z0-9._\/-]+$/.test(file)) {
      out.push(`${file}: a listed path may hold only letters, digits, ".", "_", "-" and "/": rename the file`);
    }
    if (!scenes.includes(file)) out.push(`${file} is listed but is not a scene file (a test that reads SHIFU_TEST_CONNECTOR)`);
    if (in_.length > 1) out.push(`${file} is in parts ${in_.join(" and ")}: it belongs in one`);
    // Vitest runs every test file whose path contains a file argument, so a listed path must be part of no other.
    for (const other of tests) {
      if (other !== file && other.toLowerCase().includes(file.toLowerCase())) {
        out.push(`${file} also makes Vitest run ${other}, whose path contains it: rename one`);
      }
    }
  }
  for (const file of scenes) {
    if (!where.has(file)) out.push(`${file} is a scene file that no part runs: add it to the part with the fewest seconds`);
  }
  return out;
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) {
  const all = process.argv.length === 3 && process.argv[2] === "all";
  const [part, count] = all ? [null, parts.length] : process.argv.slice(2).map(Number);
  if (!all && (process.argv.length !== 4 || !Number.isInteger(count))) {
    console.error("usage: node tests/scene-parts.mjs <part> <parts>, or all");
    process.exit(2);
  }
  const tests = testFiles();
  const found = problems(parts, sceneFiles(APP, tests), count, tests);
  if (!all && !(Number.isInteger(part) && part >= 1 && part <= parts.length)) found.push(`there is no part ${process.argv[2]} of ${parts.length}`);
  if (found.length) {
    for (const line of found) console.error(`::error file=app/tests/scene-parts.mjs::${line}`);
    process.exit(1);
  }
  console.log((all ? parts : [parts[part - 1]]).flatMap((listed) => Object.keys(listed)).join(" "));
}
