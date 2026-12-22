/** A task's record (#359): what its conversations told, asked, answered and signed, newest first, in a popover by
 *  the task. Read when opened; nothing is kept here. */
import { type RecordEvent, taskRecord } from "./api";
import { agentLabel, ageText } from "./format";
import { tr } from "./i18n";
import { closeMenu } from "./menu";
import { findAgent, reportError } from "./store";

let close: (() => void) | null = null;

export function closeRecord(): void {
  close?.();
}

/** A conversation's name as the sidebar shows it, or the name itself when it is gone (or never was one). */
function who(name: string | null): string {
  if (!name) return tr("（未注明）", "(unnamed)");
  const agent = findAgent(name);
  return agent ? agentLabel(agent) : name;
}

/** What happened, in words, before its text: "Codex → Claude", "Claude asked Codex", "✓ Claude signed". */
export function recordHead(e: RecordEvent): string {
  const [from, to] = [who(e.from), who(e.to)];
  // A question asked of the person (`shifu ask --you`) has no one it went to, and its answer no one it came from.
  const you = tr("你", "you");
  switch (e.kind) {
    case "told": return `${from} → ${to}`;
    case "asked": return tr(`${from} 问 ${e.to ? to : you}`, `${from} asked ${e.to ? to : you}`);
    case "answered": return tr(`${e.from ? from : you} 回答 ${to}`, `${e.from ? from : you} answered ${to}`);
    // The asker took its question to the person back (`shifu ask --you --withdraw`, #518).
    case "withdrawn": return tr(`${from} 撤回问${you}的问题`, `${from} withdrew its question to ${you}`);
    case "reported": return tr(`${from} 向 ${to} 汇报`, `${from} reported to ${to}`);
    case "signed": return tr(`✓ ${from} 签字`, `✓ ${from} signed`);
    case "sent_back": return tr(`✗ ${from} 打回`, `✗ ${from} sent back`);
  }
}

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className: string, text = ""): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  node.className = className;
  node.textContent = text;
  return node;
}

/** Opens the record of task `id` (shown as `title`) by `anchor`, replacing any open one. */
export function showRecord(anchor: HTMLElement, id: string, title: string): void {
  closeMenu();
  closeRecord();
  const box = el("div", "popup task-record");
  box.setAttribute("role", "dialog");
  box.setAttribute("aria-label", tr(`「${title}」的记录`, `Record of "${title}"`));
  const head = el("div", "task-record-head", tr(`记录 · ${title}`, `Record · ${title}`));
  const list = el("ol", "task-record-list");
  const note = el("div", "task-record-note", tr("读取中…", "Loading…"));
  box.append(head, note, list);
  document.body.append(box);
  const position = () => {
    const at = anchor.getBoundingClientRect();
    const { width, height } = box.getBoundingClientRect();
    box.style.left = `${Math.max(4, Math.min(at.right + 6, window.innerWidth - width - 4))}px`;
    box.style.top = `${Math.max(4, Math.min(at.top, window.innerHeight - height - 4))}px`;
  };
  position();
  let open = true;
  taskRecord(id).then((events) => {
    if (!open) return;
    const now = Math.floor(Date.now() / 1000);
    note.textContent = events.length ? "" : tr("还没有记录：对话之间用 shifu tell/ask 交代的事和 shifu sign 签的字会出现在这里。",
      "Nothing yet: what the conversations tell and ask each other (shifu tell/ask) and sign off (shifu sign) shows up here.");
    note.hidden = events.length > 0;
    list.replaceChildren(...[...events].reverse().map((e) => {
      const item = el("li", `task-record-item k-${e.kind}`);
      const line = el("div", "task-record-line");
      const when = el("span", "task-record-when", ageText(Math.max(0, now - e.at)));
      when.title = new Date(e.at * 1000).toLocaleString();
      line.append(el("span", "task-record-who", recordHead(e)), when);
      const text = el("div", "task-record-text", e.commit ? `${e.text} @${e.commit}` : e.text);
      text.title = text.textContent ?? "";
      item.append(line, text);
      return item;
    }));
    position();
  }).catch((error) => {
    if (!open) return;
    note.textContent = tr("记录读不出来。", "The record could not be read.");
    reportError(error);
  });

  const onPointer = (e: PointerEvent) => {
    if (!box.contains(e.target as Node) && !anchor.contains(e.target as Node)) closeRecord();
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape") closeRecord();
  };
  window.addEventListener("pointerdown", onPointer, true);
  window.addEventListener("keydown", onKey, true);
  close = () => {
    open = false;
    window.removeEventListener("pointerdown", onPointer, true);
    window.removeEventListener("keydown", onKey, true);
    box.remove();
    close = null;
  };
}
