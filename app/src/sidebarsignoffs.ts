import { coalescingSync } from "./nav";
import { storedItem } from "./storedjson";
import type { AwaitingSignoff } from "./tasks";

const KEY = "shifu.showSignoffs";

/** Only the read-only sign-off list is optional. The conversations waiting for a reply have their own source. */
export function sidebarSignoffs(load: () => Promise<AwaitingSignoff[]>, apply: (rows: AwaitingSignoff[]) => void, failed: (error: unknown) => void) {
  let visible = storedItem(KEY) === "1";
  let revision = 0;
  // A queued read may start after hiding. A read already in flight may finish after hiding and showing again.
  const sync = coalescingSync(
    async () => visible ? { revision, rows: await load() } : null,
    (result) => { if (result?.revision === revision) apply(result.rows); },
    (error) => { if (visible) failed(error); },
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
