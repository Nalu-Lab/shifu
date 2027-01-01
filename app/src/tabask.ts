/** A `shifu ask --you` question in the open chat itself: its buttons (askreply.ts) stand under the terminal of each
 *  conversation on screen that asked one, in its own pane, until the question is answered, taken back or gone, read or not,
 *  listed in Waiting for you or not. They come and go without taking the keyboard, and never show under an approval or a menu
 *  of the agent's own (`shownAsk`). Each conversation has a card of its own, so an answer half typed stays with its question
 *  while another tab is in front.
 *
 *  A new size makes the program in a terminal draw its screen again, and a selection begun in it goes. So a terminal changes
 *  size only when a question of a conversation on screen comes, goes or is replaced: not for a click into another pane, nor
 *  for the drawer or an approval, under which the card keeps its place, empty. That of a tab that is behind is kept as it
 *  was, and made right once the tab is shown. (In Team mode the line above the panes that names who else waits, teambar.ts, is
 *  not the card's: it changes them all as it comes and goes.) */
import { AskReply } from "./askreply";
import { type AgentView, agentLabel, menuUp, shownAsk } from "./format";
import { noteMoved, watchRows } from "./onetap";
import type { Draft } from "./store";

/** The open tab of a conversation: its panel, which the terminal fills, and whether its group shows it. */
export interface Pane {
  name: string;
  element: HTMLElement;
  shown: boolean;
}

export interface TabAskHooks {
  panes(): Pane[];
  /** The conversation of the tab in front; null for none or a file. */
  front(): string | null;
  /** The drawer lies over the panes, with a card of its own. */
  drawerOpen(): boolean;
  find(name: string): AgentView | undefined;
  /** Text typed in a card was taken, or is a draft again: `drafts` may have changed. */
  changed(): void;
  /** Brings the list up to this moment; false when that failed. */
  look(): Promise<boolean>;
  /** The keyboard goes to the terminal in front. */
  toTerminal(): void;
}

/** The room of a card under its terminal. Its height is that of the card, or, while it has one of its own, held at that. */
interface Place {
  readonly element: HTMLElement;
  readonly card: AskReply;
  /** The question whose buttons show now. */
  asked: string | null;
  /** Its card can be seen and used. */
  open: boolean;
  unwatch: () => void;
}

export class TabAsk {
  /** The conversations that asked something with their tab shown, until they are gone. */
  private readonly places = new Map<string, Place>();
  private front: string | null = null;

  constructor(private readonly hooks: TabAskHooks) {}

  private make(): Place {
    const element = document.createElement("div");
    element.className = "tab-ask";
    // A press on the question, whose words can be selected, puts the keyboard here, and the terminal leaves it
    // (terminal.ts `focusWhenShown`): taking it would end the selection.
    element.tabIndex = -1;
    // WebKit takes the keyboard out of the terminal when a button is pressed (#552): whoever answers here types on there. A
    // press on a button out of use reaches what is behind it (style.css): of its own it has no event, and would take the
    // keyboard all the same. So would one on the empty place under an approval.
    element.addEventListener("mousedown", (e) => {
      if (!(e.target as Element).closest("input, .ask-question")) e.preventDefault();
    });
    // Its "Open" is left out by style.css: the conversation is open.
    const card: AskReply = new AskReply(() => {}, true, () => this.hooks.changed(), (agent) => void this.toTerminal(card, agent));
    // What it says has one line (style.css), so that it does not change its height: the whole of it is a hover away.
    card.feedback.addEventListener("mouseenter", () => { card.feedback.title = card.feedback.textContent ?? ""; });
    element.append(card.element);
    return { element, card, asked: null, open: false, unwatch: () => {} };
  }

  /** Cheap, and called on every change: a card that is up to date is not touched, so the terminal over it keeps its size. */
  render(): void {
    const panes = new Map(this.hooks.panes().map((pane) => [pane.name, pane]));
    for (const [name, { shown }] of panes) {
      if (shown && !this.places.has(name) && shownAsk(this.hooks.find(name))) this.places.set(name, this.make());
    }
    const front = this.hooks.front(), drawerOpen = this.hooks.drawerOpen();
    for (const [name, place] of this.places) {
      const agent = this.hooks.find(name), pane = agent && panes.get(name), { element } = place;
      const follows = !!pane?.shown && !menuUp(agent!), open = follows && !drawerOpen;
      // The keyboard does not stay in a card out of sight, nor in one whose pane the person has left (⌘J, a notification):
      // there it goes to the terminal in front, as long as no field has it.
      if (!open || (this.front === name && front !== name)) {
        const at = document.activeElement as HTMLElement | null;
        if (at && element.contains(at)) at.blur();
      }
      // The panel of a tab that is closed may come up in the drawer (terminal.ts `parked`).
      if (element.parentElement !== (pane?.element ?? null)) {
        place.unwatch();
        element.remove();
        pane?.element.append(element);
        // The pane too: when one beside it closes, the card is at another place.
        place.unwatch = pane ? watchRows(element, [element, pane.element]) : () => {};
      }
      if (!follows && pane && !element.style.height) element.style.height = `${element.getBoundingClientRect().height}px`;
      place.card.update(agent);
      if (!agent) this.places.delete(name);
      if (follows && element.style.height) element.style.height = "";
      const visibility = pane?.shown && !drawerOpen ? "" : "hidden";
      if (element.style.visibility !== visibility) element.style.visibility = visibility;
      // Another question in the same place, perhaps with the same buttons: a press that was on its way to the one before is
      // not taken for it, and it is read from its first line.
      const asked = place.card.identity, another = asked !== null && asked !== place.asked;
      if (another) element.scrollTop = 0;
      // Out of its pane it is in no list of rows, and is not to be in one again.
      if (pane && (another || place.open !== open)) noteMoved(element);
      place.open = open;
      place.asked = asked;
    }
    this.front = front;
  }

  /** A typed answer to this conversation has gone in: the keyboard goes to its terminal, so that the person types on there, if
   *  at this moment they have not put it anywhere else, the same conversation is still in front, and no approval or menu is up
   *  there, which would take the next key for its answer. Otherwise it stays nowhere, and a click puts it there. Not before the
   *  answer has gone in either: what is typed in the agent's box would hold it back (src/inbox.rs `QueueWait::Composer`). */
  private async toTerminal(card: AskReply, { name, session_id }: AgentView): Promise<void> {
    const waits = () => card.keyboardNowhere && !this.hooks.drawerOpen() && this.hooks.front() === name;
    // An approval or a menu may be up that the list has not heard of yet.
    if (!waits() || !await this.hooks.look()) return;
    const agent = this.hooks.find(name);
    if (!agent || agent.session_id !== session_id || menuUp(agent) || !waits()) return;
    // Still on the field that is out of use: the browser takes it from there only in its next frame.
    (document.activeElement as HTMLElement | null)?.blur();
    this.hooks.toTerminal();
  }

  /** The answers typed and not sent, those of tabs that are not in front too. */
  get drafts(): Draft[] {
    return [...this.places].flatMap(([of, { card }]) => {
      const agent = this.hooks.find(of);
      return card.draftText ? [{ field: "tab", of, label: agent ? agentLabel(agent) : of, text: card.draftText }] : [];
    });
  }
}
