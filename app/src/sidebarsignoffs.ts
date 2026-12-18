import { coalescingSync } from "./nav";
import { storedItem } from "./storedjson";
import type { AwaitingSignoff } from "./tasks";

const KEY = "shifu.showSignoffs";

/** Only the read-only sign-off list is optional. The conversations waiting for a reply have their own source. */
export function sidebarSignoffs(load: () => Promise<AwaitingSignoff[]>, apply: (rows: AwaitingSignoff[]) => void, failed: (error: unknown) => void) {
  let visible = storedItem(KEY) === "1";
  let revision = 0;
  // coalescingSync runs one read at a time. Hiding invalidates its rows and errors, even if the list reopens.
  let readRevision = 0;
  const current = () => visible && readRevision === revision;
  const sync = coalescingSync(
    () => {
      readRevision = revision;
      return visible ? load() : Promise.resolve([]); // A queued refresh may start after hiding.
    },
    (rows) => { if (current()) apply(rows); },
    (error) => { if (current()) failed(error); },
  );
  const refresh = () => visible ? sync() : Promise.resolve();
  return {
    get visible() { return visible; },
    refresh,
    setVisible(show: boolean) {
      visible = show;
      revision++;
      try {
        localStorage.setItem(KEY, show ? "1" : "0");
      } catch (error) {
        failed(error);
      }
      if (show) return refresh();
      apply([]);
    },
  };
}
