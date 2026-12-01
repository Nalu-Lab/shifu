import { describe, expect, it } from "vitest";
import confText from "../src-tauri/tauri.conf.json?raw";
import { PAGE_SANDBOX, assetUrl, fileGrant, markdownImageAllowed, pageGrant, svgImageUrl } from "./untrusted";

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

  it("open their own folder to the asset protocol; media and images only the one file", () => {
    expect(pageGrant("/Users/me/site/index.html")).toEqual({ path: "/Users/me/site/index.html", folder: true });
    expect(fileGrant("/Users/me/clip.mp4")).toEqual({ path: "/Users/me/clip.mp4", folder: false });
  });

  it("keep folders as real URL segments so relative links resolve beside the page", () => {
    expect(assetUrl("asset://localhost/", "/Users/me/my site/index.html")).toBe("asset://localhost/%2FUsers/me/my%20site/index.html");
    expect(new URL("style.css", assetUrl("asset://localhost/", "/Users/me/site/index.html")).href).toBe("asset://localhost/%2FUsers/me/site/style.css");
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
  it("serves nothing over the asset protocol until a preview opens it, and never dot-files by wildcard", () => {
    expect(security.assetProtocol.enable).toBe(true);
    expect(security.assetProtocol.scope.allow).toEqual([]);
    expect(security.assetProtocol.scope.requireLiteralLeadingDot).toBe(true);
  });

  it("has a real content security policy", () => {
    expect(security.csp).toBeTypeOf("object");
    expect(security.dangerousDisableAssetCspModification).toBeUndefined();
    expect(sources("default-src")).toEqual(["'self'"]);
    // Only the app's own scripts; WASM for the remote channel's crypto.
    expect(sources("script-src")).toEqual(["'self'", "'wasm-unsafe-eval'"]);
    // IPC, plus the remote relay's WebSocket.
    expect(sources("connect-src")).toEqual(expect.arrayContaining(["ipc:", "http://ipc.localhost", "wss:"]));
    expect(sources("media-src")).toEqual(expect.arrayContaining(["asset:", "http://asset.localhost"]));
    expect(sources("img-src")).toEqual(expect.arrayContaining(["'self'", "data:", "blob:", "asset:", "http://asset.localhost"]));
    expect(sources("form-action")).toEqual(["'none'"]);
  });

  it("lets frames show previews but never load the app's own pages", () => {
    const frames = sources("frame-src");
    expect(frames).toEqual(expect.arrayContaining(["asset:", "http://asset.localhost", "blob:"]));
    expect(frames).not.toContain("'self'");
    expect(frames).not.toContain("tauri:");
    expect(frames).not.toContain("*");
  });
});
