import { invoke } from "@tauri-apps/api/core";
import { PAGE_OWNER } from "./api";
import type { AgentView } from "./format";
import { tr } from "./i18n";
import { getAgents, reportError } from "./store";
import { dropButtonAnswer, noteButtonAnswer } from "./answered";
import { MOVED, bindPress, movedText, takePress } from "./onetap";

let nextReply = 0;
const warnedRequests = new Set<string>();
const pollingRequests = new Map<string, symbol>();

export function replyIdentity(agent: AgentView): string | null {
  if (agent.exited || agent.asleep || agent.status !== "needs_reply"
    || !["claude", "codex"].includes(agent.kind) || agent.pending_questions?.length
    || !["turn_question", "turn_done"].includes(agent.wait_kind ?? "")
    || !agent.session_id?.trim() || !agent.pane_id?.trim() || !agent.wait_id?.trim()) return null;
  return JSON.stringify([agent.name, agent.session_id, agent.pane_id, agent.wait_id]);
}

/** One-tap answers (decision queue step 2, Eddie 2026-12-16): only on a turn that finished, never on an interrupted
 *  one (`turn_done` false), and only where the typed Reply is offered. A turn that ended on a `shifu ask --you`
 *  question gets none: a "Yes" sent as a new prompt would not answer that question (its options are step 4). */
export function quickReplies(agent: AgentView): boolean {
  return !!replyIdentity(agent) && agent.turn_done === true && !agent.ask;
}

/** What each answer button does: the first two send their text at once; "No" and "Stop" open the Reply box with
 *  their start filled in, so a refusal always carries a reason. */
export const QUICK = () => [
  { label: tr("好，就这么做", "Yes, go ahead"), send: tr("好，就这么做", "Yes, go ahead") },
  { label: tr("继续", "Continue"), send: tr("继续", "Continue") },
  { label: tr("不…", "No…"), prefill: tr("不，", "No, ") },
  { label: tr("停下…", "Stop…"), prefill: tr("停下，", "Stop, ") },
] as { label: string; send?: string; prefill?: string }[];

/** Refusal words, quotes, punctuation and spaces a refusal may start with; whatever follows them is its reason. */
const REFUSAL_START = /^(?:[\p{P}\p{S}\s]|no(?:pe)?|stop|不要|不行|不|停下|停止|停|别)+/iu;

/** A prefilled refusal is sent only with a reason: a letter or digit after any leading refusal words and
 *  punctuation, whichever of them was typed ("Stop" in the "No" box, «No», "no!"). */
export function readyToSend(text: string, prefill?: string): boolean {
  if (!validReply(text)) return false;
  if (!prefill) return true;
  return /[\p{L}\p{N}]/u.test(text.trim().replace(REFUSAL_START, ""));
}

const letRest = () => tr("这一轮已经让它歇着了。草稿留着，不会发出去", "This turn was let rest. Your draft is kept and will not be sent.");
const changed = () => tr("等待内容已变化，没有发送", "The wait changed. Nothing was sent.");

export function validReply(text: string): boolean {
  return !!text.trim() && Array.from(text).length <= 200 && !/[\u0000-\u001f\u007f-\u009f\u2028\u2029]/.test(text);
}

type Phase = "queued" | "delivering" | "written" | "received" | "unknown" | "cancelled";
const pending = (phase: string) => ["queued", "delivering", "written"].includes(phase);
const message = (phase: string) => ({
  queued: tr("回复已排队", "Reply queued"), delivering: tr("正在发送回复", "Sending reply"),
  written: tr("已提交，等待确认", "Submitted. Waiting for confirmation."),
  received: tr("回复已收到", "Reply received"),
  unknown: tr("无法确认是否送达，请打开对话查看", "Delivery unconfirmed. Open the conversation to check."),
  cancelled: tr("回复已取消，请打开对话查看", "Reply cancelled. Open the conversation to check."),
}[phase] ?? tr("无法确认是否送达，请打开对话查看", "Delivery unconfirmed. Open the conversation to check."));

/** Each receipt reserves one exact wait before invoking; refresh only queries it, never sends it again. */
export class WaitReply {
  readonly element = document.createElement("div");
  private readonly button = document.createElement("button");
  private readonly feedback = document.createElement("div");
  private readonly quick = document.createElement("div");
  private readonly quickButtons: HTMLButtonElement[] = [];
  /** A tap found its wait gone: said on the row even after it shows the next wait. */
  private staleTap = false;
  private identity: string | null = null;
  private agent: AgentView | null = null;
  private form: HTMLFormElement | null = null;
  private epoch = 0;

  constructor() {
    this.element.className = "wait-reply";
    this.element.hidden = true;
    this.button.type = "button";
    this.button.className = "wait-reply-open";
    this.button.textContent = tr("回复…", "Reply…");
    this.feedback.className = "wait-reply-status";
    this.feedback.setAttribute("role", "status");
    this.quick.className = "wait-reply-quick";
    this.quick.hidden = true;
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
        else if (this.sameWait(pressed)) this.edit(answer.prefill);
      });
      this.quickButtons.push(b);
      this.quick.append(b);
    }
    this.element.append(this.quick, this.button, this.feedback);
    this.element.addEventListener("click", (e) => e.stopPropagation());
    this.element.addEventListener("keydown", (e) => e.stopPropagation());
    this.button.addEventListener("click", () => this.edit());
  }

  update(agent: AgentView): void {
    agent = getAgents().find((current) => current.name === agent.name) ?? agent;
    this.agent = agent;
    const identity = replyIdentity(agent);
    // An Esc keeps the wait id but ends the finished turn: its buttons go at once.
    this.quick.hidden = !quickReplies(agent);
    if (identity === this.identity) {
      if (agent.rested && this.form && !this.button.disabled) this.feedback.textContent = letRest();
      return;
    }
    this.epoch++;
    this.identity = identity;
    this.form?.remove();
    this.form = null;
    this.feedback.textContent = "";
    if (this.staleTap && identity) this.feedback.textContent = changed();
    this.staleTap = false;
    this.element.hidden = !identity;
    this.busy(false);
    if (!identity) return;
    try {
      const saved = JSON.parse(localStorage.getItem(`shifu.wait-reply:${agent.name}`) ?? "null");
      const requestId = saved?.identity === identity && typeof saved.requestId === "string" ? saved.requestId : null;
      if (requestId) {
        this.busy(true);
        this.feedback.textContent = tr("正在查询回复状态", "Checking reply status");
        void this.poll(agent.name, requestId, this.epoch, identity);
      }
    } catch {
      this.busy(true);
      this.feedback.textContent = tr("无法保存发送状态，请打开对话回复", "Cannot save send status. Open the conversation to reply.");
    }
  }

  /** A reply is being typed: its editor has the keyboard or text. */
  get hasDraft(): boolean {
    return !!this.form && (this.form.contains(document.activeElement) || !!this.form.querySelector("input")?.value.trim());
  }

  private busy(on: boolean): void {
    this.button.disabled = on;
    for (const b of this.quickButtons) b.disabled = on;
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
    if (this.form || this.button.disabled || !this.identity || !this.agent) return;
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
    return !!this.identity && this.element.isConnected
      && getAgents().some((a) => replyIdentity(a) === this.identity);
  }

  private edit(prefill?: string): void {
    if (this.form || this.button.disabled || !this.current()) return;
    // Bind the editor to the original destination, even if a queued event outlives its form.
    const agent = { ...this.agent! };
    const identity = this.identity!;
    const epoch = this.epoch;
    const form = document.createElement("form");
    form.className = "wait-reply-form";
    form.dataset.agent = agent.name;
    const input = document.createElement("input");
    input.type = "text";
    input.placeholder = tr("回复（最多 200 字）", "Reply (up to 200 characters)");
    if (prefill) input.value = prefill;
    input.setAttribute("aria-label", tr("回复内容", "Reply text"));
    const send = document.createElement("button");
    send.type = "submit";
    send.textContent = tr("发送", "Send");
    send.disabled = true;
    input.addEventListener("input", () => {
      send.disabled = !readyToSend(input.value, prefill);
      this.feedback.textContent = !input.value.trim() || !send.disabled ? ""
        : validReply(input.value) ? tr("请补上原因", "Add a reason.")
        : tr("请输入一行，不超过 200 字", "Enter one line of up to 200 characters.");
    });
    const cancel = document.createElement("button");
    cancel.type = "button";
    cancel.textContent = tr("取消", "Cancel");
    const close = () => {
      if (this.form !== form) return;
      form.remove();
      this.form = null;
      this.feedback.textContent = "";
      this.button.focus();
    };
    // A menu over the form (another row's times) that goes as a press begins, because its wait was replaced or its
    // row left the list, shows Send or Cancel under a click aimed at the menu: that press sends nothing and keeps the
    // draft (#457). Only that counts, not the row's own height changing as one types.
    bindPress(send, () => this.identity);
    bindPress(cancel, () => this.identity);
    send.addEventListener("click", (e) => {
      if (takePress(send, e, true) !== MOVED) return;
      // The submit this click would make is not made.
      e.preventDefault();
      this.feedback.textContent = movedText();
    });
    cancel.addEventListener("click", (e) => {
      if (takePress(cancel, e, true) === MOVED) this.feedback.textContent = movedText();
      else close();
    });
    form.addEventListener("keydown", (e) => {
      if (e.key === "Escape" && !e.isComposing) { e.preventDefault(); close(); }
      if (e.key === "Enter" && e.isComposing) e.preventDefault();
    });
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      if (this.form !== form || !form.isConnected || epoch !== this.epoch || identity !== this.identity
        || send.disabled || !readyToSend(input.value, prefill)) return;
      if (!this.current()) {
        close();
        this.element.hidden = true;
        return;
      }
      // The person ended this wait, here or in another window: the backend refuses it too.
      if (getAgents().some((a) => a.name === agent.name && a.rested)) {
        this.feedback.textContent = letRest();
        return;
      }
      this.deliver(agent, identity, epoch, input.value.trim(), { input, send, cancel, close });
    });
    form.append(input, send, cancel);
    this.form = form;
    this.element.append(form);
    input.focus();
    if (prefill) input.setSelectionRange(input.value.length, input.value.length);
  }

  /** Reserves the wait, then hands the text to the backend's guarded reply, which checks the wait again. */
  private deliver(agent: AgentView, identity: string, epoch: number, text: string,
    typed: { input: HTMLInputElement; send: HTMLButtonElement; cancel: HTMLButtonElement; close: () => void } | null): void {
    const close = () => typed?.close();
    const setControls = (disabled: boolean) => {
      if (typed) typed.input.disabled = typed.send.disabled = typed.cancel.disabled = disabled;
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
    setControls(true);
    this.feedback.textContent = tr("正在提交回复", "Submitting reply");
    // The person answered this wait (the Answer drawer counts it, #393), unless it turns out not to go in.
    noteButtonAnswer(agent.name, agent.wait_id);
    void invoke<Phase>("reply_to_wait", { name: agent.name, sessionId: agent.session_id, paneId: agent.pane_id,
      waitId: agent.wait_id, requestId, text }).then((phase) => {
      close();
      this.showPhase(phase, agent.name, requestId, epoch, identity);
      if (pending(phase)) void this.poll(agent.name, requestId, epoch, identity);
    }).catch((error: unknown) => {
      const reason = String(error);
      dropButtonAnswer(agent.name, agent.wait_id);
      const rejected = reason.includes("stale_wait") || reason.includes("invalid_reply");
      if (rejected) {
        this.release(agent.name, requestId, identity);
        if (reason.includes("stale_wait") && (epoch !== this.epoch || identity !== this.identity || !this.current())) {
          this.warn(agent.name, requestId, "cancelled");
        }
        if (epoch !== this.epoch || identity !== this.identity) return;
        if (!this.current()) {
          if (!typed) {
            // A tap whose wait is gone: the row says so, also once it shows the next wait.
            this.staleTap = true;
            this.feedback.textContent = changed();
            this.busy(false);
            return;
          }
          this.form?.remove();
          this.form = null;
          this.element.hidden = true;
          return;
        }
        this.busy(false);
        setControls(false);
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
      close();
      if (reason.includes("already_answered")) {
        if (epoch === this.epoch) this.feedback.textContent = tr("这一轮已回复，请打开对话查看", "This turn was already answered. Open the conversation to check.");
      } else {
        this.showPhase("unknown", agent.name, requestId, epoch, identity);
      }
    });
  }

  private release(name: string, requestId: string, identity: string): void {
    try {
      const key = `shifu.wait-reply:${name}`;
      const saved = JSON.parse(localStorage.getItem(key) ?? "null");
      if (saved?.identity === identity && saved.requestId === requestId) localStorage.removeItem(key);
    } catch { /* Keep the reservation when its ownership cannot be established. */ }
  }

  private warn(name: string, requestId: string, phase: "unknown" | "cancelled"): void {
    if (warnedRequests.has(requestId)) return;
    warnedRequests.add(requestId);
    reportError(phase === "unknown"
      ? tr(`无法确认给「${name}」的回复是否送达，请打开原对话查看。`,
        `Delivery of your reply to “${name}” is unconfirmed. Open the original conversation to check.`)
      : tr(`给「${name}」的回复已取消，请打开原对话查看。`,
        `Your reply to “${name}” was cancelled. Open the original conversation to check.`));
  }

  private showPhase(phase: Phase, name: string, requestId: string, epoch: number, identity: string): void {
    const visible = epoch === this.epoch && identity === this.identity && this.current();
    if (visible) this.feedback.textContent = message(phase);
    if (phase === "cancelled") {
      // Given back: it answered nothing (the identity is name, session, pane, wait id).
      dropButtonAnswer(name, JSON.parse(identity)[3]);
      this.release(name, requestId, identity);
      if (visible) this.busy(false);
    }
    if ((phase === "unknown" || phase === "cancelled") && !visible) this.warn(name, requestId, phase);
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
