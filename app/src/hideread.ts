/** "Hide conversations I've read from Waiting for you" (Appearance; Eddie, 2026-12-23): off, a question stays in the list
 *  until it is answered; on, as it is unless turned off, it leaves once it was opened (tasks.ts `waitingList`). Approvals
 *  always stay. */
import { reportError, setHideRead } from "./store";
import { storedItem } from "./storedjson";

const KEY = "shifu.hideReadQuestions";

export const loadHideRead = (): void => setHideRead(storedItem(KEY) !== "0");

/** Applied at once, also when it cannot be saved for the next start. */
export function chooseHideRead(hide: boolean): void {
  setHideRead(hide);
  try {
    localStorage.setItem(KEY, hide ? "1" : "0");
  } catch (error) {
    reportError(error);
  }
}
