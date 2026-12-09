/** Tells the backend whether the window can be seen (performance plan, row 10): its polling loops (tmux's pane
 *  table, transcripts, limits, full screen, computer use) slow down while the window is hidden and read again at once
 *  when it shows (`hidden.rs`). Sent once now and once per change of `document.hidden`. */
import type { Visible } from "./visibility";

export function reportHidden(send: (hidden: boolean) => void, doc: Visible = document): void {
  let sent = doc.hidden;
  send(sent);
  doc.addEventListener("visibilitychange", () => {
    if (doc.hidden === sent) return;
    sent = doc.hidden;
    send(sent);
  });
}
