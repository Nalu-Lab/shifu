import { invoke } from "@tauri-apps/api/core";
import { PAGE_OWNER } from "./api";
import { type AgentView, agentLabel, displayKey } from "./format";
import { tr } from "./i18n";
import { getAgents, reportError, reportKept } from "./store";
import { dropButtonAnswer, noteButtonAnswer } from "./answered";
import { keepWhileSent, saveDrafts } from "./keptdrafts";
import { MOVED, bindPress, movedText, takePress } from "./onetap";

let nextReply = 0;
const warnedRequests = new Set<string>();
const pollingRequests = new Map<string, symbol>();
/** The typed replies the backend took, by request, until they went in or were told: another row may hear the outcome. */
const typedTexts = new Map<string, string>();

export function replyIdentity(agent: AgentView): string | null {
  if (agent.exited || agent.asleep || agent.status !== "needs_reply"
    || !["claude", "codex"].includes(agent.kind) || agent.pending_questions?.length
    || !["turn_question", "turn_done"].includes(agent.wait_kind ?? "")
    || !agent.session_id?.trim() || !agent.pane_id?.trim() || !agent.wait_id?.trim()) return null;
  return JSON.stringify([agent.name, agent.session_id, agent.pane_id, agent.wait_id]);
}

/** One-tap answers (decision queue step 2, Eddie 2026-12-16): only on a turn that finished, never on an interrupted
 *  one (`turn_done` false), and only where a reply can go in. A turn that ended on a `shifu ask --you` question gets
 *  none: a "Yes" sent as a new prompt would not answer that question (its options are step 4). */
export function quickReplies(agent: AgentView): boolean {
  return !!replyIdentity(agent) && agent.turn_done === true && !agent.ask;
}

interface Answer { label: string; send?: string; prefill?: string; asked: boolean }

/** What each answer button does, and whether it answers a question or a finished turn (`asked`): "Yes" and "Continue" send
 *  their text at once; the others open the reply field, "No" with its start filled in, so a refusal always carries a
 *  reason. */
export const QUICK = (): Answer[] => [
  { label: tr("好，就这么做", "Yes, go ahead"), send: tr("好，就这么做", "Yes, go ahead"), asked: true },
  { label: tr("不…", "No…"), prefill: tr("不，", "No, "), asked: true },
  { label: tr("继续", "Continue"), send: tr("继续", "Continue"), asked: false },
  { label: tr("回复…", "Reply…"), prefill: "", asked: false },
];

/** Refusal words, quotes, punctuation and spaces a refusal may start with; whatever follows them is its reason. */
const REFUSAL_START = /^(?:[\p{P}\p{S}\s]|no(?:pe)?|stop|不要|不行|不|停下|停止|停|别)+/iu;

/** A prefilled refusal is sent only with a reason: a letter or digit after any leading refusal words and
 *  punctuation, whichever of them was typed ("Stop" in the "No" box, «No», "no!"). */
export function readyToSend(text: string, prefill?: string): boolean {
  if (!validReply(text)) return false;
  if (!prefill) return true;
  return /[\p{L}\p{N}]/u.test(text.trim().replace(REFUSAL_START, ""));
}

/** Why a typed reply cannot go to the wait it was typed for (`replyIdentity` then) as things are now; null when it can.
 *  The text stays all the same, until the person sends or cancels it. */
export function draftHeld(name: string, identity: string, agents: readonly AgentView[]): string | null {
  const agent = agents.find((a) => a.name === name);
  if (agent && replyIdentity(agent) === identity) {
    // The person ended this wait, here or in another window: the backend refuses it too.
    if (agent.rested) return tr("这一轮已经让它歇着了。草稿留着，不会发出去", "This turn was let rest. Your draft is kept and will not be sent.");
    if (agent.ask) return tr("它在问你一个问题，先答那个。草稿留着", "It has a question for you. Answer that first. Your draft is kept.");
    return null;
  }
  if (agent?.pending_questions?.length && replyIdentity({ ...agent, pending_questions: undefined }) === identity) {
    return tr("它在对话里问了一个问题，先答那个。草稿留着", "It asks a question in the conversation. Answer that first. Your draft is kept.");
  }
  if (!agent || agent.exited || agent.asleep) return tr("现在联系不上这个对话。草稿留着，没有发送", "The conversation cannot be reached now. Your draft is kept and was not sent.");
  return tr("对话已经往下走了，草稿留着，不会发给它", "The conversation moved on. Your draft is kept and will not be sent.");
}

const answered = () => tr("这一轮已回复，请打开对话查看", "This turn was already answered. Open the conversation to check.");
const changed = () => tr("等待内容已变化，没有发送", "The wait changed. Nothing was sent.");

export function validReply(text: string): boolean {
  return !!text.trim() && Array.from(text).length <= 200 && !/[\u0000-\u001f\u007f-\u009f\u2028\u2029]/.test(text);
}

/** Whether what a panel says can be read there: its row is on the list, and not only its empty place (sidebar.ts). */
export const inSight = (panel: Element): boolean => panel.isConnected && !panel.closest(".gone")
  && panel.closest<HTMLElement>(".tab-ask")?.style.visibility !== "hidden";

type Phase = "queued" | "delivering" | "written" | "received" | "unknown" | "cancelled";
const pending = (phase: string) => ["queued", "delivering", "written"].includes(phase);
const message = (phase: string) => ({
  queued: tr("回复已排队", "Reply queued"), delivering: tr("正在发送回复", "Sending reply"),
  written: tr("已提交，等待确认", "Submitted. Waiting for confirmation."),
  received: tr("回复已收到", "Reply received"),
  unknown: tr("无法确认是否送达，请打开对话查看", "Delivery unconfirmed. Open the conversation to check."),
  cancelled: tr("回复已取消，请打开对话查看", "Reply cancelled. Open the conversation to check."),
}[phase] ?? tr("无法确认是否送达，请打开对话查看", "Delivery unconfirmed. Open the conversation to check."));

const submitting = () => tr("正在提交回复", "Submitting reply");

/** What an answer given by a button says while all is well, for a screen reader alone as long as no field is open in the row
 *  (style.css `.quiet`): the buttons out of use show it, and no row moves for it, so that the next answer counts at once. */
export function quiet(text: string): HTMLElement {
  const words = document.createElement("span");
  words.className = "quiet";
  words.textContent = text;
  return words;
}

/** Typed words as a notice quotes them; nothing for an answer given by a button. */
export const quoted = (text?: string) => text === undefined ? "" : tr(`「${text}」`, ` “${text}”`);

interface Typed {
  /** The wait it was opened for (`replyIdentity`). */
  identity: string;
  input: HTMLInputElement;
  /** What the field opened with: not the person's words. */
  prefill: string;
  send: HTMLButtonElement;
  cancel: HTMLButtonElement;
  close: () => void;
  /** Send offered or not, and why not, as things are now; `moved`: the row was cleared, so the reason is said again. */
  redraw: (moved?: boolean) => void;
  /** Its call has not returned: the text is no draft, but may be one again. */
  sending: boolean;
  /** Why the text can never go to its wait, when the backend said so: answered already, or perhaps by this very text. */
  blocked: string | null;
}

/** Each receipt reserves one exact wait before invoking; refresh only queries it, never sends it again. */
export class WaitReply {
  /** Its answer buttons. */
  readonly element = document.createElement("div");
  /** The reply field that No… and Reply… open, and what a press said: the row places them. */
  readonly below = document.createElement("div");
  private readonly feedback = document.createElement("div");
  private readonly quickButtons = new Map<HTMLButtonElement, Answer>();
  /** An answer to this wait is on its way, or was given: it takes no other. */
  private reserved = false;
  /** A tap found its wait gone: said on the row even after it shows the next wait. */
  private staleTap = false;
  /** The wait its buttons answer. */
  identity: string | null = null;
  private agent: AgentView | null = null;
  private form: HTMLFormElement | null = null;
  /** The open editor: the wait it was opened for, which its text goes to or to none, and how it is drawn again. */
  private typed: Typed | null = null;
  private epoch = 0;
  /** The requests whose call has not returned. */
  private readonly outstanding = new Set<string>();

  /** `onDraft`: the open editor is closed (sent, or cancelled), or its text is a draft again. */
  constructor(private readonly onDraft: () => void = () => {}) {
    this.element.className = "wait-reply";
    this.element.hidden = true;
    this.feedback.className = "wait-reply-status";
    this.feedback.setAttribute("role", "status");
    for (const answer of QUICK()) {
      const b = document.createElement("button");
      b.type = "button";
      b.textContent = answer.label;
      // The row and the wait the press began on (#457): a new wait that replaces it, or another row that slides
      // under the pointer, does not take the answer.
      bindPress(b, () => this.identity);
      b.addEventListener("click", (e) => {
        const pressed = takePress(b, e);
        if (pressed === MOVED) {
          this.feedback.textContent = movedText();
          return;
        }
        if (answer.send) this.tap(answer.send, pressed);
        else if (this.sameWait(pressed)) this.edit(b, answer.prefill!);
      });
      this.quickButtons.set(b, answer);
      this.element.append(b);
    }
    this.below.append(this.feedback);
    this.element.addEventListener("click", (e) => e.stopPropagation());
    this.element.addEventListener("keydown", (e) => e.stopPropagation());
  }

  update(agent: AgentView): void {
    agent = getAgents().find((current) => current.name === agent.name) ?? agent;
    this.agent = agent;
    const identity = replyIdentity(agent);
    // An Esc keeps the wait id but ends the finished turn: only Reply… is left then, at once.
    const quick = quickReplies(agent), asked = !!identity && displayKey(agent) === "asked";
    this.element.classList.toggle("asked", asked);
    for (const [b, answer] of this.quickButtons) b.hidden = quick ? answer.asked !== asked : answer.prefill !== "";
    if (identity === this.identity) {
      this.typed?.redraw();
      return;
    }
    this.epoch++;
    this.identity = identity;
    // Text typed for the wait that went stays, whatever took it away, also while it is on its way; an empty editor goes
    // with it, unless that very wait is back.
    if (!this.hasDraft && !this.isSending && this.typed?.identity !== identity) this.dropForm();
    this.feedback.textContent = this.isSending ? submitting() : "";
    if (this.staleTap && identity) this.feedback.textContent = changed();
    this.staleTap = false;
    this.element.hidden = !identity;
    this.busy(false);
    this.typed?.redraw(true);
    if (!identity) return;
    try {
      const saved = JSON.parse(localStorage.getItem(`shifu.wait-reply:${agent.name}`) ?? "null");
      const requestId = saved?.identity === identity && typeof saved.requestId === "string" ? saved.requestId : null;
      if (requestId) {
        this.busy(true);
        // Its call has not returned: that asks for the status then.
        if (this.outstanding.has(requestId)) return;
        this.feedback.replaceChildren(quiet(tr("正在查询回复状态", "Checking reply status")));
        void this.poll(agent.name, requestId, this.epoch, identity);
      }
    } catch {
      this.busy(true);
      this.feedback.textContent = tr("无法保存发送状态，请打开对话回复", "Cannot save send status. Open the conversation to reply.");
    }
  }

  /** The editor holds text not sent. */
  get hasDraft(): boolean {
    return !this.isSending && !!this.typed?.input.value.trim();
  }

  /** The words typed in it and not sent; "" when it holds only what it opened with. */
  get draftText(): string {
    const text = this.hasDraft ? this.typed!.input.value.trim() : "";
    return text === this.typed?.prefill.trim() ? "" : text;
  }

  /** A typed reply is on its way: its call has not returned, so its text may be a draft again. */
  get isSending(): boolean {
    return !!this.typed?.sending;
  }

  private dropForm(): void {
    this.form?.remove();
    this.form = this.typed = null;
  }

  private busy(on: boolean): void {
    this.reserved = on;
    for (const b of this.quickButtons.keys()) b.disabled = on;
  }

  /** Whether the row still shows the wait a press began on; if not, says so and nothing happens. */
  private sameWait(pressed: string | null): boolean {
    if (pressed === null || pressed === this.identity) return true;
    this.staleTap = true;
    this.feedback.textContent = changed();
    return false;
  }

  /** One tap: the text goes at once to the wait this row shows, through the same guarded path as a typed reply.
   *  `pressed` is the wait shown when the press began (null for a click with no press, onetap.ts). */
  private tap(text: string, pressed: string | null = null): void {
    if (this.form || this.reserved || !this.identity || !this.agent) return;
    if (!this.sameWait(pressed)) return;
    const agent = { ...this.agent };
    const identity = this.identity;
    const live = getAgents().find((a) => replyIdentity(a) === identity);
    if (!this.element.isConnected || !live || !quickReplies(live)) {
      this.staleTap = true;
      this.feedback.textContent = changed();
      return;
    }
    this.deliver(agent, identity, this.epoch, text, null);
  }

  private current(): boolean {
    return !!this.identity && inSight(this.element)
      && getAgents().some((a) => replyIdentity(a) === this.identity);
  }

  /** `opener`: the button that opened it, where the keyboard goes back to. */
  private edit(opener: HTMLElement, prefill: string): void {
    if (this.form || this.reserved || !this.current()) return;
    // Bind the editor to the original destination, even if a queued event outlives its form.
    const agent = { ...this.agent! };
    const identity = this.identity!;
    const form = document.createElement("form");
    form.className = "wait-reply-form";
    form.dataset.agent = agent.name;
    const input = document.createElement("input");
    input.type = "text";
    input.placeholder = tr("回复（最多 200 字）", "Reply (up to 200 characters)");
    input.value = prefill;
    input.setAttribute("aria-label", tr("回复内容", "Reply text"));
    const send = document.createElement("button");
    send.type = "submit";
    send.textContent = tr("发送", "Send");
    send.disabled = true;
    let held: string | null = null;
    const redraw = (moved = false) => {
      if (typed.sending) return;
      const why = typed.blocked ?? draftHeld(agent.name, identity, getAgents());
      send.disabled = why !== null || !readyToSend(input.value, prefill);
      if (why !== held || (moved && why)) this.feedback.textContent = why ?? "";
      held = why;
    };
    input.addEventListener("input", () => {
      redraw();
      this.feedback.textContent = held !== null ? held : !input.value.trim() || !send.disabled ? ""
        : validReply(input.value) ? tr("请补上原因", "Add a reason.")
        : tr("请输入一行，不超过 200 字", "Enter one line of up to 200 characters.");
    });
    const cancel = document.createElement("button");
    cancel.type = "button";
    cancel.textContent = tr("取消", "Cancel");
    const close = () => {
      if (this.form !== form) return;
      this.dropForm();
      this.feedback.textContent = "";
      if (this.identity === identity) opener.focus({ preventScroll: true });
      // The row may have been kept for this text alone (sidebar.ts).
      this.onDraft();
    };
    const typed: Typed = { identity, input, prefill, send, cancel, close, redraw, sending: false, blocked: null };
    // As every one-tap button they take no press just after the list moved or scrolled, or after they went to another place
    // on the screen, where the field was, say (onetap.ts): that press sends nothing and keeps the draft. Also when its
    // conversation goes on under the press: they are bound to the wait of the text.
    bindPress(send, () => identity);
    bindPress(cancel, () => identity);
    send.addEventListener("click", (e) => {
      if (takePress(send, e) !== MOVED) return;
      // The submit this click would make is not made.
      e.preventDefault();
      this.feedback.textContent = movedText();
    });
    cancel.addEventListener("click", (e) => {
      if (takePress(cancel, e) === MOVED) this.feedback.textContent = movedText();
      else close();
    });
    form.addEventListener("keydown", (e) => {
      if (e.key === "Escape" && !e.isComposing) { e.preventDefault(); close(); }
      if (e.key === "Enter" && e.isComposing) e.preventDefault();
    });
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      if (this.form !== form || !form.isConnected || send.disabled) return;
      // The list may have heard more since this row was drawn.
      redraw();
      if (send.disabled || identity !== this.identity) return;
      this.deliver(agent, identity, this.epoch, input.value.trim(), typed);
    });
    form.append(input, send, cancel);
    this.form = form;
    this.typed = typed;
    this.below.prepend(form);
    // At the foot of the list style.css keeps it in sight: the rows do not scroll. Laid out first, or WebKit scrolls to
    // it a moment later all the same.
    void input.offsetHeight;
    input.focus({ preventScroll: true });
  }

  /** Reserves the wait, then hands the text to the backend's guarded reply, which checks the wait again. */
  private deliver(agent: AgentView, identity: string, epoch: number, text: string,
    typed: Typed | null): void {
    const setSending = (on: boolean) => {
      if (typed) typed.sending = typed.input.disabled = typed.send.disabled = typed.cancel.disabled = on;
    };
    const requestId = `${PAGE_OWNER}-${++nextReply}`;
    // A synchronous reservation also stops a second submit while invoke is unresolved.
    try {
      const saved = JSON.parse(localStorage.getItem(`shifu.wait-reply:${agent.name}`) ?? "null");
      if (saved?.identity === identity) return;
      localStorage.setItem(`shifu.wait-reply:${agent.name}`, JSON.stringify({ identity, requestId }));
    } catch {
      this.feedback.textContent = tr("无法保存发送状态，请打开对话回复", "Cannot save send status. Open the conversation to reply.");
      return;
    }
    this.busy(true);
    setSending(true);
    const heard = typed ? keepWhileSent(agent.name, agentLabel(agent), text) : () => {};
    this.outstanding.add(requestId);
    this.feedback.replaceChildren(quiet(submitting()));
    // The person answered this wait (the Answer drawer counts it, #393), unless it turns out not to go in.
    noteButtonAnswer(agent.name, agent.wait_id);
    void invoke<Phase>("reply_to_wait", { name: agent.name, sessionId: agent.session_id, paneId: agent.pane_id,
      waitId: agent.wait_id, requestId, text }).then((phase) => {
      this.outstanding.delete(requestId);
      // The wait may have been away and be back since.
      if (identity === this.identity) epoch = this.epoch;
      if (typed) {
        // Taken: no draft any more, whether the list or this came first, and never one again.
        typedTexts.set(requestId, text);
        typed.close();
        heard();
        saveDrafts();
      }
      this.showPhase(phase, agent.name, requestId, epoch, identity);
      if (pending(phase)) void this.poll(agent.name, requestId, epoch, identity);
    }).catch((error: unknown) => {
      const reason = String(error);
      this.outstanding.delete(requestId);
      if (identity === this.identity) epoch = this.epoch;
      dropButtonAnswer(agent.name, agent.wait_id);
      const lost = reason.includes("already_answered");
      const rejected = reason.includes("stale_wait") || reason.includes("invalid_reply");
      // The text stays in its editor. Closed meanwhile: the notice has it.
      if (typed && this.typed !== typed) {
        this.warn(agent.name, requestId, lost || rejected ? "cancelled" : "unknown", text);
        typed = null;
      }
      if (rejected) {
        this.release(agent.name, requestId, identity);
        if (reason.includes("stale_wait") && (epoch !== this.epoch || identity !== this.identity || !this.current())) {
          this.warn(agent.name, requestId, "cancelled");
        }
        // Not sent: the text is a draft again, and says why if its wait has gone meanwhile.
        setSending(false);
        typed?.redraw(true);
        this.onDraft();
        heard();
        saveDrafts();
        if (epoch !== this.epoch || identity !== this.identity) return;
        this.busy(false);
        if (!this.current()) {
          if (typed) return;
          // A tap whose wait is gone: the row says so, also once it shows the next wait.
          this.staleTap = true;
          this.feedback.textContent = changed();
          return;
        }
        if (!typed && reason.includes("stale_wait")) {
          // The backend saw a newer wait than this row: said here, and kept once the row shows that wait.
          this.staleTap = true;
          this.feedback.textContent = changed();
          return;
        }
        this.feedback.textContent = reason.includes("stale_wait")
          ? tr("等待内容已变化，请重新查看后回复", "The waiting turn changed. Review it before replying.")
          : tr("回复未提交，请输入一行，不超过 200 字", "Reply not submitted. Enter one line of up to 200 characters.");
        return;
      }
      // Another reply won, from another window say, or this one may have gone in all the same: the text stays, and
      // cannot go to this wait again.
      setSending(false);
      if (typed) typed.blocked = lost ? answered() : message("unknown");
      if (!lost) this.showPhase("unknown", agent.name, requestId, epoch, identity);
      else if (epoch === this.epoch) this.feedback.textContent = answered();
      typed?.redraw(true);
      this.onDraft();
      heard();
      saveDrafts();
    });
  }

  private release(name: string, requestId: string, identity: string): void {
    try {
      const key = `shifu.wait-reply:${name}`;
      const saved = JSON.parse(localStorage.getItem(key) ?? "null");
      if (saved?.identity === identity && saved.requestId === requestId) localStorage.removeItem(key);
    } catch { /* Keep the reservation when its ownership cannot be established. */ }
  }

  /** `text`: what was typed, when it is in no editor any more: quoted, and kept until the person closes the notice. */
  private warn(name: string, requestId: string, phase: "unknown" | "cancelled", text?: string): void {
    if (text === undefined && warnedRequests.has(requestId)) return;
    warnedRequests.add(requestId);
    (text === undefined ? reportError : reportKept)(phase === "unknown"
      ? tr(`无法确认给「${name}」的回复${quoted(text)}是否送达，请打开原对话查看。`,
        `Delivery of your reply${quoted(text)} to “${name}” is unconfirmed. Open the original conversation to check.`)
      : tr(`给「${name}」的回复${quoted(text)}已取消，请打开原对话查看。`,
        `Your reply${quoted(text)} to “${name}” was cancelled. Open the original conversation to check.`));
    if (text !== undefined) saveDrafts();
  }

  private showPhase(phase: Phase, name: string, requestId: string, epoch: number, identity: string): void {
    const visible = epoch === this.epoch && identity === this.identity && this.current();
    if (visible) this.feedback.replaceChildren(pending(phase) || phase === "received" ? quiet(message(phase)) : message(phase));
    if (phase === "cancelled") {
      // Given back: it answered nothing (the identity is name, session, pane, wait id).
      dropButtonAnswer(name, JSON.parse(identity)[3]);
      this.release(name, requestId, identity);
      // Also with its row hidden under the pointer (sidebar.ts `render`), which may show this wait again.
      if (epoch === this.epoch && identity === this.identity) this.busy(false);
    }
    // Typed words that did not go in are told whatever this row shows, or whether anyone sees it.
    const text = phase === "cancelled" ? typedTexts.get(requestId) : undefined;
    if (phase === "received" || phase === "cancelled") typedTexts.delete(requestId);
    if ((phase === "unknown" || phase === "cancelled") && (!visible || text !== undefined)) this.warn(name, requestId, phase, text);
  }

  private async poll(name: string, requestId: string, epoch: number, identity: string): Promise<void> {
    const watch = Symbol(requestId);
    pollingRequests.set(requestId, watch);
    try {
      // Queued items may legitimately wait a long time. Only a backend outcome ends their watch.
      while (pollingRequests.get(requestId) === watch) {
        let phase: Phase;
        try {
          phase = await invoke<Phase>("wait_reply_status", { name, requestId });
        } catch {
          this.showPhase("unknown", name, requestId, epoch, identity);
          return;
        }
        this.showPhase(phase, name, requestId, epoch, identity);
        if (!pending(phase)) return;
        await new Promise((resolve) => setTimeout(resolve, phase === "queued" ? 10000 : 2000));
      }
    } finally {
      if (pollingRequests.get(requestId) === watch) pollingRequests.delete(requestId);
    }
  }
}
