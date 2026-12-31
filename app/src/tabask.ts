/** A `shifu ask --you` question in the open chat itself: its buttons (askreply.ts) stand under the terminal of the tab in
 *  front until the question is answered, taken back or gone, read or not, listed in Waiting for you or not. They come and
 *  go without taking the keyboard, and never show under an approval or a menu of the agent's own (`shownAsk`). Each
 *  conversation has a card of its own, so an answer half typed stays with its question while another tab is in front. */
import { AskReply } from "./askreply";
import { type AgentView, agentLabel, shownAsk } from "./format";
import { noteMoved, watchRows } from "./onetap";
import type { Draft } from "./store";

export interface TabAskHooks {
  /** The conversation of the tab in front; null for none, a file, or while the drawer lies over it with a card of its own. */
  front(): string | null;
  find(name: string): AgentView | undefined;
  /** Text typed in a card was taken, or is a draft again: `drafts` may have changed. */
  changed(): void;
}

export class TabAsk {
  readonly element = document.createElement("div");
  /** The conversations that asked something with their tab in front, until they are gone. */
  private readonly cards = new Map<string, AskReply>();
  /** The question whose buttons show now. */
  private asked: string | null = null;

  constructor(private readonly hooks: TabAskHooks) {
    this.element.className = "tab-ask";
    // WebKit takes the keyboard out of the terminal when a button is pressed (#552): whoever answers here types on there. The
    // words can still be selected. A press on a button out of use reaches what is behind it (style.css): of its own it has no
    // event, and would take the keyboard all the same.
    this.element.addEventListener("mousedown", (e) => {
      if (!(e.target as Element).closest("input, .ask-question")) e.preventDefault();
    });
    watchRows(this.element);
  }

  /** Cheap, and called on every change: a card that is up to date is not touched, so the terminal over it keeps its size. */
  render(): void {
    const front = this.hooks.front();
    if (front !== null && !this.cards.has(front) && shownAsk(this.hooks.find(front))) {
      // Its "Open" is left out by style.css: the conversation is open.
      this.cards.set(front, new AskReply(() => {}, true, () => this.hooks.changed()));
    }
    for (const [name, card] of this.cards) {
      const agent = this.hooks.find(name);
      card.update(agent);
      if (!agent) this.cards.delete(name);
    }
    const card = front === null ? undefined : this.cards.get(front);
    if (this.element.children[0] !== card?.element) this.element.replaceChildren(...(card ? [card.element] : []));
    // Another question in the same place, perhaps with the same buttons: a press that was on its way to the one before is
    // not taken for it.
    const asked = card?.identity ?? null;
    if (asked !== null && asked !== this.asked) noteMoved(this.element);
    this.asked = asked;
  }

  /** The answers typed and not sent, those of tabs that are not in front too. */
  get drafts(): Draft[] {
    return [...this.cards].flatMap(([of, card]) => {
      const agent = this.hooks.find(of);
      return card.draftText ? [{ field: "tab", of, label: agent ? agentLabel(agent) : of, text: card.draftText }] : [];
    });
  }
}
