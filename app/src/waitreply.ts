import { invoke } from "@tauri-apps/api/core";
import { PAGE_OWNER } from "./api";
import type { AgentView } from "./format";
import { tr } from "./i18n";
import { getAgents, reportError } from "./store";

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
    this.element.append(this.button, this.feedback);
    this.element.addEventListener("click", (e) => e.stopPropagation());
    this.element.addEventListener("keydown", (e) => e.stopPropagation());
    this.button.addEventListener("click", () => this.edit());
  }

  update(agent: AgentView): void {
    agent = getAgents().find((current) => current.name === agent.name) ?? agent;
    this.agent = agent;
    const identity = replyIdentity(agent);
    if (identity === this.identity) return;
    this.epoch++;
    this.identity = identity;
    this.form?.remove();
    this.form = null;
    this.feedback.textContent = "";
    this.element.hidden = !identity;
    this.button.disabled = false;
    if (!identity) return;
    try {
      const saved = JSON.parse(localStorage.getItem(`shifu.wait-reply:${agent.name}`) ?? "null");
      const requestId = saved?.identity === identity && typeof saved.requestId === "string" ? saved.requestId : null;
      if (requestId) {
        this.button.disabled = true;
        this.feedback.textContent = tr("正在查询回复状态", "Checking reply status");
        void this.poll(agent.name, requestId, this.epoch, identity);
      }
    } catch {
      this.button.disabled = true;
      this.feedback.textContent = tr("无法保存发送状态，请打开对话回复", "Cannot save send status. Open the conversation to reply.");
    }
  }

  private current(): boolean {
    return !!this.identity && this.element.isConnected
      && getAgents().some((a) => replyIdentity(a) === this.identity);
  }

  private edit(): void {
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
    input.setAttribute("aria-label", tr("回复内容", "Reply text"));
    const send = document.createElement("button");
    send.type = "submit";
    send.textContent = tr("发送", "Send");
    send.disabled = true;
    input.addEventListener("input", () => {
      send.disabled = !validReply(input.value);
      this.feedback.textContent = input.value.trim() && send.disabled
        ? tr("请输入一行，不超过 200 字", "Enter one line of up to 200 characters.") : "";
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
    cancel.addEventListener("click", close);
    form.addEventListener("keydown", (e) => {
      if (e.key === "Escape" && !e.isComposing) { e.preventDefault(); close(); }
      if (e.key === "Enter" && e.isComposing) e.preventDefault();
    });
    form.addEventListener("submit", (e) => {
      e.preventDefault();
      if (this.form !== form || !form.isConnected || epoch !== this.epoch || identity !== this.identity
        || send.disabled || !validReply(input.value)) return;
      if (!this.current()) {
        close();
        this.element.hidden = true;
        return;
      }
      const text = input.value.trim();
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
      this.button.disabled = true;
      input.disabled = send.disabled = cancel.disabled = true;
      this.feedback.textContent = tr("正在提交回复", "Submitting reply");
      void invoke<Phase>("reply_to_wait", { name: agent.name, sessionId: agent.session_id, paneId: agent.pane_id,
        waitId: agent.wait_id, requestId, text }).then((phase) => {
        close();
        this.showPhase(phase, agent.name, requestId, epoch, identity);
        if (pending(phase)) void this.poll(agent.name, requestId, epoch, identity);
      }).catch((error: unknown) => {
        const reason = String(error);
        const rejected = reason.includes("stale_wait") || reason.includes("invalid_reply");
        if (rejected) {
          this.release(agent.name, requestId, identity);
          if (reason.includes("stale_wait") && (epoch !== this.epoch || identity !== this.identity || !this.current())) {
            this.warn(agent.name, requestId, "cancelled");
          }
          if (epoch !== this.epoch || identity !== this.identity) return;
          if (!this.current()) {
            this.form?.remove();
            this.form = null;
            this.element.hidden = true;
            return;
          }
          this.button.disabled = false;
          input.disabled = send.disabled = cancel.disabled = false;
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
    });
    form.append(input, send, cancel);
    this.form = form;
    this.element.append(form);
    input.focus();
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
      this.release(name, requestId, identity);
      if (visible) this.button.disabled = false;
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
