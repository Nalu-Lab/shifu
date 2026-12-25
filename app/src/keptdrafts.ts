/** Text typed and not sent outlives the window (#600). It is written down while it is typed, and the next start shows it in
 *  a notice, whatever ended Shifu: an update, ⌘Q or a crash. It is never sent from there. */
import { tr } from "./i18n";
import { type Draft, drafts, reportError, reportKept } from "./store";

const KEY = "shifu.unsentDrafts";
/** How often, while there is any. What was typed in the last moment before Shifu ended may be missing. */
const SAVE_MS = 500;

/** The notice for it. One that is a notice already stays as it is, and is not quoted in another. */
const told = ({ field, label, text }: Draft): string => field === "notice" ? text
  : tr(`Shifu 关闭时还没发送或保存（${label}）：${text}`, `Not sent or saved when Shifu closed (${label}): ${text}`);

function written(raw: string): string[] {
  try {
    const list: unknown = JSON.parse(raw || "[]");
    return Array.isArray(list) ? list.filter((text): text is string => typeof text === "string") : [];
  } catch { return []; }
}

/** Shows what the last window left, and from then on writes down what this one holds. Call it once the sidebar shows
 *  notices: those are drafts too, until the person closes them, and what no part of the window holds is dropped here. */
export function keepDrafts(store: Pick<Storage, "getItem" | "setItem" | "removeItem"> = localStorage): void {
  let saved = store.getItem(KEY) ?? "", timer = 0, failed = false;
  for (const text of written(saved)) reportKept(text);
  const save = () => {
    const texts = drafts().map(told), now = texts.length ? JSON.stringify(texts) : "";
    if (now !== saved) {
      try {
        if (now) store.setItem(KEY, now);
        else store.removeItem(KEY);
        saved = now;
        failed = false;
      } catch (error) {
        if (!failed) reportError(tr(`没能暂存还没发送的字，关闭 Shifu 前请先发送：${String(error)}`, `Couldn't keep what you typed. Send it before you close Shifu: ${String(error)}`));
        failed = true;
      }
    }
    if (now || !timer) return;
    window.clearInterval(timer);
    timer = 0;
  };
  const watch = () => { timer ||= window.setInterval(save, SAVE_MS); };
  if (saved) watch();
  document.addEventListener("input", watch, true);
  // Sent, it is no draft at once: a quit right after must not tell it as unsent.
  document.addEventListener("submit", () => window.setTimeout(save), true);
}
