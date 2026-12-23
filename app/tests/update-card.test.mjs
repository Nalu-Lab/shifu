import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;

/** Serves src/update.ts on a page whose IPC `mock` (page source, run with `mockIPC`) answers the backend, puts its
 *  toolbar entry in a <nav>, keeps the menu item as `window.menu`, and hands the page to `run`. */
async function updatePage(mock, run) {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await createServer({
    configFile: false,
    optimizeDeps: { entries: ["src/update.ts"] },
    server: { host: "127.0.0.1", port: 0, hmr: false },
    logLevel: "error",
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
