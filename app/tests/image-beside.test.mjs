// Run with SHIFU_TEST_CONNECTOR. An image linked in a conversation opens beside it (#349): only that conversation's
// group gives up room, the others keep their sizes and get them back when the image closes, a narrow conversation
// gets it below or as a tab, and later images join the image group already open, also once a task switch or a
// restart has rebuilt the dock from the saved layout (#488). The real Workspace in the browser, with a stub backend.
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
        // Each task's saved layout, kept the way the backend keeps it: across task switches and a restart.
        const layouts = new Map();
        mockIPC(async (cmd, args) => {
          if (cmd === "term_attach") return 1;
          if (cmd === "file_read") return new Uint8Array([137, 80, 78, 71]).buffer;
          if (cmd === "layout_save") return void layouts.set(args.taskId, args.json);
          if (cmd === "layout_load") return layouts.get(args.taskId) ?? null;
          return null;
        }, { shouldMockEvents: true });
        const { setAgents, setCurrent, setTaskFile } = await import("/src/store.ts");
        const { Workspace } = await import("/src/workspace.ts");
        const { openFile } = await import("/src/preview.ts");
        // Undo (\`reopenClosed\`) switches to the closed tab's task first; here that task is already on screen.
        const hooks = { activeChanged() {}, tabClosed() {}, wentOnTo() {}, async selectTask() {} };
        window.ws = new Workspace(document.querySelector("#dock"), hooks);
        window.agents = (names) => setAgents(names.map((name) => ({ name, kind: "claude", session_id: "s-" + name, cwd: "/tmp", status: "idle" })));
        window.setup = (names) => {
          window.agents(names);
          names.forEach((name, i) => ws.open(name, i ? { group: ws.api.getPanel(names[i - 1]).group, direction: "right" } : undefined));
        };
        // The task list, with \`id\` the current task.
        window.tasks = (list, id) => {
          setTaskFile({ current: id, tasks: list.map(([tid, agents]) => ({ id: tid, project: "/tmp", name: tid, auto_name: false, created_at: 0, agents })) });
          setCurrent(id);
        };
        // Shows the task's saved layout, as a task switch and the app's start do.
        window.showTask = (id, agents) => ws.show({ id, agents });
        // Waits until the task's saved layout holds the panel (the dock saves half a second after a change).
        window.savedWith = async (id, panel) => {
          for (let i = 0; i < 60 && !JSON.parse(layouts.get(id) ?? "{}").panels?.[panel]; i++) await new Promise((r) => setTimeout(r, 50));
          if (!JSON.parse(layouts.get(id) ?? "{}").panels?.[panel]) throw new Error(id + "'s saved layout has no " + panel);
        };
        // The app quits (its dock goes, unsaved changes with it) and starts again: a new Workspace, the same layouts.
        window.restart = async () => {
          await ws.detach();
          const dock = document.querySelector("#dock");
          const fresh = dock.cloneNode(false);
          dock.replaceWith(fresh);
          window.ws = new Workspace(fresh, hooks);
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

scene("task switches keep the latest terminals warm and shed only cold views on memory pressure", 1000, 600, async (page) => {
  const result = await page.evaluate(`(async () => {
    const { TerminalPanel } = await import("/src/terminal.ts");
    const { setAgents } = await import("/src/store.ts");
    const { startPtyBus } = await import("/src/ptybus.ts");
    const { emit } = await import("/node_modules/@tauri-apps/api/event.js");
    await startPtyBus();
    const invoke = window.__TAURI_INTERNALS__.invoke;
    const attached = [], closed = [], read = new Set(), writes = [];
    let release, first, disconnected = false;
    window.__TAURI_INTERNALS__.invoke = async (cmd, args, options) => {
      if (cmd === "term_attach") return attached.push(args.name);
      if (cmd === "pty_read" && disconnected && args.id === 1) return { code: 0 };
      if (cmd === "pty_read") read.add(attached[args.id - 1]);
      if (cmd === "pty_kill") closed.push(attached[args.id - 1]);
      if (cmd === "pty_write" && args.id === 2) {
        if (args.data === "typing") await new Promise(done => { release = done; });
        writes.push(args.data);
      }
      if (cmd === "agent_close_idle") throw Error("unexpected sleep");
      return invoke(cmd, args, options);
    };
    const names = ["ended", "busy", "a", "b", "c", "d", "front"];
    const list = names.map(name => [name, [name]]);
    window.agents(names);
    for (const name of names) {
      window.tasks(list, name);
      await window.showTask(name, [name]);
      for (let i = 0; i < 50 && !read.has(name); i++) await window.settle();
      if (!read.has(name)) throw Error("no attachment for " + name);
      const panel = ws.api.activePanel.view.content;
      if (name === "ended") first = panel;
      if (name === "busy") {
        panel.term.input("typing");
        panel.term.input("next");
        // The pane query can also fail before this panel parks, with its writes still outstanding.
        setAgents(names.map(name => ({ name, kind: "claude", session_id: "s-" + name, cwd: "/tmp",
          exited: name === "busy", status: name === "busy" ? "exited" : "idle" })));
      }
    }
    if (!release) throw Error("missing delayed write");
    TerminalPanel.trimParked(true);
    const fresh = closed.slice();
    // A failed pane poll briefly reports every agent as exited. The next one can find them all alive.
    setAgents(names.map(name => ({ name, kind: "claude", session_id: "s-" + name, cwd: "/tmp", exited: true, status: "exited" })));
    window.agents(names);
    const transient = closed.slice();
    disconnected = true;
    await emit("pty-ready", 1);
    await window.settle();
    const ended = !first.element.querySelector(".xterm");
    const later = performance.now() + 31_000;
    TerminalPanel.trimParked(false, later);
    const warning = closed.slice();
    TerminalPanel.trimParked(true, later);
    const critical = closed.slice();
    release();
    await window.settle();
    TerminalPanel.trimParked(true, later);
    const current = ws.visibleAgents();
    window.tasks(list, "a");
    await window.showTask("a", ["a"]);
    for (let i = 0; i < 50 && attached.length < 8; i++) await window.settle();
    return { fresh, transient, ended, warning, critical, closed, writes, current, attached };
  })()`);
  expect(result).toEqual({
    fresh: [], transient: [], ended: true, warning: ["a", "b"], critical: ["a", "b", "c", "d"],
    closed: ["a", "b", "c", "d", "busy"], writes: ["typing", "next"], current: ["front"],
    attached: ["ended", "busy", "a", "b", "c", "d", "front", "a"],
  });
});

scene("pressure protects reading, drafts, unfinished drops and unconfirmed writes", 1000, 600, async (page) => {
  const result = await page.evaluate(`(async () => {
    const { TerminalPanel } = await import("/src/terminal.ts");
    const { onError } = await import("/src/store.ts");
    const { startPtyBus } = await import("/src/ptybus.ts");
    await startPtyBus();
    const invoke = window.__TAURI_INTERNALS__.invoke;
    const attached = [], read = new Set(), closed = [], errors = [], left = [], writes = [];
    let releaseDrop;
    onError(e => errors.push(e));
    window.__TAURI_INTERNALS__.invoke = async (cmd, args, options) => {
      if (cmd === "term_attach") return attached.push(args.name);
      if (cmd === "pty_read") read.add(attached[args.id - 1]);
      if (cmd === "pty_kill") closed.push(attached[args.id - 1]);
      if (cmd === "term_leave_scroll") left.push(args.name);
      if (cmd === "drop_save") return new Promise(done => { releaseDrop = () => done("/tmp/synthetic.gif"); });
      if (cmd === "pty_write") {
        if (args.data === "stall") throw Error("write stalled");
        writes.push(args.data);
      }
      return invoke(cmd, args, options);
    };
    const names = ["reading", "stalled", "draft", "drop", "ordinary", "front"];
    const list = names.map(n => [n, [n]]);
    window.agents(names);
    async function open(name) {
      window.tasks(list, name);
      await window.showTask(name, [name]);
      for (let i = 0; i < 50 && !read.has(name); i++) await window.settle();
      if (!read.has(name)) throw Error("no attachment for " + name);
      return ws.api.activePanel.view.content;
    }
    const reading = await open("reading");
    reading.wheel(true, 1);
    reading.term.input("\\x1b[O");
    reading.term.input("\\x1b[22;5R");
    (await open("stalled")).term.input("stall");
    const draft = await open("draft");
    draft.domInputAt = Date.now();
    draft.term.input("保留的草稿");
    const drop = await open("drop");
    const data = new DataTransfer();
    data.items.add(new File(["gif"], "synthetic.gif", { type: "image/gif" }));
    drop.element.dispatchEvent(new DragEvent("drop", { dataTransfer: data, bubbles: true, cancelable: true }));
    await open("ordinary");
    await open("front");
    await window.settle();
    TerminalPanel.trimParked(true, performance.now() + 31_000);
    const first = closed.slice(), beforeKeys = left.slice();
    releaseDrop();
    for (let i = 0; i < 50 && !writes.some(text => text.includes("synthetic.gif")); i++) await window.settle();
    (await open("reading")).term.input("k");
    (await open("stalled")).term.input("k");
    await open("front");
    await window.settle();
    TerminalPanel.trimParked(true, performance.now() + 31_000);
    return { first, beforeKeys, closed, left, attached, errors, pasted: writes.some(text => text.includes("synthetic.gif")) };
  })()`);
  expect(result).toEqual({
    first: ["ordinary"], beforeKeys: [], closed: ["ordinary", "drop", "reading", "stalled"], left: ["reading"],
    attached: ["reading", "stalled", "draft", "drop", "ordinary", "front"], errors: ["write stalled"], pasted: true,
  });
});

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

// #488: the dock is cleared and rebuilt from the saved layout on a task switch and when the app starts. A preview
// opened after that joins the preview group the layout brought back, and the conversation keeps its room.
scene("after a task switch, a preview joins the preview group beside the conversation", 1600, 800, async (page) => {
  await page.evaluate(() => window.agents(["a", "b"]));
  await page.evaluate(() => window.showTask("t1", ["a"]));
  await page.evaluate(() => window.openFrom("a", "/tmp/notes.md"));
  const beside = await sizes(page);
  expect(beside).toEqual([{ ids: ["a"], width: 800, height: 800 }, { ids: ["file:/tmp/notes.md"], width: 800, height: 800 }]);
  await page.evaluate(async () => { await window.showTask("t2", ["b"]); await window.showTask("t1", ["a"]); });
  expect(await sizes(page)).toEqual(beside);
  await page.evaluate(() => window.openFrom("a", "/tmp/plan.md"));
  expect(await sizes(page)).toEqual([
    { ids: ["a"], width: 800, height: 800 },
    { ids: ["file:/tmp/notes.md", "file:/tmp/plan.md"], width: 800, height: 800 },
  ]);
});

scene("after a restart, a preview joins the preview group the saved layout brought back", 1600, 800, async (page) => {
  await page.evaluate(() => window.agents(["a"]));
  await page.evaluate(() => window.showTask("t1", ["a"]));
  await page.evaluate(() => window.openFrom("a", "/tmp/notes.md"));
  await page.evaluate(() => window.savedWith("t1", "file:/tmp/notes.md"));
  await page.evaluate(() => window.restart());
  await page.evaluate(() => window.showTask("t1", ["a"]));
  expect((await sizes(page)).map((g) => g.ids)).toEqual([["a"], ["file:/tmp/notes.md"]]);
  await page.evaluate(() => window.openFrom("a", "/tmp/plan.md"));
  expect(await sizes(page)).toEqual([
    { ids: ["a"], width: 800, height: 800 },
    { ids: ["file:/tmp/notes.md", "file:/tmp/plan.md"], width: 800, height: 800 },
  ]);
});

scene("a tab reopened with Undo does not land in a later preview group", 1600, 600, async (page) => {
  await page.evaluate(() => { window.agents(["a", "b"]); window.tasks([["t1", ["a", "b"]]], "t1"); });
  await page.evaluate(() => window.showTask("t1", ["a"]));
  await page.evaluate(() => window.openFrom("a", "/tmp/notes.md"));
  // The person puts a conversation in the preview group, then closes both tabs there: the group goes.
  await page.evaluate(() => window.ws.open("b", { group: window.ws.api.getPanel("file:/tmp/notes.md").group, direction: "within" }));
  await page.evaluate(() => { window.ws.closeTab("file:/tmp/notes.md"); window.ws.closeTab("b"); });
  expect((await sizes(page)).map((g) => g.ids)).toEqual([["a"]]);
  // A new preview group, then Undo with the conversation in front. Its own group is gone, so the tab comes back
  // beside the conversation, not in the new preview group, and the next preview still joins that one.
  await page.evaluate(() => window.openFrom("a", "/tmp/plan.md"));
  await page.evaluate(() => window.ws.open("a"));
  await page.evaluate(() => window.ws.reopenClosed());
  // At its old place in the tab row: first.
  expect((await sizes(page)).map((g) => g.ids)).toEqual([["b", "a"], ["file:/tmp/plan.md"]]);
  await page.evaluate(() => window.openFrom("a", "/tmp/notes.md"));
  expect((await sizes(page)).map((g) => g.ids)).toEqual([["b", "a"], ["file:/tmp/plan.md", "file:/tmp/notes.md"]]);
});
