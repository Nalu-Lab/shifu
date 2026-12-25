/** Text typed and not sent outlives the window (#600). It is written down as it is typed, and the next start shows it in a
 *  notice, whatever ended Shifu: an update, ⌘Q or a crash. It is never sent from there. */
import { tr } from "./i18n";
import { type Draft, drafts, reportError, reportKept } from "./store";

const KEY = "shifu.unsentDrafts";
/** What is typed is written at once. This look is for what comes back or goes without the person: a send that is refused
 *  or cancelled, a goal that is saved. It always runs, so that no such way has to be known here; it reads a few fields. */
const LOOK_MS = 1000;

/** The notice for it. One that is a notice already stays as it is, and is not quoted in another. */
const noticeOf = ({ field, label, text }: Draft): string => field === "notice" ? text
  : tr(`还没发送或保存（${label}）：${text}`, `Not sent or saved (${label}): ${text}`);

/** The window is about to drop them: each goes to a notice. */
export function leaveInNotice(list: readonly Draft[]): void {
  for (const draft of list) reportKept(noticeOf(draft));
}

function written(raw: string): string[] {
  try {
    const list: unknown = JSON.parse(raw || "[]");
    return Array.isArray(list) ? list.filter((text): text is string => typeof text === "string") : [];
  } catch { return []; }
}

type Store = Pick<Storage, "getItem" | "setItem" | "removeItem">;
let store: Store | null = null, saved = "", failed = false;

/** Writes down what the window holds. False when that is not on disk: the page's storage refused it. */
export function saveDrafts(): boolean {
  if (!store) return false;
  const texts = drafts().map(noticeOf), now = texts.length ? JSON.stringify(texts) : "";
  if (now === saved) return true;
  try {
    if (now) store.setItem(KEY, now);
    else store.removeItem(KEY);
    saved = now;
    failed = false;
  } catch (error) {
    if (!failed) reportError(tr(`没能暂存还没发送的字，关闭 Shifu 前请先发送：${String(error)}`, `Couldn't keep what you typed. Send it before you close Shifu: ${String(error)}`));
    failed = true;
  }
  return !failed;
}

/** Shows what the last window left, and from then on writes down what this one holds. Call it once the sidebar shows
 *  notices: those are drafts too, until the person closes them, and what no part of the window holds is dropped here. */
export function keepDrafts(storage: Store = localStorage): void {
  store = storage;
  saved = store.getItem(KEY) ?? "";
  for (const text of written(saved)) reportKept(text);
  // Once the fields have taken the event. What is typed in a terminal is no draft of ours.
  const soon = (e: Event) => { if (!(e.target as Element | null)?.closest?.(".xterm")) window.setTimeout(saveDrafts); };
  for (const kind of ["input", "submit", "click"]) document.addEventListener(kind, soon, true);
  window.setInterval(saveDrafts, LOOK_MS);
}
