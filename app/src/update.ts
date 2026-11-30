/** Updating Shifu from inside the app: a quiet check soon after launch (at most once a day, `update_check: false`
 *  in settings.json turns it off) and 「检查更新…」 in the Shifu menu. Text follows the system language (i18n.ts). */
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { isChinese, tr } from "./i18n";

export interface UpdateCheck {
  status: "available" | "latest" | "skipped" | "unsupported";
  current: string;
  version: string | null;
  notes: string | null;
  date: string | null;
  message: string | null;
}

type Progress = { phase: "download"; downloaded: number; total: number | null } | { phase: "install" } | { phase: "restart" };

const LAUNCH_DELAY_MS = 20_000;

/** Release notes are written Chinese first, then English after a `---` line; each language gets its half. */
export function notesFor(notes: string | null, zh: boolean): string {
  if (!notes) return "";
  const parts = notes.split(/\r?\n-{3,}\r?\n/);
  const text = parts.length > 1 ? (zh ? parts[0] : parts.slice(1).join("\n")) : notes;
  return text.trim();
}

/** A run of text inside a note line: plain, `code` or **bold**. */
export type Inline = { kind: "text" | "code" | "bold"; text: string };
/** A paragraph or a "- " bullet list: the only structure release notes get. */
export type NoteBlock = { kind: "p"; spans: Inline[] } | { kind: "ul"; items: Inline[][] };

export function parseInline(line: string): Inline[] {
  const spans: Inline[] = [];
  for (const part of line.split(/(`[^`\n]+`|\*\*[^*\n]+\*\*)/)) {
    if (!part) continue;
    if (part.length > 2 && part.startsWith("`") && part.endsWith("`")) spans.push({ kind: "code", text: part.slice(1, -1) });
    else if (part.length > 4 && part.startsWith("**") && part.endsWith("**")) spans.push({ kind: "bold", text: part.slice(2, -2) });
    else spans.push({ kind: "text", text: part });
  }
  return spans;
}

/** Wrapped lines join with a space, except between two Chinese characters. */
const joinLine = (a: string, b: string): string => (/[\u3000-\u9fff\uff00-\uffef]$/.test(a) && /^[\u3000-\u9fff\uff00-\uffef]/.test(b) ? a + b : `${a} ${b}`);

/** Blank lines separate paragraphs; "- " (or "* ") lines make a list, an indented line continues the item above.
 *  A "#" heading becomes a bold paragraph. */
export function parseNotes(text: string): NoteBlock[] {
  const blocks: NoteBlock[] = [];
  let para: string[] = [];
  let items: string[] | null = null;
  const flush = () => {
    if (para.length) blocks.push({ kind: "p", spans: parseInline(para.reduce(joinLine)) });
    if (items) blocks.push({ kind: "ul", items: items.map(parseInline) });
    para = [];
    items = null;
  };
  for (const raw of text.split(/\r?\n/)) {
    const line = raw.trim();
    const bullet = /^[-*]\s+(.*)$/.exec(line);
    if (!line) flush();
    else if (bullet) {
      if (para.length) flush();
      (items ??= []).push(bullet[1]);
    } else if (/^#{1,6}\s/.test(line)) {
      flush();
      blocks.push({ kind: "p", spans: [{ kind: "bold", text: line.replace(/^#+\s+/, "") }] });
    } else if (items && /^\s/.test(raw)) items[items.length - 1] = joinLine(items[items.length - 1], line);
    else {
      if (items) flush();
      para.push(line);
    }
  }
  flush();
  return blocks;
}

/** Release notes come from the release feed: built as elements with textContent, never as HTML. */
export function renderNotes(text: string, doc: Pick<Document, "createElement"> = document): HTMLElement {
  const box = doc.createElement("div");
  box.className = "update-notes";
  const fill = (parent: HTMLElement, spans: Inline[]) => {
    for (const s of spans) {
      const node = doc.createElement(s.kind === "code" ? "code" : s.kind === "bold" ? "strong" : "span");
      node.textContent = s.text;
      parent.append(node);
    }
  };
  for (const block of parseNotes(text)) {
    if (block.kind === "p") {
      const p = doc.createElement("p");
      fill(p, block.spans);
      box.append(p);
    } else {
      const ul = doc.createElement("ul");
      for (const item of block.items) {
        const li = doc.createElement("li");
        fill(li, item);
        ul.append(li);
      }
      box.append(ul);
    }
  }
  return box;
}

export function progressText(p: Progress): string {

  if (p.phase === "install") return tr("正在安装…", "Installing…");
  if (p.phase === "restart") return tr("正在重启…", "Restarting…");
  const mb = (n: number) => (n / 1048576).toFixed(1);
  if (p.total) return tr(`正在下载 ${Math.floor((p.downloaded / p.total) * 100)}%（${mb(p.downloaded)} / ${mb(p.total)} MB）`,
    `Downloading ${Math.floor((p.downloaded / p.total) * 100)}% (${mb(p.downloaded)} / ${mb(p.total)} MB)`);
  return tr(`正在下载 ${mb(p.downloaded)} MB`, `Downloading ${mb(p.downloaded)} MB`);
}

let card: HTMLElement | null = null;
let installing = false;
/** The newest update found, so the status bar icon can bring the card back after 「以后」. */
let waiting: UpdateCheck | null = null;
let entry: HTMLButtonElement | null = null;

/** During a download the card only hides: the download goes on, and the status bar icon or the menu shows it again. */
function closeCard(): void {
  if (installing) {
    if (card) card.hidden = true;
    return;
  }
  card?.remove();
  card = null;
}

function button(label: string, primary: boolean, run: () => void): HTMLButtonElement {
  const b = document.createElement("button");
  b.className = primary ? "btn primary" : "btn";
  b.textContent = label;
  b.addEventListener("click", run);
  return b;
}

/** A small card in the bottom-right corner; nothing else is blocked while it shows. */
function showCard(fill: (body: HTMLElement) => void): void {
  card?.remove();
  card = document.createElement("div");
  card.className = "update-card";
  card.setAttribute("role", "dialog");
  card.setAttribute("aria-live", "polite");
  fill(card);
  document.body.append(card);
}

function showMessage(text: string): void {
  showCard((body) => {
    const p = document.createElement("p");
    p.className = "update-message";
    p.textContent = text;
    const row = document.createElement("div");
    row.className = "update-actions";
    row.append(button(tr("好", "OK"), true, closeCard));
    body.append(p, row);
  });
}

function showAvailable(check: UpdateCheck): void {

  showCard((body) => {
    const title = document.createElement("div");
    title.className = "update-title";
    title.textContent = tr(`Shifu ${check.version} 可以更新了`, `Shifu ${check.version} is available`);
    const sub = document.createElement("div");
    sub.className = "update-sub";
    sub.textContent = tr(`现在是 ${check.current}`, `You have ${check.current}`) + (check.date ? ` · ${check.date}` : "");
    body.append(title, sub);
    const notes = notesFor(check.notes, isChinese());
    if (notes) body.append(renderNotes(notes));
    const safe = document.createElement("p");
    safe.className = "update-hint";
    safe.textContent = tr("更新时 Shifu 会重启。Agent 对话在 tmux 里继续运行，重启后照常接上，不会中断。",
      "Shifu restarts to update. Agent conversations keep running in tmux and reconnect after the restart.");
    const status = document.createElement("p");
    status.className = "update-status";
    status.hidden = true;
    const bar = document.createElement("progress");
    bar.className = "update-progress";
    bar.hidden = true;
    const row = document.createElement("div");
    row.className = "update-actions";
    const later = button(tr("以后", "Later"), false, closeCard);
    const go = button(tr("更新并重启", "Update and Restart"), true, () => void install());
    row.append(later, go);
    body.append(safe, bar, status, row);

    const install = async () => {
      installing = true;
      paintEntry();
      later.textContent = tr("隐藏", "Hide");
      go.disabled = true;
      status.hidden = bar.hidden = false;
      status.classList.remove("error");
      status.textContent = tr("正在连接…", "Connecting…");
      const stop = await listen<Progress>("update-progress", ({ payload }) => {
        status.textContent = progressText(payload);
        if (payload.phase === "download" && payload.total) bar.value = payload.downloaded / payload.total;
        else if (payload.phase !== "download") bar.removeAttribute("value");
      });
      try {
        await invoke("update_install");
      } catch (error) {
        installing = false;
        paintEntry();
        card?.removeAttribute("hidden");
        later.textContent = tr("以后", "Later");
        go.disabled = false;
        bar.hidden = true;
        status.classList.add("error");
        status.textContent = tr(`更新没有完成：${String(error)}。Shifu 还是原来的版本，可以再试一次。`,
          `The update did not finish: ${String(error)}. Shifu is unchanged; you can try again.`);
        go.textContent = tr("再试一次", "Try Again");
      } finally {
        stop();
      }
    };
  });
}

async function check(manual: boolean): Promise<void> {
  if (installing) {
    card?.removeAttribute("hidden");
    return;
  }
  const result = await invoke<UpdateCheck | null>("update_check", { manual });
  if (!result) return; // preview mocks
  if (result.status === "available") {
    waiting = result;
    paintEntry();
    showAvailable(result);
  }
  else if (manual && result.status === "latest")
    showMessage(tr(`Shifu ${result.current} 已是最新版本。`, `Shifu ${result.current} is up to date.`));
  else if (manual && result.message) showMessage(result.message);
}

function paintEntry(): void {
  if (!entry) return;
  entry.classList.toggle("available", waiting !== null || installing);
  entry.title = installing
    ? tr("正在更新 Shifu：点这里看进度", "Updating Shifu: click to see progress")
    : waiting
    ? tr(`Shifu ${waiting.version} 可以更新了`, `Shifu ${waiting.version} is available`)
    : tr("检查更新…", "Check for Updates…");
  entry.setAttribute("aria-label", entry.title);
}

/** The status bar icon: shows the waiting update's card again, otherwise checks like the menu item. */
export function updateButton(): HTMLButtonElement {
  entry = document.createElement("button");
  entry.className = "icon-btn update-button";
  entry.innerHTML = '<svg width="18" height="18" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9 2.5v8.5M5.5 7.5 9 11l3.5-3.5M3 12.5v1a2 2 0 0 0 2 2h8a2 2 0 0 0 2-2v-1"/></svg>';
  paintEntry();
  entry.addEventListener("click", () => {
    if (installing) card?.removeAttribute("hidden");
    else if (waiting) showAvailable(waiting);
    else checkForUpdates();
  });
  return entry;
}

/** The menu item: always asks, and says so when there is nothing new or the check failed. */
export function checkForUpdates(): void {
  void check(true).catch((error) => showMessage(String(error)));
}

/** Once after launch; failures stay quiet (the menu item reports them). The Computer Use helper inside this app
 *  replaces an installed older one; `notice` gets a message when that should have happened and could not, and once
 *  when the helper moved to the Developer ID signature (macOS then asks for its permissions again). */
export function startUpdateChecks(notice: (text: string) => void): void {
  void invoke<string | null>("computer_helper_sync").then((why) => why && notice(why)).catch(() => {});
  window.setTimeout(() => void check(false).catch((error) => console.warn("update check:", error)), LAUNCH_DELAY_MS);
}
