import type { AgentView } from "./format";
import { reportError } from "./store";
import { tr } from "./i18n";

/** Each requested end has its own five-second grace period; hovering never extends it. */
/** Whether `now` is the conversation `then` was, as the backend tells it (`Identity`, src/app_session.rs). */
export const sameConversation = (then: AgentView, now: AgentView): boolean =>
  then.created_at === now.created_at && (then.pane_id ?? null) === (now.pane_id ?? null)
  && (!then.session_id || then.session_id === now.session_id);

export class EndNotices {
  readonly element = document.createElement("div");
  private readonly pending = new Map<string, { agent: AgentView; remove: () => void }>();

  constructor(private readonly end: (agent: AgentView) => Promise<void>, private readonly cancelled: () => void) {
    this.element.className = "end-notices";
    this.element.hidden = true;
  }

  /** Drops the notice of every conversation that is gone (ended elsewhere, by `shifu end` say, before its five
   *  seconds were up), its name free or already another's: that one must not be ended in its place. */
  forget(find: (name: string) => AgentView | undefined): void {
    for (const { agent, remove } of [...this.pending.values()]) {
      const now = find(agent.name);
      if (!now || !sameConversation(agent, now)) remove();
    }
  }

  schedule(agent: AgentView, label: string): void {
    const name = agent.name;
    if (this.pending.has(name)) return;
    const notice = document.createElement("div");
    notice.className = "undo-close";
    const message = document.createElement("span");
    message.setAttribute("role", "status");
    const undo = document.createElement("button");
    undo.textContent = tr("撤销", "Undo");
    undo.title = tr(`取消结束 ${label}`, `Don't end ${label}`);
    notice.append(message, undo);
    this.element.append(notice);
    this.element.hidden = false;

    const deadline = Date.now() + 5000;
    const paint = () => {
      const secs = Math.max(1, Math.ceil((deadline - Date.now()) / 1000));
      message.textContent = tr(`${secs} 秒后结束 ${label}`, `Ending ${label} in ${secs}s`);
    };
    paint();
    const clock = window.setInterval(paint, 250);
    const remove = () => {
      window.clearTimeout(timer);
      window.clearInterval(clock);
      this.pending.delete(name);
      notice.remove();
      this.element.hidden = this.pending.size === 0;
    };
    const timer = window.setTimeout(() => {
      remove();
      void this.end(agent).catch(reportError);
    }, 5000);
    this.pending.set(name, { agent, remove });
    undo.addEventListener("click", () => {
      remove();
      this.cancelled();
    });
  }
}
