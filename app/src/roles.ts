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

/** Saves 我的 Bot's pinned roles one write at a time, in the order they were chosen: each write is the whole list, so
 *  two at once could finish in either order and leave an older choice saved. A failed write is reported; once no
 *  write is left, `settled` gets the list last saved, so the sidebar shows what the next start will show. */
export class RoleSaves<R extends string> {
  private chain: Promise<void> = Promise.resolve();
  private pending = 0;

  constructor(
    private saved: readonly R[],
    private readonly write: (roles: R[]) => Promise<void>,
    private readonly settled: (saved: R[]) => void,
    private readonly failed: (error: unknown) => void,
  ) {}

  /** Queues `roles` after every earlier write; resolves once it is written or has failed. */
  save(roles: readonly R[]): Promise<void> {
    const list = [...roles];
    this.pending++;
    this.chain = this.chain
      .then(() => this.write(list))
      .then(() => void (this.saved = list), this.failed)
      .finally(() => {
        if (--this.pending === 0) this.settled([...this.saved]);
      });
    return this.chain;
  }
}
