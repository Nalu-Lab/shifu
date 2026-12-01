import { describe, expect, it } from "vitest";
import confText from "../src-tauri/tauri.conf.json?raw";
import { PAGE_SANDBOX, TabGrants, markdownImageAllowed, previewUrl, svgImageUrl, type Grant, type PreviewKind } from "./untrusted";

const conf = JSON.parse(confText);
const security = conf.app.security;
const sources = (directive: string): string[] => security.csp[directive]?.split(/\s+/) ?? [];

describe("previewed web pages", () => {
  it("run scripts without an origin, so they cannot read other files or reach the app", () => {
    expect(PAGE_SANDBOX).toContain("allow-scripts");
    expect(PAGE_SANDBOX).not.toContain("allow-same-origin");
    expect(PAGE_SANDBOX).not.toContain("allow-top-navigation");
    expect(PAGE_SANDBOX).not.toContain("allow-popups-to-escape-sandbox");
  });

  it("are opened once per tab and given back when the tab closes, even if the answer comes later", async () => {
    const log: string[] = [];
    let answer!: () => void;
    const pending = new Promise<void>((resolve) => { answer = resolve; });
    const allow = async (path: string, kind: PreviewKind): Promise<Grant> => {
      log.push(`allow ${kind} ${path}`);
      if (kind === "media") await pending;
      if (path.endsWith("bad.png")) throw new Error("refused");
      return { id: `id-${path}`, name: path.split("/").pop()! };
    };
    const release = async (id: string) => { log.push(`release ${id}`); };
    const tab = new TabGrants(allow, release);
    expect(await tab.open("/site/index.html", "page")).toEqual({ id: "id-/site/index.html", name: "index.html" });
    await tab.open("/site/index.html", "page"); // redrawn: not asked again
    await tab.open("/notes/a.png", "image");
    await expect(tab.open("/notes/bad.png", "image")).rejects.toThrow("refused");
    const media = tab.open("/clip.mp4", "media");
    tab.close();
    answer();
    await expect(media).resolves.toEqual({ id: "id-/clip.mp4", name: "clip.mp4" });
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(log).toEqual([
      "allow page /site/index.html", "allow image /notes/a.png", "allow image /notes/bad.png", "allow media /clip.mp4",
      "release id-/site/index.html", "release id-/notes/a.png", "release id-/clip.mp4",
    ]);
    await expect(tab.open("/site/index.html", "page")).rejects.toThrow();
  });

  it("are addressed through their own grant, so relative links stay inside it", () => {
    const grant = { id: "0f1e2d3c4b5a69788796a5b4c3d2e1f0", name: "my report.html" };
    expect(previewUrl("preview://localhost/", grant)).toBe("preview://localhost/0f1e2d3c4b5a69788796a5b4c3d2e1f0/my%20report.html");
    expect(new URL("lib/chart.js", previewUrl("preview://localhost/", grant)).href).toBe("preview://localhost/0f1e2d3c4b5a69788796a5b4c3d2e1f0/lib/chart.js");
    // The URL carries no file system path at all.
    expect(previewUrl("http://preview.localhost/", grant)).not.toContain("Users");
  });
});

describe("Markdown images from disk", () => {
  it("only open image files, never keys or configs a document points at", () => {
    expect(markdownImageAllowed("/Users/me/notes/shot.PNG")).toBe(true);
    expect(markdownImageAllowed("/Users/me/notes/diagram.svg")).toBe(true);
    expect(markdownImageAllowed("/Users/me/.ssh/id_ed25519")).toBe(false);
    expect(markdownImageAllowed("/Users/me/project/.env")).toBe(false);
    expect(markdownImageAllowed("/Users/me/.png")).toBe(false);
  });
});

describe("pairing QR code", () => {
  it("becomes an image URL of type SVG instead of markup in the app's document", async () => {
    const url = svgImageUrl('<svg xmlns="http://www.w3.org/2000/svg"></svg>');
    expect(url.startsWith("blob:")).toBe(true);
    URL.revokeObjectURL(url);
  });
});

describe("tauri.conf.json", () => {
  it("has no asset protocol: previews go through preview: (preview.rs), which serves only what a tab opened", () => {
    expect(security.assetProtocol?.enable ?? false).toBe(false);
  });

  it("has a real content security policy", () => {
    expect(security.csp).toBeTypeOf("object");
    expect(security.dangerousDisableAssetCspModification).toBeUndefined();
    expect(sources("default-src")).toEqual(["'self'"]);
    // Only the app's own scripts; WASM for the remote channel's crypto.
    expect(sources("script-src")).toEqual(["'self'", "'wasm-unsafe-eval'"]);
    // IPC, plus the remote relay's WebSocket.
    expect(sources("connect-src")).toEqual(expect.arrayContaining(["ipc:", "http://ipc.localhost", "wss:"]));
    expect(sources("media-src")).toEqual(expect.arrayContaining(["preview:", "http://preview.localhost"]));
    expect(sources("img-src")).toEqual(expect.arrayContaining(["'self'", "data:", "blob:", "preview:", "http://preview.localhost"]));
    expect(JSON.stringify(security.csp)).not.toContain("asset");
    expect(sources("form-action")).toEqual(["'none'"]);
  });

  it("lets frames show previews but never load the app's own pages", () => {
    const frames = sources("frame-src");
    expect(frames).toEqual(expect.arrayContaining(["preview:", "http://preview.localhost", "blob:"]));
    expect(frames).not.toContain("'self'");
    expect(frames).not.toContain("tauri:");
    expect(frames).not.toContain("*");
  });
});
