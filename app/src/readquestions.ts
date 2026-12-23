/** "Keep read questions in Waiting for you" (Appearance; Eddie, 2026-12-22): off, a question leaves the list once it was
 *  read; on, it stays there dimmed until it is answered. Approvals always stay (tasks.ts `waitingList`). */
import { reportError, setKeepReadQuestions } from "./store";
import { storedItem } from "./storedjson";

const KEY = "shifu.keepReadQuestions";

export const loadKeepReadQuestions = (): void => setKeepReadQuestions(storedItem(KEY) === "1");

/** Applied at once, also when it cannot be saved for the next start. */
export function chooseKeepReadQuestions(keep: boolean): void {
  setKeepReadQuestions(keep);
  try {
    localStorage.setItem(KEY, keep ? "1" : "0");
  } catch (error) {
    reportError(error);
  }
}
