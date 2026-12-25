/** Text typed and not sent outlives the window (#600). It is written down as it is typed, and the next start shows it in a
 *  notice, whatever ended Shifu: an update, ⌘Q or a crash. It is never sent from there. */
import { PAGE_OWNER } from "./api";
import { tr } from "./i18n";
import { type Draft, drafts, reportError, reportKept } from "./store";

const KEY = "shifu.unsentDrafts:";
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

type Store = Pick<Storage, "length" | "key" | "getItem" | "setItem" | "removeItem">;
let store: Store | null = null, count = 0, failed = false;
/** The entry each text is in. Each has its own, so that one the storage refuses, or one that goes, touches no other. An
 *  entry is never written twice: a second copy of the app has the same storage, and may have taken it over. */
const entries = new Map<string, string>();

/** Writes those that are not there. What the storage said when it refused one, or null. */
function write(to: Store, texts: ReadonlySet<string>): unknown {
  let refused: unknown = null;
  for (const text of texts) {
    const at = entries.get(text), key = `${KEY}${Date.now()}:${count++}:${PAGE_OWNER}`;
    // As it is there, not as it was left: another copy may have removed it.
    if (at !== undefined && to.getItem(at) === text) continue;
    entries.delete(text);
    try { to.setItem(key, text); entries.set(text, key); } catch (error) { refused = error; }
  }
  return refused;
}

/** Writes down what the window holds. False when some of it is not on disk: the page's storage refused it. */
export function saveDrafts(): boolean {
  if (!store) return false;
  const texts = new Set(drafts().map(noticeOf)), gone = [...entries].filter(([text]) => !texts.has(text));
  let refused = write(store, texts);
  for (const [text, key] of gone) { store.removeItem(key); entries.delete(text); }
  // What went may have made room.
  if (refused && gone.length) refused = write(store, texts);
  if (refused && !failed) reportError(tr(`没能暂存还没发送的字，关闭 Shifu 前请先发送：${String(refused)}`, `Couldn't keep what you typed. Send it before you close Shifu: ${String(refused)}`));
  failed = !!refused;
  return !failed;
}

/** Shows what earlier windows left, and from then on writes down what this one holds. Call it once the sidebar shows
 *  notices: those are drafts too, until the person closes them. */
export function keepDrafts(storage: Store = localStorage): void {
  store = storage;
  const left = Array.from({ length: storage.length }, (_, i) => storage.key(i) ?? "").filter((key) => key.startsWith(KEY));
  for (const key of left.sort()) {
    const text = storage.getItem(key);
    // It stays where it is, and is this window's from now on: nothing has to be written for it to be there again.
    if (text && !entries.has(text)) { entries.set(text, key); reportKept(text); }
    else storage.removeItem(key);
  }
  // Once the fields have taken the event. What is typed in a terminal is no draft of ours.
  const soon = (e: Event) => { if (!(e.target as Element | null)?.closest?.(".xterm")) window.setTimeout(saveDrafts); };
  for (const kind of ["input", "submit", "click", "keyup"]) document.addEventListener(kind, soon, true);
  window.setInterval(saveDrafts, LOOK_MS);
}
