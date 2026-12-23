/** Answers typed and not sent, each under the exact wait it was typed for, so that a panel that shows another
 *  conversation meanwhile, or goes with its row, gives the text back when it shows that wait again. In memory only.
 *  A key is a JSON list that starts with the wait (name, session, pane, wait id: `replyIdentity`, waitreply.ts); a
 *  structured question adds its own id (`askIdentity`, askreply.ts), so one question's text never reaches another. */
const drafts = new Map<string, string>();

/** The wait a key belongs to, as `replyIdentity` gives it. */
export const waitOf = (key: string): string => JSON.stringify((JSON.parse(key) as unknown[]).slice(0, 4));

export const draftFor = (key: string | null): string => (key !== null && drafts.get(key)) || "";

/** Blank text is no draft: what was typed was sent or discarded. */
export function keepDraft(key: string, text: string): void {
  if (text.trim()) drafts.set(key, text);
  else drafts.delete(key);
}

export const draftKeys = (): string[] => [...drafts.keys()];

/** Forgets the drafts whose wait is over; `waits` are the ones there are now. */
export function pruneDrafts(waits: ReadonlySet<string>): void {
  for (const key of drafts.keys()) if (!waits.has(waitOf(key))) drafts.delete(key);
}
