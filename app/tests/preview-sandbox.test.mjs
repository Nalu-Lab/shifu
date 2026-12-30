import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { expect, it } from "vitest";
import { createServer } from "vite";

const connector = process.env.SHIFU_TEST_CONNECTOR;

// The policy the desktop window gets from Tauri, sent here as a header on the test page.
const csp = JSON.parse(readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8")).app.security.csp;
const cspHeader = csp && Object.entries(csp).map(([name, value]) => `${name} ${value}`).join("; ");

// The policy preview.rs sends with every answer, read from its source so this page runs under the real one.
const pagePolicy = readFileSync(new URL("../src-tauri/src/preview.rs", import.meta.url), "utf8").match(/^const PAGE_POLICY: &str = "(.+)";$/m)[1];
// A server that is not the page's folder. Reachable from this browser (the routes below answer it), so only the
// page's policy keeps a request from arriving.
const OUTSIDE = "https://outside.example/";

// Files on "disk", answered the way preview.rs answers (its Rust tests pin these rules): a URL is
// /<grant id>/<path inside it>, answered only from that grant's folder, never dot-files, and the opaque origin
// ("null") only for .js/.mjs in the grant (WebKit sends no Sec-Fetch-Dest, so treat it as absent here too).
const SECRET = "ssh-ed25519 do-not-leak";
const files = {
  "/fixture/secret.txt": { type: "text/plain", body: SECRET },
  "/fixture/site/style.css": { type: "text/css", body: "body { background: rgb(1, 2, 3); }" },
  "/fixture/site/pic.svg": { type: "image/svg+xml", body: '<svg xmlns="http://www.w3.org/2000/svg" width="7" height="7"><rect width="7" height="7"/></svg>' },
  "/fixture/site/data.json": { type: "application/json", body: '{"points": [1, 2, 3]}' },
  "/fixture/other/index.html": { type: "text/html", body: "<p>another report</p>" },
  "/fixture/other/secret.js": { type: "text/javascript", body: "export const key = 'other tab';" },
  "/fixture/site/lib.js": { type: "text/javascript", body: "export const draw = points => points.length;" },
  "/fixture/site/chart.js": {
    type: "text/javascript",
    body: `import { draw } from "./lib.js";
      const report = (key, value) => parent.postMessage({ key, value }, "*");
      report("module", draw([1, 2, 3]));
      fetch("./data.json").then(r => r.text()).then(t => report("data", t), () => report("data", "blocked"));
      fetch("./chart.js").then(r => r.text()).then(t => report("source", t.slice(0, 6)), () => report("source", "blocked"));
      // Another tab's folder, open at the same time: by relative path, and by the old path-shaped URL.
      import("../other/secret.js").then(m => report("otherTab", m.key), () => report("otherTab", "blocked"));
      import("http://preview.localhost/%2Ffixture/other/secret.js").then(m => report("otherPath", m.key), () => report("otherPath", "blocked"));`,
  },
  "/fixture/site/index.html": {
    type: "text/html",
    body: `<!doctype html><link rel="stylesheet" href="style.css"><body style="margin: 0">
    <img id="pic" src="pic.svg">
    <form id="send" method="post" action="${OUTSIDE}form"><input name="note" value="private"></form>
    <script type="module" src="./chart.js"></script>
    <script>
      const report = (key, value) => parent.postMessage({ key, value }, "*");
      const refused = [];
      document.addEventListener("securitypolicyviolation", e => refused.push(e.violatedDirective + " " + e.blockedURI));
      report("script", "ran");
      // A server outside the folder: by fetch, by a beacon, by an image over plain http, and (below) by a form.
      fetch("${OUTSIDE}fetch", { method: "POST", body: "private" }).then(() => report("outsideFetch", "sent"), () => report("outsideFetch", "blocked"));
      navigator.sendBeacon("${OUTSIDE}beacon", "private"); // true even when refused: see "refused" and what arrived
      const plain = new Image();
      plain.onload = () => report("plainHttpImage", "loaded");
      plain.onerror = () => report("plainHttpImage", "blocked");
      plain.src = "http://local-service.example/pixel.svg";
      try { report("parent", parent.document.title); } catch { report("parent", "blocked"); }
      fetch("../secret.txt").then(r => r.text()).then(t => report("secret", t), () => report("secret", "blocked"));
      addEventListener("load", () => {
        report("css", getComputedStyle(document.body).backgroundColor);
        report("image", document.getElementById("pic").naturalWidth);
        document.getElementById("send").submit();
        setTimeout(() => report("refused", refused.sort()), 200);
        // Last: try to turn the frame into one of the app's own pages.
        setTimeout(() => { location.href = APP + "app-page"; }, 300);
      });
    </script>`,
  },
};
const open = new Map();
function answer(url, headers) {
  const [id, ...rest] = new URL(url).pathname.slice(1).split("/").map(decodeURIComponent);
  const folder = open.get(id);
  const refused = { "Access-Control-Allow-Origin": "tauri://localhost" };
  if (!folder || rest.some(part => part.startsWith("."))) return { status: 403, headers: refused, body: "" };
  const path = folder + "/" + rest.join("/");
  const file = files[path];
  if (!file) return { status: 404, headers: refused, body: "" };
  // preview.rs sends no CORS header here; Playwright's fulfill would add a permissive one, so name another origin.
  const out = { "X-Content-Type-Options": "nosniff", "Access-Control-Allow-Origin": "tauri://localhost", "Content-Security-Policy": pagePolicy };
  const dest = headers["sec-fetch-dest"];
  if (/\.m?js$/.test(path) && (!dest || dest === "script")) out["Access-Control-Allow-Origin"] = "null";
  return { status: 200, headers: out, body: file.body, contentType: file.type };
}

it.skipIf(!connector)("a previewed web page runs its scripts, module charts, CSS and images, but reads no other file, sends nothing to a server and cannot reach the app; closing it gives the folder back", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await createServer({
    configFile: false,
    optimizeDeps: { entries: ["src/preview.ts"] },
    server: { host: "127.0.0.1", port: 0, hmr: false },
    logLevel: "error",
  });
  try {
    await server.listen();
    const app = server.resolvedUrls.local[0];
    const appOrigin = new URL(app).origin;
    const page = await browser.newPage();
    await page.route("**/preview-test", route => route.fulfill({
      contentType: "text/html",
      headers: cspHeader ? { "Content-Security-Policy": cspHeader } : {},
      // No inline script: the policy would refuse it, as it would in the app.
      body: `<title>Shifu</title><div id="tab"></div>`,
    }));
    await page.route("**/app-page", route => route.fulfill({ contentType: "text/html", body: "<p>app page</p>" }));
    // Everything that arrives outside the page's folder. Answered as a real server would, so a request that is let
    // through succeeds and shows up here.
    const arrived = [];
    const outside = route => {
      arrived.push(`${route.request().method()} ${route.request().url()}`);
      return route.fulfill({ contentType: "image/svg+xml", headers: { "Access-Control-Allow-Origin": "*" }, body: files["/fixture/site/pic.svg"].body });
    };
    await page.route(OUTSIDE + "**", outside);
    await page.route("http://local-service.example/**", outside);
    await page.route("http://preview.localhost/**", route => {
      const reply = answer(route.request().url(), route.request().headers());
      if (reply.contentType === "text/html") reply.body = reply.body.replace("APP +", `${JSON.stringify(app)} +`);
      return route.fulfill(reply);
    });
    let next = 0;
    await page.exposeFunction("grantFolder", (path) => { const id = `${(++next).toString(16).padStart(32, "0")}`; open.set(id, path); return id; });
    await page.exposeFunction("releaseGrant", (id) => { open.delete(id); });
    await page.goto(app + "preview-test");
    await page.evaluate(`(async () => {
      window.violations = [];
      window.messages = {};
      document.addEventListener("securitypolicyviolation", e => violations.push(e.violatedDirective + " " + e.blockedURI));
      addEventListener("message", e => { messages[e.data.key] = e.data.value; });
      const { mockIPC, mockConvertFileSrc } = await import("/node_modules/@tauri-apps/api/mocks.js");
      window.calls = [];
      mockIPC(async (cmd, args) => {
        calls.push([cmd, args]);
        if (cmd === "preview_allow" && args.kind === "page") {
          const cut = args.path.lastIndexOf("/");
          return { id: await grantFolder(args.path.slice(0, cut)), name: args.path.slice(cut + 1) };
        }
        if (cmd === "preview_release") return releaseGrant(args.id);
        throw new Error("unexpected " + cmd);
      });
      mockConvertFileSrc("windows");
      const { FilePanel } = await import("/src/preview.ts");
      // Another report open in another tab first, so its folder is granted while this page runs.
      const other = window.other = new FilePanel();
      other.init({ params: { path: "/fixture/other/index.html" } });
      document.querySelector("#tab").append(other.element);
      await new Promise(resolve => setTimeout(resolve, 200));
      const panel = window.panel = new FilePanel();
      panel.init({ params: { path: "/fixture/site/index.html" } });
      document.querySelector("#tab").append(panel.element);
    })()`);

    const frame = page.locator("iframe.file-page").nth(1);
    await frame.waitFor();
    expect((await frame.getAttribute("sandbox")).split(" ")).not.toContain("allow-same-origin");
    await page.waitForFunction(() => ["css", "image", "secret", "module", "data", "source", "otherTab", "otherPath", "outsideFetch", "plainHttpImage", "refused"].every(k => k in window.messages), null, { timeout: 10000 });
    const messages = await page.evaluate(() => window.messages);
    expect(messages).toEqual({
      script: "ran",
      // Its own folder's stylesheet and image load, and so does a module chart with its sibling import...
      css: "rgb(1, 2, 3)",
      image: 7,
      module: 3,
      // ...but the page reads no data: not another file, not its own data file, not the window.
      parent: "blocked",
      secret: "blocked",
      data: "blocked",
      // Nor another tab's folder, though it is open right now.
      otherTab: "blocked",
      otherPath: "blocked",
      // Nor the source of the scripts in its own folder, which the protocol alone would answer (WebKit sends no
      // Sec-Fetch-Dest): the page's policy allows no fetch at all.
      source: "blocked",
      // And nothing leaves for a server: no fetch, beacon, plain-http image or posted form.
      outsideFetch: "blocked",
      plainHttpImage: "blocked",
      refused: expect.arrayContaining([
        `connect-src ${OUTSIDE}fetch`,
        `connect-src ${OUTSIDE}beacon`,
        `form-action ${OUTSIDE}form`,
        "img-src http://local-service.example/pixel.svg",
      ]),
    });
    expect(arrived).toEqual([]);

    // The page tried to navigate its frame to the app's own origin; the window's frame-src refuses it.
    await page.waitForTimeout(500);
    const appFrames = page.frames().filter(f => f !== page.mainFrame() && f.url().startsWith(appOrigin));
    expect(appFrames).toEqual([]);
    // Nothing else the app itself did tripped the policy.
    const violations = await page.evaluate(() => window.violations);
    expect(violations.filter(v => !v.startsWith("frame-src " + appOrigin))).toEqual([]);

    // Closing the tab gives its own grant back; the other tab keeps its own.
    const siteId = [...open].find(([, folder]) => folder === "/fixture/site")[0];
    expect(siteId).toMatch(/^[0-9a-f]{32}$/);
    expect(await frame.getAttribute("src")).toBe(`http://preview.localhost/${siteId}/index.html`);
    await page.evaluate(() => window.panel.dispose());
    await expect.poll(() => open.size).toBe(1);
    expect(await page.evaluate(() => calls.map(([cmd, args]) => [cmd, args.kind ?? args.id]))).toEqual([
      ["preview_allow", "page"],
      ["preview_allow", "page"],
      ["preview_release", siteId],
    ]);
    expect(answer(`http://preview.localhost/${siteId}/style.css`, {}).status).toBe(403);
    await page.evaluate(() => window.other.dispose());
    await expect.poll(() => open.size).toBe(0);
  } finally {
    await browser.close();
    await server.close();
  }
}, 30000);

it.skipIf(!connector)("a closed file tab ignores late data and a text preview asks for just one byte beyond the displayed prefix", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await createServer({
    configFile: false,
    optimizeDeps: { entries: ["src/preview.ts"] },
    server: { host: "127.0.0.1", port: 0, hmr: false },
    logLevel: "error",
  });
  try {
    await server.listen();
    const page = await browser.newPage();
    await page.route("**/preview-reads", route => route.fulfill({
      contentType: "text/html",
      headers: cspHeader ? { "Content-Security-Policy": cspHeader } : {},
      body: "<title>Shifu</title><body></body>",
    }));
    await page.goto(server.resolvedUrls.local[0] + "preview-reads");
    const observed = await page.evaluate(String.raw`(async () => {
      const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
      const { setChinese } = await import("/src/i18n.ts");
      const { FilePanel } = await import("/src/preview.ts");
      setChinese(false);
      const requests = [], queue = [], urls = new Map();
      const create = URL.createObjectURL.bind(URL), revoke = URL.revokeObjectURL.bind(URL);
      URL.createObjectURL = blob => {
        const url = create(blob);
        urls.set(url, blob.size);
        return url;
      };
      URL.revokeObjectURL = url => { urls.delete(url); revoke(url); };
      mockIPC((cmd, args) => {
        if (cmd === "docx_preview") return new Promise(resolve => queue.push(() => resolve("<p>Report</p>")));
        if (cmd !== "file_read") throw Error(cmd);
        requests.push(args.limit ?? null);
        return new Promise(resolve => queue.push(bytes => resolve(bytes.slice(0, args.limit ?? bytes.byteLength))));
      });
      const open = path => {
        const panel = new FilePanel();
        panel.init({ params: { path } });
        document.body.append(panel.element);
        return panel;
      };
      const close = panel => { panel.dispose(); panel.element.remove(); };
      const finish = async bytes => {
        queue.shift()(bytes);
        await new Promise(resolve => setTimeout(resolve, 0));
      };
      const shown = open("/fixture/shown.svg");
      await finish(new TextEncoder().encode('<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"/>').buffer);
      const before = urls.size;
      close(shown);
      const after = urls.size;
      for (const path of ["/fixture/picture.PNG", "/fixture/report.pdf"]) {
        const late = open(path);
        close(late);
        await finish(new ArrayBuffer(1024 * 1024));
      }
      const word = open("/fixture/report.docx");
      close(word);
      await finish();
      const text = open("/fixture/readme.md");
      await finish(new TextEncoder().encode("a".repeat(2 * 1024 * 1024 + 8)).buffer);
      const truncated = text.element.textContent.includes("the rest is not shown");
      const editable = !!text.element.querySelector("textarea");
      close(text);
      return { before, after, retained: urls.size, lateWord: !!word.element.querySelector("article"),
        requests, truncated, editable };
    })()`);
    expect(observed).toEqual({ before: 1, after: 0, retained: 0, lateWord: false,
      requests: [null, null, null, 2 * 1024 * 1024 + 1], truncated: true, editable: false });
  } finally {
    await browser.close();
    await server.close();
  }
}, 30000);

it.skipIf(!connector)("a Markdown preview asks for nothing before it knows where an image leads, shows files named with a percent sign, takes no other host's address for a local file, and reloads once however fast Reload is clicked", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await createServer({
    configFile: false,
    optimizeDeps: { entries: ["src/preview.ts"] },
    server: { host: "127.0.0.1", port: 0, hmr: false },
    logLevel: "error",
  });
  try {
    await server.listen();
    const app = server.resolvedUrls.local[0];
    const page = await browser.newPage();
    await page.route("**/markdown-test", route => route.fulfill({
      contentType: "text/html",
      headers: cspHeader ? { "Content-Security-Policy": cspHeader } : {},
      body: `<title>Shifu</title><div id="tab"></div>`,
    }));
    const picture = { contentType: "image/svg+xml", body: files["/fixture/site/pic.svg"].body };
    await page.route("http://preview.localhost/**", route => route.fulfill(picture));
    await page.route("https://outside.example/**", route => route.fulfill(picture));
    // Every address the window asks for, to see that no image is looked for beside the app's own page.
    const asked = [];
    page.on("request", request => asked.push(request.url()));
    page.on("dialog", dialog => dialog.accept());
    await page.goto(app + "markdown-test");
    await page.evaluate(String.raw`(async () => {
      const { mockIPC, mockConvertFileSrc } = await import("/node_modules/@tauri-apps/api/mocks.js");
      const { setChinese } = await import("/src/i18n.ts");
      setChinese(false);
      const text = [
        "# Report",
        "![beside](shot.png)",
        "![stray percent](100%_report.png)",
        "![not an escape](<50%af.png>)",
        "![another host](//outside.example/etc/hosts.png)",
        "![on the web](https://outside.example/web.png)",
        "[notes](<50%af notes.md>) [elsewhere](//outside.example/notes.md)",
      ].join("\n\n");
      window.calls = [];
      window.reads = 0;
      mockIPC(async (cmd, args) => {
        calls.push([cmd, args.path ?? args.id]);
        if (cmd === "file_read") {
          const turn = ++window.reads;
          // Slow enough for a second click to land while the first read is still out.
          await new Promise(resolve => setTimeout(resolve, 150));
          return new TextEncoder().encode(text + "\n\nread " + turn).buffer;
        }
        if (cmd === "preview_allow") return { id: String(calls.length).padStart(32, "0"), name: args.path.split("/").pop() };
        if (cmd === "preview_release") return null;
        throw new Error("unexpected " + cmd);
      });
      mockConvertFileSrc("windows");
      const { FilePanel, setFileOpener } = await import("/src/preview.ts");
      window.opened = [];
      setFileOpener((path) => opened.push(path));
      const panel = window.panel = new FilePanel();
      panel.init({ params: { path: "/fixture/my notes/report.md" } });
      document.querySelector("#tab").append(panel.element);
    })()`);

    const images = page.locator(".file-markdown img");
    await expect.poll(() => images.count()).toBe(5);
    const shown = name => page.locator(`.file-markdown img[alt="${name}"]`);
    // Each local image is opened by the path it really has, percent sign and all, and then shown.
    await expect.poll(() => page.evaluate(() => calls.filter(([cmd]) => cmd === "preview_allow").map(([, path]) => path))).toEqual([
      "/fixture/my notes/shot.png",
      "/fixture/my notes/100%_report.png",
      "/fixture/my notes/50%af.png",
    ]);
    await expect.poll(() => shown("not an escape").evaluate(img => img.complete && img.naturalWidth)).toBe(7);
    expect(await shown("not an escape").getAttribute("src")).toMatch(/^http:\/\/preview\.localhost\/\d{32}\/50%25af\.png$/);
    await expect.poll(() => shown("stray percent").evaluate(img => img.complete && img.naturalWidth)).toBe(7);
    await expect.poll(() => shown("on the web").evaluate(img => img.complete && img.naturalWidth)).toBe(7);
    // "//outside.example/etc/hosts.png" is neither /etc/hosts.png on this Mac nor fetched: the image stays empty.
    expect(await shown("another host").getAttribute("src")).toBeNull();
    // A link to a file with a percent sign opens that file; one on another host opens nothing.
    await page.locator(".file-markdown a", { hasText: "notes" }).first().click();
    await page.locator(".file-markdown a", { hasText: "elsewhere" }).click();
    expect(await page.evaluate(() => opened)).toEqual(["/fixture/my notes/50%af notes.md"]);
    // Nothing was looked for beside the app's own page, and nothing on the other host but the web image.
    const appOrigin = new URL(app).origin;
    expect(asked.filter(url => url.startsWith(appOrigin) && /\.png/.test(url))).toEqual([]);
    expect(asked.filter(url => url.startsWith("https://outside.example/"))).toEqual(["https://outside.example/web.png"]);

    // An unsaved edit brings up Reload; two clicks before the first read returns still leave one preview and one editor.
    await page.evaluate(() => {
      const editor = document.querySelector("textarea.file-editor");
      editor.value += "\nedited";
      editor.dispatchEvent(new Event("input"));
    });
    const reload = page.getByRole("button", { name: "Reload" });
    await reload.waitFor();
    await page.evaluate(() => {
      const reload = [...document.querySelectorAll(".file-head button")].find(b => b.textContent === "Reload");
      reload.click();
      reload.click();
    });
    await expect.poll(() => page.evaluate(() => window.reads)).toBe(3);
    await expect.poll(() => page.locator(".file-markdown").count()).toBe(1);
    await page.waitForTimeout(400);
    expect(await page.locator(".file-markdown").count()).toBe(1);
    expect(await page.locator("textarea.file-editor").count()).toBe(1);
    // What stays is the last read, with the edit gone.
    expect(await page.locator(".file-markdown").textContent()).toContain("read 3");
    expect(await page.locator("textarea.file-editor").inputValue()).not.toContain("edited");
  } finally {
    await browser.close();
    await server.close();
  }
}, 30000);

it.skipIf(!connector)("a Markdown preview says how many local images the limit on open previews left out, and nothing about images refused for another reason", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await createServer({
    configFile: false,
    optimizeDeps: { entries: ["src/preview.ts"] },
    server: { host: "127.0.0.1", port: 0, hmr: false },
    logLevel: "error",
  });
  try {
    await server.listen();
    const app = server.resolvedUrls.local[0];
    const page = await browser.newPage();
    await page.route("**/markdown-limit-test", route => route.fulfill({
      contentType: "text/html",
      headers: cspHeader ? { "Content-Security-Policy": cspHeader } : {},
      body: `<title>Shifu</title><div id="english"></div><div id="chinese"></div>`,
    }));
    await page.route("http://preview.localhost/**", route => route.fulfill({ contentType: "image/svg+xml", body: files["/fixture/site/pic.svg"].body }));
    await page.goto(app + "markdown-limit-test");
    await page.evaluate(String.raw`(async () => {
      const { mockIPC, mockConvertFileSrc } = await import("/node_modules/@tauri-apps/api/mocks.js");
      const { setChinese } = await import("/src/i18n.ts");
      // Room for two previews, as preview.rs has room for MAX_GRANTS: what it answers past that, and for a file
      // it will not open.
      const LIMIT = 2;
      window.held = 0;
      window.documents = {
        "/fixture/all-shown.md": ["![a](a.png)", "![b](b.png)"],
        "/fixture/report.md": ["# Report", "![a](a.png)", "![b](b.png)", "![missing](missing.png)", "![c](c.png)", "![d](d.png)", "![e](e.png)"],
        "/fixture/one-over.md": ["![a](a.png)", "![b](b.png)", "![c](c.png)"],
      };
      mockIPC(async (cmd, args) => {
        if (cmd === "file_read") return new TextEncoder().encode(documents[args.path].join("\n\n")).buffer;
        if (cmd === "preview_release") { window.held -= 1; return null; }
        if (cmd !== "preview_allow") throw new Error("unexpected " + cmd);
        if (args.path.endsWith("missing.png")) throw { message: "No such file", full: false };
        if (window.held >= LIMIT) throw { message: "Too many previews are open at once (limit 2). Close some file tabs first", full: true };
        window.held += 1;
        return { id: String(window.held).padStart(32, "0"), name: args.path.split("/").pop() };
      });
      mockConvertFileSrc("windows");
      const { FilePanel } = await import("/src/preview.ts");
      window.show = (path, into, chinese) => {
        setChinese(chinese);
        const panel = new FilePanel();
        panel.init({ params: { path } });
        document.querySelector(into).replaceChildren(panel.element);
        return panel;
      };
    })()`);
    const settled = into => expect.poll(() => page.locator(`${into} .file-markdown img`).evaluateAll(all => all.length && all.filter(img => img.complete && img.naturalWidth === 7).length));
    const notes = into => page.locator(`${into} .file-markdown .file-images-note`);

    // Within the limit: every image shows and the preview says nothing.
    await page.evaluate(() => { window.panel = show("/fixture/all-shown.md", "#english", false); });
    await settled("#english").toBe(2);
    await page.waitForTimeout(200);
    expect(await notes("#english").count()).toBe(0);
    await page.evaluate(() => panel.dispose());
    await expect.poll(() => page.evaluate(() => window.held)).toBe(0);

    // Two shown, one that is not there, three past the limit: one note, counting the three.
    await page.evaluate(() => { window.panel = show("/fixture/report.md", "#english", false); });
    await settled("#english").toBe(2);
    await expect.poll(() => notes("#english").allTextContents()).toEqual([
      "3 local images were not loaded: too many previews are open at once. Close some other file tabs, then close this tab and open the file again.",
    ]);
    // Above the document, small, and not where an image would be.
    expect(await page.locator("#english .file-markdown > :first-child").getAttribute("class")).toBe("file-note file-images-note");
    await page.evaluate(() => panel.dispose());
    await expect.poll(() => page.evaluate(() => window.held)).toBe(0);

    await page.evaluate(() => { window.panel = show("/fixture/one-over.md", "#english", false); });
    await expect.poll(() => notes("#english").allTextContents()).toEqual([
      "1 local image was not loaded: too many previews are open at once. Close some other file tabs, then close this tab and open the file again.",
    ]);
    await page.evaluate(() => panel.dispose());
    await expect.poll(() => page.evaluate(() => window.held)).toBe(0);

    await page.evaluate(() => { window.panel = show("/fixture/report.md", "#chinese", true); });
    await expect.poll(() => notes("#chinese").allTextContents()).toEqual([
      "有 3 张本地图片没有加载：同时打开的预览已到上限。先关掉一些别的文件标签页，再关掉这个标签页、重新打开这个文件。",
    ]);
  } finally {
    await browser.close();
    await server.close();
  }
}, 30000);

it.skipIf(!connector)("the pairing QR code is shown as an image, so markup in it never runs in the app", async () => {
  const browser = await createRequire(import.meta.url)(connector).connect();
  const server = await createServer({
    configFile: false,
    optimizeDeps: { entries: ["src/remote.ts"] },
    // The remote controller (terminal, WASM crypto) plays no part in the host settings; this job has no WASM build.
    plugins: [{
      name: "stub-remote-controller",
      enforce: "pre",
      resolveId: id => (id === "./remotecontrol" ? "\0remotecontrol" : null),
      load: id => (id === "\0remotecontrol" ? "export function showRemoteController() {}" : null),
    }],
    server: { host: "127.0.0.1", port: 0, hmr: false },
    logLevel: "error",
  });
  try {
    await server.listen();
    const page = await browser.newPage();
    await page.route("**/qr-test", route => route.fulfill({ contentType: "text/html", body: "<main></main>" }));
    await page.goto(server.resolvedUrls.local[0] + "qr-test");
    await page.evaluate(`(async () => {
      const { mockIPC } = await import("/node_modules/@tauri-apps/api/mocks.js");
      const status = { available: true, running: true, managed: true, compatible: true, autostart: false, port: 1,
        relay: "https://relay.example", host: "h", status: { state: "online", error: null }, devices: [], pending: [] };
      mockIPC((cmd) => {
        if (cmd === "remote_status") return status;
        if (cmd === "remote_pair") return { url: "https://relay.example/#pair=x", expires: Date.now() / 1000 + 600,
          svg: '<svg xmlns="http://www.w3.org/2000/svg" width="21" height="21"><rect width="21" height="21"/><image href="x" onerror="window.pwned = true"/></svg>' };
        throw new Error("unexpected " + cmd);
      });
      const { RemoteButton } = await import("/src/remote.ts");
      const button = new RemoteButton();
      document.querySelector("main").append(button.element);
      button.showHostSettings();
    })()`);
    const pair = page.getByRole("button", { name: "配对设备" });
    await expect.poll(() => pair.isDisabled()).toBe(false);
    await pair.click();
    const code = page.locator(".remote-qr img");
    await code.waitFor({ timeout: 5000 });
    expect(await code.getAttribute("src")).toMatch(/^blob:/);
    await expect.poll(() => code.evaluate(img => img.complete && img.naturalWidth)).toBe(21);
    expect(await page.locator(".remote-qr svg").count()).toBe(0);
    await page.waitForTimeout(200);
    expect(await page.evaluate(() => window.pwned)).toBeUndefined();
  } finally {
    await browser.close();
    await server.close();
  }
}, 30000);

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
      expect(layout).toMatchObject({ groups: 2, sameGroup: false });
      expect(layout.width).toBeGreaterThanOrEqual(420);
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

// #335. Codex takes the mouse (press, drag and motion reports), draws a local Markdown link as its underlined title
// alone, and opens the file in its own reader on a click. Shifu claims that click only once it knows the title is a
// file link, which it learns by asking the backend. A press on underlined Codex text that xterm has no link for
// waits for that answer, for a limited time; these scenes are what the wait must and must not do.
async function codexScene(run) {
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
    await page.route("**/markdown-link-test", route => route.fulfill({
      contentType: "text/html",
      body: '<div id="dock" style="width:900px;height:500px"></div>',
    }));
    await page.goto(server.resolvedUrls.local[0] + "markdown-link-test");
    await page.evaluate(String.raw`(async () => {
      await import("/node_modules/dockview/dist/styles/dockview.css");
      await import("/node_modules/@xterm/xterm/css/xterm.css");
      await import("/src/style.css");
      const { mockIPC, mockConvertFileSrc } = await import("/node_modules/@tauri-apps/api/mocks.js");
      const { setChinese } = await import("/src/i18n.ts");
      setChinese(false);
      // As in the report: [直接读全文](</tmp/中文目录/主稿-v4.md>), shown as the underlined title with no destination.
      const label = "直接读全文";
      const path = "/tmp/中文目录/主稿-v4.md";
      const png = "/tmp/test-pattern.png";
      const longLabel = "主稿第四版：直接读全文";
      // What the program is told: presses (M) and releases (m) with their row, and keys; the mouse merely moving is
      // left out. How long reading the transcript takes: longer than a quick click, or (hang) for ever.
      window.reports = [];
      window.lookup = { delay: 150, hang: false };
      mockIPC(async (cmd, args) => {
        if (cmd === "codex_file_link_labels") {
          if (window.lookup.hang) await new Promise(() => {});
          await new Promise(resolve => setTimeout(resolve, window.lookup.delay));
          return [{ label, target: path }, { label: longLabel, target: path }, { label: "PNG preview", target: png }];
        }
        if (cmd === "paths_resolve") return args.paths.map(p => (p === path || p === png) ? { path: p, is_dir: false } : null);
        if (cmd === "file_read" && args.path === png) return (await fetch("/src-tauri/icons/128x128.png")).arrayBuffer();
        if (cmd === "file_read") return new TextEncoder().encode("# 主稿\n\n## 第一节\n\n正文").buffer;
        if (cmd === "preview_allow") return { id: "0".repeat(32), name: "主稿-v4.md" };
        if (cmd === "term_attach") return 1;
        if (cmd === "term_shift_enter") window.reports.push("shift-enter");
        if (cmd === "pty_write") {
          const m = /^\x1b\[<(\d+);\d+;(\d+)([Mm])$/.exec(args.data);
          if (!m) window.reports.push(args.data);
          else if (!(m[1] & 32)) window.reports.push(m[3] + m[2]);
        }
        return null;
      }, { shouldMockEvents: true });
      mockConvertFileSrc("windows");
      const { setAgents } = await import("/src/store.ts");
      const { Workspace } = await import("/src/workspace.ts");
      window.setAgent = (more) => setAgents([{ name: "demo", kind: "codex", session_id: "fixture", cwd: "/tmp", status: "idle", ...more }]);
      window.setAgent({});
      const ws = new Workspace(document.querySelector("#dock"), { activeChanged() {} });
      ws.open("demo");
      const chat = ws.api.getPanel("demo");
      window.chatLayout = () => ({
        width: chat.group.width, groups: ws.api.groups.length, panels: ws.api.panels.length,
        sameGroup: ws.api.activePanel.group.id === chat.group.id, active: ws.api.activePanel.id,
      });
      window.selectChat = () => ws.open("demo");
      // What a task switch does to the conversation's panel: off the page, its terminal kept for the way back.
      window.park = () => ws.api.removePanel(ws.api.getPanel("demo"));
      const term = window.term = chat.view.content.term;
      // The mouse modes Codex turns on, then a reply: the link (row 0), prose (row 2), a heading (row 4; underlined,
      // not a link).
      await new Promise(resolve => term.write("\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h• \x1b[4m" + label + "\x1b[0m\r\n\r\nprose\r\n\r\n\x1b[1;4mHeading\x1b[0m", resolve));
      window.drawPng = () => new Promise(resolve => term.write("\x1b[7;1H• \x1b[4mPNG preview\x1b[0m", resolve));
      window.drawSecondLink = () => new Promise(resolve => term.write("\x1b[7;1H• \x1b[4m" + label + "\x1b[0m", resolve));
      // A longer title that starts three characters before the pane's edge and carries on in the next row.
      window.drawWrappedLink = () => new Promise(resolve => term.write("\x1b[9;" + (term.cols - 5) + "H\x1b[4m" + longLabel + "\x1b[0m", resolve));
      window.cell = (column, row) => {
        const screen = document.querySelector(".xterm-screen").getBoundingClientRect();
        return { x: screen.left + (column + 0.5) * screen.width / term.cols, y: screen.top + (row + 0.5) * screen.height / term.rows };
      };
      // Every menu Shifu puts up, also one replaced at once by the next.
      window.menus = 0;
      new MutationObserver(changes => {
        for (const change of changes) for (const node of change.addedNodes) if (node.getAttribute?.("role") === "menu") window.menus++;
      }).observe(document.body, { childList: true });
    })()`);
    // The stylesheets and the terminal's fit arrive after the first paint; cells are measured once they have.
    const settled = () => page.evaluate(async () => {
      const box = () => JSON.stringify([document.querySelector(".xterm-screen").getBoundingClientRect(), window.term.cols]);
      for (let last = "", same = 0; same < 3; same = box() === last ? same + 1 : 0) {
        last = box();
        await new Promise(resolve => setTimeout(resolve, 100));
      }
    });
    await settled();
    const before = await page.evaluate(() => window.chatLayout());
    const move = async (column, row) => {
      const point = await page.evaluate(([column, row]) => window.cell(column, row), [column, row]);
      await page.mouse.move(point.x, point.y);
    };
    const click = async () => { await page.mouse.down(); await page.mouse.up(); };
    const view = page.getByRole("menuitem", { name: "View in Shifu" });
    await run({
      page, move, click, view, settled,
      reports: () => page.evaluate(() => window.reports),
      // The pointer comes from the prose onto a cell with no pause, as a tap or a scripted click does.
      arrive: async (column, row) => { await move(30, 2); await move(column, row); },
      // The conversation remains visible beside the article.
      shown: async () => {
        await view.click();
        await page.locator(".file-markdown:visible h1").waitFor();
        expect(await page.locator(".file-markdown:visible h2").textContent()).toBe("第一节");
        expect(await page.locator(".file-path:visible").textContent()).toBe("/tmp/中文目录/主稿-v4.md");
        const layout = await page.evaluate(() => window.chatLayout());
        expect(layout).toMatchObject({ groups: 2, panels: 2, sameGroup: false });
        expect(layout.width).toBeGreaterThanOrEqual(420);
        expect(layout.width).toBeLessThan(before.width);
      },
    });
  } finally {
    await browser.close();
    await server.close();
  }
}

it.skipIf(!connector)("a click on a Codex Markdown title that comes before Shifu has looked the link up opens Shifu's file tab, also for a title wrapped at the pane's edge", () => codexScene(async ({ page, arrive, click, shown, reports }) => {
  await arrive(6, 0);
  await click();
  await shown();
  // A title cut by the pane's edge is still one link; here the click is on the part in the second row.
  await page.evaluate(() => window.selectChat());
  await page.evaluate(() => window.drawWrappedLink());
  await arrive(4, 9);
  await click();
  await shown();
  expect(await reports()).toEqual([]);
}), 30000);

it.skipIf(!connector)("a PNG chat link renders the image while its conversation stays visible", () => codexScene(async ({ page, arrive, click, view, reports }) => {
  await page.evaluate(() => window.drawPng());
  await arrive(5, 6);
  await click();
  await view.click();
  const image = page.locator(".file-image:visible");
  await image.waitFor();
  expect(await image.evaluate(async img => {
    await img.decode();
    return [img.naturalWidth, img.naturalHeight];
  })).toEqual([128, 128]);
  const chat = await page.locator(".xterm-screen:visible").boundingBox();
  const picture = await image.boundingBox();
  expect(chat.width).toBeGreaterThan(0);
  expect(chat.x + chat.width).toBeLessThanOrEqual(picture.x + 1);
  expect(await reports()).toEqual([]);
}), 30000);

it.skipIf(!connector)("back from the file tab, a click on the same cell of the Codex title opens the same tab again", () => codexScene(async ({ page, move, click, shown, reports }) => {
  // A patient first click, which xterm's own link handling takes.
  await move(6, 0);
  await page.locator(".xterm-cursor-pointer").waitFor();
  await click();
  await shown();
  // The pointer returns to the cell it left, which xterm does not ask about again, however long it stays.
  await page.evaluate(() => window.selectChat());
  await move(6, 0);
  await page.waitForTimeout(600);
  await click();
  await shown();
  expect(await reports()).toEqual([]);
}), 30000);

it.skipIf(!connector)("a click on a Codex title drawn on the row the pointer was already resting in opens Shifu's file tab", () => codexScene(async ({ page, move, click, shown, reports }) => {
  // A reply arriving, or the wheel scrolling it there: xterm keeps the answer it got for the row while it was
  // empty, however long the pointer then stays on the title.
  await move(40, 6);
  await page.waitForTimeout(700);
  await page.evaluate(() => window.drawSecondLink());
  await move(7, 6); // the right half of 读
  await page.waitForTimeout(600);
  await click();
  await shown();
  expect(await reports()).toEqual([]);
}), 30000);

it.skipIf(!connector)("a click on a Codex title as the reply ends, when the conversation's state changes during the lookup, still opens Shifu's menu", () => codexScene(async ({ page, arrive, click, shown, reports }) => {
  await page.evaluate(() => { window.lookup.delay = 80; });
  await arrive(6, 0);
  await click();
  await page.evaluate(() => window.setAgent({ last_message: "done", status_since: 5 }));
  await shown();
  expect(await reports()).toEqual([]);
}), 30000);

it.skipIf(!connector)("a double click on a Codex title before the lookup answers opens one menu and sends the program nothing", () => codexScene(async ({ page, arrive, view, reports }) => {
  await arrive(6, 0);
  await page.mouse.down();
  await page.mouse.up();
  await page.mouse.down({ clickCount: 2 });
  await page.mouse.up({ clickCount: 2 });
  await view.waitFor();
  await page.waitForTimeout(500);
  expect(await page.evaluate(() => window.menus)).toBe(1);
  expect(await view.count()).toBe(1);
  expect(await reports()).toEqual([]);
}), 30000);

it.skipIf(!connector)("underlined Codex text that is no file link gets its click, once, and no menu", () => codexScene(async ({ page, arrive, click, view, reports }) => {
  await arrive(3, 4);
  await click();
  await expect.poll(reports).toEqual(["M5", "m5"]);
  await page.waitForTimeout(500);
  expect(await view.count()).toBe(0);
  expect(await reports()).toEqual(["M5", "m5"]);
}), 30000);

it.skipIf(!connector)("when the lookup never answers, each click on underlined Codex text still reaches the program once, after a short wait", () => codexScene(async ({ page, arrive, move, click, reports }) => {
  await page.evaluate(() => { window.lookup.hang = true; });
  await arrive(3, 4);
  await click();
  // Held for the limit (300 ms), not for good.
  await page.waitForTimeout(100);
  expect(await reports()).toEqual([]);
  await expect.poll(reports, { timeout: 2000 }).toEqual(["M5", "m5"]);
  await click();
  await expect.poll(reports, { timeout: 2000 }).toEqual(["M5", "m5", "M5", "m5"]);
  // Plain text is not held at all.
  await move(2, 2);
  await click();
  await expect.poll(reports, { timeout: 2000 }).toEqual(["M5", "m5", "M5", "m5", "M3", "m3"]);
  await page.waitForTimeout(500);
  expect(await reports()).toEqual(["M5", "m5", "M5", "m5", "M3", "m3"]);
}), 30000);

for (const hang of [false, true]) {
  it.skipIf(!connector)(`a second press on underlined Codex text while the first still waits (${hang ? "no answer" : "slow answer"}) is released when the hand releases it, each press and release reported once and in order`, () => codexScene(async ({ page, arrive, reports }) => {
    await page.evaluate(hang => { window.lookup.hang = hang; window.lookup.delay = 250; }, hang);
    await arrive(3, 4);
    await page.mouse.down();
    await page.mouse.up();
    await page.waitForTimeout(150);
    await page.mouse.down();
    // The button is still down: the program has the first click and the second press, and no second release.
    await page.waitForTimeout(700);
    expect(await reports()).toEqual(["M5", "m5", "M5"]);
    await page.mouse.up();
    await expect.poll(reports, { timeout: 2000 }).toEqual(["M5", "m5", "M5", "m5"]);
    await page.waitForTimeout(400);
    expect(await reports()).toEqual(["M5", "m5", "M5", "m5"]);
  }), 30000);
}

it.skipIf(!connector)("a click elsewhere and a typed key do not overtake a press on underlined Codex text that is still waiting", () => codexScene(async ({ page, arrive, move, click, reports }) => {
  await arrive(3, 4);
  await click();
  await move(2, 2);
  await click();
  await page.keyboard.type("x");
  await expect.poll(reports, { timeout: 2000 }).toEqual(["M5", "m5", "M3", "m3", "x"]);
  await page.waitForTimeout(500);
  expect(await reports()).toEqual(["M5", "m5", "M3", "m3", "x"]);
  // A key alone sends the waiting click on first, too.
  await page.evaluate(() => { window.reports.length = 0; });
  await arrive(3, 4);
  await click();
  await page.keyboard.type("y");
  await expect.poll(reports, { timeout: 2000 }).toEqual(["M5", "m5", "y"]);
}), 30000);

for (const released of [false, true]) {
  it.skipIf(!connector)(`a press on underlined Codex text still waiting${released ? ", with its release," : ""} when the conversation's panel leaves the page is dropped, and the panel works as before when it comes back`, () => codexScene(async ({ page, arrive, click, view, settled, reports }) => {
    await page.evaluate(() => { window.lookup.hang = true; });
    await arrive(3, 4);
    await page.mouse.down();
    if (released) await page.mouse.up();
    await page.evaluate(() => window.park());
    // Past the limit, and past the hand's release: nothing is written to the pane, least of all a report with no
    // coordinates.
    await page.waitForTimeout(600);
    expect(await reports()).toEqual([]);
    if (!released) await page.mouse.up();
    await page.waitForTimeout(400);
    expect(await reports()).toEqual([]);
    // The same terminal, taken back for the conversation. Its next reply is looked up afresh (the unanswered
    // lookup is shared by every question about the reply it was for).
    await page.evaluate(() => { window.lookup.hang = false; window.setAgent({ status_since: 5 }); window.selectChat(); });
    await settled();
    expect(await page.evaluate(() => window.term.element.isConnected)).toBe(true);
    await arrive(3, 4);
    await click();
    await expect.poll(reports, { timeout: 2000 }).toEqual(["M5", "m5"]);
    await arrive(6, 0);
    await click();
    await view.waitFor();
    await page.waitForTimeout(400);
    expect(await reports()).toEqual(["M5", "m5"]);
  }), 30000);
}

it.skipIf(!connector)("Shift+Enter does not overtake a press on underlined Codex text that is still waiting", () => codexScene(async ({ page, arrive, click, reports }) => {
  await page.evaluate(() => { window.lookup.hang = true; });
  await arrive(3, 4);
  await click();
  await page.keyboard.press("Shift+Enter");
  await expect.poll(reports, { timeout: 2000 }).toEqual(["M5", "m5", "shift-enter"]);
  await page.waitForTimeout(500);
  expect(await reports()).toEqual(["M5", "m5", "shift-enter"]);
}), 30000);

it.skipIf(!connector)("a press on a Codex title whose release never arrives stops waiting when the mouse next moves with no button down", () => codexScene(async ({ page, arrive, move, click, view, reports }) => {
  // Releases are kept from everything that listens after this, until `heard` is called. Then, what the
  // conversation's terminal listens for on the document, counted from here on.
  await page.evaluate(() => {
    const add = document.addEventListener.bind(document);
    const remove = document.removeEventListener.bind(document);
    const swallow = (e) => e.stopImmediatePropagation();
    add("mouseup", swallow, true);
    window.heard = () => remove("mouseup", swallow, true);
    window.listening = 0;
    document.addEventListener = (type, ...rest) => { if (type === "mouseup" || type === "mousemove") window.listening++; return add(type, ...rest); };
    document.removeEventListener = (type, ...rest) => { if (type === "mouseup" || type === "mousemove") window.listening--; return remove(type, ...rest); };
  });
  await arrive(6, 0);
  await page.mouse.down();
  // The answer comes (a file link) while the button is down; then the release is lost.
  await page.waitForTimeout(500);
  await page.mouse.up();
  await page.evaluate(() => window.heard());
  expect(await page.evaluate(() => window.listening)).toBeGreaterThan(0);
  await move(7, 0);
  await expect.poll(() => page.evaluate(() => window.listening)).toBe(0);
  expect(await view.count()).toBe(0);
  // The next click on the title is a click of its own.
  await move(6, 0);
  await click();
  await view.waitFor();
  expect(await page.evaluate(() => window.menus)).toBe(1);
  expect(await reports()).toEqual([]);
}), 30000);
