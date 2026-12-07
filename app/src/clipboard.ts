/** Longest OSC 52 payload taken, in base64 characters (about 750 KB of text). A larger one is ignored, not cut. */
export const OSC52_MAX_PAYLOAD = 1_000_000;

/** How long after a click or key in a terminal its OSC 52 still counts as the user's own copy. */
export const OSC52_USER_MS = 5_000;

/**
 * tmux owns the mouse in a panel: a drag selects inside tmux, and on release tmux hands the text to the terminal as
 * OSC 52 (`52;<selection>;<base64>`). Returns the text, or null for a clipboard query, a payload with no selection
 * field, one over `OSC52_MAX_PAYLOAD`, or one that is not base64 of UTF-8.
 */
export function decodeOsc52(data: string): string | null {
  const semi = data.indexOf(";");
  if (semi < 0) return null;
  const payload = data.slice(semi + 1);
  if (payload === "" || payload === "?" || payload.length > OSC52_MAX_PAYLOAD) return null;
  if (!/^[A-Za-z0-9+/]*={0,2}$/.test(payload)) return null;
  try {
    const binary = atob(payload);
    return new TextDecoder("utf-8", { fatal: true }).decode(Uint8Array.from(binary, (c) => c.charCodeAt(0)));
  } catch {
    return null;
  }
}

/** What the gate reads from the page: `document` in the app. */
export interface CopyDocument {
  hasFocus(): boolean;
  readonly visibilityState: string;
  readonly activeElement: Element | null;
}
/** What the gate reads from the terminal: its xterm host element in the app. */
export interface CopyPanel {
  readonly isConnected: boolean;
  readonly clientWidth: number;
  readonly clientHeight: number;
  contains(other: Node | null): boolean;
}

/**
 * Whether a terminal may write the clipboard now: only the one the user is working in. Any program in any of the
 * terminals (parked ones and hidden tabs included, see `TerminalPanel.parked`) can send OSC 52; one in the background
 * does not get to overwrite what the user copied. The window must have the keyboard and be on screen (WKWebView keeps
 * a background window's textarea as `activeElement`), the panel must be laid out in it, and then either its xterm has
 * focus or the user clicked or typed in it within `OSC52_USER_MS` (a tmux selection arrives on mouse release).
 * `visibility`: the panel's computed CSS visibility, or "hidden" when Dockview says the panel is not visible. With
 * the `always` renderer an inactive tab stays connected and keeps its size; only its visibility gives it away.
 */
export function osc52Allowed(doc: CopyDocument, panel: CopyPanel, visibility: string, sinceInput: number): boolean {
  if (!doc.hasFocus() || doc.visibilityState !== "visible") return false;
  if (!panel.isConnected || panel.clientWidth <= 0 || panel.clientHeight <= 0 || visibility !== "visible") return false;
  return (doc.activeElement !== null && panel.contains(doc.activeElement)) || sinceInput <= OSC52_USER_MS;
}
