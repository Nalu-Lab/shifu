import { agentResume, agentRetry, clipboardWrite, pathOpen, type LaunchFailure } from "./api";
import { reportError } from "./store";
import { tr } from "./i18n";

/** How the banner's Resume or Retry starts the conversation again, and whether a start of it is under way. main.ts
 *  passes the one the sidebar and the tabs use, which asks once per conversation until it is answered (#348). */
export interface Relaunch {
  run(name: string, action: "resume" | "retry"): void;
  busy(name: string): boolean;
}
let relaunch: Relaunch = {
  run: (name, action) => void (action === "retry" ? agentRetry(name) : agentResume(name)).catch(reportError),
  busy: () => false,
};
export const setRelaunch = (next: Relaunch) => {
  relaunch = next;
};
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
