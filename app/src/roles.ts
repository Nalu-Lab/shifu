/** Which pinned roles (项目经理, 每日分析) are in 我的 Bot (#313). A new user starts with none and adds them from
 *  「添加或移除 Bot」. Someone who used an earlier version, which listed both from the first start, keeps what they had.
 *  The choice is saved in settings.json (`shown_roles`) and decided once, the first time this version starts. */
import { parseHiddenRoles } from "./storedjson";

/** What an earlier version may have left, read when nothing was decided yet. */
export interface EarlierUse {
  /** How many tasks there are, the roles' own included. */
  tasks: number;
  /** The first-run guide was finished or skipped (settings.json `guide_done`). */
  guideDone: boolean;
  /** Roles whose folder is there: earlier versions made both at every start. */
  present: readonly string[];
  /** The roles taken off 我的 Bot by hand (`shifu.hiddenRoles`, raw), or null when never touched. */
  hiddenRaw: string | null;
}

/** Whether anything shows the person used Shifu before this version. */
export const usedBefore = (use: EarlierUse): boolean =>
  use.tasks > 0 || use.guideDone || use.present.length > 0 || use.hiddenRaw !== null;

/** The roles 我的 Bot starts with: none for a new user; for an earlier one, every role but those they removed. */
export function initialShownRoles<R extends string>(roles: readonly R[], use: EarlierUse): R[] {
  if (!usedBefore(use)) return [];
  const hidden = parseHiddenRoles(use.hiddenRaw, roles);
  return roles.filter((role) => !hidden.has(role));
}

/** A saved list's known roles, in `roles` order; anything else dropped. */
export const knownRoles = <R extends string>(saved: readonly string[], roles: readonly R[]): R[] =>
  roles.filter((role) => saved.includes(role));
