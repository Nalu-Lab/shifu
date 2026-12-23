/** "Not now" on a Waiting row (decision queue step 5): a small button at the end of the row's action line (after its
 *  answer buttons and Reply…, so the title has the first line) opens the times of snooze.ts over the rows (it does not
 *  change the row's height, so the list does not move under the pointer); a time puts the wait the row showed aside
 *  until then. Every press, the button's and each time's, is bound to the wait under the pointer when it began
 *  (onetap.ts), like the row's other buttons. Under the times, a finished turn that asks nothing has "Done, let it
 *  rest" (#542), which ends its wait instead of putting it off. A press refused closes the times, so what the row says is not under
 *  them. */
import { agentsList, restWait, snoozeWait } from "./api";
import { type AgentView, displayKey } from "./format";
import { tr } from "./i18n";
import { MOVED, bindPress, movedText, noteMovedAround, overRows, takePress } from "./onetap";
import { snoozeChoices, snoozeIdentity } from "./snooze";
import { getAgents, receiveAgents, reportError } from "./store";

const changed = () => tr("等待内容已变化，没有推迟", "The wait changed. Nothing was snoozed.");
const notRested = () => tr("等待内容已变化，它还在等你", "The wait changed. It was not let rest.");
const draftFirst = (hidden: boolean) => hidden
  ? tr("先处理这个：你写了一半的答复还留着，之后会回来", "Answer this first. The answer you started is kept and comes back after it.")
  : tr("先发送或取消写了一半的回复", "Send or cancel the reply you started first.");

/** Whether the wait `agent` shows can be let rest: a finished turn, by its recorded kind and by the row's own reading
 *  of its last line, with no question to the person open. The backend checks the wait again (src/rest.rs). */
export const canRest = (agent: AgentView): boolean =>
  !!snoozeIdentity(agent) && agent.status === "needs_reply" && agent.wait_kind === "turn_done" && !agent.ask
  && displayKey(agent) !== "asked";

export class NotNow {
  readonly element = document.createElement("span");
  /** What a press said; under the row's action line, empty most of the time. */
  readonly status = document.createElement("div");
  private readonly open = document.createElement("button");
  private readonly menu = document.createElement("div");
  private agent: AgentView | null = null;
  private identity: string | null = null;
  /** The wait whose press was refused as stale and said so: the replacement of that wait, which comes with the next
   *  list, leaves the words standing. */
  private refused: string | null = null;
  private busy = false;
  private readonly outside = (e: PointerEvent) => {
    if (!this.element.contains(e.target as Node)) this.close();
  };

  /** `hasDraft` says whether the row holds an answer typed and not sent: the row leaves the list when snoozed, and its
   *  editors with it, so it is not snoozed until the draft is sent or cancelled. `hidden`: an approval or a menu keeps
   *  that draft out of sight. */
  constructor(private readonly hasDraft: () => boolean = () => false, private readonly hidden: () => boolean = () => false) {
    this.element.className = "wait-snooze";
    this.element.hidden = true;
    this.status.className = "wait-snooze-status";
    this.status.setAttribute("role", "status");
    this.open.type = "button";
    this.open.className = "wait-snooze-open";
    this.open.textContent = tr("稍后", "Not now");
    this.open.setAttribute("aria-haspopup", "menu");
    this.open.setAttribute("aria-expanded", "false");
    this.menu.className = "wait-snooze-menu";
    this.menu.setAttribute("role", "menu");
    this.menu.hidden = true;
    // A scroll that leaves Not now under the pointer (as opening its times can) is spared for it and its times.
    bindPress(this.open, () => this.identity, this.element);
    this.open.addEventListener("click", (e) => {
      const pressed = takePress(this.open, e);
      // Refused, it closes its times as a second press would, so they do not cover what the row says.
      if (pressed === MOVED) { this.refuse(movedText()); return; }
      if (!this.sameWait(pressed)) return;
      if (this.menu.hidden && this.draftHeld()) return;
      if (this.menu.hidden) this.show(); else this.close();
    });
    this.element.append(this.open, this.menu);
    // Keyboard focus that moves on past the times closes them, so it never rests on a button they cover (the next
    // row's answers lie under them). Focus that goes nowhere (a press on something that takes no focus) leaves them
    // open: the outside press closes them, and a press on a time is a pick.
    this.element.addEventListener("focusout", (e) => {
      const to = e.relatedTarget;
      if (!this.menu.hidden && to instanceof Node && !this.element.contains(to)) this.close();
    });
    // The row opens its conversation on a click; a press here is this control's own.
    this.element.addEventListener("click", (e) => e.stopPropagation());
    this.element.addEventListener("keydown", (e) => {
      e.stopPropagation();
      if (e.key === "Escape" && !this.menu.hidden) { e.preventDefault(); this.close(); this.open.focus(); }
    });
  }

  update(agent: AgentView): void {
    agent = getAgents().find((current) => current.name === agent.name) ?? agent;
    this.agent = agent;
    const identity = snoozeIdentity(agent);
    if (identity === this.identity) return;
    const told = this.refused !== null && this.refused === this.identity;
    this.refused = null;
    this.identity = identity;
    this.close();
    if (!told) this.say("");
    this.element.hidden = !identity;
  }

  private draftHeld(): boolean {
    if (!this.hasDraft()) return false;
    this.close();
    this.reveal(draftFirst(this.hidden()));
    return true;
  }

  private say(text: string): void {
    this.status.textContent = text;
  }

  /** Whether the row still shows the wait a press began on (null: a click with no press, onetap.ts). */
  private sameWait(pressed: string | null, text = changed()): boolean {
    if (pressed === null || pressed === this.identity) return true;
    this.reveal(text);
    return false;
  }

  private show(): void {
    this.menu.replaceChildren();
    for (const choice of snoozeChoices(new Date())) {
      this.item(choice.key, choice.label, changed, () => {
        // The time as of the press, not as of opening the menu; one no longer offered (evening passed) snoozes nothing.
        const now = snoozeChoices(new Date()).find((c) => c.key === choice.key);
        if (!now) { this.refuse(tr("这个时间已经过了，没有推迟", "That time has passed. Nothing was snoozed.")); return; }
        void this.end((name, waitId) => snoozeWait(name, waitId, now.until), changed, tr("没能推迟", "Could not snooze it."));
      });
    }
    if (this.agent && canRest(this.agent)) {
      this.item("rest", tr("做完了，让它歇着", "Done, let it rest"), notRested, () => {
        // A question asked since the menu opened keeps the wait's id.
        if (!this.agent || !canRest(this.agent)) { this.refuse(notRested()); return; }
        void this.end(restWait, notRested, tr("没能让它歇着", "Could not let it rest."));
      }).classList.add("wait-rest");
    }
    this.menu.classList.remove("up");
    this.menu.hidden = false;
    overRows(this.menu, true);
    // Anchored at Not now's right edge, the times would run past the row's left edge in a narrow sidebar with large
    // text: there they are as wide as the room the row leaves them, and their labels wrap. Set in the row's own
    // (unzoomed) pixels; the sidebar's text size zooms what is drawn.
    for (const k of ["boxSizing", "minWidth", "maxWidth"] as const) this.menu.style[k] = "";
    const row = this.element.closest<HTMLElement>(".wait-row");
    if (row) {
      const [r, m] = [row.getBoundingClientRect(), this.menu.getBoundingClientRect()];
      if (m.left < r.left && r.width > 0) {
        const room = `${(m.right - r.left) * (row.offsetWidth / r.width)}px`;
        Object.assign(this.menu.style, { boxSizing: "border-box", minWidth: room, maxWidth: room });
      }
    }
    // At the foot of the list the times open upwards, so they are not cut off by the bottom of the sidebar. Sizes as
    // drawn on screen (the sidebar's text size zooms them). With room on neither side, they open downwards, where the
    // list can scroll to them, and are brought into view.
    const box = this.element.closest(".side-scroll")?.getBoundingClientRect();
    if (box) {
      const menu = this.menu.getBoundingClientRect();
      if (menu.bottom > box.bottom) {
        // Upwards it would end as far above the button as it now starts below it.
        const top = this.element.getBoundingClientRect().top - (menu.top - this.element.getBoundingClientRect().bottom) - menu.height;
        if (top >= box.top) this.menu.classList.add("up");
        else this.menu.scrollIntoView?.({ block: "nearest" });
      }
    }
    this.open.setAttribute("aria-expanded", "true");
    document.addEventListener("pointerdown", this.outside, true);
  }

  /** One item of the menu; `run` is its press, once that is known to be meant for the wait shown. */
  private item(key: string, label: string, stale: () => string, run: () => void): HTMLButtonElement {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "wait-snooze-choice";
    b.setAttribute("role", "menuitem");
    b.dataset.choice = key;
    b.textContent = label;
    // An item spares no scroll of its own: one that leaves it under the pointer may have put another item there.
    bindPress(b, () => this.identity);
    b.addEventListener("click", (e) => {
      const pressed = takePress(b, e);
      if (pressed === MOVED) { this.refuse(movedText()); return; }
      if (!this.sameWait(pressed, stale())) { this.refuse(stale()); return; }
      if (this.hasDraft()) { this.refuse(draftFirst(this.hidden())); return; }
      run();
    });
    this.menu.append(b);
    return b;
  }

  /** A time's press sent nothing: the times close, so what the row says is seen, and the keyboard goes back to the
   *  button that opened them. */
  private refuse(text = changed()): void {
    const focused = this.menu.contains(document.activeElement);
    this.close();
    if (focused) this.open.focus();
    this.reveal(text);
  }

  /** Says what became of a time picked. Under the button, it may be below the bottom of the sidebar (the times opened
   *  upwards there), so it is brought into view. */
  private reveal(text: string): void {
    this.say(text);
    this.status.scrollIntoView?.({ block: "nearest" });
  }

  private close(): void {
    // Closing shows the rows the menu covered: a click aimed at the menu must not land on an answer under it (#457).
    if (!this.menu.hidden) noteMovedAround(this.element);
    overRows(this.menu, false);
    this.menu.hidden = true;
    this.open.setAttribute("aria-expanded", "false");
    document.removeEventListener("pointerdown", this.outside, true);
  }

  /** Takes the wait this row shows off the list (`call`: snoozed, or let rest); the backend refuses it if that is no
   *  longer the conversation's wait, and the row says so (`stale`; `failed` for any other error). The list is read
   *  again at once, so the row leaves without waiting for the next poll. */
  private async end(call: (name: string, waitId: string) => Promise<void>, stale: () => string, failed: string): Promise<void> {
    const agent = this.agent;
    const identity = this.identity;
    if (this.busy || !agent?.wait_id || !identity || !this.element.isConnected) return;
    this.busy = true;
    this.close();
    try {
      await call(agent.name, agent.wait_id);
      receiveAgents(await agentsList());
    } catch (e) {
      // The error's footer first: it takes room from the list, and the row's message is brought into view after it.
      if (String(e) !== "stale_wait") reportError(e);
      if (String(e) === "stale_wait") {
        // Said even when the replacement has come already, and kept when it comes just after.
        if (identity === this.identity) this.refused = identity;
        this.reveal(stale());
      } else if (identity === this.identity) this.reveal(failed);
    } finally {
      this.busy = false;
    }
  }
}
