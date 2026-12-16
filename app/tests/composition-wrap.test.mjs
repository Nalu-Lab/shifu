import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;

// Long dictation, as macOS sends it while it is still listening: one composition that grows (#374).
const SPOKEN = "今天我们先把发布流程过一遍，然后再看一下 the remaining review findings 和那几个还没有合并的拉取请求，最后确认一下文档";

it.skipIf(!connector)("text being composed wraps inside the terminal from the cursor's column and stays in sight", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await createServer({
    configFile: false, cacheDir: process.env.SHIFU_TEST_VITE_CACHE_DIR,
    optimizeDeps: { entries: ["tests/fixtures/composition-page.ts"] },
    server: { host: "127.0.0.1", port: 0, hmr: false },
    logLevel: "error",
  });
  try {
    await server.listen();
    const page = await browser.newPage();
    await page.setViewportSize({ width: 800, height: 600 });
    await page.route("**/composition-test", route => route.fulfill({ contentType: "text/html", body: "<body></body>" }));
    const url = server.resolvedUrls.local[0] + "composition-test";
    const open = async (rows, cols) => {
      await page.goto(url);
      await page.evaluate(`import("/tests/fixtures/composition-page.ts").then(m => m.openTerminal(${rows}, ${cols}))`);
    };
    // What an input method does: start, then update with the whole text so far, as it grows.
    const compose = (text) => page.evaluate(async (text) => {
      const textarea = window.term.textarea;
      textarea.focus();
      textarea.dispatchEvent(new CompositionEvent("compositionstart", { data: "" }));
      for (let n = 4; n < text.length + 4; n += 4) {
        textarea.dispatchEvent(new CompositionEvent("compositionupdate", { data: text.slice(0, n) }));
        await new Promise(resolve => setTimeout(resolve, 0));
      }
      // xterm.js places the view again a tick later; measure after that, and after a paint.
      await new Promise(resolve => setTimeout(resolve, 20));
      await new Promise(resolve => requestAnimationFrame(resolve));
    }, text);
    const measure = () => page.evaluate(() => {
      const box = el => { const r = el.getBoundingClientRect(); return { left: r.left, top: r.top, right: r.right, bottom: r.bottom, height: r.height }; };
      const view = document.querySelector(".composition-view");
      const core = window.term._core;
      const cell = core._renderService.dimensions.css.cell;
      return {
        screen: box(document.querySelector(".xterm-screen")),
        view: box(view),
        textarea: box(window.term.textarea),
        active: view.classList.contains("active"),
        endInSight: Math.abs(view.scrollTop + view.clientHeight - view.scrollHeight) <= 1,
        cell: { width: cell.width, height: cell.height },
        cursor: { x: window.term.buffer.active.cursorX, y: window.term.buffer.active.cursorY },
      };
    });

    // On the first row, after the prompt: several lines, each starting at the cursor's column, none past the edge.
    await open(12, 40);
    await compose(SPOKEN);
    let m = await measure();
    expect(m.active).toBe(true);
    expect(m.view.left).toBeCloseTo(m.screen.left + m.cursor.x * m.cell.width, 0);
    expect(m.view.top).toBeCloseTo(m.screen.top, 0);
    expect(m.view.right).toBeLessThanOrEqual(m.screen.right + 0.5);
    expect(m.view.height).toBeGreaterThanOrEqual(3 * m.cell.height - 0.5);
    expect(m.view.bottom).toBeLessThanOrEqual(m.screen.bottom + 0.5);
    // The textarea, where the system draws its dictation mark or candidates, is on the last line of the text.
    expect(m.textarea.top).toBeCloseTo(m.view.bottom - m.cell.height, 0);
    expect(m.textarea.height).toBeCloseTo(m.cell.height, 0);

    // Emptied while still composing (the input method cleared its text), it keeps one cell's height, and so does
    // the textarea xterm.js sizes from it.
    await page.evaluate(async () => {
      window.term.textarea.dispatchEvent(new CompositionEvent("compositionupdate", { data: "" }));
      await new Promise(resolve => setTimeout(resolve, 20));
    });
    m = await measure();
    expect(m.view.height).toBeCloseTo(m.cell.height, 0);
    expect(m.textarea.height).toBeCloseTo(m.cell.height, 0);

    // Committed, it is typed as it was composed, and the view goes away.
    await compose(SPOKEN);
    expect((await measure()).textarea.top).toBeGreaterThan(m.screen.top + m.cell.height);
    await page.evaluate((text) => {
      const textarea = window.term.textarea;
      textarea.value += text;
      textarea.dispatchEvent(new CompositionEvent("compositionend", { data: text }));
    }, SPOKEN);
    await expect.poll(() => page.evaluate(() => window.sent.join(""))).toBe(SPOKEN);
    expect((await measure()).active).toBe(false);
    // The textarea is back at the cursor for the next composition, though the cursor has not moved (as when
    // dictation is cancelled; here nothing echoes the typed text).
    m = await measure();
    expect(m.textarea.top).toBeCloseTo(m.screen.top + m.cursor.y * m.cell.height, 0);
    expect(m.textarea.left).toBeCloseTo(m.screen.left + m.cursor.x * m.cell.width, 0);
    expect(m.textarea.height).toBeCloseTo(m.cell.height, 0);

    // On the bottom row it moves up so that all of it, and its last line, stay inside the terminal.
    await open(12, 40);
    await page.evaluate(() => new Promise(resolve => window.term.write("\r\n".repeat(11) + "> ", resolve)));
    await compose(SPOKEN);
    m = await measure();
    expect(m.cursor.y).toBe(11);
    expect(m.view.height).toBeGreaterThanOrEqual(3 * m.cell.height - 0.5);
    expect(m.view.bottom).toBeLessThanOrEqual(m.screen.bottom + 0.5);
    expect(m.view.top).toBeGreaterThanOrEqual(m.screen.top - 0.5);
    expect(m.view.right).toBeLessThanOrEqual(m.screen.right + 0.5);
    expect(m.textarea.bottom).toBeLessThanOrEqual(m.screen.bottom + 0.5);
    // Output moves the cursor up into the rows the view covers, and the composition is cancelled: the textarea
    // goes back to the cursor where it is now.
    await page.evaluate(async () => {
      await new Promise(resolve => window.term.write("\x1b[10;5H", resolve));
      await new Promise(resolve => setTimeout(resolve, 20));
      window.term.textarea.dispatchEvent(new CompositionEvent("compositionend", { data: "" }));
      await new Promise(resolve => setTimeout(resolve, 20));
    });
    m = await measure();
    expect(m.active).toBe(false);
    expect(m.cursor).toEqual({ x: 4, y: 9 });
    expect(m.textarea.top).toBeCloseTo(m.screen.top + 9 * m.cell.height, 0);
    expect(m.textarea.left).toBeCloseTo(m.screen.left + 4 * m.cell.width, 0);

    // Taller than the whole terminal: it fills it and shows its end.
    await open(3, 30);
    await compose(SPOKEN + SPOKEN);
    m = await measure();
    expect(m.view.top).toBeGreaterThanOrEqual(m.screen.top - 0.5);
    expect(m.view.bottom).toBeLessThanOrEqual(m.screen.bottom + 0.5);
    expect(m.endInSight).toBe(true);

    // From the last column it starts further left, so wide characters are not cut off.
    await open(12, 40);
    await page.evaluate(() => new Promise(resolve => window.term.write("\x1b[40G", resolve)));
    await compose("ＷＷＷＷ" + SPOKEN);
    m = await measure();
    expect(m.cursor.x).toBe(39);
    expect(m.view.right).toBeLessThanOrEqual(m.screen.right + 0.5);
    expect(m.view.right - m.view.left).toBeGreaterThanOrEqual(8 * m.cell.width - 0.5);
    expect(await page.evaluate(() => {
      const view = document.querySelector(".composition-view");
      return view.scrollWidth <= view.clientWidth;
    })).toBe(true);

    // A short one there stays at the cursor, which it fits at, with the textarea.
    await open(12, 40);
    await page.evaluate(() => new Promise(resolve => window.term.write("\x1b[40G", resolve)));
    await compose("n");
    m = await measure();
    expect(m.view.left).toBeCloseTo(m.screen.left + 39 * m.cell.width, 0);
    expect(m.textarea.left).toBeCloseTo(m.view.left, 0);
    // Wide, it moves left only as far as it needs, and the textarea goes with it.
    await open(12, 40);
    await page.evaluate(() => new Promise(resolve => window.term.write("\x1b[40G", resolve)));
    await compose("你");
    m = await measure();
    expect(m.view.right).toBeLessThanOrEqual(m.screen.right + 0.5);
    expect(m.view.left).toBeLessThan(m.screen.left + 39 * m.cell.width);
    expect(m.view.left).toBeGreaterThan(m.screen.left + 36 * m.cell.width);
    expect(m.textarea.left).toBeCloseTo(m.view.left, 0);

    // A short input-method composition (pinyin) stays on one line at the cursor, as xterm.js puts it, so the
    // candidate window still opens there.
    await open(12, 40);
    await compose("ni hao shi jie");
    m = await measure();
    expect(m.view.height).toBeCloseTo(m.cell.height, 0);
    expect(m.view.left).toBeCloseTo(m.screen.left + m.cursor.x * m.cell.width, 0);
    expect(m.view.top).toBeCloseTo(m.screen.top, 0);
    expect(m.textarea.left).toBeCloseTo(m.view.left, 0);
    expect(m.textarea.top).toBeCloseTo(m.view.top, 0);
    expect(m.textarea.height).toBeCloseTo(m.cell.height, 0);
  } finally {
    await browser.close();
    await server.close();
  }
}, 30000);
