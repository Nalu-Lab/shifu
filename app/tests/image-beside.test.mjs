// Run with SHIFU_TEST_CONNECTOR. An image linked in a conversation opens beside it (#349): only that conversation's
// group gives up room, the others keep their sizes and get them back when the image closes, a narrow conversation
// gets it below or as a tab, and later images join the image group already open. The real Workspace in the
// browser, with a stub backend.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;

/** Runs `body(page, setup)` against a Workspace in a dock of `width`×`height`; `setup(names)` opens those
 *  conversations side by side, left to right. */
function scene(name, width, height, body) {
  it.skipIf(!connector)(name, async () => {
    const browser = await createRequire(import.meta.url)(connector).connect();
    const server = await createServer({
      configFile: false, optimizeDeps: { entries: ["src/workspace.ts"] },
      server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
    });
    try {
      await server.listen();
      const page = await browser.newPage();
      await page.route("**/image-beside-fixture", route => route.fulfill({
        contentType: "text/html", body: `<div id="dock" style="width:${width}px;height:${height}px"></div>`,
      }));
      await page.goto(server.resolvedUrls.local[0] + "image-beside-fixture");
      await page.evaluate(`(async () => {
        await import("/node_modules/dockview/dist/styles/dockview.css");
        await import("/src/style.css");
        const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
        mockIPC(async (cmd) => {
          if (cmd === "term_attach") return 1;
          if (cmd === "file_read") return new Uint8Array([137, 80, 78, 71]).buffer;
          return null;
        }, { shouldMockEvents: true });
        const { setAgents } = await import("/src/store.ts");
        const { Workspace } = await import("/src/workspace.ts");
        const { openFile } = await import("/src/preview.ts");
        const ws = window.ws = new Workspace(document.querySelector("#dock"), { activeChanged() {} });
        window.setup = (names) => {
          setAgents(names.map((name) => ({ name, kind: "claude", session_id: "s-" + name, cwd: "/tmp", status: "idle" })));
          names.forEach((name, i) => ws.open(name, i ? { group: ws.api.getPanel(names[i - 1]).group, direction: "right" } : undefined));
        };
        // Left to right, then top to bottom, as they are on screen.
        window.sizes = () => ws.api.groups.map((g) => ({ g, at: g.element.getBoundingClientRect() }))
          .sort((x, y) => x.at.left - y.at.left || x.at.top - y.at.top)
          .map(({ g }) => ({ ids: g.panels.map((p) => p.id), width: Math.round(g.width), height: Math.round(g.height) }));
        window.widthOf = (id) => Math.round(ws.api.getPanel(id).group.width);
        window.setWidth = (id, width) => ws.api.getPanel(id).group.api.setSize({ width });
        window.openFrom = (name, path) => openFile(path, undefined, ws.api.getPanel(name).group);
        window.closeFile = (path) => ws.api.removePanel(ws.api.getPanel("file:" + path));
        window.settle = () => new Promise((resolve) => setTimeout(resolve, 50));
      })()`);
      await body(page);
    } finally {
      await browser.close();
      await server.close();
    }
  }, 30000);
}

const sizes = (page) => page.evaluate(async () => { await window.settle(); return window.sizes(); });
const near = (a, b) => Math.abs(a - b) <= 2;

scene("an image takes room from its own conversation only, and gives it back when closed", 1400, 600, async (page) => {
  await page.evaluate(() => window.setup(["a", "b"]));
  await page.evaluate(() => window.setWidth("a", 1000));
  const before = await sizes(page);
  const [a, b] = [before.find((g) => g.ids.includes("a")).width, before.find((g) => g.ids.includes("b")).width];
  expect(near(a, 1000)).toBe(true);
  await page.evaluate(() => window.openFrom("a", "/tmp/shot.png"));
  const beside = await sizes(page);
  expect(beside.map((g) => g.ids)).toEqual([["a"], ["file:/tmp/shot.png"], ["b"]]);
  expect(beside[2].width).toBe(b);
  expect(near(beside[0].width + beside[1].width, a), JSON.stringify({ a, b, beside })).toBe(true);
  expect(near(beside[0].width, beside[1].width), JSON.stringify(beside)).toBe(true);

  // A second image, from the other conversation, joins the image group; nothing moves.
  await page.evaluate(() => window.openFrom("b", "/tmp/chart.JPG"));
  const joined = await sizes(page);
  expect(joined.map((g) => g.ids)).toEqual([["a"], ["file:/tmp/shot.png", "file:/tmp/chart.JPG"], ["b"]]);
  expect(joined.map((g) => g.width)).toEqual(beside.map((g) => g.width));

  await page.evaluate(() => { window.closeFile("/tmp/shot.png"); window.closeFile("/tmp/chart.JPG"); });
  const after = await sizes(page);
  expect(after.map((g) => g.ids)).toEqual([["a"], ["b"]]);
  expect(near(after[0].width, a) && near(after[1].width, b)).toBe(true);
});

scene("a narrow conversation gets the image below it, and a small one as a tab", 700, 600, async (page) => {
  await page.evaluate(() => window.setup(["a"]));
  await page.evaluate(() => window.openFrom("a", "/tmp/shot.png"));
  const below = await sizes(page);
  expect(below.map((g) => g.ids)).toEqual([["a"], ["file:/tmp/shot.png"]]);
  expect(below[0].width).toBe(700);
  expect(below[1].width).toBe(700);
  expect(near(below[0].height, below[1].height)).toBe(true);
  await page.evaluate(() => window.closeFile("/tmp/shot.png"));
  expect((await sizes(page))[0].height).toBe(600);

  await page.evaluate(() => document.querySelector("#dock").style.height = "400px");
  await page.evaluate(() => window.ws.api.layout(700, 400));
  await page.evaluate(() => window.openFrom("a", "/tmp/shot.png"));
  expect((await sizes(page)).map((g) => g.ids)).toEqual([["a", "file:/tmp/shot.png"]]);
});

scene("file previews share one group and restore the conversation when closed", 1000, 600, async (page) => {
  await page.evaluate(() => window.setup(["a"]));
  const files = ["clip.mp4", "clip.mov", "clip.webm", "report.pdf", "page.html", "notes.md", "report.docx", "chart.png"];
  await page.evaluate(names => names.forEach(name => window.openFrom("a", "/tmp/" + name)), files);
  expect((await sizes(page)).map(g => g.ids)).toEqual([["a"], files.map(name => "file:/tmp/" + name)]);
  await page.evaluate(names => names.forEach(name => window.closeFile("/tmp/" + name)), files);
  expect((await sizes(page)).map(g => g.width)).toEqual([1000]);
});

scene("a document placed manually stays separate from new previews", 1000, 600, async (page) => {
  await page.evaluate(() => window.setup(["a"]));
  await page.evaluate(() => window.ws.openFile("/tmp/notes.md"));
  expect((await sizes(page)).map((g) => g.ids)).toEqual([["a", "file:/tmp/notes.md"]]);
  // The person drags the document beside the conversation: an image does not join it.
  await page.evaluate(() => window.ws.api.getPanel("file:/tmp/notes.md").api.moveTo({ group: window.ws.api.getPanel("a").group, position: "right" }));
  await page.evaluate(() => window.ws.open("a"));
  await page.evaluate(() => window.openFrom("a", "/tmp/shot.png"));
  const groups = (await sizes(page)).map((g) => g.ids);
  expect(groups).toContainEqual(["file:/tmp/notes.md"]);
  expect(groups).toContainEqual(["file:/tmp/shot.png"]);
});
