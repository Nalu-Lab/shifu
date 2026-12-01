import { tr } from "./i18n";

/** Backend wording of "this conversation has no session to open" (tmux's own, `attachment_target`, `term_attach`). */
const GONE = ["can't find session", "会话还未接回", "conversation not found"];
const CHANGED = "会话窗格已经改变";
const FAILED = " 失败: ";

/**
 * What to tell the person when a conversation's terminal could not be opened: which conversation, and what to do,
 * in the page's language; not tmux's raw "…/tmux 失败: can't find session: …". Each failure names its conversation,
 * so several shown at once stay apart.
 */
/** Starts the backend's error for a conversation only the terminal workbench can move:
 *  `workbench-only:<tmux socket>:<name>` (`WORKBENCH_ONLY` in src/app_session.rs). */
const WORKBENCH_ONLY = "workbench-only:";

/**
 * A conversation still in the terminal workbench whose pane carries no identity Shifu can read (a stock shell): the
 * app leaves it there. Say where to keep using it, and how to close it there, in the workbench session that has it.
 * `null` for any other error.
 */
export function workbenchOnlyText(raw: string): string | null {
  const at = raw.indexOf(WORKBENCH_ONLY);
  if (at < 0) return null;
  const rest = raw.slice(at + WORKBENCH_ONLY.length).trim();
  const split = rest.indexOf(":");
  const [socket, name] = split < 0 ? ["shifu-app", rest] : [rest.slice(0, split), rest.slice(split + 1)];
  const attach = `tmux -L ${socket} attach -t =shifu`;
  const close = `shifu act close ${name}`;
  return tr(
    `「${name}」还在终端工作台里。它是系统自带的 shell，Shifu 读不到它的身份，所以不会把它搬到这里，也不会替你关掉。要继续用，在终端运行 ${attach}；要关掉，在那个工作台里运行 ${close}。`,
    `${name} is still in the terminal workbench. It runs the system's own shell, whose identity Shifu can't read, so Shifu won't move it here or close it for you. To keep using it, run ${attach} in a terminal; to close it, run ${close} in that workbench.`,
  );
}

export function attachErrorText(name: string, raw: string): string {
  const workbench = workbenchOnlyText(raw);
  if (workbench) return workbench;
  if (GONE.some((s) => raw.includes(s))) {
    return tr(`「${name}」的终端会话不在了。它若已结束，在侧栏里恢复它。`, `${name}: its terminal session is gone. If it has ended, resume it from the sidebar.`);
  }
  if (raw.includes(CHANGED)) {
    return tr(`「${name}」的终端换了窗格，正在重新连接。`, `${name}: its terminal moved to another pane; reconnecting.`);
  }
  // tmux's own errors come wrapped as `"…/tmux" 失败: <tmux's English>` (`tmux::run_command`).
  const english = raw.replaceAll(FAILED, " failed: ");
  return tr(`打不开「${name}」的终端：${raw}`, `Couldn't open ${name}'s terminal: ${english}`);
}

/** A notice on screen: its text, and the id that tells two notices with the same text apart in time. */
export type Notice = { id: number; text: string };

/** At most this many notices are shown at once; older ones give way. */
export const MAX_NOTICES = 4;

/**
 * The notices after `text` arrives: a new one is added at the end; the same text again replaces its earlier copy
 * (shown once, its timer restarted) instead of stacking up repeats; the oldest go beyond `MAX_NOTICES`.
 */
export function withNotice(list: readonly Notice[], text: string, id: number): Notice[] {
  return [...list.filter((n) => n.text !== text), { id, text }].slice(-MAX_NOTICES);
}
