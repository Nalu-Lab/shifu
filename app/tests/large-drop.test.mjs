// Run with SHIFU_TEST_CONNECTOR. A file over the 100 MB copy cap dropped on a conversation (#398): its bytes are
// never read; when the native side finds its path on the drag pasteboard that path goes in, with a notice that it was
// not copied and nothing was uploaded, and when it does not, the person is told how to paste the path themselves.
// Smaller files in the same drop are still copied. The real Workspace and terminal in the browser, with a stub
// backend; the drop is a real DragEvent carrying a real 100 MB + 1 byte File.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;

/** Runs `body(page)` against one open conversation whose backend answers `drop_paths` with `located`. */
function scene(name, located, body) {
  it.skipIf(!connector)(name, async () => {
    const browser = await createRequire(import.meta.url)(connector).connect();
    const server = await createServer({
      configFile: false, cacheDir: process.env.SHIFU_TEST_VITE_CACHE_DIR, optimizeDeps: { entries: ["src/workspace.ts"] },
      server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
    });
    try {
      await server.listen();
      const page = await browser.newPage();
      await page.route("**/large-drop-fixture", route => route.fulfill({
        contentType: "text/html", body: '<div id="dock" style="width:900px;height:500px"></div>',
      }));
      await page.goto(server.resolvedUrls.local[0] + "large-drop-fixture");
      await page.evaluate(`(async () => {
        await import("/node_modules/dockview/dist/styles/dockview.css");
        await import("/src/style.css");
        window.__calls = {};
        window.__typed = "";
        const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
        mockIPC(async (cmd, args) => {
          (window.__calls[cmd] ??= []).push(cmd === "drop_save" ? "bytes" : args);
          if (cmd === "term_attach") return 1;
          if (cmd === "pty_write") window.__typed += args.data;
          if (cmd === "drop_paths") return ${JSON.stringify(located)};
          if (cmd === "drop_save") return "/h/drops/1-small.png";
          return null;
        }, { shouldMockEvents: true });
        const { setChinese } = await import("/src/i18n.ts");
        setChinese(false);
        const { setAgents, onError } = await import("/src/store.ts");
        window.__shown = [];
        onError((m) => window.__shown.push(m));
        const { Workspace } = await import("/src/workspace.ts");
        const ws = new Workspace(document.querySelector("#dock"), { activeChanged() {} });
        setAgents([{ name: "c", kind: "claude", session_id: "s-c", cwd: "/tmp", status: "idle" }]);
        ws.open("c");
        window.drop = (withSmall) => {
          const data = new DataTransfer();
          if (withSmall) data.items.add(new File([new Uint8Array(10)], "small.png", { type: "image/png" }));
          data.items.add(new File([new Uint8Array(100 * 1024 * 1024 + 1)], "会议 录像.mp4", { type: "video/mp4" }));
          document.querySelector(".term-panel").dispatchEvent(new DragEvent("drop", { dataTransfer: data, bubbles: true, cancelable: true }));
        };
        window.settle = () => new Promise((resolve) => setTimeout(resolve, 100));
      })()`);
      await page.waitForFunction(() => window.__calls.term_attach?.length > 0, null, { timeout: 5000 });
      await body(page);
    } finally {
      await browser.close();
      await server.close();
    }
  }, 30000);
}

/** Drops, waits until the footer has said something and, when `typedEnd` is given, until the terminal input ends
 *  with it; then a moment more, so anything that should not happen has had the chance to. */
async function after(page, withSmall, typedEnd) {
  await page.evaluate((small) => window.drop(small), withSmall);
  await page.waitForFunction((end) => window.__shown.length > 0 && (!end || window.__typed.endsWith(end)), typedEnd, { timeout: 10000 });
  return page.evaluate(async () => {
    await window.settle();
    return { shown: window.__shown, typed: window.__typed, calls: window.__calls };
  });
}

scene("a big file whose path cannot be found says how to paste it, and nothing goes in", [null], async (page) => {
  const { shown, typed, calls } = await after(page, true);
  expect(calls.drop_paths).toEqual([{ files: [{ name: "会议 录像.mp4", size: 100 * 1024 * 1024 + 1 }] }]);
  expect(shown).toEqual(["The dropped file 会议 录像.mp4 is 100 MB, over the 100 MB limit for a copy, and its location could not be "
    + "found. Nothing was uploaded. Select it in Finder, press Option-Command-C to copy its path, and paste it here."]);
  expect(typed).toBe("");
  expect(calls.drop_save).toBeUndefined();
});

scene("a big file found on the drag pasteboard goes in as its own path, the small one as a copy", ["/Users/me/Movies/会议 录像.mp4"], async (page) => {
  const { shown, typed, calls } = await after(page, true, ".mp4 ");
  // Escaped as every pasted path is (links.ts shellEscape).
  expect(typed).toBe("/h/drops/1-small.png /Users/me/Movies/会议\\ 录像.mp4 ");
  expect(calls.drop_save).toEqual(["bytes"]);
  expect(shown).toEqual(["会议 录像.mp4 (100 MB): over 100 MB, so its path on this Mac was pasted instead of a copy. Nothing was uploaded."]);
});
