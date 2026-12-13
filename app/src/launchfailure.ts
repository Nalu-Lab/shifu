import { agentRestart, agentResume, agentRetry, clipboardWrite, pathOpen, type LaunchFailure } from "./api";
import { reportError } from "./store";
import type { AgentView } from "./format";
import { tr } from "./i18n";

export type RelaunchAction = "resume" | "retry" | "restart";
/** How the banner's Resume or Retry (and a menu's Restart) starts the conversation again, and whether a start of it is
 *  under way. main.ts passes the one the sidebar and the tabs use, which asks once per conversation until it is
 *  answered (#348). */
export interface Relaunch {
  /** `confirmed`: a Restart the person confirmed while the conversation worked. */
  run(name: string, action: RelaunchAction, confirmed?: boolean): void;
  busy(name: string): boolean;
}
/** The backend command each action asks for. */
export const relaunchCommand = (action: RelaunchAction, confirmed = false): ((name: string) => Promise<void>) =>
  action === "retry" ? agentRetry : action === "restart" ? (name) => agentRestart(name, confirmed) : agentResume;
let relaunch: Relaunch = {
  run: (name, action, confirmed) => void relaunchCommand(action, confirmed)(name).catch(reportError),
  busy: () => false,
};
export const setRelaunch = (next: Relaunch) => {
  relaunch = next;
};
/** Whether `action` may be asked for `agent` now: Resume and Retry for one whose process is gone, Restart for a
 *  running one that its saved id brings back (`AgentView.restartable`). */
export function relaunchAllowed(agent: Pick<AgentView, "exited" | "restartable"> | undefined, action: RelaunchAction): boolean {
  if (!agent) return false;
  return action === "restart" ? !agent.exited && agent.restartable === true : agent.exited;
}
/** Restart from a conversation's menu (tab.ts), through the same guarded start as Resume and Retry. */
export const restartConversation = (name: string, confirmed: boolean) => relaunch.run(name, "restart", confirmed);
/** The banners' Resume and Retry are disabled while their conversation is being started, from wherever it was asked. */
export function showRelaunchBusy(): void {
  document.querySelectorAll<HTMLButtonElement>(".term-banner button[data-relaunch]")
    .forEach((b) => (b.disabled = relaunch.busy(b.dataset.relaunch!)));
}

/** What the exited banner says and offers: plain "已退出" + resume, or why it ended at launch + retry. */
export interface BannerView {
  message: string;
  action: "resume" | "retry";
  actionLabel: string;
  command: string | null;
  url: string | null;
  output: string[];
}

export function bannerView(failure: LaunchFailure | null): BannerView {
  if (!failure) return { message: tr("已退出", "Exited"), action: "resume", actionLabel: tr("恢复会话", "Resume"), command: null, url: null, output: [] };
  return {
    message: failure.message,
    action: "retry",
    actionLabel: tr("重试", "Retry"),
    command: failure.command,
    url: failure.install_url,
    output: failure.output,
  };
}

function button(text: string, className: string, onClick: () => void): HTMLButtonElement {
  const b = Object.assign(document.createElement("button"), { type: "button", className, textContent: text });
  b.addEventListener("click", onClick);
  return b;
}

/** Fills `banner` for agent `name`; `failure` is what `agent_launch_failure` found (null: it did not end at launch). */
export function paintBanner(banner: HTMLElement, name: string, failure: LaunchFailure | null): void {
  const view = bannerView(failure);
  banner.replaceChildren();
  banner.classList.toggle("launch-failed", failure !== null);
  const head = document.createElement("div");
  head.className = "term-banner-head";
  const message = Object.assign(document.createElement("span"), { textContent: view.message });
  head.append(message);
  if (view.url) {
    const url = view.url;
    const link = button(tr("安装说明", "Install Guide"), "link-btn", () => pathOpen(url).catch(reportError));
    link.title = url;
    head.append(link);
  }
  const action = view.action;
  const start = button(view.actionLabel, "btn", () => relaunch.run(name, action));
  start.dataset.relaunch = name;
  start.disabled = relaunch.busy(name);
  head.append(start);
  banner.append(head);
  if (view.command) {
    const command = view.command;
    const row = document.createElement("div");
    row.className = "term-banner-command";
    const code = Object.assign(document.createElement("code"), { textContent: command });
    const copy = button(tr("复制", "Copy"), "btn", () => {
      clipboardWrite(command).then(() => (copy.textContent = tr("已复制", "Copied"))).catch(reportError);
    });
    row.append(code, copy);
    banner.append(row);
  }
  if (view.output.length > 0) {
    banner.append(Object.assign(document.createElement("pre"), { className: "term-banner-output", textContent: view.output.join("\n") }));
  }
}
