// In-page PTY fixture for the desktop scenes. Keep pending output until a read, and return bytes
// through mockIPC exactly as the native command does. A notice contains only the terminal id.
import { emit } from "@tauri-apps/api/event";

const batches = new Map();

export function send(id, data) {
  const batch = typeof data === "string" ? new TextEncoder().encode(data).buffer : data;
  if (!batches.has(id)) batches.set(id, []);
  batches.get(id).push(batch);
  return emit("pty-ready", id);
}

export function read(id) {
  return batches.get(id)?.shift() ?? null;
}
