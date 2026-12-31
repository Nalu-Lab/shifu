/** Updating Shifu from inside the app: a quiet check soon after launch and about once a day while it is open
 *  (`update_check: false` in settings.json turns it off) and 「检查更新…」 in the Shifu menu. Text follows the system language (i18n.ts). */
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { isChinese, tr } from "./i18n";
import { saveDrafts } from "./keptdrafts";
import { drafts, type Draft } from "./store";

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
/** How often an open window asks for the quiet check. The backend lets one through a day, so after a night's sleep the
 *  next one comes within the hour. */
const ASK_AGAIN_MS = 60 * 60_000;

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
let availableVersion: string | null = null;
let entry: HTMLButtonElement | null = null;
/** A manual check is waiting for `update_check`: another click opens its card instead of asking again. */
let asking = false;
/** The last release a check found (the one `update_install` would install): a check that fails offers it again. */
let found: UpdateCheck | null = null;
/** The card shows a failed check: a release that another check finds then takes its place. */
let failed = false;

/** Keep the same card and its live progress listener when it is tucked into the toolbar. */
function setCardOpen(open: boolean, moveFocus = true): void {
  if (!card) return;
  card.hidden = !open;
  paintEntry();
  if (moveFocus) {
    const target = open ? card.querySelector<HTMLButtonElement>(".update-collapse") : entry;
    target?.focus({ preventScroll: true });
  }
}

function button(label: string, primary: boolean, run: (click: MouseEvent) => void): HTMLButtonElement {
  const b = document.createElement("button");
  b.className = primary ? "btn primary" : "btn";
  b.textContent = label;
  b.addEventListener("click", run);
  return b;
}

/** Fills the card. One that is already up is filled in place: it stays open or minimized, and its head (with the
 *  focus, if the Minimize button has it) is kept. */
function showCard(heading: string, fill: (body: HTMLElement) => void): void {
  if (!card) {
    card = document.createElement("div");
    card.className = "update-card";
    card.id = "update-card";
    card.setAttribute("role", "dialog");
    card.setAttribute("aria-labelledby", "update-card-title");
    card.setAttribute("aria-live", "polite");
    const head = document.createElement("div");
    head.className = "update-head";
    const title = document.createElement("strong");
    title.className = "update-title";
    title.id = "update-card-title";
    const collapse = button(tr("收起", "Minimize"), false, () => setCardOpen(false));
    collapse.classList.add("update-collapse");
    collapse.title = tr("收起到左侧工具栏", "Minimize to the left toolbar");
    head.append(title, collapse);
    card.append(head);
    card.addEventListener("keydown", (event) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        setCardOpen(false);
      }
    });
    document.body.append(card);
  }
  const head = card.firstElementChild!;
  while (head.nextSibling) head.nextSibling.remove();
  head.querySelector(".update-title")!.textContent = heading;
  failed = false;
  fill(card);
  paintEntry();
}

function closeCard(): void {
  card?.remove();
  card = null;
  paintEntry();
  entry?.focus({ preventScroll: true });
}

/** A line of text with its buttons, if any (none while checking). */
function showMessage(text: string, ...actions: HTMLButtonElement[]): void {
  availableVersion = null;
  showCard(tr("Shifu 更新", "Shifu Updates"), (body) => {
    const p = document.createElement("p");
    p.className = "update-message";
    p.textContent = text;
    body.append(p);
    if (!actions.length) return;
    const row = document.createElement("div");
    row.className = "update-actions";
    row.append(...actions);
    body.append(row);
  });
}

const okButton = (): HTMLButtonElement => button(tr("好", "OK"), true, closeCard);

/** One draft: this text in this place. Another place may have the same name, and the same place other text later. */
const draftKey = ({ field, of, text }: Draft): string => JSON.stringify([field, of, text]);

/** Where they are, each name once, with how many when there are more. */
function draftNames(list: readonly Draft[]): string {
  const count = new Map<string, number>();
  for (const { label } of list) count.set(label, (count.get(label) ?? 0) + 1);
  return [...count].map(([label, n]) => n > 1 ? tr(`${label}（${n} 处）`, `${label} (${n})`) : label).join(tr("、", ", "));
}

function showAvailable(check: UpdateCheck): void {
  availableVersion = check.version;
  showCard(tr(`Shifu ${check.version} 可以更新了`, `Shifu ${check.version} is available`), (body) => {
    const sub = document.createElement("div");
    sub.className = "update-sub";
    sub.textContent = tr(`现在是 ${check.current}`, `You have ${check.current}`) + (check.date ? ` · ${check.date}` : "");
    body.append(sub);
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
    // The restart moves what is typed and not sent to a notice (keptdrafts.ts), where it can only be copied from, so the
    // card names it before anything is installed, and "Update Anyway" is for the drafts it named and no other, in this one
    // attempt. A double click, or Enter held down, does not answer.
    let named = new Set<string>(), promised = false;
    const go = button(tr("更新并重启", "Update and Restart"), true, (click) => {
      const typed = drafts(), kept = saveDrafts();
      if (!typed.length || (click.detail < 2 && kept === promised && typed.every((d) => named.has(draftKey(d))))) { void install(); return; }
      named = new Set(typed.map(draftKey));
      promised = kept;
      status.hidden = false;
      status.classList.add("error");
      const names = draftNames(typed);
      status.textContent = kept ? tr(`写了还没发送或保存：${names}。最好先发送或保存。现在就更新的话，重启后这些字在侧栏的通知里。`,
        `Typed and not sent or saved yet: ${names}. Best send or save it first. If you update now, it is in a sidebar notice after the restart.`)
        : tr(`写了还没发送或保存：${names}。没能暂存，重启后这些字就没有了。先发送、保存或复制，再更新。`,
          `Typed and not sent or saved yet: ${names}. It could not be kept, so the restart loses it. Send, save or copy it first.`);
      go.textContent = tr("仍要更新", "Update Anyway");
    });
    go.addEventListener("keydown", (e) => { if (e.repeat) e.preventDefault(); });
    row.append(go);
    body.append(safe, bar, status, row);

    const install = async () => {
      named.clear();
      installing = true;
      paintEntry();
      row.hidden = true;
      status.hidden = bar.hidden = false;
      status.classList.remove("error");
      status.textContent = tr("正在连接…", "Connecting…");
      let stop: UnlistenFn | undefined;
      try {
        stop = await listen<Progress>("update-progress", ({ payload }) => {
          status.textContent = progressText(payload);
          if (payload.phase === "download" && payload.total) bar.value = payload.downloaded / payload.total;
          else bar.removeAttribute("value");
        });
        await invoke("update_install");
      } catch (error) {
        installing = false;
        setCardOpen(true, false);
        row.hidden = false;
        bar.hidden = true;
        status.classList.add("error");
        status.textContent = tr(`更新没有完成：${String(error)}。Shifu 还是原来的版本，可以再试一次。`,
          `The update did not finish: ${String(error)}. Shifu is unchanged; you can try again.`);
        go.textContent = tr("再试一次", "Try Again");
      } finally {
        stop?.();
      }
    };
  });
}

/** A manual check puts up its card at once and fills it in place with the answer, open or minimized as the user
 *  left it; another manual check while it waits opens that card. The automatic one shows only a new release, also in
 *  a card that is up for something else or for an older one. A failure never drops a release the other check found,
 *  whichever answers first. */
async function check(manual: boolean): Promise<void> {
  if (installing || asking) {
    if (manual) setCardOpen(true);
    return;
  }
  if (manual) {
    showMessage(tr("正在检查更新…", "Checking for updates…"));
    setCardOpen(true);
  }
  const shown = card;
  // A late answer must not replace a card that has changed since, or one that is downloading.
  const superseded = () => card !== shown || installing;
  let result: UpdateCheck | null;
  if (manual) asking = true;
  try {
    result = await invoke<UpdateCheck | null>("update_check", { manual });
  } catch (error) {
    if (!manual || found) console.warn("update check:", error);
    if (!manual || superseded()) return;
    if (found) showAvailable(found);
    else {
      showMessage(String(error), button(tr("好", "OK"), false, closeCard), button(tr("再试一次", "Try Again"), true, checkForUpdates));
      failed = true;
    }
    return;
  } finally {
    if (manual) asking = false;
  }
  // Not while installing: a failed install puts its own release back as the one to install.
  if (result?.status === "available" && !installing) found = result;
  else if (manual && result?.status === "latest") found = null;
  if (superseded() && !(failed && result?.status === "available")) return;
  if (result?.status === "available") {
    // The one the card offers already stays as it is, with what it says and asks.
    if (manual || result.version !== availableVersion) showAvailable(result);
  } else if (!manual) return;
  else if (result?.status === "latest")
    showMessage(tr(`Shifu ${result.current} 已是最新版本。`, `Shifu ${result.current} is up to date.`), okButton());
  else showMessage(result?.message ?? tr("没有拿到检查结果。", "The check returned no result."), okButton());
}

function paintEntry(): void {
  if (!entry) return;
  const open = !!card && !card.hidden;
  entry.classList.toggle("available", availableVersion !== null || installing);
  entry.setAttribute("aria-expanded", String(open));
  if (card) entry.setAttribute("aria-controls", card.id);
  else entry.removeAttribute("aria-controls");
  if (open) entry.title = tr("收起更新卡", "Minimize update card");
  else if (installing) entry.title = tr("查看更新进度", "Show update progress");
  else if (availableVersion) entry.title = tr(`Shifu ${availableVersion} 可以更新了`, `Shifu ${availableVersion} is available`);
  else if (card) entry.title = tr("显示更新信息", "Show update information");
  else entry.title = tr("检查更新…", "Check for Updates…");
  entry.setAttribute("aria-label", entry.title);
}

/** The toolbar entry toggles the same card, or starts a check when there is no card yet. */
export function updateButton(): HTMLButtonElement {
  entry = document.createElement("button");
  entry.className = "icon-btn update-button";
  entry.setAttribute("aria-haspopup", "dialog");
  entry.innerHTML = '<svg width="18" height="18" viewBox="0 0 18 18" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9 2.5v8.5M5.5 7.5 9 11l3.5-3.5M3 12.5v1a2 2 0 0 0 2 2h8a2 2 0 0 0 2-2v-1"/></svg>';
  paintEntry();
  entry.addEventListener("click", () => {
    if (card) setCardOpen(card.hidden);
    else checkForUpdates();
  });
  return entry;
}

/** The menu item: asks (or opens the card of the check still waiting), and says so when there is nothing new or the
 *  check failed. */
export function checkForUpdates(): void {
  void check(true);
}

/** Soon after launch and then for as long as the window is open; failures stay quiet (the menu item reports them). The Computer Use helper inside this app
 *  replaces an installed older one; `notice` gets a message when that should have happened and could not, and once
 *  when the helper moved to the Developer ID signature (macOS then asks for its permissions again). */
export function startUpdateChecks(notice: (text: string) => void): void {
  void invoke<string | null>("computer_helper_sync").then((why) => why && notice(why)).catch(() => {});
  window.setTimeout(() => {
    void check(false);
    window.setInterval(() => void check(false), ASK_AGAIN_MS);
  }, LAUNCH_DELAY_MS);
}
