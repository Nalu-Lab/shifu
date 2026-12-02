/** Which user request the window follows (#313). Every explicit request that implies a selection takes a ticket
 *  (`beginNav`): a click on a task, conversation, pinned role, bot or search result, a New Task or guide Start, a
 *  setup tab, ⌘T, deleting the current task. Selecting on its own (showing a created task, restoring at start,
 *  repairing a lost selection) takes none. When an async flow finishes, it may change the selection, the dock or
 *  the saved layout only while its ticket is still the latest (`isLatestNav`): a later request has the last word. */
let seq = 0;

export const beginNav = (): number => ++seq;

export const isLatestNav = (ticket: number): boolean => ticket === seq;

/** Applies `load`ed snapshots one at a time, each read only after the one before was applied, so a later read
 *  never loses to an earlier one: the task list shown is always at least as new as the last one applied. A reply
 *  carried by a command is never applied itself (it may be overtaken); the list is read again instead. */
export function serialSync<T>(load: () => Promise<T>, apply: (value: T) => void, failed: (error: unknown) => void): () => Promise<void> {
  let chain: Promise<void> = Promise.resolve();
  return () => (chain = chain.then(load).then(apply, failed));
}
