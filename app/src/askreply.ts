/** Buttons for a `shifu ask --you` question (decision queue step 4, Eddie 2026-12-16): on a Waiting row, above the
 *  Answer drawer and under the terminal of its open tab (tabask.ts), the question, one button per option (at most
 *  four), a free-text "Other" answer, and "Open". A tap answers through `shifu reply`'s own path (`answer_ask`,
 *  src/ask_you.rs `answer_shown`); only a typed one is written down, until it is taken or refused (keptdrafts.ts).
 *  Each press is bound to the question the row showed when it began: if that changed, or was answered meanwhile,
 *  nothing is sent, the row says so, and the item stays on the list. Turns that begin or end change nothing: the
 *  question outlives them, and so does an answer half typed. Only Claude and Codex get answers this way (the kinds
 *  step 3 delivers to); any other shows the question and "Open". */
import { invoke } from "@tauri-apps/api/core";
import { type AgentView, agentLabel, menuUp, shownAsk } from "./format";
import { tr } from "./i18n";
import { keepWhileSent, saveDrafts } from "./keptdrafts";
import { getAgents, reportError, reportKept } from "./store";
import { inSight, quiet, quoted, validReply } from "./waitreply";
import { dropButtonAnswer, noteButtonAnswer } from "./answered";
import { MOVED, bindPress, movedText, takePress } from "./onetap";
import { setText } from "./settext";

/** Option buttons shown; a question with more is answered in the free-text field or in its terminal. Claude's own
 *  question tool allows four. */
export const MAX_OPTIONS = 4;

type Ask = NonNullable<AgentView["ask"]>;
type Phase = "queued" | "delivering" | "written" | "received" | "unknown" | "cancelled";
const pending = (phase: string) => ["queued", "delivering", "written"].includes(phase);
/** How often, and how many times, a typed answer under a terminal is asked after until it has gone in: the keyboard waits for
 *  that (`toTerminal`), and the queue it is in is served twice a second. */
const SOON_MS = 500, SOON = 20;

/** The Enter that sends an answer may be held down until after the keyboard is in the terminal, where what it repeats would send
 *  a line or take a menu's choice: that reaches nothing until this key is let go, whatever other key is pressed meanwhile. */
function dropRepeats(code: string): void {
  const held = new AbortController(), early = { capture: true, signal: held.signal };
  document.addEventListener("keydown", (e) => {
    if (e.code !== code) return;
    // Pressed anew: it was let go where this page does not hear of it.
    if (!e.repeat) return held.abort();
    e.preventDefault();
    e.stopImmediatePropagation();
  }, early);
  document.addEventListener("keyup", (e) => { if (e.code === code) held.abort(); }, early);
}

/** The exact question a button answers: its conversation, session and id. Null when it cannot be answered by button: not
 *  a Claude or Codex conversation, one that sleeps, or no question shown. */
export function askIdentity(agent: AgentView | null | undefined): string | null {
  const ask = shownAsk(agent);
  if (!agent || !ask || agent.asleep || !["claude", "codex"].includes(agent.kind) || !agent.session_id?.trim()) return null;
  return JSON.stringify([agent.name, agent.session_id, ask.id]);
}

/** The options drawn as buttons, and how many more there are. */
export function visibleOptions(ask: Ask): { shown: string[]; more: number } {
  const options = Array.isArray(ask.options) ? ask.options.filter((o) => typeof o === "string" && o.trim()) : [];
  return { shown: options.slice(0, MAX_OPTIONS), more: Math.max(0, options.length - MAX_OPTIONS) };
}

/** The wait an answer goes to: name, session, pane, wait id, the last two "" while the conversation has none (it works),
 *  without the question (which leaves once answered). Null once it has ended or shows an approval or a menu. */
const waitOf = (agent: AgentView | null | undefined): string | null => !agent || agent.exited || menuUp(agent) ? null
  : JSON.stringify([agent.name, agent.session_id, agent.pane_id ?? "", agent.wait_id ?? ""]);

const changed = () => tr("等待内容已变化，没有发送", "The wait changed. Nothing was sent.");
const taken = () => tr("这个问题已经回答过了，没有发送", "This question was already answered. Nothing was sent.");
const message = (phase: Phase) => ({
  queued: tr("答复已排队", "Answer queued"), delivering: tr("正在发送答复", "Sending answer"),
  written: tr("已提交，等待确认", "Submitted. Waiting for confirmation."),
  received: tr("答复已收到", "Answer received"),
  unknown: tr("无法确认是否送达，请打开对话查看", "Delivery unconfirmed. Open the conversation to check."),
  cancelled: tr("答复没送进去，可以再答一次", "The answer did not go in. It can be answered again."),
}[phase] ?? tr("无法确认是否送达，请打开对话查看", "Delivery unconfirmed. Open the conversation to check."));

export class AskReply {
  readonly element = document.createElement("div");
  private readonly question = document.createElement("div");
  private readonly options = document.createElement("div");
  private readonly form = document.createElement("form");
  private readonly input = document.createElement("input");
  private readonly send = document.createElement("button");
  private readonly open = document.createElement("button");
  /** What a press said: here, or where the row places it. */
  readonly feedback = document.createElement("div");
  private agent: AgentView | null = null;
  /** The question its buttons answer. */
  identity: string | null = null;
  /** The options drawn now, so a poll that changes nothing rebuilds nothing (and a press is never cut short). */
  private drawn = "";
  /** The identity shown when the free-text answer's Enter or Send press began; null for one without a press. */
  private pressed: string | null = null;
  /** The identity the free-text answer was typed for. While the question is away the kept field stays bound to it, also
   *  once emptied: what is typed there next is for that question too, or for none. */
  private draftFor: string | null = null;
  /** The wait an answer went to (or was found already answered on): the panel stays, with what happened, until that
   *  wait ends, though the question leaves the list once answered. */
  private settled: string | null = null;
  /** A press found its wait gone: said on the row even after it shows the next wait. */
  private stale = "";
  /** The question left the list while its answer was settled, or on its way: if it comes back on the same wait, that
   *  answer was given back (cancelled), and the buttons are offered again, as they are on another question. */
  private sawGone = false;
  /** Counts the answers sent from here. The latest has the panel from its press on, not only once its call returns: an
   *  older one's outcome does not touch it. */
  private attempt = 0;
  /** The question an answer in progress (or given) went to, and the option it was, when a button gave it: marked
   *  while the others are out of use, as long as that question's options are the ones drawn (they stay once it is
   *  claimed and leaves the list). */
  private chosen: { ask: string; text: string | null } | null = null;
  /** The question whose options are drawn now. */
  private drawnAsk: string | null = null;
  /** The conversation whose draft in Other is kept after its question went away (see `update`). */
  private keptFor: string | null = null;
  /** The question (`askIdentity`) a typed answer is on its way to: its call has not returned. The text is still in the
   *  field, which takes nothing meanwhile. */
  private sending: string | null = null;
  /** The questions with an answer whose call has not returned, by option or typed: they take no second one. */
  private readonly outstanding = new Set<string>();
  /** Why the text in the field is still there: its answer was not sent. */
  private why = "";

  /** `withQuestion`: show the question's text (a Waiting row already shows it as its line). `onOpen`: open the
   *  conversation's terminal. `onDraft`: a typed answer was taken, or its text is a draft again, or `leftover` may have
   *  changed without an update from outside. `toTerminal`, for the card under a terminal alone: a typed answer to this
   *  conversation, as it was then, has gone in (tabask.ts says whether the keyboard follows). That card does not go because
   *  the keyboard leaves it: a click elsewhere would change the size of its terminal. */
  constructor(private readonly onOpen: () => void, withQuestion = true, private readonly onDraft: () => void = () => {},
    private readonly toTerminal: ((agent: AgentView) => void) | null = null) {
    this.element.className = "ask-reply";
    this.element.hidden = true;
    this.question.className = "ask-question";
    this.options.className = "ask-options";
    this.form.className = "ask-other";
    this.input.type = "text";
    this.input.placeholder = tr("其他答复…", "Other…");
    this.input.setAttribute("aria-label", tr("其他答复", "Other answer"));
    this.send.type = "submit";
    this.send.textContent = tr("发送", "Send");
    this.send.disabled = true;
    this.form.append(this.input, this.send);
    this.open.type = "button";
    this.open.className = "ask-open";
    this.open.textContent = tr("打开", "Open");
    this.feedback.className = "ask-status";
    this.feedback.setAttribute("role", "status");
    this.question.hidden = !withQuestion;
    this.element.append(this.question, this.options, this.form, this.open, this.feedback);
    this.element.addEventListener("click", (e) => e.stopPropagation());
    this.element.addEventListener("keydown", (e) => e.stopPropagation());
    this.open.addEventListener("click", () => this.onOpen());
    this.input.addEventListener("input", () => {
      if (this.input.value.trim()) this.draftFor ??= this.identity;
      else if (this.identity !== null) this.draftFor = null;
      this.why = "";
      this.markDraft();
      // A draft kept for a wait that is gone (see `update`) stays unsendable, and says so.
      this.send.disabled = !!this.settled || !validReply(this.input.value) || this.elsewhere || this.identity === null
        || this.outstanding.has(this.identity);
      this.feedback.textContent = this.elsewhere || !this.input.value.trim() || validReply(this.input.value) ? this.said()
        : tr("请输入一行，不超过 200 字", "Enter one line of up to 200 characters.");
      if (this.toTerminal && this.keptFor !== null) goesEmpty();
    });
    // A field kept for a draft (see `update`) goes once it is left empty, and under a terminal as soon as it is emptied. An
    // input method takes away what it composed just before it puts the text in: looked at after both.
    const goesEmpty = () => {
      if (!this.input.value.trim()) setTimeout(() => {
        this.update(this.agent);
        this.onDraft();
      });
    };
    this.input.addEventListener("blur", goesEmpty);
    this.bindPress(this.send);
    this.send.addEventListener("click", (e) => {
      const pressed = takePress(this.send, e);
      if (pressed === MOVED) {
        // The submit this click would make is not made.
        e.preventDefault();
        this.feedback.textContent = movedText();
      } else if (pressed !== null) this.pressed = pressed;
    });
    this.input.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && e.isComposing) e.preventDefault();
      else if (e.key === "Enter") this.pressed = this.identity;
    });
    // From the field or from Send.
    this.form.addEventListener("keydown", (e) => { if (this.toTerminal && e.key === "Enter") dropRepeats(e.code); });
    this.form.addEventListener("submit", (e) => {
      e.preventDefault();
      const pressed = this.pressed ?? this.draftFor;
      this.pressed = null;
      if (this.send.disabled || !validReply(this.input.value)) return;
      // Typed for one question and wait, sent on another: nothing goes.
      if (this.draftFor !== null && this.draftFor !== this.identity) return this.refuse();
      this.answer(this.input.value.trim(), pressed, true);
    });
  }

  /** Whether the panel stands in for the plain Reply on this row (the question can be answered here). */
  get answering(): boolean {
    return !this.element.hidden && (this.identity !== null || this.settled !== null);
  }

  /** What still shows of a question that has left: the answer just given, or text typed for it. */
  get leftover(): "answer" | "draft" | null {
    if (this.element.hidden || shownAsk(this.agent)) return null;
    return this.settled !== null ? "answer" : "draft";
  }

  /** It holds text typed for a question that an approval or a menu keeps out of sight. */
  get draftHidden(): boolean {
    return this.element.hidden && this.draftOf !== null;
  }

  /** The conversation an answer is typed for in Other and not sent; null with no text there, and once Send is pressed. */
  get draftOf(): string | null {
    return !this.sending && this.input.value.trim() ? this.agent?.name ?? null : null;
  }

  /** That answer; "" with none. */
  get draftText(): string {
    return this.draftOf === null ? "" : this.input.value.trim();
  }

  /** A typed answer is on its way: its call has not returned, so its text may be a draft again. */
  get isSending(): boolean {
    return this.sending !== null;
  }

  /** The keyboard is nowhere, as it is once a typed answer was sent (its field takes nothing meanwhile) and the person has not
   *  put it anywhere since. */
  get keyboardNowhere(): boolean {
    const at = document.activeElement;
    return !at || at === document.body || (this.element.contains(at) && (at as HTMLInputElement).disabled);
  }

  /** The person drops the text not sent (the drawer's ×): it goes without a word, unless it was out of sight. */
  dropDraft(): void {
    if (this.draftOf !== null && !this.draftHidden) this.clearField();
  }

  /** The field holds text for another question than the one shown, or for one that is away. */
  private get elsewhere(): boolean {
    return this.draftFor !== null && this.draftFor !== this.identity && !!this.input.value.trim();
  }

  /** What the panel says about the text in the field, or else about the last press. */
  private said(): string {
    if (this.elsewhere) return this.why ? `${this.why} ${tr("草稿留着", "Your draft is kept.")}` : this.kept();
    return this.why || this.stale;
  }

  update(agent: AgentView | null | undefined): void {
    agent = agent ? getAgents().find((a) => a.name === agent!.name) ?? agent : null;
    this.agent = agent ?? null;
    // Under an approval or a menu only that shows. A draft is out of sight with its question, and back with it; the
    // keyboard leaves the field, so what is typed at the approval is in no answer to the question.
    const covered = !!agent && menuUp(agent);
    if (covered && document.activeElement === this.input) this.input.blur();
    const ask = shownAsk(agent);
    const identity = askIdentity(agent);
    const onItsWay = this.isSending;
    // Another question, or another conversation, takes the field from an answer on its way as from a draft; if that
    // answer then fails, a notice has its text.
    if (this.sending && (agent?.name !== JSON.parse(this.sending)[0] || (identity !== null && identity !== this.sending))) this.sending = null;
    // After an answer the question leaves; its wait keeps the panel until it ends, and while the call is out.
    if (this.sending) {
      this.sawGone ||= !ask;
    } else if (this.settled && waitOf(agent) !== this.settled) {
      this.settled = null;
      if (!identity) this.feedback.textContent = this.draftOf ? this.said() : "";
    } else if (this.settled && !ask) {
      this.sawGone = true;
    } else if (this.settled && ask && (this.sawGone || ask.id !== this.chosen?.ask)) {
      this.settled = null;
      this.sawGone = false;
      this.stale = "";
      this.feedback.textContent = this.said();
      // It answered nothing: the Answer drawer does not close on it.
      dropButtonAnswer(agent!.name, agent!.wait_id);
    }
    // Someone typing an answer here keeps the field, its text and the keyboard when the question goes away under
    // them because the conversation went to work (a report or a shifu tell delivered to it, #393). The draft stays
    // bound to the wait it was typed for, so it is never sent to another one: Send refuses and says so. Another
    // question in its place still takes the field back, so typing on cannot answer that one.
    // Only for the conversation (and so the question) the draft was typed for: the drawer showing another
    // conversation, or none, does not carry it there.
    const draftOf = this.identity ? JSON.parse(this.identity)[0] as string : this.keptFor;
    const keep = identity === null && !!agent && agent.name === draftOf
      && ((!this.toTerminal && document.activeElement === this.input) || !!this.input.value.trim());
    // The very question it was typed for is back (a pane that could not be read for a moment, a Codex question
    // answered): the draft is its answer again.
    const back = identity !== null && identity === this.draftFor;
    const dropKept = this.keptFor !== null && !keep && !back;
    this.keptFor = keep ? agent!.name : null;
    if (identity !== this.identity || dropKept) {
      if (keep) this.draftFor ??= this.identity;
      this.identity = identity;
      if (!keep && !back) {
        // Typing on cannot carry a half-written answer over to the next question.
        if (document.activeElement === this.input) this.input.blur();
        // The person did not drop it: a notice has it. An answer on its way is told by its own outcome.
        const text = this.input.value.trim();
        if (text && !onItsWay) reportKept(tr(`写给「${draftOf}」的草稿${quoted(text)}没有发送。`, `Your draft${quoted(text)} for “${draftOf}” was not sent.`));
        this.clearField();
        if (text) saveDrafts();
      }
      if (!this.settled) this.feedback.textContent = this.said();
    }
    this.element.hidden = this.feedback.hidden = covered || (!ask && !this.settled && !keep);
    if (!ask) {
      // Nothing asked any more: a refusal said earlier is not carried to the next question. A draft that stays says why it
      // is not sent now: the question can be taken back while an approval covers it.
      if (!this.settled) {
        this.stale = "";
        if (keep) this.feedback.textContent = this.said();
      }
      this.paintControls(false, keep);
      return;
    }
    const { shown, more } = visibleOptions(ask);
    const all = Array.isArray(ask.options) ? ask.options : [];
    setText(this.question, ask.question);
    // Another question starts at its beginning, wherever a long one before it was scrolled to.
    if (this.drawnAsk !== ask.id) this.question.scrollTop = 0;
    this.question.title = [ask.question, ...(all.length ? [all.join(" / ")] : [])].join("\n");
    this.drawnAsk = ask.id;
    const key = JSON.stringify([identity !== null, shown, more]);
    if (key !== this.drawn) {
      this.drawn = key;
      this.options.replaceChildren(...shown.map((label) => this.optionButton(label)));
      if (more) {
        const rest = document.createElement("span");
        rest.className = "ask-more";
        rest.textContent = tr(`另 ${more} 项`, `+${more} more`);
        rest.title = all.slice(MAX_OPTIONS).join("\n");
        this.options.append(rest);
      }
    }
    this.paintControls(identity !== null, keep);
  }

  /** `keep`: a draft is being typed; its field stays shown and editable (disabling it would take the keyboard). */
  private paintControls(answerable: boolean, keep = false): void {
    this.element.classList.toggle("ask-reply-readonly", !answerable && !this.settled);
    this.options.hidden = !answerable && !this.settled;
    this.form.hidden = !answerable && !this.settled && !keep;
    const off = !!this.settled || !answerable || (this.identity !== null && this.outstanding.has(this.identity));
    // While an answer is on its way, and until its wait ends, nothing here can be pressed and it looks it; if it
    // fails, `settled` is cleared and everything is offered again.
    const chosen = this.settled && this.chosen && this.chosen.ask === this.drawnAsk ? this.chosen.text : null;
    this.element.classList.toggle("ask-answered", !!this.settled);
    this.options.querySelectorAll("button").forEach((b) => {
      b.disabled = off;
      b.classList.toggle("ask-chosen", chosen !== null && b.title === chosen);
    });
    this.input.disabled = (off && !keep) || this.sending !== null;
    // A draft typed for another wait than the one shown is not sent.
    this.send.disabled = off || !validReply(this.input.value) || this.elsewhere;
  }

  private kept(): string {
    return tr("对话已经往下走了，草稿留着，不会发给它", "The conversation moved on. Your draft is kept and will not be sent.");
  }

  private optionButton(label: string): HTMLButtonElement {
    const b = document.createElement("button");
    b.type = "button";
    b.className = "ask-option";
    b.textContent = label;
    // Long labels are cut on screen; the whole of it is a hover away.
    b.title = label;
    this.bindPress(b);
    b.addEventListener("click", (e) => {
      const pressed = takePress(b, e);
      // Said here only: unlike a wait that changed, it is not carried to the next question.
      if (pressed === MOVED) {
        this.feedback.textContent = movedText();
        return;
      }
      this.answer(label, pressed, false);
    });
    return b;
  }

  /** The question and wait shown when a press began (onetap.ts): a new one that replaces them before the click, or
   *  another row that slides under the pointer, gets nothing (#457). */
  private bindPress(b: HTMLButtonElement): void {
    bindPress(b, () => this.identity);
  }

  private refuse(text = changed()): void {
    this.stale = text;
    this.feedback.textContent = text;
  }

  /** Sends `text` as the answer to the question shown when the press began (`pressed`; null for a click with no
   *  press, onetap.ts). */
  private answer(text: string, pressed: string | null, typed: boolean): void {
    const identity = this.identity;
    const agent = this.agent;
    if (this.settled || !identity || this.outstanding.has(identity) || !agent?.ask || !validReply(text)) return;
    if (pressed !== null && pressed !== identity) return this.refuse();
    // The list may have heard of another question, or of an approval, since this panel was drawn.
    if (!this.element.isConnected || !getAgents().some((a) => askIdentity(a) === identity)) return this.refuse();
    const wait = waitOf(agent);
    // Taken at once: a second press (or the question leaving the list once claimed) cannot send another.
    this.settled = wait;
    const chosen = this.chosen = { ask: agent.ask.id, text: typed ? null : text };
    const words = typed ? text : undefined;
    const attempt = ++this.attempt;
    if (typed) this.sending = this.draftFor = identity;
    const heard = typed ? keepWhileSent(agent.name, agentLabel(agent), text) : () => {};
    this.outstanding.add(identity);
    this.stale = this.why = "";
    const going = tr("正在提交答复", "Submitting answer");
    this.feedback.replaceChildren(typed ? going : quiet(going));
    this.paintControls(true);
    this.sawGone = false;
    // The person answered this wait (the Answer drawer counts it, #393), unless it turns out not to go in.
    const waitId = agent.wait_id;
    noteButtonAnswer(agent.name, waitId);
    void invoke<{ phase: Phase; input: string }>("answer_ask", {
      name: agent.name, askId: agent.ask.id, sessionId: agent.session_id, paneId: agent.pane_id ?? "", waitId: waitId ?? "", text,
    }).then(({ phase, input }) => {
      heard();
      this.outstanding.delete(identity);
      if (typed && this.sending === identity) {
        // Taken: no draft any more, whether the list or this came first, and never one again.
        this.sending = null;
        this.sawGone = false;
        this.clearField();
      }
      this.update(this.agent);
      this.settle(agent.name, attempt === this.attempt ? wait : null, phase, words);
      if (pending(phase)) void this.poll(agent, input, attempt, wait, words);
      else if (typed && phase === "received") this.toTerminal?.(agent);
    }).catch((error: unknown) => {
      const reason = String(error);
      const lost = reason.includes("already_answered");
      const latest = attempt === this.attempt;
      this.outstanding.delete(identity);
      if (latest) dropButtonAnswer(agent.name, waitId);
      // As the list is now: another question may have taken the field while a search kept the row from being drawn.
      this.update(this.agent);
      // Another answer won: the buttons stay out of use, and this one is not marked as the answer.
      if (lost && identity === this.identity) chosen.text = null;
      else if (latest && this.settled === wait) {
        this.settled = null;
        this.feedback.textContent = this.said();
      }
      const why = lost ? taken() : reason.includes("stale_wait") ? changed()
        : reason.includes("invalid_reply") ? tr("答复未提交，请输入一行，不超过 200 字", "Answer not submitted. Enter one line of up to 200 characters.")
        : tr(`答复没有送出：${reason}`, `The answer was not sent: ${reason}`);
      const notSent = tr(`给「${agent.name}」的答复${quoted(words)}没有送出（${reason}），请打开原对话查看。`,
        `Your answer${quoted(words)} to “${agent.name}” was not sent (${reason}). Open the conversation to check.`);
      if (identity === this.identity && (lost || reason.includes("stale_wait"))) this.stale = why;
      if (typed && this.sending === identity) {
        // The field was its own all along: its text is a draft again, and says why.
        this.sending = null;
        this.why = why;
        this.feedback.textContent = this.said();
        // Under a terminal that is out of sight, or under an approval, nobody reads that now. The field keeps the text.
        if (this.toTerminal && (this.element.hidden || !inSight(this.element))) reportError(notSent);
      } else if (!typed && identity === this.identity && inSight(this.element)) this.feedback.textContent = why;
      // The panel shows another question now, or its row has left the list: what happened to this one is told instead.
      else (typed ? reportKept : reportError)(notSent);
      this.update(this.agent);
      this.onDraft();
      heard();
      saveDrafts();
    });
  }

  private clearField(): void {
    this.input.value = "";
    this.draftFor = null;
    this.why = "";
    this.markDraft();
  }

  /** What became of an answer the backend took. The panel stays on its wait with it; a cancelled one frees the
   *  question to be answered again. `words`: what was typed, in no field any more. */
  private settle(name: string, wait: string | null, phase: Phase, words?: string): void {
    const here = inSight(this.element) && wait !== null && (wait === this.settled
      || (this.identity !== null && this.chosen?.ask === this.drawnAsk && wait === waitOf(this.agent)));
    if (phase === "cancelled" && this.settled === wait) this.settled = null;
    // Given back: it answered nothing (the wait string is name, session, pane, wait id).
    if (phase === "cancelled" && wait) dropButtonAnswer(name, JSON.parse(wait)[3]);
    if (here) this.feedback.replaceChildren(words === undefined && (pending(phase) || phase === "received") ? quiet(message(phase)) : message(phase));
    // Its row moved on (or is gone): the outcome is still told, against the conversation it was for. Typed words that did
    // not go in are told whatever the panel shows, or whether anyone sees it: quoted, until the person closes the notice.
    if (phase === "cancelled" && (!here || words !== undefined)) {
      (words === undefined ? reportError : reportKept)(tr(`给「${name}」的答复${quoted(words)}没送进去，请打开原对话查看。`,
        `Your answer${quoted(words)} to “${name}” did not go in. Open the conversation to check.`));
    } else if (phase === "unknown" && !here) {
      reportError(tr(`无法确认给「${name}」的答复是否送达，请打开原对话查看。`, `Delivery of your answer to “${name}” is unconfirmed. Open the conversation to check.`));
    }
    this.update(this.agent);
    this.onDraft();
    if (words !== undefined) saveDrafts();
  }

  /** A non-empty free-text answer keeps its conversation from being put to sleep (main.ts `withReplyEditors`). */
  private markDraft(): void {
    const name = this.draftOf;
    if (name) this.form.dataset.agent = name;
    else delete this.form.dataset.agent;
  }

  private async poll(agent: AgentView, input: string, attempt: number, wait: string | null, words?: string): Promise<void> {
    const { name } = agent;
    /** The looks left while the keyboard waits for the answer to go in; null once it has, or when none does. */
    let soon = words !== undefined && this.toTerminal ? SOON : null;
    for (;;) {
      let phase: Phase;
      try {
        phase = await invoke<Phase>("ask_answer_status", { name, input });
      } catch {
        phase = "unknown";
      }
      // A later answer from here replaced this one: its outcome is that one's to show, but typed words that did not go
      // in are still told.
      if (attempt === this.attempt) this.settle(name, wait, phase, words);
      else if (words === undefined) return;
      else if (phase === "cancelled") this.settle(name, null, phase, words);
      if (soon !== null && (phase === "written" || phase === "received")) {
        soon = null;
        this.toTerminal!(agent);
      }
      if (!pending(phase)) return;
      await new Promise((resolve) => setTimeout(resolve, soon ? SOON_MS : phase === "queued" ? 10000 : 2000));
      if (soon) soon--;
    }
  }
}
