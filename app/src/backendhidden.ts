/** Tells the backend whether the window can be seen (performance plan, row 10): the loops only the window shows
 *  (limits, usage readers, full screen, computer-use record) slow down while it is hidden and run again at once when
 *  it shows (`hidden.rs`). Sent once now and once per change of `document.hidden`. */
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
