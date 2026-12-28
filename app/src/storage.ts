import { invoke } from "@tauri-apps/api/core";
import { getAgents } from "./store";
import { tr } from "./i18n";
import "./storage.css";

export interface DiskTotal { allocated: number; file_bytes: number; files: number }
export interface StorageReading {
  machine: string;
  measured_at: number;
  roots: Record<string, string>;
  unit: string;
  complete: boolean;
  totals: Record<string, DiskTotal>;
  linked: DiskTotal;
  linked_sessions: number;
  linked_key: string;
  issues: Record<string, number>;
}

const KEY = "shifu.storageSummary.v1";
const CATEGORIES = ["sessions", "archived_sessions", "databases", "attachments", "drops", "screenshots"] as const;
let scanSerial = 0;

export function diskBytes(bytes: number): string {
  if (Math.abs(bytes) >= 1e9) return `${(bytes / 1e9).toFixed(2)} GB`;
  if (Math.abs(bytes) >= 1e6) return `${(bytes / 1e6).toFixed(2)} MB`;
  if (Math.abs(bytes) >= 1e3) return `${(bytes / 1e3).toFixed(1)} kB`;
  return `${bytes} B`;
}

export function sameScope(a: StorageReading, b: StorageReading): boolean {
  return !!a.machine && a.machine === b.machine && a.unit === b.unit
    && CATEGORIES.every(key => a.roots[key] === b.roots[key]);
}

export function comparable(a: StorageReading, b: StorageReading): boolean { return a.complete && b.complete && sameScope(a, b); }

export function saveSummary(reading: StorageReading, store: Pick<Storage, "setItem"> | undefined): void {
  if (!reading.complete) return;
  // Fixed aggregate fields only: no per-file paths, lists, previews, messages or per-conversation timeline.
  const roots = Object.fromEntries(CATEGORIES.map(key => [key, reading.roots[key]]));
  const totals = Object.fromEntries(CATEGORIES.map(key => [key, reading.totals[key]]));
  store?.setItem(KEY, JSON.stringify({ machine: reading.machine, measured_at: reading.measured_at, roots, unit: reading.unit,
    complete: true, totals, linked: reading.linked, linked_sessions: reading.linked_sessions, linked_key: reading.linked_key, issues: {} }));
}

export function loadSummary(store: Pick<Storage, "getItem"> | undefined): StorageReading | null {
  try {
    const value = JSON.parse(store?.getItem(KEY) ?? "null") as StorageReading | null;
    const validTotal = (t: DiskTotal | undefined) => !!t && [t.allocated, t.file_bytes, t.files].every(n => Number.isSafeInteger(n) && n >= 0);
    return value?.complete === true && typeof value.machine === "string" && typeof value.unit === "string"
      && typeof value.linked_key === "string" && Number.isSafeInteger(value.measured_at)
      && CATEGORIES.every(key => typeof value.roots?.[key] === "string" && validTotal(value.totals?.[key]))
      && validTotal(value.linked) ? value : null;
  } catch { return null; }
}

/** One native scan at a time. Closing invalidates the response before asking the worker to stop. */
export class StorageScan {
  private active: { id: string; promise: Promise<void> } | null = null;
  private generation = 0;
  private shown = false;
  constructor(private readonly fetch: (id: string) => Promise<StorageReading>,
    private readonly cancel: (id: string) => Promise<unknown>,
    private readonly accept: (reading: StorageReading) => void,
    private readonly fail: (error: unknown) => void) {}

  open(): Promise<void> {
    if (this.shown && this.active) return this.active.promise;
    this.shown = true;
    const generation = ++this.generation;
    const previous = this.active?.promise;
    const id = `storage-${Date.now()}-${++scanSerial}`;
    const promise = (async () => {
      // A cancelled native worker retains its slot until it has actually stopped.
      if (previous) await previous;
      if (!this.shown || generation !== this.generation) return;
      try {
        const reading = await this.fetch(id);
        if (this.shown && generation === this.generation) this.accept(reading);
      } catch (error) {
        if (this.shown && generation === this.generation) this.fail(error);
      }
    })().finally(() => { if (this.active?.id === id) this.active = null; });
    this.active = { id, promise };
    return promise;
  }

  close(): void {
    this.shown = false;
    ++this.generation;
    if (this.active) void this.cancel(this.active.id).catch(() => {});
  }
}

function category(key: string): string {
  switch (key) {
    case "sessions": return tr("Codex 会话目录", "Codex session directory");
    case "archived_sessions": return tr("Codex 归档会话目录", "Codex archived session directory");
    case "databases": return tr("共享数据库（另列）", "Shared databases (separate)");
    case "attachments": return tr("Codex 用户附件", "Codex user attachments");
    case "drops": return tr("Shifu 用户附件", "Shifu user attachments");
    default: return tr("临时截图", "Temporary screenshots");
  }
}

export function issueLabel(key: string): string {
  switch (key) {
    case "cloud_placeholder": return tr("云端文件未落地，未下载", "Cloud placeholders excluded; not downloaded");
    case "unreadable_or_link": return tr("无权限或链接已排除", "Unreadable entries or links excluded");
    case "unreadable": return tr("无法读取目录或元数据", "Directory or metadata unreadable");
    case "changed": return tr("扫描期间文件或目录发生变化", "Files or directories changed during inspection");
    case "unindexed_session_file": return tr("文件未在会话索引中，归属未确认", "Session files absent from metadata index; ownership unknown");
    case "linked_session_missing": return tr("关联会话未全部找到", "Some linked sessions could not be resolved");
    case "linked_path_missing_or_outside_roots": return tr("关联路径缺失或超出所选目录", "Linked paths missing or outside selected roots");
    case "metadata_database_unavailable": return tr("会话元数据库不可用", "Session metadata database unavailable");
    case "metadata_schema_unavailable": return tr("会话元数据结构无法核对", "Session metadata schema could not be verified");
    case "metadata_reader_sidecars_unavailable": return tr("WAL 读取所需的本机辅助文件不可用，未新建文件", "Local WAL reader sidecars unavailable; no files created");
    case "metadata_reader_unavailable": return tr("只读元数据查询不可用或超时，未改动文件", "Read-only metadata query unavailable or timed out; files unchanged");
    case "metadata_output_limit": return tr("元数据超过本次读取上限", "Metadata exceeded this inspection's output limit");
    default: return tr("不支持的文件类型已排除", "Unsupported file types excluded");
  }
}

let opened: HTMLDialogElement | null = null;
let dismissOpened: (() => void) | null = null;

export function storageMenu(payload: string): boolean {
  if (!opened?.open) return false;
  if (payload === "close") dismissOpened?.();
  return true;
}

export function storageButton(): HTMLButtonElement {
  const button = Object.assign(document.createElement("button"), { type: "button", className: "membar-storage", textContent: tr("查看本机占用", "Inspect This Mac") });
  button.addEventListener("click", event => { event.stopPropagation(); showStorage(button); });
  return button;
}

export function showStorage(anchor: HTMLElement): void {
  if (opened) { opened.focus(); return; }
  const dialog = document.createElement("dialog");
  opened = dialog;
  dialog.className = "storage-dialog";
  dialog.setAttribute("aria-label", tr("查看本机占用", "Inspect This Mac"));
  const heading = Object.assign(document.createElement("h2"), { textContent: tr("查看本机占用", "Inspect This Mac") });
  const status = Object.assign(document.createElement("p"), { textContent: tr("正在核对本机文件元数据…", "Inspecting local file metadata…") });
  status.setAttribute("role", "status");
  const content = Object.assign(document.createElement("div"), { className: "storage-content" });
  const close = Object.assign(document.createElement("button"), { type: "button", className: "btn", textContent: tr("关闭", "Close") });
  const refresh = Object.assign(document.createElement("button"), { type: "button", className: "btn", textContent: tr("重新查看", "Inspect Again"), disabled: true });
  const actions = Object.assign(document.createElement("div"), { className: "storage-actions" });
  actions.append(refresh, close);
  dialog.append(heading, status, content, actions);
  let store: Storage | undefined;
  try { store = globalThis.localStorage; } catch { /* Inspection still works without persistence. */ }
  let previous = loadSummary(store);
  const paint = (reading: StorageReading, saved = false) => {
    content.replaceChildren();
    const shown = !reading.complete && previous && sameScope(reading, previous) ? previous : reading;
    const stamp = document.createElement("p");
    stamp.textContent = `${saved || shown !== reading ? tr("上次完整统计", "Last complete reading") : tr("统计时间", "Measured")}: ${new Date(shown.measured_at * 1000).toLocaleString()}`;
    content.append(stamp);
    const table = document.createElement("table");
    const head = document.createElement("tr");
    for (const text of [tr("范围", "Scope"), tr("磁盘占用", "Allocated disk space"), tr("文件字节数", "File bytes"), tr("文件数", "Files")]) {
      const cell = document.createElement("th"); cell.textContent = text; head.append(cell);
    }
    table.append(head);
    const row = (name: string, total: DiskTotal, root = "", delta?: number) => {
      const line = document.createElement("tr");
      const label = document.createElement("td"); label.textContent = name;
      if (root) { const path = document.createElement("small"); path.textContent = root; label.append(path); }
      line.append(label);
      const values = [diskBytes(total.allocated) + (delta === undefined ? "" : ` (${delta >= 0 ? "+" : ""}${diskBytes(delta)})`), diskBytes(total.file_bytes), String(total.files)];
      for (const text of values) { const cell = document.createElement("td"); cell.textContent = text; line.append(cell); }
      table.append(line);
    };
    const compare = !saved && previous && comparable(reading, previous) ? previous : null;
    for (const key of CATEGORIES) {
      row(category(key), shown.totals[key], shown.roots[key], compare ? shown.totals[key].allocated - compare.totals[key].allocated : undefined);
      if (key === "archived_sessions" && shown.complete) row(tr(`其中 Shifu 关联（${shown.linked_sessions} 个会话）`, `Shifu-linked subset (${shown.linked_sessions} sessions)`), shown.linked, tr("已计入上方会话目录，不相加", "Included in the session directories above; do not add"), compare?.linked_key === shown.linked_key ? shown.linked.allocated - compare.linked.allocated : undefined);
    }
    content.append(table);
    const note = document.createElement("p");
    note.textContent = tr("MB、GB 为十进制。磁盘块按文件身份去重；APFS 共享块和内容一致的副本未核对。成果文件与开发构建不在此次范围内。", "MB and GB are decimal. File identities are counted once; APFS shared blocks and byte-identical copies are not verified. Deliverables and developer builds are outside this scope.");
    content.append(note);
    if (!reading.complete) {
      const incomplete = document.createElement("p");
      incomplete.textContent = shown !== reading
        ? tr("本次统计不完整。上表保留上次完整统计，不计算本次变化。", "This reading is incomplete. The table retains the last complete reading; no change is calculated.")
        : tr("本次统计不完整。上表仅列已观察到的文件；Shifu 关联占用未完整核对，不计算变化。", "This reading is incomplete. The table includes observed files only; the Shifu-linked subset is not fully verified. No change is calculated.");
      content.append(incomplete);
      for (const [key, count] of Object.entries(reading.issues)) { const line = document.createElement("p"); line.textContent = `${issueLabel(key)}: ${count}`; content.append(line); }
      if (previous) { const old = document.createElement("p"); old.textContent = `${sameScope(reading, previous) ? tr("上次完整统计", "Last complete reading") : tr("保留的完整统计属于其他范围", "Saved complete reading belongs to a different scope")}: ${new Date(previous.measured_at * 1000).toLocaleString()}`; content.append(old); }
    }
  };
  if (previous) paint(previous, true);
  const scan = new StorageScan(id => invoke<StorageReading>("storage_inspect", { id, sessionIds: getAgents().filter(a => a.kind === "codex" && a.session_id).map(a => a.session_id!) }),
    id => invoke("storage_cancel", { id }), reading => {
      if (!dialog.open) return;
      paint(reading);
      status.textContent = reading.complete ? tr("统计完整", "Complete reading") : tr("统计不完整", "Incomplete reading");
      if (reading.complete) { try { saveSummary(reading, store); } catch { /* Keep the reading visible if persistence fails. */ } previous = reading; }
      refresh.disabled = false;
    }, error => {
      if (!dialog.open) return;
      status.textContent = String(error) === "storage_scan_busy" ? tr("上次扫描仍在停止，请稍后重新查看。", "The previous inspection is still stopping. Try again shortly.") : tr("无法完成统计。保留上次完整统计。", "Inspection could not finish. The last complete reading is retained.");
      refresh.disabled = false;
    });
  refresh.addEventListener("click", () => { refresh.disabled = true; status.textContent = tr("正在核对本机文件元数据…", "Inspecting local file metadata…"); void scan.open(); });
  const dismiss = () => { scan.close(); dialog.close(); };
  dismissOpened = dismiss;
  close.addEventListener("click", dismiss);
  dialog.addEventListener("cancel", () => scan.close());
  dialog.addEventListener("close", () => {
    scan.close(); content.replaceChildren(); dialog.remove(); opened = null; dismissOpened = null;
    // Process Monitor refreshes its rows while the modal is open; its original button may be detached or hidden.
    const target = anchor.isConnected && !anchor.closest("#process-monitor") ? anchor : document.querySelector<HTMLElement>(".membar-line");
    target?.focus();
  });
  document.body.append(dialog);
  dialog.showModal();
  close.focus({ preventScroll: true });
  dialog.scrollTop = 0;
  void scan.open();
}
