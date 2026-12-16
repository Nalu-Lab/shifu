import { invoke } from "@tauri-apps/api/core";
import type { AgentView } from "./format";
import { tr } from "./i18n";
import { getAgents } from "./store";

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
  written: tr("回复已写入，等待确认", "Reply written; awaiting confirmation"),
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
        this.feedback.textContent = message("unknown");
        void this.poll(agent.name, requestId, this.epoch);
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
    const input = document.createElement("input");
    input.type = "text";
    input.maxLength = 400;
    input.setAttribute("aria-label", tr("回复内容", "Reply text"));
    const send = document.createElement("button");
    send.type = "submit";
    send.textContent = tr("发送", "Send");
    send.disabled = true;
    input.addEventListener("input", () => { send.disabled = !validReply(input.value); });
    const cancel = document.createElement("button");
    cancel.type = "button";
    cancel.textContent = tr("取消", "Cancel");
    const close = () => {
      if (this.form !== form) return;
      form.remove();
      this.form = null;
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
        || send.disabled || !validReply(input.value) || !this.current()) return;
      const text = input.value.trim();
      const requestId = crypto.randomUUID();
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
      close();
      this.feedback.textContent = message("queued");
      void invoke<Phase>("reply_to_wait", { name: agent.name, sessionId: agent.session_id, paneId: agent.pane_id,
        waitId: agent.wait_id, requestId, text }).then((phase) => {
        if (epoch !== this.epoch) return;
        this.feedback.textContent = message(phase);
        if (pending(phase)) void this.poll(agent.name, requestId, epoch);
      }).catch((error: unknown) => {
        if (epoch !== this.epoch) return;
        const reason = String(error);
        this.feedback.textContent = reason.includes("stale_wait")
          ? tr("等待内容已变化，请重新查看对话", "The waiting turn changed. Open the conversation to review.")
          : reason.includes("already_answered") ? tr("这一轮已回复，请打开对话查看", "This turn was already answered. Open the conversation to check.") : message("unknown");
      });
    });
    form.append(input, send, cancel);
    this.form = form;
    this.element.append(form);
    input.focus();
  }

  private async poll(name: string, requestId: string, epoch: number): Promise<void> {
    for (let attempt = 0; attempt < 30 && epoch === this.epoch; attempt++) {
      try {
        const phase = await invoke<Phase>("wait_reply_status", { name, requestId });
        if (epoch !== this.epoch) return;
        this.feedback.textContent = message(phase);
        if (!pending(phase)) return;
      } catch {
        if (epoch === this.epoch) this.feedback.textContent = message("unknown");
        return;
      }
      await new Promise((resolve) => setTimeout(resolve, 1000));
    }
    if (epoch === this.epoch) this.feedback.textContent = message("unknown");
  }
}
