/** Right-click items shared by the tab and the sidebar: 标为未读 and 置顶. */
import type { AgentView } from "./format";
import { tr } from "./i18n";
import type { MenuItem } from "./menu";
import { getPinnedTasks, markUnread, setTaskPinned, wasOpened } from "./store";

/** 标为未读: a reply already looked at counts as new again, back in 在等你. Not for one let rest: its wait is over. */
export function unreadItem(agent: AgentView | undefined): MenuItem[] {
  return agent?.status === "needs_reply" && (agent.mark === "parked" || wasOpened(agent)) && !agent.rested ? [{ label: tr("标为未读", "Mark as Unread"), run: () => markUnread(agent.name) }] : [];
}

/** 置顶 keeps the task first in its project. */
export function pinItem(taskId: string | undefined): MenuItem[] {
  if (!taskId) return [];
  const pinned = getPinnedTasks().has(taskId);
  return [{ label: pinned ? tr("取消置顶", "Unpin") : tr("置顶", "Pin"), run: () => setTaskPinned(taskId, !pinned) }];
}
