// #335 and #410. A press on an underlined title in a Codex conversation is held while Shifu looks the link up, so
// that Codex does not open the file in its own reader. These scenes feed the conversation's terminal the bytes a
// tmux client attached to a real Codex (codex-cli 0.174.0-alpha.17) received at 72 × 27, in tests/fixtures/codex-title/
// (the temporary folder the recording was made in is renamed there, with a name of the same length), and answer the
// lookup with the labels the real transcript gave. Unlike the scene in preview-sandbox.test.mjs, Codex has focus
// reporting (mode 1004) on here, as it always has.
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;
const bytesOf = (name) => readFileSync(new URL(`./fixtures/codex-title/${name}`, import.meta.url));
const fixture = (bytes) => (Buffer.isBuffer(bytes) ? bytes : bytesOf(bytes)).toString("base64");
// The reply links this file, by the path the recording shows.
const PATH = "/private/tmp/tester-000/s/000000000000/scratchpad/issue-335/codexrun/中文目录/主稿-v4.md";
const MD = "# 主稿 v4：测试文章\n\n## 第一节 背景\n\n正文";
const TITLE = "直接读全文";
const LONG_ZH = "第四版主稿完整全文包括背景方法结论以及全部附录和参考资料的详细说明请点这里打开阅读";
const LONG_EN = "Read the complete fourth draft of the article with every section and appendix included here";
// What the transcript yields after each reply.
const LABELS1 = [{ label: TITLE, target: PATH }];
const LABELS2 = [{ label: LONG_ZH, target: PATH }, { label: LONG_EN, target: PATH }, { label: TITLE, target: PATH }];
// The bytes up to the first reply drawn, then the second; and the first reply as drawn before Codex had written it
// to its transcript.
const REPLY1 = "codex-reply1-72x27.bin";
const REPLY2 = "codex-reply2-72x27.bin";
const BEFORE_TRANSCRIPT = "codex-reply1-before-transcript-72x27.bin";
// That first reply up to its title, and the title being drawn: a click can come just after it appears (#494).
const [BEFORE_TITLE, TITLE_APPEARS] = (() => {
  const bytes = bytesOf(BEFORE_TRANSCRIPT);
  const at = bytes.lastIndexOf(Buffer.from(`\x1b[4m${TITLE}`));
  expect(at).toBeGreaterThan(0);
  return [bytes.subarray(0, at), { b64: bytes.subarray(at).toString("base64") }];
})();
// What Codex drew after that, as the turn ended: the same reply, its title one row higher, and "Worked for 3s".
const TURN_END = (() => {
  const before = bytesOf(BEFORE_TRANSCRIPT);
  const after = bytesOf(REPLY1);
  expect(after.subarray(0, before.length).equals(before)).toBe(true);
  return { b64: after.subarray(before.length).toString("base64") };
})();

async function realScene({ bytes, labels, delay = 150, status = "idle" }, run) {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await createServer({
    configFile: false,
    optimizeDeps: { entries: ["src/workspace.ts"] },
    server: { host: "127.0.0.1", port: 0, hmr: false },
    logLevel: "error",
  });
  try {
    await server.listen();
    const page = await browser.newPage();
    page.setDefaultTimeout(4500);
    await page.route("**/codex-title-test", route => route.fulfill({
      contentType: "text/html",
      // A text field outside the terminal, as the sidebar's search is.
      body: '<div id="dock" style="width:900px;height:500px"></div><input id="outside" style="position:fixed;right:0;bottom:0;width:80px;height:30px">',
    }));
    await page.goto(server.resolvedUrls.local[0] + "codex-title-test");
    await page.evaluate(([path, md, labels, delay, status]) => { window.T = { path, md, labels, delay, status }; }, [PATH, MD, labels, delay, status]);
    await page.evaluate(String.raw`(async () => {
      await import("/node_modules/dockview/dist/styles/dockview.css");
      await import("/node_modules/@xterm/xterm/css/xterm.css");
      await import("/src/style.css");
      const { mockIPC, mockConvertFileSrc } = await import("/node_modules/@tauri-apps/api/mocks.js");
      const { setChinese } = await import("/src/i18n.ts");
      setChinese(false);
      const { path, md } = window.T;
      // What the program is told: presses (M) and releases (m) with their row and column, and keys; the mouse merely
      // moving is left out, and drags and focus reports are kept apart. What the transcript holds when it is read,
      // and how long reading it takes. What Shifu opened outside itself.
      // Which attachment each press and release went to, and how many attachments there were.
      // Everything written to the pane, as it was written, too.
      window.reports = []; window.focusReports = []; window.drags = []; window.opened = []; window.sentTo = []; window.attached = 0; window.written = [];
      window.lookup = { delay: window.T.delay, labels: window.T.labels, asked: 0 };
      const output = await import("/tests/pty-output.mjs");
      mockIPC(async (cmd, args) => {
        if (cmd === "file_link_hostname") return "Work-Mac.local";
        if (cmd === "codex_file_link_labels") {
          window.lookup.asked++;
          await new Promise(resolve => setTimeout(resolve, window.lookup.delay));
          return window.lookup.labels;
        }
        if (cmd === "paths_resolve") return args.paths.map(p => p === path ? { path, is_dir: false } : null);
        if (cmd === "file_read") return new TextEncoder().encode(md).buffer;
        if (cmd === "preview_allow") return { id: "0".repeat(32), name: "主稿-v4.md" };
        if (cmd === "term_attach") return ++window.attached;
        if (cmd === "pty_read") return output.read(args.id);
        if (cmd === "path_open") window.opened.push(args.target);
        if (cmd === "pty_write") {
          window.written.push(args.data);
          const m = /^\x1b\[<(\d+);(\d+);(\d+)([Mm])$/.exec(args.data);
          if (args.data === "\x1b[I" || args.data === "\x1b[O") window.focusReports.push(args.data);
          else if (!m) window.reports.push(args.data);
          else if (!(m[1] & 32)) { window.reports.push(m[4] + m[3] + "," + m[2]); window.sentTo.push(args.id); }
          else if ((m[1] & 35) !== 35) window.drags.push(m[3] + "," + m[2]);
        }
        return null;
      }, { shouldMockEvents: true });
      mockConvertFileSrc("windows");
      const { setAgents } = await import("/src/store.ts");
      const { Workspace } = await import("/src/workspace.ts");
      window.setAgent = (more) => setAgents([{ name: "demo", kind: "codex", session_id: "fixture", cwd: "/tmp", status: window.T.status, ...more }]);
      window.setAgent({});
      const ws = new Workspace(document.querySelector("#dock"), { activeChanged() {} });
      ws.open("demo");
      window.selectChat = () => ws.open("demo");
      // What a task switch does to the conversation's panel: off the page, its terminal kept for the way back.
      window.park = () => ws.api.removePanel(ws.api.getPanel("demo"));
      const term = window.term = ws.api.getPanel("demo").view.content.term;
      window.cell = (column, row) => {
        const screen = document.querySelector(".xterm-screen").getBoundingClientRect();
        return { x: screen.left + (column + 0.5) * screen.width / term.cols, y: screen.top + (row + 0.5) * screen.height / term.rows };
      };
      // Where a text starts on the screen: its cell column and viewport row.
      window.locate = (text, underlinedOnly = true) => {
        const buf = term.buffer.active;
        for (let y = 0; y < term.rows; y++) {
          const line = buf.getLine(buf.viewportY + y);
          let s = "";
          const cols = [];
          for (let x = 0; x < term.cols; x++) {
            const c = line.getCell(x);
            if (c.getWidth() === 0) continue;
            const ch = c.getChars() || " ";
            for (const _ of ch) cols.push(x);
            s += ch;
          }
          let i = s.indexOf(text);
          while (i >= 0 && underlinedOnly && !line.getCell(cols[i]).isUnderline()) i = s.indexOf(text, i + 1);
          if (i >= 0) return { column: cols[i], row: y, underlined: !!line.getCell(cols[i]).isUnderline() };
        }
        return null;
      };
      // Every menu Shifu puts up.
      window.menus = 0;
      new MutationObserver(changes => {
        for (const change of changes) for (const node of change.addedNodes) if (node.getAttribute?.("role") === "menu") window.menus++;
      }).observe(document.body, { childList: true });
    })()`);
    // The stylesheets and the terminal's fit arrive after the first paint; cells are measured once they have.
    const settled = () => page.evaluate(async () => {
      const box = () => JSON.stringify([document.querySelector(".xterm-screen").getBoundingClientRect(), window.term.cols, window.term.rows]);
      for (let last = "", same = 0; same < 3; same = box() === last ? same + 1 : 0) {
        last = box();
        await new Promise(resolve => setTimeout(resolve, 100));
      }
    });
    await settled();
    // Size the dock so that the fitted terminal is 72 × 27, the size the bytes were drawn for.
    for (let i = 0; i < 8; i++) {
      const size = await page.evaluate(() => {
        const screen = document.querySelector(".xterm-screen").getBoundingClientRect();
        const dock = document.querySelector("#dock");
        return { cols: term.cols, rows: term.rows, w: screen.width / term.cols, h: screen.height / term.rows, dw: dock.offsetWidth, dh: dock.offsetHeight };
      });
      if (size.cols === 72 && size.rows === 27) break;
      await page.evaluate(([w, h]) => { const d = document.querySelector("#dock"); d.style.width = w + "px"; d.style.height = h + "px"; },
        [size.dw + (72 - size.cols) * size.w + (size.cols > 72 ? -1 : 1), size.dh + (27 - size.rows) * size.h + (size.rows > 27 ? -1 : 1)]);
      await settled();
    }
    expect(await page.evaluate(() => [term.cols, term.rows])).toEqual([72, 27]);
    await page.evaluate(async (b64) => {
      const bytes = Uint8Array.from(atob(b64), c => c.charCodeAt(0));
      await new Promise(resolve => window.term.write(bytes, resolve));
    }, fixture(bytes));
    // Focus reporting is on, as Codex left it.
    expect(await page.evaluate(() => window.term.modes.sendFocusMode)).toBe(true);
    await page.waitForTimeout(200);
    await page.evaluate(() => { window.reports.length = 0; window.focusReports.length = 0; window.written.length = 0; });
    const move = async (column, row) => {
      const point = await page.evaluate(([column, row]) => window.cell(column, row), [column, row]);
      await page.mouse.move(point.x, point.y);
    };
    const click = async () => { await page.mouse.down(); await page.mouse.up(); };
    const view = page.getByRole("menuitem", { name: "View in Shifu" });
    // What Shifu's menu says while a click waits for a reply Codex is still writing (#494).
    const waiting = page.getByRole("menuitem", { name: /Codex is still writing this reply/ });
    const locate = async (text) => {
      const at = await page.evaluate(t => window.locate(t), text);
      expect(at).toMatchObject({ underlined: true });
      return at;
    };
    await run({
      page, move, click, view, waiting, settled, locate,
      reports: () => page.evaluate(() => window.reports),
      drags: () => page.evaluate(() => window.drags),
      opened: () => page.evaluate(() => window.opened),
      // More of what Codex drew, as it came.
      draw: (bytes) => page.evaluate((data) => new Promise(resolve => window.term.write(typeof data === "string" ? data : Uint8Array.from(atob(data.b64), c => c.charCodeAt(0)), resolve)), bytes),
      focusReports: () => page.evaluate(() => window.focusReports),
      // The pointer comes from the top row onto a cell with no pause, as a tap or a scripted click does.
      arrive: async (column, row) => { await move(40, 0); await move(column, row); },
      // A click on the text field outside the terminal: the keyboard goes there.
      clickOutside: async () => {
        const box = await page.locator("#outside").boundingBox();
        await page.mouse.click(box.x + box.width / 2, box.y + box.height / 2);
      },
      outsideHasKeyboard: () => page.evaluate(() => document.activeElement?.id === "outside"),
      shown: async () => {
        await view.click();
        await page.locator(".file-markdown:visible h1").waitFor();
        expect(await page.locator(".file-markdown:visible h1").textContent()).toBe("主稿 v4：测试文章");
        expect(await page.locator(".file-path:visible").textContent()).toBe(PATH);
      },
    });
  } finally {
    await browser.close();
    await server.close();
  }
}

const scene = (name, options, fn) => it.skipIf(!connector)(name, () => realScene(options, fn), 30000);

// Codex sends an OSC 8 target with the local hostname even for a Markdown link to an absolute path.
// No transcript match here: the click must reach Shifu through xterm's hyperlink handler.
scene("an OSC 8 title naming this Mac opens its file without sending the click to Codex", {
  bytes: Buffer.from(`\x1b[?1004h\x1b[?1000h\x1b[?1006h\x1b[4m\x1b]8;;file://work-mac.local${encodeURI(PATH)}\x1b\\${TITLE}\x1b[0m\x1b]8;;\x1b\\`),
  labels: [],
}, async ({ page, locate, arrive, click, shown, reports }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 2, at.row);
  await page.locator(".xterm-screen.xterm-cursor-pointer").waitFor();
  await click();
  await shown();
  expect(await reports()).toEqual([]);
});

scene("a click on the title opens Shifu's menu, and View in Shifu opens the file; Codex is told nothing", { bytes: REPLY1, labels: LABELS1 }, async ({ locate, arrive, click, shown, reports }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  await click();
  await shown();
  expect(await reports()).toEqual([]);
});

scene("a title wrapped at the pane's edge opens Shifu's menu from either row", { bytes: REPLY2, labels: LABELS2 }, async ({ page, locate, arrive, click, view, shown, reports }) => {
  const first = await locate("第四版主稿");
  const second = await locate("这里打开阅读");
  expect(second.row).toBe(first.row + 1);
  await arrive(first.column + 10, first.row);
  await click();
  // Closed without opening the file, which would narrow the terminal these bytes were drawn for.
  await view.waitFor();
  await page.keyboard.press("Escape");
  await expect.poll(() => view.count()).toBe(0);
  // The Escape went on to Codex, as any key typed in the terminal does.
  expect(await reports()).toEqual(["\x1b"]);
  await page.evaluate(() => { window.reports.length = 0; });
  await arrive(second.column + 3, second.row);
  await click();
  await shown();
  expect(await reports()).toEqual([]);
});

scene("plain text gets its click at once, exactly once", { bytes: REPLY1, labels: LABELS1 }, async ({ page, arrive, click, view, reports }) => {
  const at = await page.evaluate(() => window.locate("Worked for", false));
  await arrive(at.column + 2, at.row);
  await click();
  await expect.poll(reports, { timeout: 2000 }).toEqual([`M${at.row + 1},${at.column + 3}`, `m${at.row + 1},${at.column + 3}`]);
  await page.waitForTimeout(500);
  expect(await reports()).toHaveLength(2);
  expect(await view.count()).toBe(0);
});

for (const wait of [0, 50, 400]) {
  scene(`a click on the title and a task switch ${wait} ms later tell Codex nothing; back, the title opens Shifu's menu`, { bytes: REPLY1, labels: LABELS1 }, async ({ page, locate, arrive, click, settled, shown, reports }) => {
    const at = await locate(TITLE);
    await arrive(at.column + 4, at.row);
    await click();
    if (wait) await page.waitForTimeout(wait);
    await page.evaluate(() => window.park());
    await page.waitForTimeout(700);
    expect(await reports()).toEqual([]);
    await page.evaluate(() => { window.setAgent({ status_since: 5 }); window.selectChat(); });
    await settled();
    await arrive(at.column + 4, at.row);
    await click();
    await shown();
    expect(await reports()).toEqual([]);
  });
}

// #410, first case: the focus report Codex asked for is no input of the person's, and does not send the waiting
// press on ahead of it.
for (const delay of [150, 20]) {
  scene(`the keyboard leaving the terminal before the lookup answers (${delay} ms) does not hand the click on the title to Codex`, { bytes: REPLY1, labels: LABELS1, delay }, async ({ page, locate, arrive, click, clickOutside, outsideHasKeyboard, view, reports, focusReports }) => {
    const at = await locate(TITLE);
    await arrive(at.column + 4, at.row);
    await click();
    await clickOutside();
    await page.waitForTimeout(500);
    expect(await reports()).toEqual([]);
    // Codex was told that the keyboard left.
    expect((await focusReports()).at(-1)).toBe("\x1b[O");
    // No menu is left over where the person went: the click outside drops a press still waiting (150 ms), and
    // closes a menu that came before it (20 ms, when the answer is that quick).
    expect(await view.count()).toBe(0);
    expect(await page.evaluate(() => window.menus)).toBeLessThanOrEqual(delay === 150 ? 0 : 1);
    expect(await outsideHasKeyboard()).toBe(true);
  });

  scene(`the keyboard leaving the terminal, then a task switch, before the lookup answers (${delay} ms): Codex is told nothing`, { bytes: REPLY1, labels: LABELS1, delay }, async ({ page, locate, arrive, click, clickOutside, reports }) => {
    const at = await locate(TITLE);
    await arrive(at.column + 4, at.row);
    await click();
    await clickOutside();
    await page.evaluate(() => window.park());
    await page.waitForTimeout(700);
    expect(await reports()).toEqual([]);
  });
}

scene("a click on underlined text that is no file link, then the keyboard leaving the terminal: Codex is not handed the click late, and the keyboard stays where it went", { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, click, clickOutside, outsideHasKeyboard, view, reports }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  await click();
  await clickOutside();
  await page.waitForTimeout(700);
  expect(await outsideHasKeyboard()).toBe(true);
  expect(await reports()).toEqual([]);
  expect(await view.count()).toBe(0);
});

// #410, second case: Codex draws the reply 150 to 450 ms before it writes it to its transcript, and the
// conversation's recorded state changes only after that.
for (const late of [50, 150]) {
  scene(`a click on the title before Codex has written the reply to its transcript opens Shifu's menu once the transcript has it (${late} ms later)`, { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, click, view, reports }) => {
    const at = await locate(TITLE);
    await arrive(at.column + 4, at.row);
    await click();
    await page.waitForTimeout(late);
    await page.evaluate((labels) => { window.lookup.labels = labels; }, LABELS1);
    await view.waitFor();
    await page.waitForTimeout(500);
    expect(await reports()).toEqual([]);
    expect(await page.evaluate(() => window.menus)).toBe(1);
  });
}

scene("after Codex's turn, a click on underlined text the transcript does not name reaches Codex once, after the short wait", { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "needs_reply" }, async ({ page, locate, arrive, click, view, reports }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  await click();
  await page.waitForTimeout(100);
  expect(await reports()).toEqual([]);
  const report = `${at.row + 1},${at.column + 5}`;
  await expect.poll(reports, { timeout: 2000 }).toEqual([`M${report}`, `m${report}`]);
  await page.waitForTimeout(500);
  expect(await reports()).toEqual([`M${report}`, `m${report}`]);
  expect(await view.count()).toBe(0);
  // Asked more than once, and not after the press was handed on.
  const asked = await page.evaluate(() => window.lookup.asked);
  expect(asked).toBeGreaterThan(1);
  await page.waitForTimeout(300);
  expect(await page.evaluate(() => window.lookup.asked)).toBe(asked);
});

for (const transcriptFirst of [false, true]) {
  scene(`a click on the title before the transcript has the reply, as Codex ${transcriptFirst ? "writes it there and then" : "first"} moves the title up a row, opens Shifu's menu`, { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, click, draw, view, reports }) => {
    const at = await locate(TITLE);
    await arrive(at.column + 4, at.row);
    await click();
    const transcript = () => page.evaluate((labels) => { window.lookup.labels = labels; }, LABELS1);
    await page.waitForTimeout(40);
    if (transcriptFirst) await transcript();
    await draw(TURN_END);
    expect((await locate(TITLE)).row).toBe(at.row - 1);
    if (!transcriptFirst) {
      await page.waitForTimeout(40);
      await transcript();
    }
    await view.waitFor();
    await page.waitForTimeout(500);
    expect(await reports()).toEqual([]);
    expect(await page.evaluate(() => window.menus)).toBe(1);
  });
}

// The press is looked up in the screen it was made on, so what Codex draws there meanwhile changes nothing about it.
for (const named of [true, false]) {
  scene(`a click on the title that Codex replaces with a web link during the lookup ${named ? "opens Shifu's menu for the title's file" : "is handed to nothing, and Shifu's menu says it waits for the reply"}, and the web link is not opened`, { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, click, draw, view, waiting, shown, reports, opened }) => {
    const at = await locate(TITLE);
    await arrive(at.column + 4, at.row);
    await click();
    await page.waitForTimeout(60);
    await draw(`\x1b[${at.row + 1};${at.column + 1}H\x1b[4mhttps://example.com/elsewhere\x1b[0m\x1b[K`);
    if (named) {
      await page.evaluate((labels) => { window.lookup.labels = labels; }, LABELS1);
      await shown();
    } else {
      await page.waitForTimeout(700);
      expect(await view.count()).toBe(0);
      expect(await waiting.count()).toBe(1);
    }
    expect(await reports()).toEqual([]);
    expect(await opened()).toEqual([]);
  });
}

scene("a slow lookup that answers after Codex moved the title up a row still opens Shifu's menu", { bytes: BEFORE_TRANSCRIPT, labels: LABELS1, delay: 150, status: "running" }, async ({ page, locate, arrive, click, draw, view, reports }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  await click();
  await page.waitForTimeout(50);
  await draw(TURN_END);
  await view.waitFor();
  await page.waitForTimeout(400);
  expect(await reports()).toEqual([]);
  expect(await page.evaluate(() => window.menus)).toBe(1);
});

scene("a press on the title moved a few pixels off its first cell and back before its release still opens Shifu's menu", { bytes: REPLY1, labels: LABELS1, delay: 150 }, async ({ page, locate, arrive, shown, reports, drags }) => {
  const at = await locate(TITLE);
  await arrive(at.column, at.row);
  const p = await page.evaluate(([c, r]) => window.cell(c, r), [at.column, at.row]);
  await page.mouse.down();
  await page.mouse.move(p.x - 5, p.y, { steps: 3 });
  await page.mouse.move(p.x, p.y, { steps: 3 });
  await page.mouse.up();
  await shown();
  expect(await reports()).toEqual([]);
  expect(await drags()).toEqual([]);
});

scene("a click on underlined text that is no file link is dropped, not sent to another cell, when the terminal moves while it waits", { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "needs_reply" }, async ({ page, locate, arrive, click, reports }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  await click();
  await page.waitForTimeout(60);
  // As when the sidebar is dragged 56 pixels wider.
  await page.evaluate(() => { const dock = document.querySelector("#dock"); dock.style.marginLeft = "56px"; dock.style.width = dock.offsetWidth - 56 + "px"; });
  await page.waitForTimeout(700);
  expect(await page.evaluate(() => window.term.cols)).toBeLessThan(72);
  expect(await reports()).toEqual([]);
});

scene("a press on the title moved a few pixels before its release still opens Shifu's menu", { bytes: REPLY1, labels: LABELS1 }, async ({ page, locate, arrive, shown, reports, drags }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 3, at.row);
  const p = await page.evaluate(([c, r]) => window.cell(c, r), [at.column + 3, at.row]);
  await page.mouse.down();
  await page.mouse.move(p.x + 4, p.y + 2, { steps: 4 });
  await page.mouse.up();
  await shown();
  expect(await reports()).toEqual([]);
  expect(await drags()).toEqual([]);
});

scene("a drag along underlined text that is no file link reaches Codex with its motion", { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, reports, drags }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 2, at.row);
  // Along the underlined text, which is ten cells wide.
  const to = await page.evaluate(([c, r]) => window.cell(c, r), [at.column + 9, at.row]);
  await page.mouse.down();
  await page.mouse.move(to.x, to.y, { steps: 8 });
  await page.mouse.up();
  await expect.poll(reports, { timeout: 2000 }).toEqual([`M${at.row + 1},${at.column + 3}`, `m${at.row + 1},${at.column + 10}`]);
  expect((await drags()).length).toBeGreaterThan(1);
  expect((await drags()).at(-1)).toBe(`${at.row + 1},${at.column + 10}`);
});

// Reads go one at a time: every 50 ms when they take less, and each as soon as the one before returns when they take
// more. One every 50 ms after each read returns would make three and two.
for (const [delay, least] of [[40, 4], [120, 3]]) {
  scene(`while a press waits, the transcript is read again 50 ms after the read before started, or as it returns when slower (${delay} ms reads)`, { bytes: BEFORE_TRANSCRIPT, labels: [], delay, status: "needs_reply" }, async ({ page, locate, arrive, click, reports }) => {
    const at = await locate(TITLE);
    await arrive(at.column + 4, at.row);
    await page.waitForTimeout(300);
    const before = await page.evaluate(() => window.lookup.asked);
    await click();
    await expect.poll(reports, { timeout: 2000 }).toHaveLength(2);
    expect(await page.evaluate(() => window.lookup.asked) - before).toBeGreaterThanOrEqual(least);
  });
}

scene("a click on the title is never looked up in another conversation that took the pane meanwhile, nor handed to it", { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, click, view, reports }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  await click();
  await page.waitForTimeout(40);
  await page.evaluate((labels) => { window.lookup.labels = labels; window.setAgent({ session_id: "another-conversation" }); }, LABELS1);
  await page.waitForTimeout(600);
  expect(await view.count()).toBe(0);
  expect(await page.evaluate(() => window.menus)).toBe(0);
  expect(await reports()).toEqual([]);
});

scene("a drag that starts with the second press of a double click on underlined text that is no file link reaches Codex with its motion", { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, click, reports, drags }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 2, at.row);
  await click();
  await page.waitForTimeout(80);
  const to = await page.evaluate(([c, r]) => window.cell(c, r), [at.column + 9, at.row]);
  await page.mouse.down({ clickCount: 2 });
  await page.mouse.move(to.x, to.y, { steps: 8 });
  await page.mouse.up({ clickCount: 2 });
  const press = `${at.row + 1},${at.column + 3}`;
  await expect.poll(reports, { timeout: 2000 }).toEqual([`M${press}`, `m${press}`, `M${press}`, `m${at.row + 1},${at.column + 10}`]);
  expect((await drags()).length).toBeGreaterThan(1);
});

scene("a press on the title whose window loses focus before the answer is dropped: a later release opens no menu", { bytes: REPLY1, labels: LABELS1, delay: 150 }, async ({ page, locate, arrive, view, reports }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  await page.mouse.down();
  await page.evaluate(() => window.dispatchEvent(new Event("blur")));
  await page.waitForTimeout(400);
  await page.mouse.up();
  await page.waitForTimeout(300);
  expect(await view.count()).toBe(0);
  expect(await page.evaluate(() => window.menus)).toBe(0);
  expect(await reports()).toEqual([]);
});

scene("a press on the title moved down within its cell before its release still opens Shifu's menu", { bytes: REPLY1, labels: LABELS1, delay: 150 }, async ({ page, locate, arrive, shown, reports, drags }) => {
  const at = await locate(TITLE);
  const [p, below] = await page.evaluate(([c, r]) => [window.cell(c, r), window.cell(c, r + 1)], [at.column + 3, at.row]);
  // From near the cell's top to near its bottom: further than a cell is wide, not out of the cell.
  const height = below.y - p.y;
  expect(height * 0.6).toBeGreaterThan(p.x - (await page.evaluate(([c, r]) => window.cell(c, r), [at.column + 2, at.row])).x);
  await arrive(at.column + 3, at.row);
  await page.mouse.move(p.x, p.y - height * 0.3);
  await page.mouse.down();
  await page.mouse.move(p.x, p.y + height * 0.3, { steps: 4 });
  await page.mouse.up();
  await shown();
  expect(await reports()).toEqual([]);
  expect(await drags()).toEqual([]);
});

scene("a click on a title Codex drew in place of the one clicked during the lookup is a click of its own, and opens Shifu's menu", { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, click, draw, shown, reports, opened }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  await click();
  await page.waitForTimeout(60);
  const other = "另一份稿全文";
  await draw(`\x1b[${at.row + 1};${at.column + 1}H\x1b[4m${other}\x1b[0m\x1b[K`);
  await page.evaluate((labels) => { window.lookup.labels = labels; }, [{ label: other, target: PATH }]);
  await click();
  await shown();
  expect(await reports()).toEqual([]);
  expect(await opened()).toEqual([]);
});

scene("the right button on the terminal while a click on the title waits opens Shifu's terminal menu, and the file menu does not replace it", { bytes: REPLY1, labels: LABELS1, delay: 150 }, async ({ page, locate, arrive, click, view, reports }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  await click();
  await page.mouse.click(...Object.values(await page.evaluate(([c, r]) => window.cell(c, r), [at.column + 4, at.row + 2])), { button: "right" });
  await page.waitForTimeout(400);
  expect(await page.getByRole("menu").count()).toBe(1);
  expect(await view.count()).toBe(0);
  expect(await page.evaluate(() => window.menus)).toBe(1);
  expect(await reports()).toEqual([]);
});

for (const how of ["the window losing focus", "the keyboard going to a field outside the terminal"]) {
  scene(`a click on the title, then ${how} before the answer: no menu opens later, and nothing goes to Codex`, { bytes: REPLY1, labels: LABELS1, delay: 150 }, async ({ page, locate, arrive, click, view, reports, outsideHasKeyboard }) => {
    const at = await locate(TITLE);
    await arrive(at.column + 4, at.row);
    await click();
    if (how.startsWith("the window")) await page.evaluate(() => window.dispatchEvent(new Event("blur")));
    else await page.evaluate(() => document.querySelector("#outside").focus());
    await page.waitForTimeout(400);
    expect(await view.count()).toBe(0);
    expect(await page.evaluate(() => window.menus)).toBe(0);
    expect(await reports()).toEqual([]);
    if (!how.startsWith("the window")) expect(await outsideHasKeyboard()).toBe(true);
  });
}

scene("a press on the title moved from one corner of its cell to the other before its release still opens Shifu's menu", { bytes: REPLY1, labels: LABELS1, delay: 150 }, async ({ page, locate, arrive, shown, reports, drags }) => {
  const at = await locate(TITLE);
  const [p, next] = await page.evaluate(([c, r]) => [window.cell(c, r), window.cell(c + 1, r + 1)], [at.column + 3, at.row]);
  const [w, h] = [next.x - p.x, next.y - p.y];
  // Whole pixels, as the browser gives them, inside the cell: further than a cell's width and height together.
  const [left, top] = [p.x - w / 2, p.y - h / 2];
  const from = { x: Math.ceil(left + 0.01), y: Math.ceil(top + 0.01) };
  const to = { x: Math.ceil(left + w) - 1, y: Math.ceil(top + h) - 1 };
  expect(Math.hypot((to.x - from.x) / w, (to.y - from.y) / h)).toBeGreaterThan(1);
  await arrive(at.column + 3, at.row);
  await page.mouse.move(from.x, from.y);
  await page.mouse.down();
  await page.mouse.move(to.x, to.y, { steps: 4 });
  await page.mouse.up();
  await shown();
  expect(await reports()).toEqual([]);
  expect(await drags()).toEqual([]);
});

scene("a click on underlined text that is no file link is not handed to another conversation that took the pane while a read was out", { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, click, reports }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  await click();
  await page.waitForTimeout(40);
  await page.evaluate(() => { window.lookup.delay = 600; });
  await page.waitForTimeout(70);
  await page.evaluate(() => window.setAgent({ session_id: "another-conversation" }));
  await page.waitForTimeout(900);
  expect(await reports()).toEqual([]);
});

scene("a click on the title whose answer came before another conversation took the pane, released after, opens no menu", { bytes: REPLY1, labels: LABELS1, delay: 20 }, async ({ page, locate, arrive, view, reports }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  await page.mouse.down();
  await page.waitForTimeout(120);
  await page.evaluate(() => window.setAgent({ session_id: "another-conversation" }));
  await page.mouse.up();
  await page.waitForTimeout(300);
  expect(await view.count()).toBe(0);
  expect(await page.evaluate(() => window.menus)).toBe(0);
  expect(await reports()).toEqual([]);
});

scene("a click on underlined text that is no file link, held when the terminal's connection ends, goes to none made after", { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 10, status: "running" }, async ({ page, locate, arrive, click, reports }) => {
  // As text, so that the test runner leaves its imports alone.
  await page.evaluate(String.raw`(async () => {
    const { startPtyBus } = await import("/src/ptybus.ts");
    await startPtyBus();
    const output = await import("/tests/pty-output.mjs");
    window.disconnect = (id) => output.send(id, { code: 1 });
  })()`);
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  await click();
  await page.waitForTimeout(75);
  await page.evaluate(() => window.disconnect(1));
  // Shifu connects again a second later, as it would to whatever then runs in the pane.
  await expect.poll(() => page.evaluate(() => window.attached), { timeout: 3000 }).toBe(2);
  await page.waitForTimeout(500);
  expect(await page.evaluate(() => window.sentTo)).not.toContain(2);
  // Nor to the one it was pressed on, which is gone.
  expect(await reports()).toEqual([]);
});

scene("a short drag on underlined text that is no file link reaches Codex with its motion", { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, reports, drags }) => {
  const at = await locate(TITLE);
  // From column 3 of the text over into column 4, a few pixels across the cells' border (less than a cell), then
  // released; in whole pixels, as the browser gives them.
  const [p, next] = await page.evaluate(([c, r]) => [window.cell(c, r), window.cell(c + 1, r)], [at.column + 2, at.row]);
  const border = Math.ceil((p.x + next.x) / 2);
  await arrive(at.column + 2, at.row);
  await page.mouse.move(border - 3, Math.round(p.y));
  await page.mouse.down();
  await page.waitForTimeout(60);
  await page.mouse.move(border + 2, Math.round(p.y));
  await page.waitForTimeout(60);
  await page.mouse.up();
  const row = at.row + 1;
  await expect.poll(reports, { timeout: 2000 }).toEqual([`M${row},${at.column + 3}`, `m${row},${at.column + 4}`]);
  expect(await drags()).toEqual([`${row},${at.column + 4}`]);
});

// #494. Codex writes a reply to its transcript only once it has finished it: 0.6 s after drawing its title for a
// short reply, 8.4 to 8.6 s for a title at the start of a long one (measured with a real Codex). A click on the title
// meanwhile stays in Shifu, whose menu says that it waits, and the file menu opens once the transcript has the reply.
const titleAppears = async ({ page, draw, locate, arrive }) => {
  await draw(TITLE_APPEARS);
  const drawn = Date.now();
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  return { at, since: () => Date.now() - drawn };
};

for (const [catchUp, streams] of [[650, false], [8500, true]]) {
  scene(`a click 100 ms after the title appears, with the transcript catching up ${catchUp} ms after it${streams ? " while Codex keeps drawing the reply" : ""}, opens Shifu's file menu and tells Codex nothing`, { bytes: BEFORE_TITLE, labels: [], delay: 20, status: "running" }, async (t) => {
    const { page, click, draw, view, waiting, shown, reports } = t;
    const { at, since } = await titleAppears(t);
    await page.waitForTimeout(Math.max(0, 100 - since()));
    await click();
    // Past the short wait, Codex has not been handed the click, and Shifu's menu says why nothing opened yet.
    await page.waitForTimeout(450);
    expect(await reports()).toEqual([]);
    await waiting.waitFor();
    if (streams) {
      // More of the reply arrives below the title, and the screen moves up under it.
      await page.waitForTimeout(1000);
      await draw(`\x1b[1;${at.row + 3}r\x1b[${at.row + 3};1H\r\n  more of the reply\r\n  and more\x1b[r`);
      expect((await page.evaluate(t => window.locate(t), TITLE))?.row).not.toBe(at.row);
      await page.waitForTimeout(catchUp - 200 - since());
      expect(await waiting.count()).toBe(1);
      expect(await reports()).toEqual([]);
    }
    await page.waitForTimeout(Math.max(0, catchUp - since()));
    await page.evaluate((labels) => { window.lookup.labels = labels; }, LABELS1);
    // The turn ends after the reply is written.
    await page.waitForTimeout(100);
    await page.evaluate(() => window.setAgent({ status: "needs_reply", status_since: 9, last_message: "done" }));
    await view.waitFor();
    expect(await waiting.count()).toBe(0);
    expect(await reports()).toEqual([]);
    await shown();
    expect(await reports()).toEqual([]);
    // The menu that waited, and the file menu.
    expect(await page.evaluate(() => window.menus)).toBe(2);
  });
}

scene("a click on a title Codex is still writing that the transcript never names: once the turn is over, Shifu's menu says it can't tell which file it is, and Codex is told nothing", { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, click, view, waiting, reports }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  await click();
  await waiting.waitFor();
  // Still waiting while the turn goes on.
  await page.waitForTimeout(1500);
  expect(await waiting.count()).toBe(1);
  await page.evaluate(() => window.setAgent({ status: "needs_reply", status_since: 9 }));
  const cannot = page.getByRole("menuitem", { name: /Shifu can't tell which file this is/ });
  await cannot.waitFor();
  expect(await waiting.count()).toBe(0);
  expect(await view.count()).toBe(0);
  await page.waitForTimeout(500);
  expect(await reports()).toEqual([]);
});

scene("a click on a title Codex is still writing that turns out to be a web link offers to open it, and Codex is told nothing", { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, click, view, waiting, reports, opened }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  await click();
  await waiting.waitFor();
  await page.evaluate((title) => { window.lookup.labels = [{ label: title, target: "https://example.com/full-text", other: true }]; }, TITLE);
  const open = page.getByRole("menuitem", { name: /Open Link/ });
  await open.waitFor();
  expect(await open.textContent()).toContain("https://example.com/full-text");
  expect(await view.count()).toBe(0);
  await open.click();
  expect(await opened()).toEqual(["https://example.com/full-text"]);
  expect(await reports()).toEqual([]);
});

scene("in a turn, a click on a web link title the transcript already has reaches Codex after the short wait, as before", { bytes: BEFORE_TRANSCRIPT, labels: [{ label: TITLE, target: "https://example.com/full-text", other: true }], delay: 20, status: "running" }, async ({ page, locate, arrive, click, waiting, reports }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  await click();
  const report = `${at.row + 1},${at.column + 5}`;
  await expect.poll(reports, { timeout: 2000 }).toEqual([`M${report}`, `m${report}`]);
  await page.waitForTimeout(400);
  expect(await reports()).toEqual([`M${report}`, `m${report}`]);
  expect(await waiting.count()).toBe(0);
  expect(await page.evaluate(() => window.menus)).toBe(0);
});

// What ends the wait: the person moving on. No file menu opens later, and Codex gets no click.
for (const how of ["Escape", "a key typed", "a click on a field outside the terminal"]) {
  scene(`${how} while a click on a title waits for its reply closes Shifu's menu; no menu opens when the reply is in, and Codex gets no click`, { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, click, clickOutside, outsideHasKeyboard, waiting, view, reports }) => {
    const at = await locate(TITLE);
    await arrive(at.column + 4, at.row);
    await click();
    await waiting.waitFor();
    if (how === "Escape") await page.keyboard.press("Escape");
    else if (how === "a key typed") await page.keyboard.type("a");
    else await clickOutside();
    await expect.poll(() => waiting.count()).toBe(0);
    await page.evaluate((labels) => { window.lookup.labels = labels; }, LABELS1);
    await page.waitForTimeout(800);
    expect(await view.count()).toBe(0);
    expect(await page.evaluate(() => window.menus)).toBe(1);
    // Escape goes no further: in a turn, Codex takes it as "stop". A key typed goes to Codex, as ever.
    expect(await reports()).toEqual(how === "a key typed" ? ["a"] : []);
    if (how.startsWith("a click")) expect(await outsideHasKeyboard()).toBe(true);
  });
}

scene("Escape on the file menu that came in place of the waiting one closes it and goes no further, nor does it reach Codex", { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, click, view, waiting, reports }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  await click();
  await waiting.waitFor();
  await page.evaluate((labels) => { window.lookup.labels = labels; }, LABELS1);
  await view.waitFor();
  await page.keyboard.press("Escape");
  await expect.poll(() => view.count()).toBe(0);
  await page.waitForTimeout(300);
  expect(await reports()).toEqual([]);
});

scene("a click on a title Codex is still writing that its reply uses for a file and for a web page: Shifu's menu says it can't tell which, and offers neither", { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, click, view, waiting, reports, opened }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  await click();
  await waiting.waitFor();
  // As the transcript lookup gives a title used both ways: once with no target, and with its web page.
  await page.evaluate((title) => {
    window.lookup.labels = [{ label: title, target: "", other: true }, { label: title, target: "https://example.com/full-text", other: true }];
  }, TITLE);
  const cannot = page.getByRole("menuitem", { name: /Shifu can't tell which file this is/ });
  await cannot.waitFor();
  expect(await cannot.textContent()).toContain("for a file and for something else");
  expect(await page.getByRole("menuitem", { name: /Open Link/ }).count()).toBe(0);
  expect(await view.count()).toBe(0);
  expect(await opened()).toEqual([]);
  expect(await reports()).toEqual([]);
});

scene("what the terminal answers by itself while a click on a title waits for its reply (a cursor position report) does not end the wait", { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, click, draw, view, waiting, reports }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  await click();
  await waiting.waitFor();
  // Asked where the cursor is, xterm answers at once.
  await draw("\x1b[6n");
  await expect.poll(reports).toHaveLength(1);
  expect((await reports())[0]).toMatch(/^\x1b\[\d+;\d+R$/);
  expect(await waiting.count()).toBe(1);
  await page.evaluate((labels) => { window.lookup.labels = labels; }, LABELS1);
  await view.waitFor();
  expect(await reports()).toHaveLength(1);
});

scene("a click on a title Codex is still writing that turns out to be a web address with a space in it offers to open it", { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, click, waiting, reports, opened }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  await click();
  await waiting.waitFor();
  // As the transcript lookup reads `[title](<https://example.com/full text>)`.
  await page.evaluate((title) => { window.lookup.labels = [{ label: title, target: "https://example.com/full text", other: true }]; }, TITLE);
  const open = page.getByRole("menuitem", { name: /Open Link/ });
  await open.waitFor();
  await open.click();
  expect(await opened()).toEqual(["https://example.com/full%20text"]);
  expect(await reports()).toEqual([]);
});

// Only a plain click waits for a reply Codex is still writing. A press still down at the end of the short wait, a drag
// and a double click go to Codex then, as they always did: Codex gets the same bytes as before #494, and no menu opens.
const menus = (page) => page.evaluate(() => window.menus);

scene("in a turn, a press on a title still down at the end of the short wait reaches Codex then, as before, also when the transcript names the file before its release", { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, reports }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  await page.mouse.down();
  const press = `${at.row + 1},${at.column + 5}`;
  await expect.poll(reports, { timeout: 2000 }).toEqual([`M${press}`]);
  await page.waitForTimeout(120);
  await page.evaluate((labels) => { window.lookup.labels = labels; }, LABELS1);
  await page.waitForTimeout(450);
  await page.mouse.up();
  await expect.poll(reports, { timeout: 2000 }).toEqual([`M${press}`, `m${press}`]);
  await page.waitForTimeout(300);
  expect(await menus(page)).toBe(0);
});

for (const named of ["after", "before"]) {
  scene(`in a turn, a short drag on a title held past the short wait reaches Codex with its motion, as before (the transcript names the file ${named} the motion)`, { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, reports, drags }) => {
    const at = await locate(TITLE);
    const [p, next] = await page.evaluate(([c, r]) => [window.cell(c, r), window.cell(c + 1, r)], [at.column + 2, at.row]);
    const border = Math.ceil((p.x + next.x) / 2);
    await arrive(at.column + 2, at.row);
    await page.mouse.move(border - 3, Math.round(p.y));
    await page.mouse.down();
    const name = () => page.evaluate((labels) => { window.lookup.labels = labels; }, LABELS1);
    if (named === "before") {
      await page.waitForTimeout(420);
      await name();
      await page.waitForTimeout(450);
    } else await page.waitForTimeout(60);
    await page.mouse.move(border + 2, Math.round(p.y));
    if (named === "after") {
      await page.waitForTimeout(360);
      await name();
      await page.waitForTimeout(450);
    } else await page.waitForTimeout(60);
    await page.mouse.up();
    const row = at.row + 1;
    await expect.poll(reports, { timeout: 2000 }).toEqual([`M${row},${at.column + 3}`, `m${row},${at.column + 4}`]);
    expect(await drags()).toEqual([`${row},${at.column + 4}`]);
    await page.waitForTimeout(300);
    expect(await menus(page)).toBe(0);
  });
}

scene("in a turn, a longer drag on a title, begun after the transcript named the file, reaches Codex as it goes, as before", { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, reports, drags }) => {
  const at = await locate(TITLE);
  const far = await page.evaluate(([c, r]) => window.cell(c, r), [at.column + 5, at.row]);
  await arrive(at.column + 2, at.row);
  await page.mouse.down();
  await page.waitForTimeout(420);
  await page.evaluate((labels) => { window.lookup.labels = labels; }, LABELS1);
  await page.waitForTimeout(450);
  await page.mouse.move(far.x, far.y, { steps: 6 });
  const row = at.row + 1;
  // The button is still down: Codex has the press and the motion now.
  await expect.poll(drags, { timeout: 2000 }).toContain(`${row},${at.column + 6}`);
  expect(await reports()).toEqual([`M${row},${at.column + 3}`]);
  await page.mouse.up();
  await expect.poll(reports, { timeout: 2000 }).toEqual([`M${row},${at.column + 3}`, `m${row},${at.column + 6}`]);
  await page.waitForTimeout(300);
  expect(await menus(page)).toBe(0);
});

scene("in a turn, a double click on a title whose second press becomes a drag after the transcript named the file reaches Codex whole, as before", { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, reports, drags }) => {
  const at = await locate(TITLE);
  const far = await page.evaluate(([c, r]) => window.cell(c, r), [at.column + 5, at.row]);
  await arrive(at.column + 2, at.row);
  await page.mouse.down();
  await page.waitForTimeout(40);
  await page.mouse.up();
  await page.waitForTimeout(60);
  await page.mouse.down({ clickCount: 2 });
  await page.waitForTimeout(320);
  await page.evaluate((labels) => { window.lookup.labels = labels; }, LABELS1);
  await page.waitForTimeout(100);
  await page.mouse.move(far.x, far.y, { steps: 6 });
  await page.mouse.up({ clickCount: 2 });
  const row = at.row + 1;
  const press = `${row},${at.column + 3}`;
  await expect.poll(reports, { timeout: 2000 }).toEqual([`M${press}`, `m${press}`, `M${press}`, `m${row},${at.column + 6}`]);
  expect(await drags()).toContain(`${row},${at.column + 6}`);
  await page.waitForTimeout(300);
  expect(await menus(page)).toBe(0);
});

scene("in a turn, a drag on a title pressed before a slow first lookup answered reaches Codex alone, as before: no menu opens on its release", { bytes: BEFORE_TRANSCRIPT, labels: LABELS1, delay: 420, status: "running" }, async ({ page, locate, arrive, reports, drags }) => {
  const at = await locate(TITLE);
  const far = await page.evaluate(([c, r]) => window.cell(c, r), [at.column + 5, at.row]);
  await arrive(at.column + 2, at.row);
  await page.mouse.down();
  // The lookups answer at 420 ms: the title is a file link by then.
  await page.waitForTimeout(900);
  await page.mouse.move(far.x, far.y, { steps: 6 });
  await page.mouse.up();
  const row = at.row + 1;
  await expect.poll(reports, { timeout: 2000 }).toEqual([`M${row},${at.column + 3}`, `m${row},${at.column + 6}`]);
  expect(await drags()).toContain(`${row},${at.column + 6}`);
  await page.waitForTimeout(300);
  expect(await menus(page)).toBe(0);
});

scene("in a turn, a long press on a title, Codex redrawing the screen as the turn ends, then a drag: Codex gets the press, the motion and the release, as before", { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, draw, reports, drags }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 2, at.row);
  await page.mouse.down();
  await page.waitForTimeout(400);
  await draw(TURN_END);
  await page.waitForTimeout(100);
  const far = await page.evaluate(([c, r]) => window.cell(c, r), [at.column + 5, at.row]);
  await page.mouse.move(far.x, far.y, { steps: 6 });
  await page.mouse.up();
  const row = at.row + 1;
  await expect.poll(reports, { timeout: 2000 }).toEqual([`M${row},${at.column + 3}`, `m${row},${at.column + 6}`]);
  expect(await drags()).toContain(`${row},${at.column + 6}`);
  await page.waitForTimeout(300);
  expect(await menus(page)).toBe(0);
});

scene("a press elsewhere in the terminal while a click on a title waits for its reply ends the wait with nothing sent for that click; the press goes to Codex as with nothing held", { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, click, move, waiting, view, reports }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  await click();
  await waiting.waitFor();
  // Plain text two rows up.
  await move(2, at.row - 2);
  await click();
  const plain = `${at.row - 1},3`;
  await expect.poll(reports, { timeout: 2000 }).toEqual([`M${plain}`, `m${plain}`]);
  expect(await waiting.count()).toBe(0);
  await page.evaluate((labels) => { window.lookup.labels = labels; }, LABELS1);
  await page.waitForTimeout(600);
  expect(await view.count()).toBe(0);
  expect(await reports()).toEqual([`M${plain}`, `m${plain}`]);
  expect(await menus(page)).toBe(1);
});

scene("a second click on a title a second after the first, while the first waits for its reply, ends that wait and waits on its own; Codex gets nothing from either", { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, click, waiting, view, shown, reports }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  await click();
  await waiting.waitFor();
  await page.waitForTimeout(1000);
  await click();
  // The first menu closes on the press; the second click's own comes after the short wait.
  await expect.poll(() => menus(page), { timeout: 2000 }).toBe(2);
  await waiting.waitFor();
  expect(await reports()).toEqual([]);
  await page.evaluate((labels) => { window.lookup.labels = labels; }, LABELS1);
  await view.waitFor();
  expect(await reports()).toEqual([]);
  await shown();
  expect(await reports()).toEqual([]);
  expect(await menus(page)).toBe(3);
});

scene("a wheel turn over the terminal while a click on a title waits for its reply, after Codex moved the title: the wheel goes to Codex as with nothing held, the click is dropped, and no menu opens later", { bytes: BEFORE_TRANSCRIPT, labels: [], delay: 20, status: "running" }, async ({ page, locate, arrive, click, draw, waiting, view, reports }) => {
  const at = await locate(TITLE);
  await arrive(at.column + 4, at.row);
  await click();
  await waiting.waitFor();
  // More of the reply arrives below the title, and the screen moves up under it.
  await draw(`\x1b[1;${at.row + 3}r\x1b[${at.row + 3};1H\r\n  more of the reply\r\n  and more\x1b[r`);
  expect((await page.evaluate(t => window.locate(t), TITLE))?.row).not.toBe(at.row);
  // Codex is told where the mouse goes (button 35, no button down); leave that out.
  const written = async () => (await page.evaluate(() => window.written)).filter((data) => !/^\x1b\[<35;\d+;\d+M$/.test(data));
  expect(await written()).toEqual([]);
  await page.mouse.wheel(0, -120);
  await expect.poll(async () => (await written()).length, { timeout: 2000 }).toBeGreaterThan(0);
  await page.waitForTimeout(300);
  // Wheel reports only (buttons 64 and 65), as the wheel sends with nothing held.
  expect((await written()).every((data) => /^(\x1b\[<6[45];\d+;\d+M)+$/.test(data)), JSON.stringify(await written())).toBe(true);
  expect(await waiting.count()).toBe(0);
  await page.evaluate((labels) => { window.lookup.labels = labels; }, LABELS1);
  await page.waitForTimeout(600);
  expect(await view.count()).toBe(0);
  expect(await menus(page)).toBe(1);
  expect((await reports()).filter((report) => report.startsWith("m"))).toEqual([]);
});
