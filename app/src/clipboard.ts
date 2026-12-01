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

/**
 * Whether a terminal may write the clipboard now: only the one the user is working in. Any program in any of the
 * terminals (parked ones included, see `TerminalPanel.parked`) can send OSC 52; one in the background does not get
 * to overwrite what the user copied. `shown`: the panel is in the window; `focused`: its xterm has the keyboard;
 * `sinceInput`: ms since the last click or key in it (a tmux selection arrives on mouse release).
 */
export function osc52Allowed(shown: boolean, focused: boolean, sinceInput: number): boolean {
  return shown && (focused || sinceInput <= OSC52_USER_MS);
}
