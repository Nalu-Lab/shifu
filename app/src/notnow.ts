/** "Not now" on a Waiting row (decision queue step 5): a small button on the row's first line opens the times of
 *  snooze.ts over the rows (it does not change the row's height, so the list does not move under the pointer); a time
 *  puts the wait the row showed aside until then. Every press, the button's and each time's, is bound to the wait under
 *  the pointer when it began (onetap.ts), like the row's other buttons. */
import { agentsList, snoozeWait } from "./api";
import type { AgentView } from "./format";
import { tr } from "./i18n";
import { MOVED, bindPress, movedText, noteMovedAround, takePress } from "./onetap";
import { snoozeChoices, snoozeIdentity } from "./snooze";
import { getAgents, receiveAgents, reportError } from "./store";

const changed = () => tr("等待内容已变化，没有推迟", "The wait changed. Nothing was snoozed.");

export class NotNow {
  readonly element = document.createElement("span");
  /** What a press said; under the row's first line, empty most of the time. */
  readonly status = document.createElement("div");
  private readonly open = document.createElement("button");
  private readonly menu = document.createElement("div");
  private agent: AgentView | null = null;
  private identity: string | null = null;
  private busy = false;
  private readonly outside = (e: PointerEvent) => {
    if (!this.element.contains(e.target as Node)) this.close();
  };

  /** `hasDraft` says whether the row holds an answer typed and not sent: the row leaves the list when snoozed, and its
   *  editors with it, so it is not snoozed until the draft is sent or cancelled. */
  constructor(private readonly hasDraft: () => boolean = () => false) {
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
    bindPress(this.open, () => this.identity);
    this.open.addEventListener("click", (e) => {
      const pressed = takePress(this.open, e);
      if (pressed === MOVED) { this.say(movedText()); return; }
      if (!this.sameWait(pressed)) return;
      if (this.menu.hidden && this.draftHeld()) return;
      if (this.menu.hidden) this.show(); else this.close();
    });
    this.element.append(this.open, this.menu);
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
    this.identity = identity;
    this.close();
    this.say("");
    this.element.hidden = !identity;
  }

  private draftHeld(): boolean {
    if (!this.hasDraft()) return false;
    this.close();
    this.say(tr("先发送或取消写了一半的回复", "Send or cancel the reply you started first."));
    return true;
  }

  private say(text: string): void {
    this.status.textContent = text;
  }

  /** Whether the row still shows the wait a press began on (null: a click with no press, onetap.ts). */
  private sameWait(pressed: string | null): boolean {
    if (pressed === null || pressed === this.identity) return true;
    this.say(changed());
    return false;
  }

  private show(): void {
    this.menu.replaceChildren();
    for (const choice of snoozeChoices(new Date())) {
      const b = document.createElement("button");
      b.type = "button";
      b.className = "wait-snooze-choice";
      b.setAttribute("role", "menuitem");
      b.dataset.choice = choice.key;
      b.textContent = choice.label;
      bindPress(b, () => this.identity);
      b.addEventListener("click", (e) => {
        const pressed = takePress(b, e);
        if (pressed === MOVED) { this.say(movedText()); return; }
        if (!this.sameWait(pressed) || this.draftHeld()) return;
        // The time as of the press, not as of opening the menu; one no longer offered (evening passed) snoozes nothing.
        const now = snoozeChoices(new Date()).find((c) => c.key === choice.key);
        if (!now) { this.close(); this.say(tr("这个时间已经过了，没有推迟", "That time has passed. Nothing was snoozed.")); return; }
        void this.snooze(now.until);
      });
      this.menu.append(b);
    }
    this.menu.hidden = false;
    this.open.setAttribute("aria-expanded", "true");
    document.addEventListener("pointerdown", this.outside, true);
  }

  private close(): void {
    // Closing shows the rows the menu covered: a click aimed at the menu must not land on an answer under it (#457).
    if (!this.menu.hidden) noteMovedAround(this.element);
    this.menu.hidden = true;
    this.open.setAttribute("aria-expanded", "false");
    document.removeEventListener("pointerdown", this.outside, true);
  }

  /** Snoozes the wait this row shows; the backend refuses it if that is no longer the conversation's wait. The list is
   *  read again at once, so the row leaves without waiting for the next poll. */
  private async snooze(until: number): Promise<void> {
    const agent = this.agent;
    const identity = this.identity;
    if (this.busy || !agent?.wait_id || !identity || !this.element.isConnected) return;
    this.busy = true;
    this.close();
    try {
      await snoozeWait(agent.name, agent.wait_id, until);
      receiveAgents(await agentsList());
    } catch (e) {
      if (identity === this.identity) this.say(String(e) === "stale_wait" ? changed() : tr("没能推迟", "Could not snooze it."));
      if (String(e) !== "stale_wait") reportError(e);
    } finally {
      this.busy = false;
    }
  }
}
