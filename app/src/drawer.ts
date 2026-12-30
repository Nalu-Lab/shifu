/** One window per task (#369): another conversation of the task on screen opens in this drawer over the lead's
 *  window, not in a tab of its own. It holds the conversation's real terminal (the same panel a tab holds, so an
 *  approval or a question is answered on the agent's own screen), with "Open as tab" and "Close". One at a time.
 *  Opened to answer something, it closes by itself once the person's answer from here sends that conversation back
 *  to work, unless it left text not sent above the terminal, or began a next message in it; a message Shifu delivers to it meanwhile (a report, a
 *  `shifu tell`) moves nothing (#393). */
import type { GroupPanelPartInitParameters } from "dockview";
import { type AgentView, agentLabel, displayKey, needsYou, statusLine } from "./format";
import { tr } from "./i18n";
import { setText } from "./settext";
import { TerminalPanel } from "./terminal";
import { buttonAnswerAt } from "./answered";
import { onlyAnswered } from "./personinput";

export interface DrawerHooks {
  find(name: string): AgentView | undefined;
  /** The conversations of the task on screen; the drawer closes when its own is no longer one of them. */
  taskAgents(): readonly string[];
  /** Move it to a tab of its own. */
  openAsTab(name: string): void;
  /** It was opened by the person (as a click on its row is): resume an ended one, mark a reply seen. */
  opened(name: string): void;
  /** It has ended, or is in no task any more, by something other than an End in this window. */
  endedOutside(name: string): boolean;
  /** It opened or closed. */
  changed(): void;
  /** It closed while the person was typing in it: give the keyboard back to the window under it. */
  restoreFocus(): void;
  /** "Other…" above the terminal holds text not sent (askreply.ts): the drawer does not close by itself over it. */
  hasDraft(): boolean;
  /** The person closed it with its ×, and drops that text with it. */
  dropDraft(): void;
}

/** How long a drawer opened to answer stays after its conversation went back to work, so the answer is seen going
 *  in. */
export const ANSWERED_CLOSE_MS = 1200;

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className: string, text = ""): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  node.className = className;
  node.textContent = text;
  return node;
}

export class AgentDrawer {
  readonly element = el("div", "agent-drawer");
  private readonly head = el("div", "agent-drawer-head");
  private readonly dot = el("span", "dot");
  private readonly name = el("span", "agent-drawer-name");
  private readonly state = el("span", "agent-drawer-state");
  private readonly body = el("div", "agent-drawer-body");
  /** Above the terminal: what its conversation asked the person, with buttons to answer it (askreply.ts). */
  readonly top = el("div", "agent-drawer-top");
  private panel: TerminalPanel | null = null;
  private agent: string | null = null;
  private hadKeyboard = false;
  /** Opened by "Answer": it closes by itself once the conversation's status moves on from `answeringFrom`, the one
   *  it was opened on. A reply that only became seen keeps its status, so the drawer stays for the answer (#412). */
  private answering = false;
  /** A next message may have been begun in its terminal: it closes only by hand (#654). */
  private staysOpen = false;
  private answeringFrom: string | null = null;
  /** When it last came to need the person (opened to answer, or asking again): only what the person sends from the
   *  drawer after that answers it. Going back to work without that was a message Shifu delivered (a report or a
   *  `shifu tell` pasted into its empty input box), and the drawer, the conversation looked at and the keyboard stay
   *  where the person left them (#393). */
  private askedAt = -Infinity;
  private closeTimer: number | undefined;
  /** Which ask `askedAt` belongs to: its `wait_id` when the record has one (two asks can share a status and a
   *  second), else its `status_since`, as older records give. */
  private askedKey: string | null = null;
  /** The `wait_id` of what it last asked, when the record has one: a button answer (answered.ts) names it. */
  private askedWait: string | null = null;
  /** The `wait_kind` of what it last asked: a question tool's picker is answered with a number or Space too. */
  private askedKind: AgentView["wait_kind"] | null = null;
  /** Decided once, when the conversation stopped asking: whether the person's input from here sent it back to work.
   *  Null while it asks (or before it was seen to stop). Input typed afterwards does not answer it after the fact. */
  private resumedByPerson: "terminal" | "button" | false | null = null;

  constructor(private readonly hooks: DrawerHooks) {
    this.element.hidden = true;
    this.element.setAttribute("role", "dialog");
    const asTab = el("button", "agent-drawer-tab", tr("在标签页打开", "Open as tab"));
    asTab.type = "button";
    asTab.addEventListener("click", () => {
      const name = this.agent;
      if (!name) return;
      this.close();
      this.hooks.openAsTab(name);
    });
    const close = el("button", "agent-drawer-close", "×");
    close.type = "button";
    close.title = tr("关上（对话照常运行）", "Close (the conversation keeps running)");
    close.setAttribute("aria-label", tr("关上", "Close"));
    // WebKit takes the keyboard out of the terminal when any button is pressed: kept there until the click, or `close`
    // would not know to hand it back (#552).
    close.addEventListener("mousedown", (e) => e.preventDefault());
    close.addEventListener("click", () => {
      this.hooks.dropDraft();
      this.close();
    });
    // The text not sent is there, or gone: whether it closes by itself is looked at again.
    this.top.addEventListener("input", () => this.render());
    this.head.append(this.dot, this.name, this.state, asTab, close);
    this.element.append(this.head, this.top, this.body);
  }

  /** The conversation in the drawer, if it is open. */
  get showing(): string | null {
    return this.agent;
  }

  /** Whether it had the keyboard since it opened. Until then the terminal under it may be getting it: a task that comes
   *  on screen focuses its tab a frame later, also when it came for this drawer. */
  get settled(): boolean {
    return this.hadKeyboard;
  }

  /** Shows `name` in the drawer, replacing whatever was there. `answer`: opened to answer what it waits for. */
  show(name: string, answer = false, notifyOpened = true): void {
    if (this.agent === name) {
      // Chosen again: a close already on its way after an answer stays on its way. What it asked since counts as opened,
      // as a click on the row of the tab in front does.
      if (answer && (!this.answering || this.staysOpen)) {
        this.staysOpen = false;
        this.answeringFrom = this.hooks.find(name)?.status ?? null;
        this.askedAt = Date.now();
        this.panel?.forgetDraft();
        if (this.panel) this.panel.answerLog = "";
      }
      this.answering ||= answer;
      this.panel?.focus();
      this.render();
      if (notifyOpened) this.hooks.opened(name);
      return;
    }
    this.close(false);
    this.agent = name;
    this.hadKeyboard = false;
    this.answering = answer;
    this.staysOpen = false;
    this.answeringFrom = answer ? this.hooks.find(name)?.status ?? null : null;
    this.askedAt = Date.now();
    this.resumedByPerson = null;
    const panel = TerminalPanel.create(name);
    this.panel = panel;
    panel.answerLog = "";
    this.body.append(panel.element);
    this.element.hidden = false;
    const noop = () => ({ dispose: () => {} });
    // The panel is dockview's; here it stands alone: always shown and active, in no group.
    panel.init({
      params: { agent: name },
      api: { id: name, group: undefined, isVisible: true, isActive: true, onDidGroupChange: noop, onDidActiveChange: noop, onDidVisibilityChange: noop },
    } as unknown as GroupPanelPartInitParameters);
    this.render();
    if (notifyOpened) this.hooks.opened(name);
    this.hooks.changed();
    const from = document.activeElement;
    requestAnimationFrame(() => {
      if (this.panel !== panel) return;
      // Not out of a field that the person went to meanwhile.
      const at = document.activeElement;
      if (at === from || !(at instanceof HTMLInputElement)) panel.focus();
      this.hadKeyboard = true;
    });
  }

  /** Brings the head up to date, and closes the drawer when its conversation left the task on screen, or was opened
   *  to answer and went back to work. Cheap: called on every change. */
  render(): void {
    const name = this.agent;
    if (!name) return;
    const agent = this.hooks.find(name);
    if (!agent || !this.hooks.taskAgents().includes(name)) {
      // Ended by something else (`shifu end`, #548): the terminal under it does not take the keyboard. The task list
      // and the conversations arrive apart, in either order, and each alone says so.
      this.close(!this.hooks.endedOutside(name));
      return;
    }
    const now = Math.floor(Date.now() / 1000);
    this.dot.className = `dot s-${displayKey(agent, now)}`;
    setText(this.name, agentLabel(agent));
    setText(this.state, statusLine(agent, now));
    this.element.setAttribute("aria-label", agentLabel(agent));
    // Whatever it waits for now is what is being answered: a reply that came in after an approval, or after an
    // Answer line that was already out of date, keeps the drawer until it too is answered.
    // A reply that arrives while the drawer is on screen is seen at once, so this goes by the status, not needsYou.
    if (this.answering && (agent.status === "needs_approval" || agent.status === "needs_reply")) {
      // Asking anew (another status, or the same one again later): the answer to it is still to come.
      const key = agent.wait_id ? `wait:${agent.wait_id}` : `since:${agent.status_since}`;
      if (agent.status !== this.answeringFrom || key !== this.askedKey) {
        this.askedAt = Date.now();
        this.panel?.forgetDraft();
        // An approval or a picker in the middle of a message: its answer does not send that. (A question in text: it does.)
        const oneKey = agent.status === "needs_approval" || agent.wait_kind === "question_tool";
        if (oneKey && !/^[na]*$/.test(this.panel?.answerLog ?? "") && !this.onlyAnswered()) this.staysOpen = true;
        if (this.panel) this.panel.answerLog = "";
      }
      this.answeringFrom = agent.status;
      this.askedKey = key;
      this.askedWait = agent.wait_id ?? null;
      this.askedKind = agent.wait_kind ?? null;
      this.resumedByPerson = null;
    } else if (this.answering && this.resumedByPerson === null) {
      this.resumedByPerson = this.sentSinceAsked();
    }
    // A button answer can still turn out not to have gone in (cancelled as stale): looked at again until it closes.
    const byPerson = () => this.resumedByPerson === "terminal"
      || (this.resumedByPerson === "button" && this.buttonAnswered());
    const answered = (a: typeof agent) => !needsYou(a) && a.status !== this.answeringFrom && byPerson() && !this.hooks.hasDraft() && !this.staysOpen;
    if (this.answering && answered(agent) && this.closeTimer === undefined) {
      const soon = () => {
        this.closeTimer = window.setTimeout(() => {
          this.closeTimer = undefined;
          const still = this.agent && this.hooks.find(this.agent);
          if (this.agent !== name || !this.answering || !still || !answered(still)) return;
          // Once a next message was begun in its terminal, the drawer stays until the person closes it: the rest of the
          // typing would go to the conversation under it (#654).
          if (!this.onlyAnswered()) this.staysOpen = true;
          else if (this.panel?.busyTyping(ANSWERED_CLOSE_MS)) soon();
          else this.close();
        }, ANSWERED_CLOSE_MS);
      };
      soon();
    } else if (this.answering && !answered(agent) && this.closeTimer !== undefined) {
      // It asks again (the next approval, or a reply), or something is typed in Other…: stay.
      window.clearTimeout(this.closeTimer);
      this.closeTimer = undefined;
    }
  }

  /** The person answered from the drawer since it last asked: a message sent (Enter) for a question asked in text,
   *  an option chosen (a number, Space or Enter) in a question tool's picker, a key or click that is no mere
   *  navigation for an approval. */
  private sentSinceAsked(): "terminal" | "button" | false {
    const at = this.answeringFrom !== "needs_reply" ? this.panel?.lastSentByPerson
      : this.askedKind === "question_tool" ? this.panel?.lastPickedByPerson : this.panel?.lastSubmittedByPerson;
    if ((at ?? -Infinity) >= this.askedAt) return "terminal";
    // Or with a button for that same wait: an ask's option or Other above the drawer, a one-tap reply elsewhere.
    return this.buttonAnswered() ? "button" : false;
  }

  /** All the person did in its terminal since it last asked was to answer that. */
  private onlyAnswered(): boolean {
    return onlyAnswered(this.panel?.answerLog ?? "", this.resumedByPerson === "button" ? "button" : this.answeringFrom !== "needs_reply" ? "approval"
      : this.askedKind === "question_tool" ? "picker" : "message");
  }

  /** A button answer to the wait it last asked, given since, and not taken back. */
  private buttonAnswered(): boolean {
    return (this.agent ? buttonAnswerAt(this.agent, this.askedWait) : -Infinity) >= this.askedAt;
  }

  /** `restore`: when the keyboard was in the drawer, it goes back to the window under it. */
  close(restore = true): void {
    window.clearTimeout(this.closeTimer);
    this.closeTimer = undefined;
    if (!this.agent) return;
    const hadFocus = this.element.contains(document.activeElement);
    // Parked like a closed tab's (terminal.ts `dispose`): "Open as tab" picks the same screen up again.
    this.panel?.dispose();
    this.panel?.element.remove();
    this.panel = null;
    this.agent = null;
    this.answering = false;
    this.answeringFrom = null;
    this.askedAt = -Infinity;
    this.askedKey = null;
    this.askedWait = null;
    this.askedKind = null;
    this.resumedByPerson = null;
    this.element.hidden = true;
    this.hooks.changed();
    if (restore && hadFocus) this.hooks.restoreFocus();
  }
}
