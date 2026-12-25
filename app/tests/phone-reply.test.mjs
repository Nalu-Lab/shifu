// Run with SHIFU_TEST_CONNECTOR. The phone page (app/remote, which `shifu remote` serves) has one reply field, for
// whichever conversation is open. What is typed in it goes only when it is sent, erased by hand, or the person says yes
// to clearing it (#602). The real page in the browser, with its list and its terminal's connection answered here.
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

/** `body` gets the page with Helper open and "half a reply" typed for it, and `mac`: what the Mac answers. */
function scene(name, body, timeout = 30000) {
  it.skipIf(!connector)(name, async () => {
    const browser = await createRequire(import.meta.url)(connector).connect();
    const server = await phoneServer();
    try {
      await server.listen();
      const page = await browser.newPage();
      await page.setViewportSize({ width: 390, height: 844 });
      const agent = (name, title) => ({ name, title, kind: "claude", task: "Release", status: "idle", cwd: "/w/mine" });
      // `lines`: every connection to a terminal the page asked for; one comes up while `reachable`. `got`: the replies
      // the page sent, each confirmed while `confirms`. `slow`: signing out is answered only once this is over,
      // and with an error while `refuses`.
      const mac = { signedIn: true, reachable: true, confirms: true, slow: null, refuses: false, lines: [], got: [] };
      await page.route("**/api/agents", (route) => (mac.signedIn
        ? route.fulfill({ json: [agent("claude-helper", "Helper"), agent("claude-second", "Second")] })
        : route.fulfill({ status: 401, body: "" })));
      await page.route("**/api/login", (route) => { mac.signedIn = true; return route.fulfill({ json: {} }); });
      await page.route("**/api/logout", async (route) => { await mac.slow; mac.signedIn = mac.refuses; return route.fulfill({ status: mac.refuses ? 500 : 200, json: {} }); });
      await page.routeWebSocket(/\/api\/terminal\//, (line) => {
        mac.lines.push(line);
        line.onMessage((text) => {
          const message = JSON.parse(text);
          if (message.type !== "paste") return;
          mac.got.push(message.text);
          if (mac.confirms) line.send(JSON.stringify({ type: "sent", id: message.id }));
        });
        if (mac.reachable) line.send(JSON.stringify({ type: "ready", cols: 80, rows: 24 }));
        else void line.close();
      });
      // The questions asked before typed text is cleared, each answered with `yes`.
      const asked = Object.assign([], { yes: false });
      page.on("dialog", (dialog) => { asked.push(dialog.message()); return asked.yes ? dialog.accept() : dialog.dismiss(); });
      await page.goto(server.resolvedUrls.local[0]);
      const list = async () => { if (await page.locator("#back").isVisible()) await page.locator("#back").click(); };
      const open = async (title) => { await list(); await page.locator(".session-row", { hasText: title }).click(); };
      const shows = (text) => expect.poll(() => page.locator("#connection").textContent(), { timeout: 5000 }).toBe(text);
      const typed = () => page.locator("#reply").inputValue();
      // A list asked for before signing out can still arrive after it and show itself until the next one is refused.
      const signIn = () => expect.poll(async () => {
        if (!mac.signedIn && await page.locator("#login-view").isVisible()) {
          await page.locator("#access-code").fill("123456", { timeout: 500 }).catch(() => {});
          await page.locator("#login-form button").click({ timeout: 500 }).catch(() => {});
        }
        return mac.signedIn && await page.locator("#workspace").isVisible();
      }, { timeout: 10000 }).toBe(true);
      /** Presses "sign out" with the answer held back and, once a yes or an empty field lets it go on, tries to type into
       *  the field and to press it again; then lets the answer come. Says whether it went on to ask the Mac. */
      const signOut = async () => {
        await list();
        const before = asked.length;
        let answer; mac.slow = new Promise((resolve) => { answer = resolve; });
        await page.locator("#logout").click();
        const goes = asked.length === before || asked.yes;
        if (goes) {
          const text = await typed();
          await page.locator("#reply").evaluate((field) => { field.closest("#workspace").classList.add("has-terminal"); field.focus(); });
          await page.keyboard.type("late");
          await page.locator("#workspace").evaluate((space) => space.classList.remove("has-terminal"));
          expect([await typed(), await page.locator("#logout").isDisabled()]).toEqual([text, true]);
        }
        answer(); mac.slow = null;
        if (goes) await expect.poll(() => page.locator("#logout").isDisabled()).toBe(false);
        return goes;
      };
      await open("Helper");
      await shows("已连接");
      await page.locator("#reply").fill("half a reply");
      await body({ page, mac, asked, open, shows, typed, signIn, signOut });
    } finally {
      await browser.close();
      await server.close();
    }
  }, timeout);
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

scene("a reply that may have been sent keeps its notice when its conversation is opened again", async ({ page, mac, open, shows, typed }) => {
  Object.assign(mac, { confirms: false, reachable: false });
  await page.locator("#send").click();
  await expect.poll(() => mac.got).toEqual(["half a reply"]);
  await mac.lines.at(-1).close();
  await shows("重新连接中");
  mac.reachable = true;
  await open("Helper");
  await shows("已连接");
  expect([await typed(), await page.locator("#notice").textContent()]).toEqual(["half a reply", "发送结果未确认，请查看终端后再决定是否重发。"]);
});

scene("text typed on the phone is cleared for another conversation, or one that has ended, only when that is confirmed", async ({ mac, asked, open, shows, typed }) => {
  await open("Second");
  expect([asked.length, await typed(), mac.lines.length]).toEqual([1, "half a reply", 1]);
  mac.lines[0].send(JSON.stringify({ type: "ended" }));
  await mac.lines[0].close();
  await shows("会话已结束");
  await open("Helper");
  expect([asked.length, await typed(), mac.lines.length]).toEqual([2, "half a reply", 1]);
  asked.yes = true;
  await open("Helper");
  await shows("已连接");
  expect([asked.length, await typed(), mac.lines.length]).toEqual([3, "", 2]);
  // Nothing typed, nothing asked.
  await open("Second");
  await expect.poll(() => mac.lines.at(-1).url()).toMatch(/claude-second$/);
  expect(asked.length).toBe(3);
});

scene("signing out on the phone asks before it clears typed text", async ({ page, asked, signOut, typed }) => {
  expect([await signOut(), asked.length, await typed(), await page.locator("#login-view").isVisible()]).toEqual([false, 1, "half a reply", false]);
  asked.yes = true;
  expect(await signOut()).toBe(true);
  await expect.poll(() => page.locator("#login-view").isVisible()).toBe(true);
  expect([asked.length, await typed()]).toEqual([2, ""]);
});

scene("a sign-out that fails leaves the text, and the field takes more", async ({ page, mac, asked, open, signOut, typed }) => {
  Object.assign(mac, { refuses: true }); asked.yes = true;
  expect([await signOut(), asked.length, await typed(), await page.locator("#login-view").isVisible()]).toEqual([true, 1, "half a reply", false]);
  await open("Helper");
  await page.locator("#reply").fill("half a reply, and more");
  expect([asked.length, await page.locator("#send").isEnabled()]).toEqual([1, true]);
});

// The rule itself, over steps in any order. The seed is printed with a failure; PHONE_SEED runs one again.
scene("typed text goes only when it is sent or given up, whatever happens in between", async ({ page, mac, asked, open, typed, signIn, signOut }) => {
  const seed = Number(process.env.PHONE_SEED) || Math.floor(Math.random() * 2 ** 31);
  let state = seed;
  const random = (n) => { state = (Math.imul(state, 1103515245) + 12345) & 0x7fffffff; return (state >>> 8) % n; };
  let text = "half a reply", words = 0, sent = 0;
  const trail = [];
  const type = async () => { text += ` w${++words}`; await page.locator("#reply").fill(text); };
  const steps = {
    type,
    drop: () => mac.lines.at(-1).close(),
    away: () => { mac.reachable = !mac.reachable; },
    end: async () => { mac.lines.at(-1).send(JSON.stringify({ type: "ended" })); await mac.lines.at(-1).close(); },
    helper: () => open("Helper"),
    second: () => open("Second"),
    send: async () => {
      mac.confirms = random(3) > 0;
      const before = mac.got.length;
      if (!(await page.locator("#send").isEnabled())) return;
      await page.locator("#send").click({ timeout: 500 }).catch(() => {});
      await page.waitForTimeout(30);
      if (mac.got.length === before) return;
      sent += 1;
      expect(mac.got.at(-1)).toBe(text);
      if (mac.confirms) text = "";
    },
    signOut: async () => { if (await signOut()) { text = ""; await signIn(); } },
    signOutFails: async () => { mac.refuses = true; await signOut(); mac.refuses = false; },
  };
  const names = Object.keys(steps);
  // First each kind of step, and a question answered both ways; then any of them.
  const first = ["type", "second", "second+", "type", "send", "drop", "helper", "type", "away", "drop", "helper", "away", "helper", "signOut", "signOut+", "helper", "type", "signOutFails+", "end", "helper+"];
  for (let i = 0; i < 90; i++) {
    let [name, yes] = first[i] ? [first[i].replace("+", ""), first[i].endsWith("+")] : [names[random(names.length)], random(3) === 0];
    // The field is on screen only with a conversation open.
    if ((name === "type" || name === "send") && !(await page.locator("#reply").isVisible())) name = "helper";
    asked.yes = yes;
    const before = asked.length;
    trail.push(name + (yes ? "+" : ""));
    await steps[name]();
    if (asked.length > before && yes && (name === "helper" || name === "second")) text = "";
    await page.waitForTimeout(20);
    expect([await typed(), mac.got.length], `seed ${seed}, after ${trail.join(" ")}`).toEqual([text, sent]);
  }
}, 90000);
