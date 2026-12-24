import "./fixtures/running-role.mjs";
import "./fixtures/fresh-start.mjs";
import "./fixtures/nav-order.mjs";
import "./fixtures/setup-guide.mjs";
import "./fixtures/tab-resume.mjs";
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;

it.skipIf(!connector)("drags the sidebar's edge to a remembered width; double-click restores the default", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await createServer({
    configFile: false,
    optimizeDeps: { entries: ["src/sidebarresize.ts"] },
    server: { host: "127.0.0.1", port: 0, hmr: false },
    logLevel: "error",
  });
  try {
    await server.listen();
    const page = await browser.newPage();
    await page.setViewportSize({ width: 1200, height: 700 });
    await page.route("**/sidebar-test", route => route.fulfill({
      contentType: "text/html",
      body: `<style>body{margin:0;display:flex;height:100vh}.sidebar{position:relative;flex:none;width:var(--sidebar-width,248px)}
        .sidebar-resizer{position:absolute;top:0;right:-3px;bottom:0;width:6px}main{flex:1}</style>
        <aside class="sidebar"></aside><main></main>`,
    }));
    await page.goto(server.resolvedUrls.local[0] + "sidebar-test");
    await page.evaluate(`(async () => {
      const { applyStoredFontSizes } = await import("/src/fontsize.ts");
      const { bindSidebarResize } = await import("/src/sidebarresize.ts");
      applyStoredFontSizes();
      bindSidebarResize(document.querySelector(".sidebar"));
    })()`);
    const width = () => page.locator(".sidebar").evaluate(el => el.getBoundingClientRect().width);
    expect(await width()).toBe(248);

    const edge = await page.locator(".sidebar-resizer").boundingBox();
    const y = edge.y + 200;
    await page.mouse.move(edge.x + 3, y);
    await page.mouse.down();
    await page.mouse.move(edge.x + 63, y, { steps: 5 });
    expect(await width()).toBe(308);
    await page.mouse.up();
    expect(JSON.parse(await page.evaluate(() => localStorage.getItem("shifu.fontSizes"))).sidebarWidth).toBe(308);

    // Past the limits it stops at them.
    await page.mouse.move(edge.x + 63, y);
    await page.mouse.down();
    await page.mouse.move(edge.x + 1000, y, { steps: 3 });
    await page.mouse.up();
    expect(await width()).toBe(520);

    await page.reload();
    await page.evaluate(`(async () => {
      const { applyStoredFontSizes } = await import("/src/fontsize.ts");
      const { bindSidebarResize } = await import("/src/sidebarresize.ts");
      applyStoredFontSizes();
      bindSidebarResize(document.querySelector(".sidebar"));
    })()`);
    expect(await width()).toBe(520);
    await page.locator(".sidebar-resizer").dblclick();
    expect(await width()).toBe(248);

    // From the keyboard: a separator with its value, the arrows by one step of 外观…'s − / +, Home and End.
    const handle = page.locator(".sidebar-resizer");
    const aria = () => handle.evaluate(el => ["role", "tabindex", "aria-orientation", "aria-valuemin", "aria-valuemax", "aria-valuenow"].map(a => el.getAttribute(a)));
    await expect.poll(aria).toEqual(["separator", "0", "vertical", "180", "520", "248"]);
    await handle.focus();
    await page.keyboard.press("ArrowRight");
    expect(await width()).toBe(268);
    await expect.poll(aria).toEqual(["separator", "0", "vertical", "180", "520", "268"]);
    await page.keyboard.press("Home");
    expect(await width()).toBe(180);
    await page.keyboard.press("End");
    await page.keyboard.press("ArrowLeft");
    expect(await width()).toBe(500);
    expect(JSON.parse(await page.evaluate(() => localStorage.getItem("shifu.fontSizes"))).sidebarWidth).toBe(500);

    // With the real stylesheet, at the narrowest window, the widest setting still leaves the dock its room.
    const narrow = await browser.newPage();
    await narrow.setViewportSize({ width: 720, height: 600 });
    await narrow.route("**/sidebar-narrow", route => route.fulfill({
      contentType: "text/html",
      body: `<div style="display:flex;height:100vh"><nav style="flex:0 0 var(--tool-rail-width)"></nav><aside class="sidebar"></aside><main style="flex:1;min-width:0"></main></div>`,
    }));
    await narrow.goto(server.resolvedUrls.local[0] + "sidebar-narrow");
    await narrow.evaluate(`(async () => {
      await import("/src/style.css");
      localStorage.setItem("shifu.fontSizes", JSON.stringify({ terminal: 14, sidebar: 100, sidebarWidth: 520 }));
      const { setFontSizes } = await import("/src/fontsize.ts");
      setFontSizes({ sidebarWidth: 520 });
    })()`);
    const main = () => narrow.locator("main").evaluate(el => el.getBoundingClientRect().width);
    expect(await main()).toBeGreaterThanOrEqual(240);
    // Three groups side by side need more: the dock's own minimum (main.ts sets --dock-min from Dockview).
    await narrow.evaluate(() => document.documentElement.style.setProperty("--dock-min", "300px"));
    expect(await main()).toBeGreaterThanOrEqual(320);

    // A click on the edge without dragging leaves the saved width as it was, though less is shown.
    await narrow.evaluate(`(async () => {
      const { bindSidebarResize } = await import("/src/sidebarresize.ts");
      bindSidebarResize(document.querySelector(".sidebar"));
    })()`);
    await narrow.locator(".sidebar-resizer").click();
    expect(JSON.parse(await narrow.evaluate(() => localStorage.getItem("shifu.fontSizes"))).sidebarWidth).toBe(520);

    // There the edge reports where it is; → keeps the wider saved width; ← starts from the width on screen, so the
    // edge moves at once.
    const capped = await narrow.locator(".sidebar").evaluate(el => Math.round(el.getBoundingClientRect().width));
    expect(capped).toBeLessThan(520);
    const edgeAt = () => narrow.locator(".sidebar-resizer").getAttribute("aria-valuenow");
    await expect.poll(edgeAt).toBe(String(capped));
    await narrow.locator(".sidebar-resizer").focus();
    await narrow.keyboard.press("ArrowRight");
    expect(JSON.parse(await narrow.evaluate(() => localStorage.getItem("shifu.fontSizes"))).sidebarWidth).toBe(520);
    await narrow.keyboard.press("ArrowLeft");
    expect(JSON.parse(await narrow.evaluate(() => localStorage.getItem("shifu.fontSizes"))).sidebarWidth).toBe(capped - 20);
    expect(await narrow.locator(".sidebar").evaluate(el => Math.round(el.getBoundingClientRect().width))).toBe(capped - 20);
    await expect.poll(edgeAt).toBe(String(capped - 20));
  } finally {
    await browser.close();
    await server.close();
  }
}, 30000);

/** A Vite server for the whole app that never loads the generated remote crypto module (not built in this job). */
async function appServer() {
  const unusedCrypto = "\0sidebar-resize-unused-crypto";
  return createServer({
    configFile: false, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
    plugins: [{
      name: "sidebar-resize-unused-crypto",
      resolveId(id) { if (id.endsWith("/crypto/pkg/shifu_channel.js")) return unusedCrypto; },
      load(id) {
        if (id === unusedCrypto) return 'export default function init() { throw Error("Unexpected remote connection"); } export class Channel {}';
      },
    }],
  });
}

it.skipIf(!connector)("in the app, the edge is grabbed beside the rows and the terminals, which refit once when the drag ends", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await appServer();
  try {
    await server.listen();
    const page = await browser.newPage();
    await page.setViewportSize({ width: 1200, height: 700 });
    await page.route("**/sidebar-app", route => route.fulfill({ contentType: "text/html", body: '<div id="app"></div>' }));
    await page.goto(server.resolvedUrls.local[0] + "sidebar-app");
    await page.evaluate(`(async () => {
      const agent = (name, title) => ({ name, kind: "claude", cwd: "/w/mine", dir_name: "w", branch: null, title,
        status: "running", status_since: 1, last_message: null, exited: false });
      const agents = [agent("live", "Live work"), agent("side", "Side work")];
      const file = { current: "o", tasks: [{ id: "o", project: "/w/mine", name: "Orig", auto_name: false, created_at: 1, agents: ["live", "side"] }] };
      // Two groups side by side, one conversation in each.
      const leaf = (name, id) => ({ type: "leaf", data: { views: [name], activeView: name, id }, size: 450 });
      const layout = JSON.stringify({
        grid: { root: { type: "branch", data: [leaf("live", "1"), leaf("side", "2")], size: 670 }, width: 900, height: 670, orientation: "HORIZONTAL" },
        panels: Object.fromEntries(["live", "side"].map((n) => [n, { id: n, contentComponent: "terminal", tabComponent: "agent", params: { agent: n }, title: n, renderer: "always" }])),
        activeGroup: "1",
      });
      window.__calls = {};
      let seq = 0;
      let pty = 0;
      const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
      mockIPC(async (cmd, args) => {
        (window.__calls[cmd] ??= []).push(args);
        switch (cmd) {
          case "agents_list": return { seq: ++seq, agents };
          case "tasks_load": return file;
          case "layout_load": return layout;
          case "term_attach": return ++pty;
          case "pm_dir": return "/h/pm";
          case "daily_dir": return "/h/daily";
          case "bots_dir": return "/h/bots";
          case "roles_get": return { shown: [], present: [] };
          case "recent_dirs": return [];
          case "projects_scan": return { projects: [], protected_left: [], partial: false };
          case "permissions_get": return "own";
          case "permissions_chosen": return true;
          case "clis_detect": return { agents: [{ kind: "claude", name: "Claude", path: "/bin/claude", install_url: "https://example.com" }], tmux: "/bin/tmux", shell_read: true };
          case "language_get": return "en";
          case "ui_chinese": return false;
          case "guide_done_get": return true;
          case "fullscreen_inset": return { fullscreen: false, top: 0 };
          case "limits_get": return { antigravity: { groups: [], updated_at: 0, error: null } };
          case "goals_get": return { files: [], agents: {} };
          case "task_goals_get": return {};
          case "search_conversations": case "bot_list": case "models_list": return [];
          default: return null;
        }
      }, { shouldMockEvents: true });
      await import("/src/main.ts");
    })()`);
    await page.locator(".sidebar .new-task").waitFor({ timeout: 5000 });
    await expect.poll(() => page.evaluate("(window.__calls.term_attach ?? []).length"), { timeout: 5000 }).toBe(2);
    const resizes = () => page.evaluate("(window.__calls.pty_resize ?? []).length");
    /** Each terminal's width in columns, as tmux was last told. */
    const cols = () => page.evaluate(`[1, 2].map((id) => (window.__calls.pty_resize ?? []).findLast((r) => r.id === id)?.cols
      ?? window.__calls.term_attach[id - 1].cols)`);
    await page.waitForTimeout(300);
    const before = { resizes: await resizes(), cols: await cols() };
    const sidebar = page.locator(".sidebar");
    const width = () => sidebar.evaluate(el => el.getBoundingClientRect().width);
    expect(await width()).toBe(248);

    // The edge takes the pointer about 4 px each side of the border, over the rows and over the terminal; further
    // out, the rows and the terminal have it again.
    const hit = (x, y) => page.evaluate(([x, y]) => {
      const el = document.elementFromPoint(x, y);
      return el?.closest(".sidebar-resizer") ? "edge" : el?.closest(".sidebar") ? "sidebar" : el?.closest(".dock") ? "dock" : el?.className ?? null;
    }, [x, y]);
    const border = (await sidebar.boundingBox()).x + 248;
    const y = 400;
    expect([await hit(border - 6, y), await hit(border - 4, y), await hit(border + 3, y), await hit(border + 4, y)])
      .toEqual(["sidebar", "edge", "edge", "dock"]);

    // A drag of 53 px in many small moves: the sidebar follows each pixel, the terminals keep their size meanwhile,
    // then refit once each at the end, narrower.
    await page.mouse.move(border, y);
    await page.mouse.down();
    await page.mouse.move(border + 20, y, { steps: 20 });
    expect(await width()).toBe(268);
    expect(await page.evaluate(() => document.body.classList.contains("sidebar-resizing"))).toBe(true);
    await page.mouse.move(border + 53, y, { steps: 33 });
    expect(await width()).toBe(301);
    await page.waitForTimeout(300);
    expect(await resizes()).toBe(before.resizes);
    // Nothing was selected on the way.
    expect(await page.evaluate(() => String(getSelection()))).toBe("");
    await page.mouse.up();
    await expect.poll(resizes, { timeout: 5000 }).toBe(before.resizes + 2);
    const after = await cols();
    expect(after[0]).toBeLessThan(before.cols[0]);
    expect(after[1]).toBeLessThan(before.cols[1]);
    await page.waitForTimeout(300);
    expect(await resizes()).toBe(before.resizes + 2);
    expect(JSON.parse(await page.evaluate(() => localStorage.getItem("shifu.fontSizes"))).sidebarWidth).toBe(301);

    // The window's edge, dragged in 40 steps: tmux is told no size on the way (each would have the agent write its
    // conversation again, #569), then one per terminal, the size that fills its place.
    const moving = await resizes();
    for (let i = 1; i <= 40; i++) await page.setViewportSize({ width: 1200 + i * 6, height: 700 + i * 2 });
    expect(await resizes()).toBe(moving);
    await expect.poll(resizes, { timeout: 5000 }).toBe(moving + 2);
    const wider = await cols();
    expect(wider[0]).toBeGreaterThan(after[0]);
    expect(wider[1]).toBeGreaterThan(after[1]);
    // What is left beside the last column is less than one more would need (and the scroll bar's room).
    expect(await page.evaluate(`[...document.querySelectorAll(".term-host")].map((host) => {
      const style = getComputedStyle(host.querySelector(".xterm")), screen = host.querySelector(".xterm-screen").getBoundingClientRect();
      const cell = screen.width / Number(window.__calls.pty_resize.at(-1).cols);
      return host.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight) - screen.width < cell + 15;
    })`)).toEqual([true, true]);
    await page.waitForTimeout(300);
    expect(await resizes()).toBe(moving + 2);
    await page.setViewportSize({ width: 1200, height: 700 });
    await expect.poll(cols, { timeout: 5000 }).toEqual(after);

    // 外观… shows the dragged width; its + steps from there, and the edge says so.
    await page.evaluate(`import("/node_modules/@tauri-apps/api/event.js").then(({ emit }) => emit("menu", "appearance"))`);
    const row = page.locator(".theme-pop .font-size-row", { hasText: "Sidebar Width" });
    await expect.poll(() => row.locator(".font-size-value").textContent(), { timeout: 5000 }).toBe("301px");
    await row.getByRole("button", { name: "Larger Sidebar Width" }).click();
    expect(await row.locator(".font-size-value").textContent()).toBe("321px");
    await expect.poll(() => page.locator(".sidebar-resizer").getAttribute("aria-valuenow")).toBe("321");
    await page.keyboard.press("Escape");

    // Double-click: the default again, refit once more.
    const settled = await resizes();
    await page.mouse.dblclick(border + 73, y);
    expect(await width()).toBe(248);
    await expect.poll(resizes, { timeout: 5000 }).toBeGreaterThan(settled);

    // With the sidebar hidden there is no edge to grab or to tab to.
    await page.getByRole("button", { name: "Hide Sidebar" }).click();
    expect(await page.locator(".sidebar-resizer").isVisible()).toBe(false);
    expect(await hit(4, y)).not.toBe("edge");
    await page.close();
  } finally {
    await browser.close();
    await server.close();
  }
}, 30000);

it.skipIf(!connector)("the terminal of a conversation on another Mac takes one size when the window's edge rests", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  // The connection to the other Mac is replaced by one that keeps what is sent to its terminal.
  const channel = "\0drag-test-remote-channel";
  const server = await createServer({
    configFile: false, server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error",
    plugins: [{
      name: "drag-test-remote-channel",
      enforce: "pre", // the real file is there too
      resolveId(id) { if (id.endsWith("/remote/channel")) return channel; },
      load(id) {
        if (id === channel) return `export const parsePairLink = () => null;
          export class RemoteChannel {
            authorized = true; supportsSessionCreate = false;
            constructor(target) { this.target = target; }
            async list() { return [{ name: "far", title: "Far work", kind: "claude", task: null, status: "running", cwd: "/w" }]; }
            open() {
              const socket = { send: (message) => window.__sent.push(JSON.parse(message)), close() {} };
              setTimeout(() => socket.onmessage({ data: JSON.stringify({ type: "ready", cols: 80, rows: 24 }) }));
              return socket;
            }
            fail() {}
          }`;
      },
    }],
  });
  try {
    await server.listen();
    const page = await browser.newPage();
    await page.setViewportSize({ width: 1200, height: 700 });
    await page.route("**/remote-drag", route => route.fulfill({ contentType: "text/html", body: '<div id="app"><button id="remote">Remote</button></div>' }));
    await page.goto(server.resolvedUrls.local[0] + "remote-drag");
    await page.evaluate(`(async () => {
      window.__sent = [];
      const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
      mockIPC(async (cmd) => cmd === "remote_macs_load" ? [{ name: "Far Mac", relay: "https://relay.example", host: "1".repeat(32), credential: { id: "2".repeat(32), key: "3".repeat(64) } }] : null);
      await import("/node_modules/@xterm/xterm/css/xterm.css");
      await import("/src/style.css");
      await import("/src/remote.css");
      (await import("/src/refits.ts")).holdRefitsWhileWindowResizes();
      (await import("/src/remotecontrol.ts")).showRemoteController(document.querySelector("#remote"), () => {}, () => {});
    })()`);
    await page.getByRole("button", { name: "Far Mac" }).first().click();
    await page.locator('button[data-name="far"]').click();
    const sizes = () => page.evaluate(`window.__sent.filter((message) => message.type === "resize").map(({ cols }) => cols)`);
    await expect.poll(async () => (await sizes()).length, { timeout: 5000 }).toBeGreaterThan(0);
    await page.waitForTimeout(300);
    const before = await sizes();
    for (let i = 1; i <= 40; i++) await page.setViewportSize({ width: 1200 + i * 6, height: 700 + i * 2 });
    expect(await sizes()).toEqual(before);
    await expect.poll(async () => (await sizes()).length, { timeout: 5000 }).toBe(before.length + 1);
    expect((await sizes()).at(-1)).toBeGreaterThan(before.at(-1));
    await page.close();
  } finally {
    await browser.close();
    await server.close();
  }
}, 30000);
