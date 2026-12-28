import { mockIPC } from "@tauri-apps/api/mocks";
import { setChinese } from "../../src/i18n";
import { setTheme, PRESETS } from "../../src/theme";
import { storageButton, storageMenu, type StorageReading } from "../../src/storage";
import "../../src/style.css";

declare global {
  interface Window { webkit?: { messageHandlers: { result: { postMessage(value: string): void } } } }
}

const turn = () => new Promise<void>(resolve => {
  const channel = new MessageChannel();
  channel.port1.onmessage = () => { channel.port1.close(); channel.port2.close(); resolve(); };
  channel.port2.postMessage(null);
});
const wait = async () => { await turn(); await turn(); };
// Chromium queues the dialog close event independently of MessageChannel turns.
// Listen before dismissing so that cleanup and focus restoration have run.
const closed = (dialog: HTMLDialogElement) => new Promise<void>(resolve => {
  dialog.addEventListener("close", () => resolve(), { once: true });
});

export async function runStorageScene(): Promise<string> {
  localStorage.clear();
  const calls: string[] = [];
  const totals = { allocated: 100_000_000, file_bytes: 100_000_000, files: 3 };
  const keys = ["sessions", "archived_sessions", "databases", "attachments", "drops", "screenshots"];
  const sample: StorageReading = { machine: "fixture-mac", measured_at: 1700000000, roots: Object.fromEntries(keys.map(key => [key, `/isolated/local/${key}`])),
    unit: "bytes-decimal", complete: true, totals: Object.fromEntries(keys.map(key => [key, { ...totals }])),
    linked: { allocated: 30_000_000, file_bytes: 30_000_000, files: 2 }, linked_key: "same-set", linked_sessions: 2, issues: {} };
  let pending: ((reading: StorageReading) => void) | null = null;
  let slow = false;
  let partial = false;
  mockIPC(async command => {
    calls.push(command);
    if (command === "storage_inspect") {
      if (slow) return new Promise<StorageReading>(resolve => { pending = resolve; });
      if (partial) return { ...sample, complete: false, measured_at: 1800000000, issues: { changed: 1 }, totals: Object.fromEntries(keys.map(key => [key, { allocated: 0, file_bytes: 0, files: 0 }])) };
      return sample;
    }
    if (command === "storage_cancel") return null;
    throw new Error(`unexpected IPC ${command}`);
  });
  let checks = 0;
  const assert = (value: unknown, message: string) => { if (!value) throw new Error(message); checks++; };
  for (const chinese of [true, false]) {
    for (const light of [false, true]) {
      setChinese(chinese);
      setTheme(PRESETS[light ? 4 : 0].theme);
      const anchor = storageButton();
      document.body.append(anchor);
      anchor.click(); anchor.click();
      await wait();
      const dialog = document.querySelector<HTMLDialogElement>(".storage-dialog")!;
      assert(dialog?.open, "dialog is open");
      assert(document.querySelectorAll(".storage-dialog").length === 1, "repeated open must share one dialog");
      assert(dialog.textContent?.includes(chinese ? "磁盘占用" : "Allocated disk space"), "glossary allocation label");
      assert(dialog.textContent?.includes("30.00 MB"), "linked subset is visible");
      assert(dialog.textContent?.includes(chinese ? "不相加" : "do not add"), "subset accounting is explicit");
      assert(dialog.getBoundingClientRect().right <= innerWidth, "dialog stays within viewport");
      assert(dialog.querySelector("h2")!.getBoundingClientRect().top >= dialog.getBoundingClientRect().top, "heading is visible when opened");
      const buttons = dialog.querySelectorAll<HTMLButtonElement>("button");
      assert(!buttons[0].disabled && !buttons[1].disabled, "both dialog controls are usable");
      assert(buttons[1].getBoundingClientRect().bottom <= innerHeight, "Close stays visible without scrolling");
      buttons[0].click();
      await wait();
      assert(dialog.textContent?.includes("+0 B"), "complete same-scope repeat compares allocations");
      const dismissed = closed(dialog);
      buttons[1].click();
      await dismissed;
      assert(!document.querySelector(".storage-dialog"), "Close dismisses the panel");
      assert(document.activeElement === anchor, "focus returns to invoking control");
      anchor.remove();
    }
  }
  const before = localStorage.getItem("shifu.storageSummary.v1");
  partial = true;
  const partialAnchor = storageButton(); document.body.append(partialAnchor); partialAnchor.click(); await wait();
  const partialDialog = document.querySelector<HTMLDialogElement>(".storage-dialog")!;
  assert(partialDialog.textContent?.includes("Incomplete reading"), "partial status is visible");
  assert(partialDialog.textContent?.includes("30.00 MB"), "partial reading retains previous complete subset");
  assert(!partialDialog.textContent?.includes("(+"), "partial reading shows no change estimate");
  assert(localStorage.getItem("shifu.storageSummary.v1") === before, "partial reading never replaces complete summary");
  const partialClosed = closed(partialDialog);
  partialDialog.close(); await partialClosed; partialAnchor.remove(); partial = false;
  const monitor = Object.assign(document.createElement("button"), { className: "membar-line", textContent: "Process Monitor" });
  const refreshedList = Object.assign(document.createElement("div"), { id: "process-monitor" });
  const detachedAnchor = storageButton(); refreshedList.append(detachedAnchor); document.body.append(monitor, refreshedList);
  detachedAnchor.click(); await wait(); refreshedList.remove();
  const refreshedDialog = document.querySelector<HTMLDialogElement>(".storage-dialog")!;
  const refreshedClosed = closed(refreshedDialog);
  refreshedDialog.close(); await refreshedClosed;
  assert(document.activeElement === monitor, "focus returns to Process Monitor after its row was refreshed");
  monitor.remove();
  slow = true;
  const anchor = storageButton(); document.body.append(anchor); anchor.click();
  await wait();
  const dialog = document.querySelector<HTMLDialogElement>(".storage-dialog")!;
  const slowClosed = closed(dialog);
  dialog.querySelectorAll<HTMLButtonElement>("button")[1].click();
  (pending as ((reading: StorageReading) => void) | null)?.({ ...sample, measured_at: 1800000000 });
  await slowClosed;
  await wait();
  assert(calls.includes("storage_cancel"), "Close cancels an in-flight native inspection");
  assert(localStorage.getItem("shifu.storageSummary.v1") === before, "late response never persists");
  assert(!document.querySelector(".storage-dialog"), "late response never reopens UI");
  // Leave a rendered page available to an offscreen visual capture.
  slow = false; anchor.click(); await wait();
  assert(storageMenu("new-task"), "workspace-changing native commands are consumed while inspection is open");
  const menuClosed = closed(document.querySelector<HTMLDialogElement>(".storage-dialog")!);
  assert(storageMenu("close"), "native Close is routed to the modal");
  await menuClosed;
  assert(!document.querySelector(".storage-dialog"), "native Close dismisses the modal");
  anchor.click(); await wait();
  assert(calls.every(command => command === "storage_inspect" || command === "storage_cancel"), "no agent or content IPC");
  return `${checks} storage UI assertions; Chinese/English, dark/light, refresh, subset totals, partial-reading retention, close cancellation and late-result persistence`;
}

if (location.search.includes("offscreen")) {
  runStorageScene().then(evidence => window.webkit?.messageHandlers.result.postMessage(`PASS ${evidence}`))
    .catch(error => window.webkit?.messageHandlers.result.postMessage(`FAIL ${String(error)}`));
}
