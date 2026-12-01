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
  } finally {
    await browser.close();
    await server.close();
  }
}, 30000);
