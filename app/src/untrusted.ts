/**
 * Showing content Shifu did not write (previewed files, a pairing QR code) without letting it reach anything else.
 *
 * A web page is untrusted: it runs its own scripts so charts and reports still work, but never with an origin of
 * its own. Without `allow-same-origin` the frame gets an opaque origin, so its scripts cannot read other files over
 * the asset protocol (Tauri only answers the app window's origin), cannot touch the Shifu window or its storage,
 * and a page it navigates to (even the app's own) stays opaque and out of reach of the IPC.
 */
export const PAGE_SANDBOX = ["allow-scripts", "allow-forms", "allow-modals"] as const;

/** Image types a Markdown file may pull from disk; anything else (keys, configs) is never opened to the asset protocol. */
const MARKDOWN_IMAGE = new Set(["png", "jpg", "jpeg", "gif", "webp", "svg", "avif", "bmp", "ico"]);

export function markdownImageAllowed(path: string): boolean {
  const name = path.split("/").pop() ?? "";
  const dot = name.lastIndexOf(".");
  return dot > 0 && MARKDOWN_IMAGE.has(name.slice(dot + 1).toLowerCase());
}

/**
 * The asset protocol starts with nothing in scope; each preview opens only what it shows. A web page gets its own
 * folder (for its relative CSS, scripts and images; dot-files stay out), everything else just the one file.
 */
export type Grant = { path: string; folder: boolean };
export const pageGrant = (path: string): Grant => ({ path, folder: true });
export const fileGrant = (path: string): Grant => ({ path, folder: false });

/**
 * `base` is `convertFileSrc("")`. convertFileSrc encodes every `/` as %2F, so the page's relative links resolve to
 * the protocol root. Keep the folders as real segments; only the leading slash stays encoded, since Tauri strips
 * one `/` before decoding.
 */
export function assetUrl(base: string, path: string): string {
  return base + "%2F" + path.replace(/^\/+/, "").split("/").map(encodeURIComponent).join("/");
}

/** An SVG from outside (the pairing QR code) as an `<img>` source: shown as a picture, never parsed into the app's DOM. */
export function svgImageUrl(svg: string): string {
  return URL.createObjectURL(new Blob([svg], { type: "image/svg+xml" }));
}
