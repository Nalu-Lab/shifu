/** Buttons for a `shifu ask --you` question (decision queue step 4, Eddie 2026-12-16): on a Waiting row and above the
 *  Answer drawer, the question, one button per option (at most four), a free-text "Other" answer, and "Open". A tap
 *  answers through `shifu reply`'s own path (`answer_ask`, src/ask_you.rs `answer_shown`); nothing new is stored.
 *  Each press is bound to the question and the wait the row showed when it began: if either changed, or the question
 *  was answered meanwhile, nothing is sent, the row says so, and the item stays on the list. Only Claude and Codex
 *  get answers this way (the kinds step 3 delivers to); any other shows the question and "Open". */
import { invoke } from "@tauri-apps/api/core";
import type { AgentView } from "./format";
import { tr } from "./i18n";
import { getAgents, reportError } from "./store";
import { replyIdentity, validReply } from "./waitreply";
import { dropButtonAnswer, noteButtonAnswer } from "./answered";
import { MOVED, bindPress, movedText, takePress } from "./onetap";

/** Option buttons shown; a question with more is answered in the free-text field or in its terminal. Claude's own
 *  question tool allows four. */
export const MAX_OPTIONS = 4;

type Ask = NonNullable<AgentView["ask"]>;
type Phase = "queued" | "delivering" | "written" | "received" | "unknown" | "cancelled";
const pending = (phase: string) => ["queued", "delivering", "written"].includes(phase);

/** The question `agent` waits on the person for, when the app should show it: a finished turn, or asleep since. */
export function shownAsk(agent: AgentView | null | undefined): Ask | null {
  if (!agent?.ask?.id || typeof agent.ask.question !== "string") return null;
  return agent.status === "needs_reply" || agent.asleep ? agent.ask : null;
}

/** The exact question and wait a button answers, or null when this conversation cannot be answered by button: not a
 *  Claude or Codex turn that finished with an identified wait (the same conditions as a typed Reply), or no question. */
export function askIdentity(agent: AgentView | null | undefined): string | null {
  const ask = shownAsk(agent);
  const wait = agent && replyIdentity(agent);
  if (!ask || !wait || agent.turn_done !== true) return null;
  return JSON.stringify([...JSON.parse(wait), ask.id]);
}

/** The options drawn as buttons, and how many more there are. */
export function visibleOptions(ask: Ask): { shown: string[]; more: number } {
  const options = Array.isArray(ask.options) ? ask.options.filter((o) => typeof o === "string" && o.trim()) : [];
  return { shown: options.slice(0, MAX_OPTIONS), more: Math.max(0, options.length - MAX_OPTIONS) };
}

/** A typed answer from its Send until its outcome is known: no draft meanwhile, but one again if it did not go in. */
interface Sent {
  name: string;
  identity: string;
  text: string;
}

/** The wait an answer went to: name, session, pane, wait id, without the question (which leaves once answered); the
 *  same string `replyIdentity` gives for that wait. */
const waitOf = (identity: string | null) => identity ? JSON.stringify(JSON.parse(identity).slice(0, 4)) : null;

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
  private readonly feedback = document.createElement("div");
  private agent: AgentView | null = null;
  private identity: string | null = null;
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
  /** The question left the list while its answer was settled: if it comes back on the same wait, that answer was
   *  given back (cancelled), and the buttons are offered again. */
  private sawGone = false;
  /** The inbox message of the latest answer sent from here: an older one's outcome does not touch the panel. */
  private attempt = "";
  /** The question an answer in progress (or given) went to, and the option it was, when a button gave it: marked
   *  while the others are out of use, as long as that question's options are the ones drawn (they stay once it is
   *  claimed and leaves the list; the same turn may ask another on the same wait, whose options are not ticked). */
  private chosen: { ask: string; text: string } | null = null;
  /** The question whose options are drawn now. */
  private drawnAsk: string | null = null;
  /** The conversation whose draft in Other is kept after its question went away (see `update`). */
  private keptFor: string | null = null;
  /** The typed answer whose call has not returned: its text is still in the field, which takes nothing meanwhile. */
  private sending: Sent | null = null;
  /** The questions with an answer whose call has not returned, by option or typed: they take no second one. */
  private readonly outstanding = new Set<string>();
  /** Typed answers the backend took, until their outcome is known. */
  private readonly sent = new Set<Sent>();
  /** Why the text in the field is there again: its answer did not go in. */
  private why = "";

  /** `withQuestion`: show the question's text (a Waiting row already shows it as its line). `onOpen`: open the
   *  conversation's terminal. `onDraft`: a typed answer was taken, or its text is a draft again. */
  constructor(private readonly onOpen: () => void, withQuestion = true, private readonly onDraft: () => void = () => {}) {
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
    });
    // A field kept for a draft (see `update`) goes once it is left empty.
    this.input.addEventListener("blur", () => {
      if (!this.input.value.trim()) setTimeout(() => this.update(this.agent));
    });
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

  /** The conversation an answer is typed for in Other and not sent; null with no text there, and once Send is pressed. */
  get draftOf(): string | null {
    return !this.sending && this.input.value.trim() ? this.agent?.name ?? null : null;
  }

  /** A typed answer is on its way: its call has not returned, so its text may be a draft again. */
  get isSending(): boolean {
    return this.sending !== null;
  }

  /** The backend took a typed answer, and may still say that it did not go in. */
  get awaiting(): boolean {
    return this.sent.size > 0;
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
    const ask = shownAsk(agent);
    const identity = askIdentity(agent);
    // Another question, or another conversation, takes the field from an answer on its way as from a draft; what
    // becomes of the answer is told.
    if (this.sending && (agent?.name !== this.sending.name || (identity !== null && identity !== this.sending.identity))) this.sending = null;
    // Taken by the backend, and asked again on the same wait: it did not go in, whatever the poll says later.
    let returned: Sent | undefined;
    // After an answer the question leaves; its wait keeps the panel until it ends, and while the call is out.
    if (this.sending) {
      // Nothing changes until its call returns.
    } else if (this.settled && (!agent || replyIdentity(agent) !== this.settled)) {
      this.settled = null;
      if (!identity) this.feedback.textContent = this.draftOf ? this.said() : "";
    } else if (this.settled && !ask) {
      this.sawGone = true;
    } else if (this.settled && ask && this.sawGone) {
      this.settled = null;
      this.sawGone = false;
      this.stale = "";
      this.feedback.textContent = "";
      returned = [...this.sent].find((out) => out.identity === identity);
    }
    // Someone typing an answer here keeps the field, its text and the keyboard when the question goes away under
    // them because the conversation went to work (a report or a shifu tell delivered to it, #393). The draft stays
    // bound to the wait it was typed for, so it is never sent to another one: Send refuses and says so. Another
    // question in its place still takes the field back, so typing on cannot answer that one.
    // Only for the conversation (and so the question) the draft was typed for: the drawer showing another
    // conversation, or none, does not carry it there.
    const draftOf = this.identity ? JSON.parse(this.identity)[0] as string : this.keptFor;
    const keep = identity === null && !!agent && agent.name === draftOf
      && (document.activeElement === this.input || !!this.input.value.trim());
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
        this.clearField();
      }
      if (!this.settled) this.feedback.textContent = this.said();
    }
    if (returned && this.giveBack(returned, message("cancelled"))) this.sent.delete(returned);
    this.element.hidden = !ask && !this.settled && !keep;
    if (!ask) {
      // Nothing asked any more: a refusal said earlier is not carried to the next question.
      if (!this.settled) this.stale = "";
      this.paintControls(false, keep);
      return;
    }
    const { shown, more } = visibleOptions(ask);
    const all = Array.isArray(ask.options) ? ask.options : [];
    this.question.textContent = ask.question;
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
    // The list may have heard of a newer wait since this panel was drawn.
    if (!this.element.isConnected || !getAgents().some((a) => askIdentity(a) === identity)) return this.refuse();
    const wait = waitOf(identity);
    // Taken at once: a second press (or the question leaving the list once claimed) cannot send another.
    this.settled = wait;
    this.chosen = typed ? null : { ask: agent.ask.id, text };
    const out: Sent | null = typed ? { name: agent.name, identity, text } : null;
    this.sending = out;
    if (out) this.draftFor = identity;
    this.outstanding.add(identity);
    this.stale = this.why = "";
    this.feedback.textContent = tr("正在提交答复", "Submitting answer");
    this.paintControls(true);
    this.sawGone = false;
    // The person answered this wait (the Answer drawer counts it, #393), unless it turns out not to go in.
    const waitId = agent.wait_id;
    noteButtonAnswer(agent.name, waitId);
    void invoke<{ phase: Phase; input: string }>("answer_ask", {
      name: agent.name, askId: agent.ask.id, sessionId: agent.session_id, paneId: agent.pane_id, waitId: agent.wait_id, text,
    }).then(({ phase, input }) => {
      this.outstanding.delete(identity);
      if (out) {
        // Taken: no draft any more, whether the list or this came first.
        if (this.sending === out) { this.sending = null; this.clearField(); }
        this.sent.add(out);
      }
      this.attempt = input;
      this.update(this.agent);
      this.settle(agent.name, wait, phase, out);
      if (pending(phase)) void this.poll(agent.name, input, wait, out);
      if (phase === "cancelled") dropButtonAnswer(agent.name, waitId);
      this.onDraft();
    }).catch((error: unknown) => {
      const reason = String(error);
      const lost = reason.includes("already_answered");
      this.outstanding.delete(identity);
      dropButtonAnswer(agent.name, waitId);
      // Another answer won: the buttons stay out of use, and this one is not marked as the answer.
      if (lost && identity === this.identity) this.chosen = null;
      else if (this.settled === wait) {
        this.settled = null;
        this.feedback.textContent = this.said();
      }
      const why = lost ? taken() : reason.includes("stale_wait") ? changed()
        : reason.includes("invalid_reply") ? tr("答复未提交，请输入一行，不超过 200 字", "Answer not submitted. Enter one line of up to 200 characters.")
        : tr(`答复没有送出：${reason}`, `The answer was not sent: ${reason}`);
      if (identity === this.identity && (lost || reason.includes("stale_wait"))) this.stale = why;
      if (out && this.giveBack(out, why)) { /* said with its text */ }
      else if (identity === this.identity) this.feedback.textContent = why;
      // The panel shows another question now: what happened to this one is not said under that one, but told.
      else reportError(out
        ? tr(`给「${agent.name}」的答复「${text}」没有送出（${reason}），请打开原对话查看。`,
          `Your answer “${text}” to “${agent.name}” was not sent (${reason}). Open the conversation to check.`)
        : tr(`给「${agent.name}」的答复没有送出（${reason}），请打开原对话查看。`,
          `Your answer to “${agent.name}” was not sent (${reason}). Open the conversation to check.`));
      this.update(this.agent);
      this.onDraft();
    });
  }

  /** Puts a typed answer that did not go in back as the draft it was, with the reason. False when the field is not its
   *  own any more: another question or conversation is shown, or something else was typed. */
  private giveBack(out: Sent, why: string): boolean {
    const inField = this.sending === out;
    if (inField) this.sending = null;
    if (this.agent?.name !== out.name || (this.identity !== null && this.identity !== out.identity)
      || (!inField && this.input.value.trim())) return false;
    this.input.value = out.text;
    this.draftFor = out.identity;
    this.why = why;
    if (this.identity === null) this.keptFor = out.name;
    this.markDraft();
    this.feedback.textContent = this.said();
    return true;
  }

  private clearField(): void {
    this.input.value = "";
    this.draftFor = null;
    this.why = "";
    this.markDraft();
  }

  /** What became of an answer the backend took. The panel stays on its wait with it; a cancelled one frees the
   *  question to be answered again, with the text `out` that was typed. */
  private settle(name: string, wait: string | null, phase: Phase, out: Sent | null): void {
    const here = this.element.isConnected && wait !== null && (wait === this.settled || wait === waitOf(this.identity));
    if (phase === "cancelled" && this.settled === wait) this.settled = null;
    // Given back: it answered nothing (the wait string is name, session, pane, wait id).
    if (phase === "cancelled" && wait) dropButtonAnswer(name, JSON.parse(wait)[3]);
    const over = out !== null && !pending(phase);
    // Given back when its question was listed again (`update`): said there.
    if (over && !this.sent.delete(out)) return;
    if (over && phase === "cancelled" && this.giveBack(out, message(phase))) { /* said with its text */ }
    else if (here && !(over && phase === "cancelled")) this.feedback.textContent = message(phase);
    else if (phase === "cancelled" || phase === "unknown") {
      // Its row moved on (or is gone): the outcome is still told, against the conversation it was for.
      reportError(phase === "cancelled" && out
        ? tr(`给「${name}」的答复「${out.text}」没送进去，请打开原对话查看。`, `Your answer “${out.text}” to “${name}” did not go in. Open the conversation to check.`)
        : phase === "cancelled" ? tr(`给「${name}」的答复没送进去，请打开原对话查看。`, `Your answer to “${name}” did not go in. Open the conversation to check.`)
        : tr(`无法确认给「${name}」的答复是否送达，请打开原对话查看。`, `Delivery of your answer to “${name}” is unconfirmed. Open the conversation to check.`));
    }
    this.update(this.agent);
    if (over) this.onDraft();
  }

  /** A non-empty free-text answer keeps its conversation from being put to sleep (main.ts `withReplyEditors`). */
  private markDraft(): void {
    const name = this.draftOf;
    if (name) this.form.dataset.agent = name;
    else delete this.form.dataset.agent;
  }

  private async poll(name: string, input: string, wait: string | null, out: Sent | null): Promise<void> {
    for (;;) {
      let phase: Phase;
      try {
        phase = await invoke<Phase>("ask_answer_status", { name, input });
      } catch {
        phase = "unknown";
      }
      // A later answer from here replaced this one: its outcome is that one's to show. Typed text that did not go in
      // is still given back.
      if (input === this.attempt) this.settle(name, wait, phase, out);
      else if (!out || !this.sent.has(out)) return;
      else if (phase === "cancelled") this.settle(name, null, phase, out);
      else if (!pending(phase)) { this.sent.delete(out); this.onDraft(); }
      if (!pending(phase)) return;
      await new Promise((resolve) => setTimeout(resolve, phase === "queued" ? 10000 : 2000));
    }
  }
}
