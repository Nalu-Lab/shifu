import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;

/** Serves src/update.ts on a page whose IPC `mock` (page source, run with `mockIPC`) answers the backend, puts its
 *  toolbar entry in a <nav>, keeps the menu item as `window.menu`, and hands the page to `run`. `channel`: the source of
 *  a stand-in for the connection to another Mac. */
async function updatePage(mock, run, channel) {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await createServer({
    configFile: false,
    optimizeDeps: { entries: ["src/update.ts"] },
    server: { host: "127.0.0.1", port: 0, hmr: false },
    logLevel: "error",
    // The generated remote crypto module is not built in the browser job, and nothing here connects.
    plugins: [{
      name: "update-unused-crypto",
      enforce: "pre",
      resolveId: (id) => (id.endsWith("/crypto/pkg/shifu_channel.js") ? "\0update-unused-crypto"
        : channel && id.endsWith("/remote/channel") ? "\0update-remote-channel" : undefined),
      load: (id) => (id === "\0update-unused-crypto" ? "export default function init() {} export class Channel {}"
        : id === "\0update-remote-channel" ? channel : undefined),
    }],
  });
  try {
    await server.listen();
    const page = await browser.newPage();
    await page.route("**/update-test", route => route.fulfill({ contentType: "text/html", body: "<nav></nav>" }));
    await page.goto(server.resolvedUrls.local[0] + "update-test");
    await page.evaluate(`(async () => {
      const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
      const { emit } = await import("/node_modules/@tauri-apps/api/event.js");
      window.progress = (downloaded) => emit("update-progress", { phase: "download", downloaded, total: 100 });
      mockIPC(${mock}, { shouldMockEvents: true });
      const update = await import("/src/update.ts");
      window.menu = update.checkForUpdates;
      window.startUpdateChecks = update.startUpdateChecks;
      document.querySelector("nav").append(update.updateButton());
      window.store = await import("/src/store.ts");
      window.kept = await import("/src/keptdrafts.ts");
      window.kept.keepDrafts();
    })()`);
    await run(page);
  } finally {
    await browser.close();
    await server.close();
  }
}

it.skipIf(!connector)("keeps the same update and live download when minimized to the toolbar", async () => {
  await updatePage(`(() => {
    window.installs = 0;
    window.checks = 0;
    return (cmd) => {
      if (cmd === "update_check") {
        window.checks++;
        return { status: "available", current: "1.0", version: "1.1" };
      }
      if (cmd === "update_install") {
        window.installs++;
        return new Promise(() => {});
      }
    };
  })()`, async (page) => {
    const entry = page.locator("nav button");
    const card = page.getByRole("dialog");
    await entry.click();
    await card.getByRole("button", { name: "收起" }).click();
    expect(await entry.getAttribute("aria-expanded")).toBe("false");
    expect(await card.count()).toBe(0);
    await entry.click();
    await card.getByRole("button", { name: "更新并重启" }).click();
    await card.getByRole("button", { name: "收起" }).click();
    await page.evaluate(() => window.progress(71));
    expect(await card.count()).toBe(0);
    await entry.click();
    expect(await card.locator("progress").evaluate(bar => bar.value)).toBe(0.71);
    expect(await card.locator(".update-status").textContent()).toContain("71%");
    // Check for Updates during the download only opens its card: no check, the progress stays.
    await card.getByRole("button", { name: "收起" }).click();
    await page.evaluate(() => window.menu());
    expect(await card.count()).toBe(1);
    expect(await card.locator(".update-status").textContent()).toContain("71%");
    expect(await page.evaluate(() => [window.checks, window.installs])).toEqual([1, 1]);
  });
}, 30000);

it.skipIf(!connector)("shows the check at once and fills the same card when a slow answer comes", async () => {
  // Every check waits until the test answers it: `window.answer(value)` or `window.answer(error, true)`.
  await updatePage(`(() => {
    window.checks = 0;
    const waiting = [];
    window.answer = (value, failed) => {
      const next = waiting.shift();
      failed ? next.reject(value) : next.resolve(value);
    };
    return (cmd) => {
      if (cmd === "computer_helper_sync") return null;
      if (cmd === "update_check") {
        window.checks++;
        return new Promise((resolve, reject) => waiting.push({ resolve, reject }));
      }
    };
  })()`, async (page) => {
    const entry = page.locator("nav button");
    const card = page.getByRole("dialog");
    const answered = () => page.evaluate(() => new Promise(done => setTimeout(done, 50)));

    // The toolbar icon, with no card yet: the checking card is up by the next frame, with the answer still held.
    const first = await page.evaluate(async () => {
      document.querySelector("nav button").click();
      await new Promise(done => requestAnimationFrame(() => done()));
      window.firstCard = document.getElementById("update-card");
      return { text: window.firstCard?.textContent, hidden: window.firstCard?.hidden, checks: window.checks };
    });
    expect(first).toEqual({ text: expect.stringContaining("正在检查更新…"), hidden: false, checks: 1 });

    // While it waits: the menu item opens the same card, the icon minimizes and reopens it, none asks again.
    await card.getByRole("button", { name: "收起" }).click();
    expect(await card.count()).toBe(0);
    await page.evaluate(() => window.menu());
    await expect.poll(() => card.count()).toBe(1);
    await entry.click();
    expect(await card.count()).toBe(0);
    await entry.click();
    expect(await card.textContent()).toContain("正在检查更新…");
    await page.keyboard.press("Escape");
    expect(await card.count()).toBe(0);
    expect(await page.evaluate(() => window.checks)).toBe(1);

    // A new release arrives while the card is minimized: it stays minimized, filled in place.
    await page.evaluate(() => window.answer({ status: "available", current: "1.0", version: "1.1" }));
    await expect.poll(() => entry.getAttribute("class")).toContain("available");
    expect(await card.count()).toBe(0);
    await entry.click();
    expect(await card.locator(".update-title").textContent()).toBe("Shifu 1.1 可以更新了");
    expect(await card.getByRole("button", { name: "更新并重启" }).count()).toBe(1);
    expect(await page.evaluate(() => document.getElementById("update-card") === window.firstCard)).toBe(true);

    // The menu item over that card: checking at once in the same card; a failure brings the release back (#543).
    await page.evaluate(() => window.menu());
    expect(await card.textContent()).toContain("正在检查更新…");
    expect(await card.getByRole("button", { name: "更新并重启" }).count()).toBe(0);
    await page.evaluate(() => window.answer("检查更新失败：offline", true));
    await expect.poll(() => card.locator(".update-title").textContent()).toBe("Shifu 1.1 可以更新了");

    // With no release found, an error offers Try Again.
    await page.evaluate(() => window.menu());
    await page.evaluate(() => window.answer({ status: "latest", current: "1.0" }));
    await expect.poll(() => card.textContent()).toContain("Shifu 1.0 已是最新版本。");
    await page.evaluate(() => window.menu());
    await page.evaluate(() => window.answer("检查更新失败：offline", true));
    await expect.poll(() => card.textContent()).toContain("检查更新失败：offline");
    await card.getByRole("button", { name: "再试一次" }).click();
    expect(await card.textContent()).toContain("正在检查更新…");
    expect(await page.evaluate(() => window.checks)).toBe(5);
    await page.evaluate(() => window.answer({ status: "latest", current: "1.0" }));
    await expect.poll(() => card.textContent()).toContain("Shifu 1.0 已是最新版本。");
    expect(await page.evaluate(() => document.getElementById("update-card") === window.firstCard)).toBe(true);
    await card.getByRole("button", { name: "好" }).click();
    expect(await page.locator("#update-card").count()).toBe(0);

    // The check after launch stays quiet: no card while it waits, none when it finds nothing new.
    await page.evaluate(() => {
      const later = window.setTimeout;
      window.setTimeout = (run) => run();
      try {
        window.startUpdateChecks(() => {});
      } finally {
        window.setTimeout = later;
      }
    });
    expect(await page.evaluate(() => window.checks)).toBe(6);
    await answered();
    expect(await page.locator("#update-card").count()).toBe(0);
    await page.evaluate(() => window.answer({ status: "latest", current: "1.0" }));
    await answered();
    expect(await page.locator("#update-card").count()).toBe(0);
    expect(await entry.getAttribute("title")).toBe("检查更新…");
  });
}, 30000);

it.skipIf(!connector)("a failed check keeps the release another check found, whichever answers first", async () => {
  // Checks wait until the test answers them: `window.answer("launch" | "manual", value, failed)`.
  await updatePage(`(() => {
    window.checks = [];
    const waiting = {};
    window.answer = (which, value, failed) => failed ? waiting[which].reject(value) : waiting[which].resolve(value);
    return (cmd, args) => {
      if (cmd === "computer_helper_sync") return null;
      if (cmd === "update_check") {
        const which = args.manual ? "manual" : "launch";
        window.checks.push(which);
        return new Promise((resolve, reject) => waiting[which] = { resolve, reject });
      }
    };
  })()`, async (page) => {
    const card = page.locator("#update-card");
    const title = card.locator(".update-title");
    const install = card.getByRole("button", { name: "更新并重启" });
    const retry = card.getByRole("button", { name: "再试一次" });
    const found = (version) => ({ status: "available", current: "1.0", version });
    const answer = async (which, value, failed = false) => {
      await page.evaluate(async ([w, v, f]) => {
        window.answer(w, v, f);
        await new Promise(done => setTimeout(done, 50));
      }, [which, value, failed]);
    };
    const launch = () => page.evaluate(() => {
      const later = window.setTimeout;
      window.setTimeout = (run) => run();
      try {
        window.startUpdateChecks(() => {});
      } finally {
        window.setTimeout = later;
      }
    });
    const menu = () => page.evaluate(() => window.menu());

    // The launch check answers first: the card waits for the manual one, whose failure leaves the release offered.
    await launch();
    await menu();
    expect(await page.evaluate(() => window.checks)).toEqual(["launch", "manual"]);
    await answer("launch", found("1.1"));
    expect(await card.textContent()).toContain("正在检查更新…");
    await answer("manual", "检查更新失败：offline", true);
    expect(await title.textContent()).toBe("Shifu 1.1 可以更新了");
    expect(await install.count()).toBe(1);

    // A manual check that says there is nothing newer is believed: the next failure offers Try Again, no old release.
    await menu();
    await answer("manual", { status: "latest", current: "1.0" });
    await card.getByRole("button", { name: "好" }).click();
    await launch();
    await menu();
    await answer("manual", "检查更新失败：offline", true);
    expect(await card.textContent()).toContain("检查更新失败：offline");
    expect(await retry.count()).toBe(1);

    // The manual check failed first: a launch check with nothing new leaves the error, one with a release replaces it.
    await answer("launch", { status: "latest", current: "1.0" });
    expect(await retry.count()).toBe(1);
    await card.getByRole("button", { name: "好" }).click();
    await launch();
    await menu();
    await answer("manual", "检查更新失败：offline", true);
    expect(await retry.count()).toBe(1);
    await answer("launch", found("1.2"));
    expect(await title.textContent()).toBe("Shifu 1.2 可以更新了");
    expect(await install.count()).toBe(1);
  });
}, 30000);

it.skipIf(!connector)("goes on asking for the quiet check while the window is open, and never takes the keyboard (#651)", async () => {
  // `window.next`: what the backend answers, as it does when the quiet check is not due ("skipped") or was let through.
  await updatePage(`(() => {
    window.checks = 0;
    window.next = { status: "skipped", current: "1.0" };
    return (cmd) => {
      if (cmd === "computer_helper_sync") return null;
      if (cmd === "update_check") {
        window.checks++;
        if (window.next instanceof Error) throw window.next;
        return window.next;
      }
    };
  })()`, async (page) => {
    const card = page.locator("#update-card"), title = card.locator(".update-title"), entry = page.locator("nav button");
    const checks = () => page.evaluate(() => window.checks);
    const answers = (next) => page.evaluate((value) => { window.next = value === "offline" ? new Error(value) : value; }, next);
    const found = (version) => ({ status: "available", current: "1.0", version });
    const typing = () => page.evaluate(() => document.activeElement === window.field);
    await page.clock.install();
    await page.evaluate(() => {
      window.field = document.body.appendChild(document.createElement("textarea"));
      window.field.focus();
      window.startUpdateChecks(() => {});
    });
    expect(await checks()).toBe(0);
    await page.clock.runFor(20_000);
    expect(await checks()).toBe(1);
    await page.clock.runFor(24 * 3_600_000);
    expect(await checks()).toBe(25);
    // Asleep for two days: the timer that came due meanwhile fires once.
    await page.clock.fastForward(48 * 3_600_000);
    expect(await checks()).toBe(26);
    await answers("offline");
    await page.clock.runFor(3_600_000);
    expect([await checks(), await card.count()]).toEqual([27, 0]);

    await answers(found("1.1"));
    await page.clock.runFor(3_600_000);
    await expect.poll(() => title.textContent()).toBe("Shifu 1.1 可以更新了");
    expect(await typing()).toBe(true);
    // The same one again leaves the card as it is, and one with nothing to say too.
    await page.evaluate(() => { window.body = document.querySelector(".update-sub"); });
    const same = () => page.evaluate(() => document.querySelector(".update-sub") === window.body);
    for (const next of [found("1.1"), { status: "latest", current: "1.0" }, "offline"]) {
      await answers(next);
      await page.clock.runFor(3_600_000);
      expect([await title.textContent(), await same()]).toEqual(["Shifu 1.1 可以更新了", true]);
    }
    // A newer one takes its place, where the person left the card.
    await card.getByRole("button", { name: "收起" }).click();
    await page.evaluate(() => window.field.focus());
    await answers(found("1.2"));
    await page.clock.runFor(3_600_000);
    await expect.poll(() => entry.getAttribute("title")).toBe("Shifu 1.2 可以更新了");
    expect([await card.isHidden(), await typing()]).toEqual([true, true]);

    // "Up to date", left up or tucked away, does not stop it.
    await answers({ status: "latest", current: "1.0" });
    await page.evaluate(() => window.menu());
    await expect.poll(() => card.textContent()).toContain("Shifu 1.0 已是最新版本。");
    await card.getByRole("button", { name: "收起" }).click();
    await answers(found("1.3"));
    await page.clock.runFor(3_600_000);
    await expect.poll(() => entry.getAttribute("title")).toBe("Shifu 1.3 可以更新了");
    expect(await card.isHidden()).toBe(true);
  });
}, 30000);

/** An update to 1.1; `window.fail(why)` fails the install under way. `window.typed`: the drafts in the window. */
const offered = `(() => {
  window.installs = 0;
  window.typed = [];
  return (cmd) => {
    if (cmd === "update_check") return { status: "available", current: "1.0", version: "1.1" };
    if (cmd === "update_install") { window.installs++; return new Promise((_, no) => { window.fail = no; }); }
  };
})()`;
const types = (page, ...typed) => page.evaluate((list) => { window.typed = list.map(([field, of, label, text]) => ({ field, of, label, text })); }, typed);

it.skipIf(!connector)("asks before the restart drops what was typed and not sent, and Update Anyway is for what it named alone (#598)", async () => {
  await updatePage(offered, async (page) => {
    const card = page.getByRole("dialog"), status = card.locator(".update-status"), go = card.locator(".update-actions button");
    const installs = () => page.evaluate(() => window.installs);
    await page.evaluate(() => window.store.addDraftSource(() => window.typed));
    await types(page, ["reply", "claude-1", "修复登录", "可以"], ["drawer", "claude-1", "修复登录", "先等等"], ["remote", "加州 Mac/x", "加州 Mac", "跑测试"]);
    await page.locator("nav button").click();
    await go.click();
    expect(await status.textContent()).toBe("写了还没发送或保存：修复登录（2 处）、加州 Mac。最好先发送或保存。现在就更新的话，重启后这些字在侧栏的通知里。");
    expect(await go.textContent()).toBe("仍要更新");
    // Not named, though the name is the same: other text in the same place, the same text in another, another thing.
    for (const other of [["reply", "claude-1", "修复登录", "先跑测试"], ["drawer", "claude-1", "修复登录", "先跑测试"], ["drawer", "claude-2", "修复登录", "先跑测试"]]) {
      await card.getByRole("button", { name: "收起" }).click();
      await types(page, other);
      await page.locator("nav button").click();
      await go.click();
      expect([await installs(), await status.textContent()]).toEqual([0, "写了还没发送或保存：修复登录。最好先发送或保存。现在就更新的话，重启后这些字在侧栏的通知里。"]);
    }
    await go.click();
    expect([await installs(), await status.textContent()]).toEqual([1, "正在连接…"]);
    // A failed update used the answer up.
    await page.evaluate(() => window.fail("offline"));
    await expect.poll(() => go.textContent()).toBe("再试一次");
    await go.click();
    expect([await installs(), await go.textContent()]).toEqual([1, "仍要更新"]);
    await go.click();
    expect(await installs()).toBe(2);
  });
}, 30000);

it.skipIf(!connector)("goes on at once when some of what it named is gone and nothing else was typed", async () => {
  for (const left of [[], [["reply", "b", "b", "later"]]]) await updatePage(offered, async (page) => {
    await page.evaluate(() => window.store.addDraftSource(() => window.typed));
    await types(page, ["reply", "a", "a", "later"], ["reply", "b", "b", "later"]);
    await page.locator("nav button").click();
    const go = page.locator(".update-actions button");
    await go.click();
    expect(await page.evaluate(() => window.installs)).toBe(0);
    await types(page, ...left);
    await go.click();
    expect(await page.evaluate(() => window.installs)).toBe(1);
  });
}, 30000);

it.skipIf(!connector)("promises the text after the restart only when it is written down, and asks again when that changed", async () => {
  await updatePage(offered, async (page) => {
    await page.evaluate(() => {
      window.store.addDraftSource(() => window.typed);
      window.writes = Storage.prototype.setItem;
      Storage.prototype.setItem = () => { throw new Error("full"); };
    });
    await types(page, ["reply", "a", "a", "later"]);
    await page.locator("nav button").click();
    const go = page.locator(".update-actions button"), status = page.locator(".update-status");
    const installs = () => page.evaluate(() => window.installs);
    await go.click();
    expect(await status.textContent()).toBe("写了还没发送或保存：a。没能暂存，重启后这些字就没有了。先发送、保存或复制，再更新。");
    await page.evaluate(() => { Storage.prototype.setItem = window.writes; });
    await go.click();
    expect([await installs(), await status.textContent()]).toEqual([0, "写了还没发送或保存：a。最好先发送或保存。现在就更新的话，重启后这些字在侧栏的通知里。"]);
    expect((await page.evaluate(() => Object.keys(localStorage).filter((key) => key.startsWith("shifu.unsentDrafts:")).sort().map((key) => localStorage[key]))).join()).toContain("later");
    await go.click();
    expect(await installs()).toBe(1);
  });
}, 30000);

it.skipIf(!connector)("Enter held down asks and does not answer; pressed again it does", async () => {
  await updatePage(offered, async (page) => {
    await page.evaluate(() => window.store.addDraftSource(() => window.typed));
    await types(page, ["reply", "a", "a", "later"]);
    await page.locator("nav button").click();
    const go = page.locator(".update-actions button");
    await go.focus();
    for (let i = 0; i < 4; i++) await page.keyboard.down("Enter");
    await page.keyboard.up("Enter");
    expect([await page.evaluate(() => window.installs), await go.textContent()]).toEqual([0, "仍要更新"]);
    await page.keyboard.press("Enter");
    expect(await page.evaluate(() => window.installs)).toBe(1);
  });
}, 30000);

it.skipIf(!connector)("knows of a goal being edited and of a reply to another Mac", async () => {
  await updatePage(`(cmd, args) => cmd === "task_goal_save" ? new Promise((ok) => { window.goalSaved = () => ok({ saved: true, goal: { path: "/g", text: args.text } }); })
    : cmd === "remote_macs_load"
    ? [{ name: "加州 Mac", relay: "https://127.0.0.1:1", host: "1".repeat(32), credential: { id: "2".repeat(32), key: "3".repeat(64) } }] : null`, async (page) => {
    const typed = () => page.evaluate(() => window.store.drafts().map((d) => [d.label, d.text]));
    await page.evaluate(`(async () => { window.progressPage = await import("/src/progress.ts"); window.remote = await import("/src/remotecontrol.ts"); })()`);
    await page.evaluate(() => {
      const tasks = [["t-1", "求职"], ["t-2", "搬家"]].map(([id, name]) => ({ id, project: "/w", name, auto_name: false, created_at: 0, agents: [] }));
      window.goals = new window.progressPage.ProgressPage(() => {}, () => tasks);
      window.goals.element.hidden = false;
      document.body.append(window.goals.element);
      window.goals.setTaskGoals({ "t-1": { path: "/g/t-1.md", text: "# 终点\r\n拿到 offer\r\n" }, "t-2": { path: "/g/t-2.md", text: "# 终点\n搬完\n" } });
      window.store.addDraftSource(() => window.goals.drafts);
    });
    await page.locator(".goal-head", { hasText: "求职" }).click();
    await page.getByRole("button", { name: "编辑" }).click();
    expect(await typed()).toEqual([]);
    // A conversation writes a note to the file meanwhile: nothing was typed.
    await page.evaluate(() => window.goals.setTaskGoals({ "t-1": { path: "/g/t-1.md", text: "# 终点\r\n拿到 offer\r\n# 记录\r\n- 投了三家\r\n" }, "t-2": { path: "/g/t-2.md", text: "# 终点\n搬完\n" } }));
    expect(await typed()).toEqual([]);
    const area = page.locator(".goal-editor-text");
    await area.press("End");
    await area.pressSequentially("x");
    expect(await typed()).toEqual([["「求职」的目标", await area.inputValue()]]);
    // Another goal is opened in the editor: what was typed in this one is in a notice.
    await page.evaluate(() => { window.told = []; window.store.onError((text, keep) => { if (keep) window.told.push(text); }); });
    const before = await area.inputValue();
    await page.locator(".goal-head", { hasText: "搬家" }).click();
    await page.getByRole("button", { name: "编辑" }).last().click();
    expect(await page.evaluate(() => window.told)).toEqual([`还没发送或保存（「求职」的目标）：${before}`]);
    expect(await typed()).toEqual([]);
    await area.press("End");
    await area.pressSequentially("y");
    const kept = async () => (await page.evaluate(() => Object.keys(localStorage).filter((key) => key.startsWith("shifu.unsentDrafts:")).sort().map((key) => localStorage[key]))).join();
    await expect.poll(kept).toContain("「搬家」的目标");
    await page.getByRole("button", { name: "保存" }).click();
    await expect.poll(() => page.evaluate(() => !!window.goalSaved)).toBe(true);
    expect(await kept()).toContain("「搬家」的目标");
    // Saved, it is forgotten at once: read before the next look can come.
    expect(await page.evaluate(async () => {
      window.goalSaved();
      while (document.querySelector(".goal-editor")) await new Promise((ok) => setTimeout(ok));
      return Object.keys(localStorage).filter((key) => key.startsWith("shifu.unsentDrafts:")).sort().map((key) => localStorage[key]);
    })).toEqual([]);
    expect(await page.evaluate(() => window.told.length)).toBe(1);

    await page.evaluate(() => {
      document.body.append(Object.assign(document.createElement("div"), { id: "app" }));
      window.remote.showRemoteController(document.querySelector("nav button"), () => {}, () => {});
    });
    await page.getByRole("button", { name: "加州 Mac" }).click();
    const reply = page.locator(".remote-control-workspace textarea[aria-label='回复远端会话']");
    // Its field opens with the connection, which there is none of here.
    const type = (text) => reply.evaluate((field, value) => { field.value = value; }, text);
    expect(await typed()).toEqual([]);
    await type("先跑测试");
    expect(await typed()).toEqual([["远程 Mac「加州 Mac」", "先跑测试"]]);
    await type("  ");
    expect(await typed()).toEqual([]);
  });
}, 30000);

it.skipIf(!connector)("a reply typed while a conversation is created on another Mac is in a notice once that one opens, or once it is disconnected; one it asked about is not", async () => {
  await updatePage(`(cmd) => cmd === "remote_macs_load"
    ? [{ name: "加州 Mac", relay: "https://127.0.0.1:1", host: "1".repeat(32), credential: { id: "2".repeat(32), key: "3".repeat(64) } }] : null`, async (page) => {
    await page.evaluate(`(async () => {
      // On this bare page the terminal and what holds it would make each other larger without end.
      window.ResizeObserver = class { observe() {} unobserve() {} disconnect() {} };
      window.remote = await import("/src/remotecontrol.ts");
      window.told = [];
      window.store.onError((text, keep) => { if (keep) window.told.push(text); });
      window.confirm = (text) => { window.asked = text; return true; };
      document.body.append(Object.assign(document.createElement("div"), { id: "app" }));
      window.remote.showRemoteController(document.querySelector("nav button"), () => {}, () => {});
    })()`);
    await page.getByRole("button", { name: "加州 Mac" }).click();
    const reply = page.locator(".remote-control-workspace textarea[aria-label='回复远端会话']");
    await page.locator(".remote-control-rows button[data-name=far]").click();
    await expect.poll(() => reply.isEnabled()).toBe(true);
    await reply.fill("先跑测试");
    const kept = async () => (await page.evaluate(() => Object.keys(localStorage).filter((key) => key.startsWith("shifu.unsentDrafts:")).sort().map((key) => localStorage[key]))).join();
    await expect.poll(kept).toContain("先跑测试");
    expect(await page.evaluate(async () => {
      document.querySelector(".remote-control-reply").requestSubmit();
      const field = document.querySelector(".remote-control-reply textarea");
      while (field.value) await new Promise((ok) => setTimeout(ok));
      return Object.keys(localStorage).filter((key) => key.startsWith("shifu.unsentDrafts:")).sort().map((key) => localStorage[key]);
    })).toEqual([]);
    // `null`: nothing is typed after the question. The same words typed again are not those it asked about.
    for (const [asked, later, told] of [["旧的", null, []], ["", "先跑测试", ["还没发送或保存（远程 Mac「加州 Mac」）：先跑测试"]], ["好的", "好的", ["还没发送或保存（远程 Mac「加州 Mac」）：好的"]]]) {
      await page.evaluate(() => { window.told.length = 0; });
      await reply.fill(asked);
      await page.locator(".remote-control-sessions > button").first().click();
      const create = page.locator(".remote-control-create button[type=submit]");
      await expect.poll(() => create.isEnabled()).toBe(true);
      await create.click();
      await expect.poll(() => page.evaluate(() => !!window.creates)).toBe(true);
      expect(await page.evaluate(() => !!window.asked)).toBe(!!asked);
      if (later !== null) await reply.fill(later);
      await page.evaluate(() => { window.creates(); window.creates = window.asked = null; });
      await expect.poll(() => reply.inputValue()).toBe("");
      expect(await page.evaluate(() => window.told)).toEqual(told);
    }
    // Disconnected before the other Mac has answered.
    for (const [asked, later, told] of [["旧的", null, []], ["旧的", "再跑一次", ["还没发送或保存（远程 Mac「加州 Mac」）：再跑一次"]]]) {
      await page.evaluate(() => { window.told.length = 0; window.creates = null; });
      if (!await reply.count()) {
        await page.evaluate(() => { window.remote.showRemoteController(document.querySelector("nav button"), () => {}, () => {}); });
        await page.getByRole("button", { name: "加州 Mac" }).click();
        await page.locator(".remote-control-rows button[data-name=far]").click();
        await expect.poll(() => reply.isEnabled()).toBe(true);
      }
      await reply.fill(asked);
      await page.locator(".remote-control-sessions > button").first().click();
      const create = page.locator(".remote-control-create button[type=submit]");
      await expect.poll(() => create.isEnabled()).toBe(true);
      await create.click();
      await expect.poll(() => page.evaluate(() => !!window.creates)).toBe(true);
      if (later !== null) await reply.fill(later);
      await page.locator(".remote-control-disconnect").click();
      await expect.poll(() => reply.count()).toBe(0);
      expect(await page.evaluate(() => window.told)).toEqual(told);
    }
  }, `export const parsePairLink = () => null;
    export class RemoteChannel {
      authorized = true; supportsSessionCreate = true; made = [];
      constructor(target, credential, temporary, store, said) { this.target = target; setTimeout(() => said("")); }
      async list() { return ["far", ...this.made].map((name) => ({ name, title: name, kind: "claude", task: null, status: "running", cwd: "/w" })); }
      async catalog() { return { projects: [{ name: "w", path: "/w" }], agents: [{ name: "Claude", kind: "claude", installed: true }] }; }
      create() { const name = "new-" + this.made.length; return new Promise((ok) => { window.creates = () => { this.made.push(name); ok(name); }; }); }
      open() {
        const socket = { close() {}, send(raw) {
          const { type, id } = JSON.parse(raw);
          if (type === "paste") setTimeout(() => socket.onmessage({ data: JSON.stringify({ type: "sent", id }) }));
        } };
        setTimeout(() => socket.onmessage({ data: JSON.stringify({ type: "ready", cols: 80, rows: 24 }) }));
        return socket;
      }
      close() {} fail() {}
    }`);
}, 30000);
