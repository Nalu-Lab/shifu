/** Text typed and not sent outlives the window (#600). It is written down as it is typed, and the next start shows it in a
 *  notice, whatever ended Shifu: an update, ⌘Q or a crash. It is never sent from there. */
import { PAGE_OWNER } from "./api";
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

type Store = Pick<Storage, "length" | "key" | "getItem" | "setItem" | "removeItem">;
/** `mine`: this window's own key. A second copy of the app has the same storage, and must not write over it. */
let store: Store | null = null, mine = "", failed = false;

function write(to: Store, texts: string[]): void {
  const now = texts.length ? JSON.stringify(texts) : null;
  // As it is there, not as it was left: another copy that started since has taken it over.
  if (to.getItem(mine) === now) return;
  if (now === null) to.removeItem(mine);
  else to.setItem(mine, now);
}

/** Writes down what the window holds. False when some of it is not on disk: the page's storage refused it. */
export function saveDrafts(): boolean {
  if (!store) return false;
  let refused: unknown = null;
  // One too long keeps neither the others from being written, nor what was sent since from being forgotten.
  for (const texts = drafts().map(noticeOf); ; texts.splice(texts.indexOf(texts.reduce((a, b) => b.length > a.length ? b : a)), 1)) {
    try { write(store, texts); break; } catch (error) { refused = error; }
    if (!texts.length) break;
  }
  if (refused && !failed) reportError(tr(`没能暂存还没发送的字，关闭 Shifu 前请先发送：${String(refused)}`, `Couldn't keep what you typed. Send it before you close Shifu: ${String(refused)}`));
  failed = refused !== null;
  return !failed;
}

/** Shows what earlier windows left, and from then on writes down what this one holds. Call it once the sidebar shows
 *  notices: those are drafts too, until the person closes them. */
export function keepDrafts(storage: Store = localStorage): void {
  store = storage;
  mine = `${KEY}:${PAGE_OWNER}`;
  const left = Array.from({ length: storage.length }, (_, i) => storage.key(i) ?? "").filter((key) => key.startsWith(KEY));
  for (const key of left) {
    for (const text of written(storage.getItem(key) ?? "")) reportKept(text);
    storage.removeItem(key);
  }
  saveDrafts();
  // Once the fields have taken the event. What is typed in a terminal is no draft of ours.
  const soon = (e: Event) => { if (!(e.target as Element | null)?.closest?.(".xterm")) window.setTimeout(saveDrafts); };
  for (const kind of ["input", "submit", "click", "keyup"]) document.addEventListener(kind, soon, true);
  window.setInterval(saveDrafts, LOOK_MS);
}
