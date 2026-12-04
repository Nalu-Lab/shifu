/** Timing of navigation in the desktop window (#317): launches and saves take seconds, and the user keeps
 *  clicking meanwhile. The pieces here are plain functions so each can be tested with controlled timing; main.ts
 *  wires them to the backend. */

/** Reads a snapshot and applies it, one read at a time. A call during a read gets one more read after it, shared by
 *  everyone who called meanwhile: the read in flight may have started before the caller's change was written. So
 *  reads never overlap, a later read is never overwritten by an earlier one, and what is applied when a call
 *  resolves is at least as new as that call. A command's own reply is never applied: it may have been overtaken. */
export function coalescingSync<T>(load: () => Promise<T>, apply: (value: T) => void, failed: (error: unknown) => void): () => Promise<void> {
  let inFlight: Promise<void> | null = null;
  let waiting: Promise<void> | null = null;
  const read = (): Promise<void> => {
    const done: Promise<void> = load().then(apply).catch(failed).then(() => {
      if (inFlight === done) inFlight = null;
    });
    return done;
  };
  return () => {
    if (waiting) return waiting;
    if (!inFlight) return (inFlight = read());
    return (waiting = inFlight.then(() => {
      waiting = null;
      return (inFlight = read());
    }));
  };
}

/** Saves the latest value asked for, one write at a time. A value asked for while a write is under way waits for
 *  it; one that is replaced while waiting is never written. So writes cannot cross, and what is stored ends as the
 *  last value asked for. The promise resolves once nothing is left to write. */
export function latestWriter<T>(write: (value: T) => Promise<unknown>, failed: (error: unknown) => void): (value: T) => Promise<void> {
  let next: { value: T } | null = null;
  let writing: Promise<void> | null = null;
  const drain = async (): Promise<void> => {
    while (next) {
      const { value } = next;
      next = null;
      try {
        await write(value);
      } catch (error) {
        failed(error);
      }
    }
    writing = null;
  };
  return (value) => {
    next = { value };
    return (writing ??= drain());
  };
}

/** Which request the window follows. Every request of the user that implies a selection takes a ticket
 *  (`beginNav`): a click on a task, conversation, pinned role, bot, search result or the progress page, New Task,
 *  the guide's Start, a setup terminal, ⌘T, reopening a closed tab of another task. A flow that finishes later
 *  asks `isLatestNav` before it switches the task on screen, uncovers the task area or takes the focus: a later
 *  request has the last word on those. Nothing else depends on the ticket: the tab of a conversation that was
 *  started is opened and saved whoever holds it (workspace.ts `ensureAgentTab`). */
let latestNav = 0;
export const beginNav = (): number => ++latestNav;
export const isLatestNav = (ticket: number): boolean => ticket === latestNav;
