/**
 * Values the app saved in localStorage are read back at startup. A value from an older build, cut short, or edited by
 * hand must not stop the window from opening: whatever does not parse, or does not have the expected shape, reads as
 * the default instead.
 */
export function readStoredJson<T>(raw: string | null, valid: (value: unknown) => value is T, fallback: T): T {
  if (raw === null) return fallback;
  try {
    const value: unknown = JSON.parse(raw);
    return valid(value) ? value : fallback;
  } catch {
    return fallback;
  }
}

/** The roles hidden from 我的 Bot: the saved list's known names, anything else dropped. */
export function parseHiddenRoles<R extends string>(raw: string | null, roles: readonly R[]): Set<R> {
  const list = readStoredJson(raw, Array.isArray, []);
  return new Set(list.filter((r): r is R => roles.includes(r as R)));
}
