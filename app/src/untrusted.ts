/**
 * Showing content Shifu did not write (previewed files, a pairing QR code) without letting it reach anything else.
 *
 * A web page is untrusted: it runs its own scripts so charts and reports still work, but never with an origin of
 * its own. Without `allow-same-origin` the frame gets an opaque origin, so its scripts cannot read files over the
 * `preview:` protocol (preview.rs answers that origin only for the .js/.mjs module scripts in the page's own grant), cannot touch
 * the Shifu window or its storage, and a page it navigates to (even the app's own) stays opaque and out of reach
 * of the IPC. What it may load and send is set by the policy preview.rs sends with the page (`PAGE_POLICY`): its own
 * folder and public https resources; no fetch to any server, nothing over plain http, no form posted elsewhere.
 */
export const PAGE_SANDBOX = ["allow-scripts", "allow-forms", "allow-modals"] as const;

/** Image types a Markdown file may pull from disk. The backend checks again on the real target (preview.rs). */
const MARKDOWN_IMAGE = new Set(["png", "jpg", "jpeg", "gif", "webp", "svg", "avif", "bmp", "ico"]);

export function markdownImageAllowed(path: string): boolean {
  const name = path.split("/").pop() ?? "";
  const dot = name.lastIndexOf(".");
  return dot > 0 && MARKDOWN_IMAGE.has(name.slice(dot + 1).toLowerCase());
}

/**
 * Percent-escapes read as the UTF-8 they spell; anything else stays as written. A stray "%" or an escape that is not
 * UTF-8 is part of the name (a file called "50%af.png"), not an error: `decodeURIComponent` alone throws on it.
 */
export function decodedPath(path: string): string {
  return path.replace(/(?:%[0-9a-f]{2})+/gi, (escapes) => {
    let out = "";
    for (let at = 0; at < escapes.length; ) {
      // One character at a time, by the length its first byte announces, so "%af%20" still reads its space.
      const first = parseInt(escapes.slice(at + 1, at + 3), 16);
      const bytes = first >= 0xf0 ? 4 : first >= 0xe0 ? 3 : first >= 0xc0 ? 2 : 1;
      const character = escapes.slice(at, at + 3 * bytes);
      try {
        out += decodeURIComponent(character);
        at += character.length;
      } catch {
        out += escapes.slice(at, at + 3);
        at += 3;
      }
    }
    return out;
  });
}

/** Where a Markdown image or link leads: a file on this Mac (absolute path), or a URL of some other scheme. */
export type MarkdownTarget = { file: string } | { url: string };

/**
 * `written` as it stands in the Markdown file at `from`, resolved beside that file. A `file:` URL that names another
 * host is nothing here, as in links.ts: "//server/a.png" resolves to `file://server/a.png`, and its path alone would
 * be a different file on this Mac.
 */
export function markdownTarget(written: string, from: string): MarkdownTarget | null {
  let target: URL;
  try {
    target = new URL(written, `file://${from.split("/").map(encodeURIComponent).join("/")}`);
  } catch {
    return null;
  }
  if (target.protocol !== "file:") return { url: target.href };
  if (target.hostname && target.hostname !== "localhost") return null;
  return { file: decodedPath(target.pathname) };
}

/** What a tab shows: a web page opens its folder, media and images just the one file (preview.rs decides). */
export type PreviewKind = "page" | "media" | "image";
/** The backend's answer to `preview_allow`: an unguessable id for this tab alone, and the shown file's path in it. */
export type Grant = { id: string; name: string };

/**
 * A refused `preview_allow`. `full`: the limit on previews open at once was the reason (preview.rs `Refused`), which
 * a Markdown tab tells its reader about; nothing else about a refusal is for the tab to act on.
 */
export class PreviewRefused extends Error {
  constructor(message: string, readonly full: boolean) {
    super(message);
  }

  /** Shown as it is where a page or a video would have been. */
  override toString(): string {
    return this.message;
  }
}

/** What `preview_allow` rejected with, as a `PreviewRefused`. */
export function previewRefusal(reason: unknown): PreviewRefused {
  if (reason instanceof PreviewRefused) return reason;
  const told = typeof reason === "object" && reason !== null ? (reason as { message?: unknown; full?: unknown }) : null;
  if (told && typeof told.message === "string") return new PreviewRefused(told.message, told.full === true);
  return new PreviewRefused(String(reason), false);
}

/**
 * The grants one tab holds. Each (path, kind) is asked for once however often the tab redraws, and all are given
 * back when the tab closes, also those still on their way. Ids are per tab, so another tab on the same folder has
 * its own and is not affected.
 */
export class TabGrants {
  private readonly held = new Map<string, Promise<Grant>>();
  private closed = false;

  constructor(
    private readonly allow: (path: string, kind: PreviewKind) => Promise<Grant>,
    private readonly release: (id: string) => Promise<void>,
  ) {}

  open(path: string, kind: PreviewKind): Promise<Grant> {
    if (this.closed) return Promise.reject(new Error("closed"));
    const key = `${kind}\n${path}`;
    let grant = this.held.get(key);
    if (!grant) {
      grant = this.allow(path, kind);
      this.held.set(key, grant);
      grant.catch(() => this.held.delete(key));
    }
    return grant;
  }

  close(): void {
    this.closed = true;
    for (const grant of this.held.values()) void grant.then((g) => this.release(g.id)).catch(() => {});
    this.held.clear();
  }
}

/**
 * `base` is `convertFileSrc("", "preview")`. A URL names its grant first, then the path inside it as real segments,
 * so a page's relative links resolve beside it, and the backend answers each request only from that grant.
 */
export function previewUrl(base: string, grant: Grant): string {
  return base + grant.id + "/" + grant.name.split("/").map(encodeURIComponent).join("/");
}

/** An SVG from outside (the pairing QR code) as an `<img>` source: shown as a picture, never parsed into the app's DOM. */
export function svgImageUrl(svg: string): string {
  return URL.createObjectURL(new Blob([svg], { type: "image/svg+xml" }));
}
