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
/** Starts the backend's error for a conversation only the terminal workbench can move (`WORKBENCH_ONLY`). */
const WORKBENCH_ONLY = "workbench-only:";

/**
 * A conversation still inside a split in the terminal workbench, which Shifu cannot confirm as its own: what to run
 * so it can be opened here. `null` for any other error.
 */
export function workbenchOnlyText(raw: string): string | null {
  const at = raw.indexOf(WORKBENCH_ONLY);
  if (at < 0) return null;
  const name = raw.slice(at + WORKBENCH_ONLY.length).trim();
  return tr(
    `「${name}」还在终端工作台的分屏里，Shifu 没法确认那就是它。在终端运行 shifu act own ${name}，让它单独占一页，再回来打开或关闭。`,
    `${name} is still in a split in the terminal workbench, where Shifu can't confirm it is this conversation. Run shifu act own ${name} in a terminal to give it a page of its own, then open or close it here again.`,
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
