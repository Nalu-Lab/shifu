// Run with SHIFU_TEST_CONNECTOR. A question an agent asks the person (`shifu ask --you`) on the phone page (app/remote).
// The rule: while the Mac's list says that a conversation has an open question, the phone's list marks it and its open
// view shows the question and its options in full as text; at any other time neither does; and neither ever changes what
// is being typed, where the typing goes or where it is sent. The real page in the browser, with its list and its
// terminal's connection answered here, at the sizes of a phone.
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { phoneServer } from "./phone-page.mjs";

const connector = process.env.SHIFU_TEST_CONNECTOR;
const ask = (question, options = [], more = {}) => ({ id: `ask-you-1-${question.length}`, question, options, at: 1795949839, ...more });
const LONG = ask(`${"Which of these should ship first? 先发哪一个？".repeat(40)}\nThe last line of the question.`,
  Array.from({ length: 9 }, (_, n) => `${n + 1}. ${"an option as long as shifu takes ".repeat(5)}end`));
/** The sizes: two phones, each with and without the keyboard over the lower part of the page. */
const SIZES = [[320, 568], [320, 300], [390, 844], [390, 410]];

/** `body` gets the page with Helper open, and `mac`: what the Mac answers. Nothing may fail in the page. */
function scene(name, body, timeout = 30000) {
  it.skipIf(!connector)(name, async () => {
    const browser = await createRequire(import.meta.url)(connector).connect();
    const server = await phoneServer();
    try {
      await server.listen();
      const page = await browser.newPage();
      await page.setViewportSize({ width: 390, height: 844 });
      const row = (name, title) => ({ name, title, kind: "claude", task: "Release", status: "needs_reply", cwd: "/w/mine", wait_kind: "turn_done" });
      const mac = { signedIn: true, reachable: true, rows: [row("claude-helper", "Helper"), row("claude-second", "Second")], resizes: 0, got: [] };
      const errors = [];
      page.on("pageerror", (error) => errors.push(String(error)));
      await page.route("**/api/agents", (route) => (!mac.reachable ? route.abort()
        : mac.signedIn ? route.fulfill({ json: mac.rows }) : route.fulfill({ status: 401, body: "" })));
      await page.route("**/api/logout", (route) => { mac.signedIn = false; return route.fulfill({ json: {} }); });
      await page.routeWebSocket(/\/api\/terminal\//, (line) => {
        const to = decodeURIComponent(line.url().split("/").at(-1));
        line.onMessage((text) => {
          const message = JSON.parse(text);
          if (message.type === "resize") mac.resizes += 1;
          else mac.got.push([to, message.type, message.text ?? message.data]);
          if (message.type === "paste") line.send(JSON.stringify({ type: "sent", id: message.id }));
        });
        line.send(JSON.stringify({ type: "ready", cols: 80, rows: 24 }));
      });
      page.on("dialog", (dialog) => dialog.accept());
      await page.goto(server.resolvedUrls.local[0]);
      /** What the page says: the marked rows, and the question over the open terminal. */
      const seen = () => page.evaluate(() => {
        const box = document.getElementById("ask");
        const texts = (selector) => [...box.querySelectorAll(selector)].map((element) => element.textContent);
        return {
          marked: [...document.querySelectorAll(".session-row")].filter((row) => row.querySelector(".session-ask")).map((row) => row.dataset.name),
          ask: box && !box.hidden ? [texts(".ask-question")[0], texts("li")] : null,
        };
      });
      /** Has the page read its list again until it shows `expected`. */
      const shows = (expected, why) => expect.poll(async () => {
        await page.evaluate(() => document.getElementById("refresh").click());
        return seen();
      }, { timeout: 5000, interval: 20, message: why }).toEqual(expected);
      const open = async (title) => {
        if (await page.locator("#back").isVisible()) await page.locator("#back").click();
        await page.locator(".session-row", { hasText: title }).click();
        await expect.poll(() => page.locator("#connection").textContent()).toBe("已连接");
      };
      /** The page at a size of a phone: the lower one is the keyboard opening over it. */
      const resize = async ([width, height]) => {
        await page.setViewportSize({ width, height });
        await expect.poll(() => page.evaluate(() => document.getElementById("workspace").getBoundingClientRect().height)).toBe(height);
      };
      await open("Helper");
      await body({ page, mac, seen, shows, open, resize, helper: mac.rows[0], second: mac.rows[1] });
      expect(errors).toEqual([]);
    } finally {
      await browser.close();
      await server.close();
    }
  }, timeout);
}

scene("an open question marks its row and stands over its terminal until it is answered, taken back or replaced", async ({ page, mac, seen, shows, open, helper, second }) => {
  await shows({ marked: [], ask: null });
  helper.ask = ask("Ship it today?", ["Yes, today", "After the weekend"]);
  await shows({ marked: ["claude-helper"], ask: ["Ship it today?", ["Yes, today", "After the weekend"]] });
  // The conversation goes on working: the question stays.
  helper.status = "running";
  await shows({ marked: ["claude-helper"], ask: ["Ship it today?", ["Yes, today", "After the weekend"]] });
  // Replaced, by one without options.
  helper.ask = ask("Ship it on Monday?");
  await shows({ marked: ["claude-helper"], ask: ["Ship it on Monday?", []] });
  // Another conversation asks: only its row says so, until it is opened.
  second.ask = ask("Which colour?", ["Red", "Blue"]);
  await shows({ marked: ["claude-helper", "claude-second"], ask: ["Ship it on Monday?", []] });
  await open("Second");
  expect((await seen()).ask).toEqual(["Which colour?", ["Red", "Blue"]]);
  // Answered or taken back: the Mac's list no longer has it.
  delete second.ask;
  await shows({ marked: ["claude-helper"], ask: null });
  await open("Helper");
  expect((await seen()).ask).toEqual(["Ship it on Monday?", []]);
  mac.rows = [second];
  await shows({ marked: [], ask: null });
  mac.rows = [helper, second];
  await shows({ marked: ["claude-helper"], ask: ["Ship it on Monday?", []] });
  await page.locator("#back").click();
  await page.locator("#logout").click();
  await expect.poll(() => page.locator("#login-view").isVisible()).toBe(true);
  expect((await seen()).ask).toBe(null);
});

scene("a question is shown as text, never as markup", async ({ page, shows, helper }) => {
  const question = `<img src=x onerror="document.title='run'"> <b>bold</b>\n&lt;script&gt;`;
  const option = "<a href='javascript:document.title=1'>Yes</a>";
  helper.ask = ask(question, [option]);
  await shows({ marked: ["claude-helper"], ask: [question, [option]] });
  expect(await page.locator("#ask :is(img, b, a, script, button, input)").count()).toBe(0);
  expect(await page.title()).toBe("Shifu");
  // Its line break is kept.
  expect(await page.locator(".ask-question").innerText()).toBe(question);
});

scene("a list from an older Mac, or with a question the page cannot read, shows as it did", async ({ page, shows, helper, second }) => {
  for (const bad of [null, "Ship it?", 7, [], {}, { question: 7 }, { question: " \n" }, { id: "ask-you-1", options: ["Yes"] }]) {
    helper.ask = bad;
    await shows({ marked: [], ask: null }, JSON.stringify(bad));
    expect(await page.locator(".session-row .session-title").allTextContents()).toEqual(["Helper", "Second"]);
  }
  // Parts of it missing: what there is shows.
  second.ask = { question: "Which colour?" };
  helper.ask = { question: "Ship it?", options: ["Yes", 7, null] };
  await shows({ marked: ["claude-helper", "claude-second"], ask: ["Ship it?", ["Yes"]] });
});

scene("a question says when it was cut, and when an approval or a menu comes first", async ({ page, shows, helper }) => {
  const notes = () => page.locator(".ask-note").allTextContents();
  helper.ask = ask("Ship it?");
  await shows({ marked: ["claude-helper"], ask: ["Ship it?", []] });
  expect(await notes()).toEqual([]);
  helper.status = "needs_approval";
  await shows({ marked: ["claude-helper"], ask: ["Ship it?", []] });
  await expect.poll(notes).toEqual([expect.stringContaining("先处理它，再回答这个问题")]);
  Object.assign(helper, { status: "needs_reply", wait_kind: "question_tool", ask: ask("Ship it?", [], { cut: true }) });
  await expect.poll(async () => { await shows({ marked: ["claude-helper"], ask: ["Ship it?", []] }); return notes(); })
    .toEqual([expect.stringContaining("先处理它"), expect.stringContaining("完整的请在 Mac 上看")]);
  helper.wait_kind = "turn_done";
  await expect.poll(async () => { await shows({ marked: ["claude-helper"], ask: ["Ship it?", []] }); return notes(); })
    .toEqual([expect.stringContaining("完整的请在 Mac 上看")]);
});

scene("a question starts at its top when it is another one, also one that came while the list was open, and when an approval comes first", async ({ page, shows, open, helper }) => {
  const top = () => page.evaluate(() => document.querySelector("#ask > div").scrollTop);
  const down = async () => { await page.evaluate(() => { const box = document.querySelector("#ask > div"); box.scrollTop = box.scrollHeight; }); expect(await top()).toBeGreaterThan(100); };
  helper.ask = LONG;
  await shows({ marked: ["claude-helper"], ask: [LONG.question, LONG.options] });
  await down();
  helper.status = "needs_approval";
  await expect.poll(async () => { await shows({ marked: ["claude-helper"], ask: [LONG.question, LONG.options] }); return page.locator(".ask-note").count(); }).toBe(1);
  expect(await top()).toBe(0);
  await down();
  await page.locator("#back").click();
  helper.ask = ask(`Another. ${LONG.question}`, LONG.options);
  await shows({ marked: ["claude-helper"], ask: [helper.ask.question, LONG.options] });
  await open("Helper");
  expect(await top()).toBe(0);
});

scene("at a phone's sizes a long question can be read to its end and moves nothing that is typed in", async ({ page, mac, shows, resize, helper }) => {
  const places = () => page.evaluate(() => Object.fromEntries(["reply", "send", "keys"].map((id) => {
    const { x, y, width, height } = document.getElementById(id).getBoundingClientRect();
    return [id, [x, y, width, height].map(Math.round)];
  })));
  const typing = () => page.evaluate(() => {
    const field = document.getElementById("reply");
    return [document.activeElement === field, field.value, field.selectionStart, field.selectionEnd];
  });
  /** How often the terminal was given a size, once that is over. */
  const settled = async () => { for (;;) { const before = mac.resizes; await page.waitForTimeout(100); if (mac.resizes === before) return before; } };
  await page.locator("#reply").click();
  await page.keyboard.type("half a reply");
  for (let i = 0; i < 5; i++) await page.keyboard.press("ArrowLeft");
  let text = "half a reply", at = 7;
  for (const each of SIZES) {
    const size = each.join("x");
    await resize(each);
    await shows({ marked: [], ask: null });
    const before = await places();
    helper.ask = LONG;
    await shows({ marked: ["claude-helper"], ask: [LONG.question, LONG.options] });
    expect([await places(), await typing()], size).toEqual([before, [true, text, at, at]]);
    const measure = () => page.evaluate(() => {
      const box = document.querySelector("#ask > div"), terminal = document.getElementById("terminal-viewport");
      box.scrollTop = box.scrollHeight;
      const [outer, last, below, line] = [box, box.querySelector("li:last-child"), terminal, terminal.querySelector(".xterm-screen")].map((element) => element.getBoundingClientRect());
      return { height: outer.height, end: last.bottom <= outer.bottom && last.top >= outer.top - last.height, over: outer.bottom <= below.top + 1,
        terminal: below.height, prompt: line.bottom <= below.bottom + 1, wide: box.scrollWidth - box.clientWidth, page: document.scrollingElement.scrollWidth - innerWidth };
    });
    // The terminal takes its new size with one of the next frames.
    await expect.poll(async () => { const box = await measure(); return { ...box, height: box.height >= 48, terminal: box.terminal >= 52 }; }, { message: size })
      .toEqual({ height: true, end: true, over: true, terminal: true, prompt: true, wide: 0, page: 0 });
    // The same question in the next lists: not drawn again, so what is selected in it and where it is scrolled to stay,
    // and the terminal keeps its size.
    const resizes = await settled();
    const scrolled = await page.evaluate(() => { document.querySelector(".ask-question").dataset.same = "yes"; return document.querySelector("#ask > div").scrollTop; });
    for (let i = 0; i < 3; i++) await shows({ marked: ["claude-helper"], ask: [LONG.question, LONG.options] });
    expect(await page.evaluate(() => [document.querySelector(".ask-question").dataset.same, document.querySelector("#ask > div").scrollTop]), size).toEqual(["yes", scrolled]);
    expect(await settled(), size).toBe(resizes);
    // Another one starts at its first line.
    helper.ask = ask(`Another. ${LONG.question}`, LONG.options);
    await shows({ marked: ["claude-helper"], ask: [helper.ask.question, LONG.options] });
    expect(await page.evaluate(() => document.querySelector("#ask > div").scrollTop), size).toBe(0);
    await page.keyboard.type("x"); text = `${text.slice(0, at)}x${text.slice(at)}`; at += 1;
    delete helper.ask;
    await shows({ marked: [], ask: null });
    expect([await places(), await typing()], size).toEqual([before, [true, text, at, at]]);
  }
  // The keyboard in the terminal itself stays there too, and what is typed goes to it alone.
  await page.evaluate(() => document.querySelector(".xterm-helper-textarea").focus());
  helper.ask = LONG;
  await shows({ marked: ["claude-helper"], ask: [LONG.question, LONG.options] });
  await page.keyboard.type("y");
  delete helper.ask;
  await shows({ marked: [], ask: null });
  await page.keyboard.type("n");
  await expect.poll(() => mac.got).toEqual([["claude-helper", "input", "y"], ["claude-helper", "input", "n"]]);
  expect(await page.locator("#reply").inputValue()).toBe(text);
});

// The rule itself, over steps in any order. The seed is printed with a failure; PHONE_SEED runs one again.
scene("the phone says what the Mac's list says of each question, whatever the person and the agents do", async ({ page, mac, seen, shows, resize, helper, second }) => {
  const seed = Number(process.env.PHONE_SEED) || Math.floor(Math.random() * 2 ** 31);
  let state = seed;
  const random = (n) => { state = (Math.imul(state, 1103515245) + 12345) & 0x7fffffff; return (state >>> 8) % n; };
  // `of`: which conversation, or which size, a step is about when the walk says; any of them otherwise.
  let of;
  const all = [helper, second], conversation = () => all[of ?? random(2)];
  let asked = 0, opened = helper, size = 2, text = "", listed = [...all], sent = 0;
  const trail = [], reached = {};
  const field = page.locator("#reply");
  const inList = () => page.locator("#sessions").isVisible();
  const open = async (agent) => {
    if (await page.locator("#back").isVisible()) await page.locator("#back").click();
    const row = page.locator(`.session-row[data-name="${agent.name}"]`);
    if (!(await row.count()) || await row.isDisabled()) return;
    // Another conversation, or one that ended meanwhile, clears what was typed once that is confirmed (phone-reply).
    const ended = await page.locator("#connection").textContent() === "会话已结束";
    if (opened !== agent || ended) text = "";
    await row.click();
    opened = agent;
  };
  const steps = {
    ask: () => { const agent = conversation(); asked += 1; agent.ask = ask(`Question ${asked} ${"of some length ".repeat(random(3) * 60)}`, ["Yes", "No", "Later"].slice(random(4)), { id: `ask-you-${asked}` }); },
    settle: () => { delete conversation().ask; },
    works: () => { Object.assign(conversation(), { status: "running", wait_kind: "none" }); },
    stops: () => { Object.assign(conversation(), { status: "needs_reply", wait_kind: "turn_done" }); },
    approval: () => { Object.assign(conversation(), { status: "needs_approval", wait_kind: "approval" }); },
    sleeps: () => { Object.assign(conversation(), { status: "exited", asleep: true }); },
    leaves: () => { const agent = conversation(); mac.rows = mac.rows.includes(agent) ? mac.rows.filter((row) => row !== agent) : all.filter((row) => row === agent || mac.rows.includes(row)); },
    offline: () => { mac.reachable = !mac.reachable; },
    helper: () => open(helper),
    second: () => open(second),
    back: async () => { if (await page.locator("#back").isVisible()) await page.locator("#back").click(); },
    keyboard: async () => { size = of ?? random(SIZES.length); await resize(SIZES[size]); },
    type: async () => {
      if (!(await field.isVisible())) return;
      await field.focus(); await page.keyboard.press("End"); await page.keyboard.type(" w"); text += " w";
    },
    send: async () => {
      if (!(await field.isVisible()) || !(await page.locator("#send").isEnabled())) return;
      const before = mac.got.length;
      await page.locator("#send").click();
      await expect.poll(() => mac.got.length).toBe(before + 1);
      expect(mac.got.at(-1)).toEqual([opened.name, "paste", text]);
      sent += 1; text = "";
      await expect.poll(() => field.inputValue()).toBe("");
    },
  };
  // First a way through every state; then any step, and the Mac out of reach for a few at a time.
  const first = ["back", ...SIZES.flatMap((_, n) => [`keyboard:${n}`, "helper", "ask:0", "settle:0"]), "type", "ask:0", "works:0", "approval:0", "stops:0", "sleeps:0", "works:0",
    "second", "ask:1", "back", "offline", "settle:0", "offline", "second", "type", "send", "leaves:1", "leaves:1"];
  const often = [...Object.keys(steps), "ask", "ask", "ask", "stops", "helper", "helper", "second", "second"];
  /** Where the keyboard is, if it is where something can be typed, and where in the reply. */
  const typingIn = () => page.evaluate(() => [["reply", "xterm-helper-textarea"].find((name) => [document.activeElement.id, document.activeElement.className].includes(name)) ?? null,
    document.getElementById("reply").selectionStart]);
  for (let i = 0; i < 300; i++) {
    const step = i < first.length ? first[i] : !mac.reachable && random(3) === 0 ? "offline" : often[random(often.length)];
    const [name, about] = step.split(":");
    of = about && Number(about);
    trail.push(step);
    const why = `seed ${seed}, after ${trail.join(" ")}`;
    await steps[name]();
    // A field that was just hidden gives up the keyboard with the next frame.
    await page.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
    const typing = await typingIn();
    if (mac.reachable) listed = mac.rows.map((row) => structuredClone(row));
    const now = listed.find((row) => row.name === opened.name);
    const expected = { marked: listed.filter((row) => row.ask).map((row) => row.name), ask: now?.ask ? [now.ask.question, now.ask.options] : null };
    // Not reachable: what the last list said stands.
    if (mac.reachable) await shows(expected, why);
    else { await page.evaluate(() => document.getElementById("refresh").click()); await page.waitForTimeout(20); expect(await seen(), why).toEqual(expected); }
    // A list that came meanwhile took neither the keyboard nor a letter, and sent nothing.
    expect([await typingIn(), await field.inputValue(), mac.got.length], why).toEqual([typing, text, sent]);
    const view = await inList() ? "list" : "open";
    for (const key of [`${view}, ${expected.ask ? "asked" : "quiet"}`, `${view}, marked ${expected.marked.length}`, `asked while ${expected.ask ? now.status : "nothing"}`,
      `${SIZES[size].join("x")}, ${expected.ask && view === "open" ? "asked" : "quiet"}`, `typed ${!!text}, ${expected.ask ? "asked" : "quiet"}`, `reachable ${mac.reachable}`]) reached[key] = (reached[key] ?? 0) + 1;
    if (view === "open" && expected.ask) expect(await page.locator("#ask").evaluate((box) => box.getBoundingClientRect().height), why).toBeGreaterThanOrEqual(48);
  }
  if (process.env.PHONE_WALK_STATES) console.log(seed, reached);
  const wanted = ["open, asked", "open, quiet", "list, marked 0", "list, marked 1", "list, marked 2", "open, marked 1", "asked while running", "asked while needs_reply", "asked while needs_approval",
    "asked while exited", ...SIZES.flatMap((each) => [`${each.join("x")}, asked`, `${each.join("x")}, quiet`]), "typed true, asked", "typed true, quiet", "reachable false"];
  expect(wanted.filter((key) => !reached[key]), `seed ${seed} never reached these`).toEqual([]);
}, 120000);
