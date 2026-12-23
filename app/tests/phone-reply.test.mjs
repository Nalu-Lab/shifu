// Run with SHIFU_TEST_CONNECTOR. The phone page (app/remote, which `shifu remote` serves) has one reply field, for
// whichever conversation is open. What is typed in it goes only for another conversation, and only once the person has
// said so (#548): it stays while its conversation reconnects, and once that has ended its name can be another's.
// The real page in the browser, with its list and its terminal's connection answered here.
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;

/** The page as vite.remote.config.ts has it. Without the generated crypto module (not built in the browser job; only a
 *  page opened through a relay uses it), and without the dependency cache, which is the app's own page's. */
const phoneServer = () => createServer({
  configFile: false, root: fileURLToPath(new URL("../remote/", import.meta.url)),
  server: { host: "127.0.0.1", port: 0, hmr: false }, logLevel: "error", optimizeDeps: { noDiscovery: true, include: [] },
  plugins: [{
    name: "phone-reply-unused-crypto",
    resolveId: (id) => (id.endsWith("/crypto/pkg/shifu_channel.js") ? "\0phone-reply-unused-crypto" : undefined),
    load: (id) => (id === "\0phone-reply-unused-crypto" ? "export default function init() {} export class Channel {}" : undefined),
  }],
});

/** `body` gets the page with Helper open, "half a reply" typed for it, and `mac`: what the Mac answers. */
function scene(name, body) {
  it.skipIf(!connector)(name, async () => {
    const browser = await createRequire(import.meta.url)(connector).connect();
    const server = await phoneServer();
    try {
      await server.listen();
      const page = await browser.newPage();
      await page.setViewportSize({ width: 390, height: 844 });
      const agent = (name, title) => ({ name, title, kind: "claude", task: "Release", status: "idle", cwd: "/w/mine" });
      // `lines`: every connection to a terminal the page asked for; one comes up while `reachable`. `launched`: when the
      // conversation now behind it was, which its `ready` says (an older Mac's does not). `got`: what the page sent.
      const mac = { agents: [agent("claude-helper", "Helper"), agent("claude-second", "Second")], agent, reachable: true, launched: 1, lines: [], got: [] };
      await page.route("**/api/agents", (route) => route.fulfill({ json: mac.agents }));
      await page.routeWebSocket(/\/api\/terminal\//, (line) => {
        mac.lines.push(line);
        line.onMessage((text) => { const message = JSON.parse(text); if (message.type === "paste") mac.got.push(message.text); });
        if (mac.reachable) line.send(JSON.stringify({ type: "ready", cols: 80, rows: 24, created_at: mac.launched }));
        else void line.close();
      });
      // The questions asked before typed text is cleared, each answered with `yes`.
      const asked = Object.assign([], { yes: false });
      page.on("dialog", (dialog) => { asked.push(dialog.message()); return asked.yes ? dialog.accept() : dialog.dismiss(); });
      await page.goto(server.resolvedUrls.local[0]);
      const open = async (title) => {
        if (await page.locator("#back").isVisible()) await page.locator("#back").click();
        await page.locator(".session-row", { hasText: title }).click();
      };
      const shows = (text) => expect.poll(() => page.locator("#connection").textContent(), { timeout: 5000 }).toBe(text);
      const typed = () => page.locator("#reply").inputValue();
      await open("Helper");
      await shows("已连接");
      await page.locator("#reply").fill("half a reply");
      await body({ page, mac, asked, open, shows, typed });
    } finally {
      await browser.close();
      await server.close();
    }
  }, 30000);
}

scene("text typed on the phone stays when its conversation is opened again while it reconnects", async ({ mac, asked, open, shows, typed }) => {
  mac.reachable = false;
  await mac.lines.at(-1).close();
  await shows("重新连接中");
  const before = mac.lines.length;
  await open("Helper");
  await expect.poll(() => mac.lines.length).toBeGreaterThan(before);
  expect([asked.length, await typed()]).toEqual([0, "half a reply"]);
  mac.reachable = true;
  await shows("已连接");
  expect([asked.length, await typed()]).toEqual([0, "half a reply"]);
});

scene("text typed on the phone is cleared for another conversation, one of the same name too, only when that is confirmed", async ({ mac, asked, open, shows, typed }) => {
  await open("Second");
  expect([asked.length, await typed(), mac.lines.length]).toEqual([1, "half a reply", 1]);
  mac.lines[0].send(JSON.stringify({ type: "ended" }));
  await mac.lines[0].close();
  await shows("会话已结束");
  mac.agents[0] = mac.agent("claude-helper", "Replacement");
  await open("Replacement");
  expect([asked.length, await typed(), mac.lines.length]).toEqual([2, "half a reply", 1]);
  asked.yes = true;
  await open("Replacement");
  await shows("已连接");
  expect([asked.length, await typed(), mac.lines.length]).toEqual([3, "", 2]);
  // Nothing typed, nothing asked.
  await open("Second");
  await expect.poll(() => mac.lines.at(-1).url()).toMatch(/claude-second$/);
  expect(asked.length).toBe(3);
});

for (const how of ["by itself", "opened again by hand"]) {
  scene(`a reconnection ${how} that reaches another conversation of the name keeps the text and sends nothing there`, async ({ page, mac, asked, open, shows, typed }) => {
    // Ended while the phone was away, so the page never heard of it.
    mac.reachable = false;
    await mac.lines.at(-1).close();
    await shows("重新连接中");
    Object.assign(mac, { launched: 2, agents: [mac.agent("claude-helper", "Replacement"), mac.agents[1]], reachable: true });
    if (how !== "by itself") await open("Helper");
    await shows("会话已结束");
    expect(await page.locator("#notice").textContent()).toMatch(/已经结束/);
    expect([asked.length, await typed(), await page.locator("#send").isDisabled()]).toEqual([0, "half a reply", true]);
    await page.locator("#reply").fill("half a reply, and more");
    expect(await page.locator("#send").isDisabled()).toBe(true);
    // And it does not try again by itself.
    const lines = mac.lines.length;
    await page.waitForTimeout(1200);
    expect(mac.lines.length).toBe(lines);
    // Opened again, it is asked about as any other conversation is.
    await open("Replacement");
    expect([asked.length, await typed(), mac.lines.length]).toEqual([1, "half a reply, and more", lines]);
    asked.yes = true;
    await open("Replacement");
    await shows("已连接");
    expect([asked.length, await typed()]).toEqual([2, ""]);
    await page.locator("#reply").fill("for the new one");
    await page.locator("#send").click();
    await expect.poll(() => mac.got).toEqual(["for the new one"]);
  });
}

scene("a Mac that does not say when the conversation was launched is reconnected to as before", async ({ page, mac, asked, shows, typed }) => {
  mac.launched = undefined;
  await mac.lines.at(-1).close();
  await shows("重新连接中");
  await shows("已连接");
  expect([asked.length, await typed(), await page.locator("#send").isDisabled()]).toEqual([0, "half a reply", false]);
});
