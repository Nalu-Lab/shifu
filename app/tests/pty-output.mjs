// In-page PTY fixture for the desktop scenes. Keep pending output until a read, and return bytes
// through mockIPC exactly as the native command does. A notice contains only the terminal id.
import { emit } from "@tauri-apps/api/event";

const batches = new Map();

export function send(id, data) {
  if (!batches.has(id)) batches.set(id, []);
  const queue = batches.get(id);
  if (typeof data === "string" && typeof queue.at(-1) === "string") {
    queue[queue.length - 1] += data;
    return;
  }
  queue.push(data);
  return emit("pty-ready", id);
}

export function read(id) {
  const queue = batches.get(id);
  const data = queue?.shift() ?? null;
  if (!queue?.length) batches.delete(id);
  return typeof data === "string" ? new TextEncoder().encode(data).buffer : data;
}
