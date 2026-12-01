/**
 * Showing content Shifu did not write (previewed files, a pairing QR code) without letting it reach anything else.
 *
 * A web page is untrusted: it runs its own scripts so charts and reports still work, but never with an origin of
 * its own. Without `allow-same-origin` the frame gets an opaque origin, so its scripts cannot read files over the
 * `preview:` protocol (preview.rs answers that origin only for the page's own .js/.mjs module scripts), cannot touch
 * the Shifu window or its storage, and a page it navigates to (even the app's own) stays opaque and out of reach
 * of the IPC.
 */
export const PAGE_SANDBOX = ["allow-scripts", "allow-forms", "allow-modals"] as const;

/** Image types a Markdown file may pull from disk. The backend checks again on the real target (preview.rs). */
const MARKDOWN_IMAGE = new Set(["png", "jpg", "jpeg", "gif", "webp", "svg", "avif", "bmp", "ico"]);

export function markdownImageAllowed(path: string): boolean {
  const name = path.split("/").pop() ?? "";
  const dot = name.lastIndexOf(".");
  return dot > 0 && MARKDOWN_IMAGE.has(name.slice(dot + 1).toLowerCase());
}

/** What a tab shows: a web page opens its folder, media and images just the one file (preview.rs decides). */
export type PreviewKind = "page" | "media" | "image";
/** The backend's answer to `preview_allow`, handed back unchanged to `preview_release`. */
export type Grant = { type: "file" | "folder"; path: string };

/**
 * The grants one tab holds. Each (path, kind) is asked for once however often the tab redraws, and all are given
 * back when the tab closes, also those still on their way. The backend counts holders, so another tab on the same
 * folder keeps it open.
 */
export class TabGrants {
  private readonly held = new Map<string, Promise<Grant>>();
  private closed = false;

  constructor(
    private readonly allow: (path: string, kind: PreviewKind) => Promise<Grant>,
    private readonly release: (grant: Grant) => Promise<void>,
  ) {}

  open(path: string, kind: PreviewKind): Promise<void> {
    if (this.closed) return Promise.reject(new Error("closed"));
    const key = `${kind}\n${path}`;
    let grant = this.held.get(key);
    if (!grant) {
      grant = this.allow(path, kind);
      this.held.set(key, grant);
      grant.catch(() => this.held.delete(key));
    }
    return grant.then(() => undefined);
  }

  close(): void {
    this.closed = true;
    for (const grant of this.held.values()) void grant.then((g) => this.release(g)).catch(() => {});
    this.held.clear();
  }
}

/**
 * `base` is `convertFileSrc("", "preview")`. convertFileSrc encodes every `/` as %2F, so the page's relative links
 * resolve to the protocol root. Keep the folders as real segments; only the leading slash stays encoded, since the
 * protocol strips one `/` before decoding.
 */
export function previewUrl(base: string, path: string): string {
  return base + "%2F" + path.replace(/^\/+/, "").split("/").map(encodeURIComponent).join("/");
}

/** An SVG from outside (the pairing QR code) as an `<img>` source: shown as a picture, never parsed into the app's DOM. */
export function svgImageUrl(svg: string): string {
  return URL.createObjectURL(new Blob([svg], { type: "image/svg+xml" }));
}
