/** Names of saved remote Macs. The CLI and MCP tools pick a Mac by its name, so two saved Macs must not share one. */

export interface NamedMac { name: string; relay: string; host: string }

/** Longest name the desktop store accepts (`remotecontrol.rs`). */
const MAX = 80;

/**
 * The name to save a newly paired Mac under: the typed name, or the Mac's current name when it is paired again
 * with none typed, or `fallback`. Taken by another saved Mac, it gets the first free " 2", " 3"… suffix.
 */
export function pairingName(typed: string, fallback: string, saved: readonly NamedMac[], target: {relay: string; host: string}): string {
  const same = (m: NamedMac) => m.relay === target.relay && m.host === target.host;
  const base = typed.trim() || saved.find(same)?.name || fallback;
  const taken = new Set(saved.filter(m => !same(m)).map(m => m.name));
  if (!taken.has(base)) return base;
  for (let n = 2; ; n++) {
    const suffix = ` ${n}`;
    const candidate = Array.from(base).slice(0, MAX - suffix.length).join("") + suffix;
    if (!taken.has(candidate)) return candidate;
  }
}
