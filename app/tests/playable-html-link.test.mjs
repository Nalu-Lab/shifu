import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;

it.skipIf(!connector)("opens a playable Codex link in the conversation's dock group", async () => {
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
    await page.route("**/html-link-test", route => route.fulfill({
      contentType: "text/html",
      body: '<div id="dock" style="width:900px;height:500px"></div>',
    }));
    await page.route("http://preview.localhost/**", route => route.fulfill({
      contentType: "text/html",
      body: '<button onclick="this.textContent=\'Played\'">Play</button>',
    }));
    await page.goto(server.resolvedUrls.local[0] + "html-link-test");
    await page.evaluate(String.raw`(async () => {
      await import("/node_modules/dockview/dist/styles/dockview.css");
      await import("/node_modules/@xterm/xterm/css/xterm.css");
      await import("/src/style.css");
      const { mockIPC, mockConvertFileSrc } = await import("/node_modules/@tauri-apps/api/mocks.js");
      const { setChinese } = await import("/src/i18n.ts");
      setChinese(false);
      const paths = ["/tmp/小游戏.html", "/tmp/b/小游戏.html"];
      window.writes = [];
      mockIPC((cmd, args) => {
        if (cmd === "codex_file_link_labels") return [
          { label: "试玩 abc123", target: encodeURI(paths[0]) },
          { label: "普通标题", target: encodeURI(paths[1]) },
        ];
        if (cmd === "paths_resolve") return args.paths.map(path => paths.includes(path) ? { path, is_dir: false } : null);
        if (cmd === "preview_allow") return { id: String(paths.indexOf(args.path)), name: "小游戏.html" };
        if (cmd === "file_read") return new TextEncoder().encode("<button>Play</button>");
        if (cmd === "term_attach") return 1;
        if (cmd === "pty_write") window.writes.push(args.data);
        return null;
      }, { shouldMockEvents: true });
      mockConvertFileSrc("windows");
      const { setAgents } = await import("/src/store.ts");
      const { Workspace } = await import("/src/workspace.ts");
      setAgents([{ name: "demo", kind: "codex", session_id: "fixture", cwd: "/tmp", status: "idle" }]);
      const ws = new Workspace(document.querySelector("#dock"), { activeChanged() {} });
      ws.open("demo");
      const chat = ws.api.getPanel("demo");
      window.chatLayout = () => ({
        width: chat.group.width, groups: ws.api.groups.length,
        sameGroup: ws.api.activePanel.group.id === chat.group.id, active: ws.api.activePanel.id,
      });
      window.selectChat = () => ws.open("demo");
      const term = chat.view.content.term;
      await new Promise(resolve => term.write("\x1b[?1000h• 试玩 abc123 (/tmp/小游戏.html)\r\n\x1b[4m普通标题\x1b[0m\r\n\x1b[4m试玩 abc123\x1b[0m", resolve));
      window.linkPoint = (line) => {
        const screen = document.querySelector(".xterm-screen").getBoundingClientRect();
        return { x: 4.5 * screen.width / term.cols, y: (line + 0.5) * screen.height / term.rows };
      };
    })()`);
    const before = await page.evaluate(() => window.chatLayout());
    expect(before.width).toBeGreaterThan(500);
    const open = async (row) => {
      const point = await page.evaluate(row => window.linkPoint(row), row);
      const screen = page.locator(".xterm-screen");
      await screen.hover({ position: point });
      await page.locator(".xterm-cursor-pointer").waitFor();
      await screen.click({ position: point });
      await page.getByRole("menuitem", { name: "View in Shifu" }).click();
    };
    for (const [row, path] of [[0, "/tmp/小游戏.html"], [1, "/tmp/b/小游戏.html"]]) {
      await open(row);
      await page.frameLocator("iframe.file-page:visible").getByRole("button", { name: "Play" }).click();
      expect(await page.frameLocator("iframe.file-page:visible").getByRole("button").textContent()).toBe("Played");
      expect(await page.locator(".file-path:visible").textContent()).toBe(path);
      const layout = await page.evaluate(() => window.chatLayout());
      expect(layout).toMatchObject({ width: before.width, groups: 1, sameGroup: true });
      await page.getByRole("button", { name: "View Source" }).click();
      expect(await page.locator(".file-text:visible").textContent()).toContain("<button>");
      await page.evaluate(() => window.selectChat());
    }
    await open(2);
    await page.frameLocator("iframe.file-page:visible").getByRole("button", { name: "Play" }).waitFor();
    expect(await page.locator(".file-text:visible").count()).toBe(0);
    expect(await page.evaluate(() => window.writes)).toEqual([]);
  } finally {
    await browser.close();
    await server.close();
  }
}, 30000);
