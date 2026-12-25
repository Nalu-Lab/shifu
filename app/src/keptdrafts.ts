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
/** The entry each notice of the next start is in, and the draft it is of. Each has its own, so that one the storage
 *  refuses touches no other. An entry is never written twice: a second copy of the app has the same storage, and may
 *  have taken it over. */
const entries = new Map<string, { key: string; draft: Draft }>();

/** The same words, typed on, told in another way or under a new title; or what the same field holds now. */
const follows = (now: Draft, old: Draft): boolean =>
  now.text.includes(old.text) || (now.field === old.field && now.of === old.of);

/** Writes down what the window holds. False when some of it is not on disk: the page's storage refused it. */
export function saveDrafts(): boolean {
  if (!store) return false;
  const held = new Map(drafts().map((draft) => [noticeOf(draft), draft]));
  let error: unknown, refused: Draft[], room: boolean;
  do {
    [error, refused, room] = [null, [], false];
    for (const [text, draft] of held) {
      const at = entries.get(text), key = `${KEY}${Date.now()}:${count++}:${PAGE_OWNER}`;
      // As it is there, not as it was left: another copy may have removed it.
      if (at && store.getItem(at.key) === text) continue;
      entries.delete(text);
      try { store.setItem(key, text); entries.set(text, { key, draft }); } catch (e) { error = e; refused.push(draft); }
    }
    for (const [text, { key, draft }] of entries) {
      // What was to replace it is not there: an older copy is better than none.
      if (held.has(text) || refused.some((now) => follows(now, draft))) continue;
      store.removeItem(key);
      entries.delete(text);
      room = true;
    }
  } while (refused.length && room);
  if (error && !failed) reportError(tr(`没能暂存还没发送的字，关闭 Shifu 前请先发送：${String(error)}`, `Couldn't keep what you typed. Send it before you close Shifu: ${String(error)}`));
  failed = !!error;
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
    if (text && !entries.has(text)) { entries.set(text, { key, draft: { field: "notice", of: key, label: "", text } }); reportKept(text); }
    else storage.removeItem(key);
  }
  // Once the fields have taken the event. What is typed in a terminal is no draft of ours.
  const soon = (e: Event) => { if (!(e.target as Element | null)?.closest?.(".xterm")) window.setTimeout(saveDrafts); };
  for (const kind of ["input", "submit", "click", "keyup"]) document.addEventListener(kind, soon, true);
  window.setInterval(saveDrafts, LOOK_MS);
}
