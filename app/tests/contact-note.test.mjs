import { createRequire } from "node:module";
import { createServer } from "vite";
import { expect, it } from "vitest";

const connector = process.env.SHIFU_TEST_CONNECTOR;
it.skipIf(!connector)("keeps outreach status across reloads and separate between conversations", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await createServer({ configFile: false, server: { host: "127.0.0.1", port: 0 } });
  await server.listen();
  const page = await browser.newPage();
  try {
    await page.route("**/note-test", route => route.fulfill({contentType: "text/html", body: "<main></main>"}));
    await page.goto(server.resolvedUrls.local[0] + "note-test");
    const mount = id => page.evaluate(async id => {
      const { contactNote } = await import("/src/contactnote.ts");
      document.querySelector("main").replaceChildren(contactNote(() => id, e => {throw e;}));
    }, id);
    await mount("first");
    await page.locator("summary").click();
    await page.locator("input").fill("Example");
    await page.locator("form button").click();
    await page.locator("select").selectOption("active");
    await page.reload();
    await mount("second");
    await page.locator("summary").click();
    expect(await page.locator("li").count()).toBe(0);
    await mount("first");
    await page.locator("summary").click();
    expect(await page.locator("select").inputValue()).toBe("active");
    await page.locator("li button").click();
    expect(await page.locator("li").count()).toBe(0);
  } finally {
    await page.close();
    await browser.close();
    await server.close();
  }
});
