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
  : field === "sent" ? tr(`Shifu 关闭时还没送到，可能没有发出去（${label}）：${text}`, `Still on its way when Shifu closed, and may not have been sent (${label}): ${text}`)
  : tr(`还没发送或保存（${label}）：${text}`, `Not sent or saved (${label}): ${text}`);

/** The window is about to drop them: each goes to a notice. */
export function leaveInNotice(list: readonly Draft[]): void {
  for (const draft of list) reportKept(noticeOf(draft));
}

type Store = Pick<Storage, "length" | "key" | "getItem" | "setItem" | "removeItem">;
type Entry = { key: string; text: string };
let store: Store | null = null, count = 0, failed = false;
/** What this window has in the storage, by the field or the notice it is of. Each has an entry of its own, so that one the
 *  storage refuses touches no other. */
const entries = new Map<string, Entry>();
/** The entries of what the window holds no more. They go once everything it does hold is written. */
let left: Entry[] = [];
const idOf = (field: string, of: string): string => JSON.stringify([field, of]);

/** Typed answers that were sent and that nothing has taken or refused yet. They are no drafts, but Shifu may close first.
 *  Each has an id of its own for as long as it is here, so none is ever written over another one's entry. */
const onTheirWay = new Map<string, Draft>();
let sends = 0;
/** Keeps `text`, sent to `of`, written down until what this returns is called: once it was taken, or is a draft or in a
 *  notice again. Call `saveDrafts` after that. */
export function keepWhileSent(of: string, label: string, text: string): () => void {
  const id = idOf("sent", String(++sends));
  onTheirWay.set(id, { field: "sent", of, label, text });
  saveDrafts();
  return () => void onTheirWay.delete(id);
}

/** Writes down what the window holds. False when some of it is not on disk: the page's storage refused it. Call it too
 *  right after a text went from its field or came back by itself, before anything else can be typed there. */
export function saveDrafts(): boolean {
  if (!store) return false;
  const held = new Map<string, string>();
  for (const [id, draft] of onTheirWay) held.set(id, noticeOf(draft));
  for (const draft of drafts()) {
    let id = idOf(draft.field, draft.field === "notice" ? draft.text : draft.of);
    while (held.has(id)) id += "+";
    held.set(id, noticeOf(draft));
  }
  let refused: unknown = null;
  for (const [id, text] of held) {
    const at = entries.get(id), there = at && store.getItem(at.key);
    if (there === text) continue;
    // Over the older words of the same field, in one step: refused, those stay. A second copy of the app has the same
    // storage: what it wrote there, or took away, is not ours.
    const key = at && there === at.text ? at.key : `${KEY}${Date.now()}:${count++}:${PAGE_OWNER}`;
    try { store.setItem(key, text); entries.set(id, { key, text }); } catch (error) { refused = error; }
  }
  for (const [id, entry] of entries) if (!held.has(id)) { entries.delete(id); left.push(entry); }
  if (refused) {
    // Nothing is removed meanwhile. What went may be the only copy of a text that is refused now, say as a notice quotes it;
    // told once too often is better than gone.
    if (!failed) reportError(tr(`没能暂存还没发送的字，关闭 Shifu 前请先发送：${String(refused)}`, `Couldn't keep what you typed. Send it before you close Shifu: ${String(refused)}`));
  } else {
    for (const { key, text } of left) if (store.getItem(key) === text) store.removeItem(key);
    left = [];
  }
  failed = !!refused;
  return !failed;
}

/** Shows what earlier windows left, and from then on writes down what this one holds. Call it once the sidebar shows
 *  notices: those are drafts too, until the person closes them. */
export function keepDrafts(storage: Store = localStorage): void {
  store = storage;
  const keys = Array.from({ length: storage.length }, (_, i) => storage.key(i) ?? "").filter((key) => key.startsWith(KEY));
  for (const key of keys.sort()) {
    const text = storage.getItem(key), id = idOf("notice", text ?? "");
    // It stays where it is, and is this window's from now on: nothing has to be written for it to be there again.
    if (text && !entries.has(id)) { entries.set(id, { key, text }); reportKept(text); }
    else storage.removeItem(key);
  }
  // Once the fields have taken the event. What is typed in a terminal is no draft of ours.
  const soon = (e: Event) => { if (!(e.target as Element | null)?.closest?.(".xterm")) window.setTimeout(saveDrafts); };
  for (const kind of ["input", "submit", "click", "keyup"]) document.addEventListener(kind, soon, true);
  window.setInterval(saveDrafts, LOOK_MS);
}
