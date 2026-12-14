/**
 * Which task's layout the dock is showing, and who it gets saved for.
 *
 * Switching tasks clears the dock and loads another layout; both fire layout-change events, and a debounced save
 * that read "the current task" when it ran could write an empty or the other task's layout into the wrong file.
 * So the dock has an owner: changes are ignored while there is none (mid-switch), and a save is always for the
 * task that owned the dock when the change happened.
 */

import { tr } from "./i18n";

export interface DockPort {
  toJSON(): string;
  clear(): void;
  /** Throws on a layout it cannot read. */
  fromJSON(json: string): void;
  openAgents(names: readonly string[], behind?: boolean): void;
  /** `quiet`: the tab that takes its place in front does not take the keyboard (a move made by an agent, not the
   *  person, so keys typed meanwhile cannot land in another conversation). */
  closeAgents(names: readonly string[], quiet?: boolean): void;
  /** Resolves once the layout-change events caused by the calls above have been delivered. */
  settled(): Promise<void>;
}

export interface LayoutStore {
  load(taskId: string): Promise<string | null>;
  save(taskId: string, json: string): Promise<void>;
}

const SAVE_DELAY_MS = 500;

export class TaskDock {
  private owner: string | null = null;
  private timer: ReturnType<typeof setTimeout> | undefined;
  private writes: Promise<void> = Promise.resolve();
  /** A queued layout write failed since `moveAgent` last looked. */
  private writeFailed = false;
  /** Switches run one after another; a click during a switch waits its turn. */
  private queue: Promise<void> = Promise.resolve();
  /** Counts the switches asked for; one that is no longer the last when its turn comes is skipped. */
  private asked = 0;
  /** Tasks being deleted, or deleted: nothing is written for them (`drop`). */
  private readonly dropped = new Set<string>();

  constructor(
    private readonly dock: DockPort,
    private readonly store: LayoutStore,
    private readonly onError: (e: unknown) => void,
    private readonly ownerOfAgent: (name: string) => string | undefined,
    private readonly delayMs = SAVE_DELAY_MS,
  ) {}

  /** The task whose layout is on screen; null while switching or when no task is shown. */
  get shown(): string | null {
    return this.owner;
  }

  /** To be called on every layout change of the dock. */
  changed(): void {
    const id = this.owner;
    if (id === null) return;
    clearTimeout(this.timer);
    this.timer = setTimeout(() => {
      if (this.owner === id) this.enqueue(id, this.dock.toJSON());
    }, this.delayMs);
  }

  /** Save the shown task's layout, then show `taskId` with its saved layout, or all of `agents` as tabs. A switch
   *  that another one was asked for after, while it waited its turn, does nothing: clicking A, B, C in a row goes
   *  from A straight to C, without mounting B's terminals and saving B on the way (#317). So after this resolves,
   *  `shown` says whether `taskId` is the one on screen. */
  show(taskId: string, agents: readonly string[]): Promise<void> {
    const turn = ++this.asked;
    return this.run(async () => {
      if (turn !== this.asked) return;
      await this.release(true);
      // Another switch was asked for while the task before was saved, or (below) while this layout loaded: the
      // dock is empty and owned by nobody, so stopping here leaves it ready for that switch, and this task's
      // terminals are never mounted only to be saved and torn down at once.
      if (turn !== this.asked) return;
      let json: string | null = null;
      try {
        json = await this.store.load(taskId);
      } catch (e) {
        this.onError(e);
      }
      if (turn !== this.asked) return;
      let repaired = false;
      if (json !== null) {
        try {
          const saved = JSON.parse(json);
          const moves = Object.entries(saved.shifuPendingMoves ?? {});
          const owners = saved.shifuAgentOwners ?? {};
          delete saved.shifuPendingMoves;
          delete saved.shifuAgentOwners;
          this.dock.fromJSON(JSON.stringify(saved));
          // An old layout can outlive a task move, including one made before pending moves existed.
          // Keep a foreign tab only when it was explicitly saved with that same foreign owner.
          // File panels have no agent owner and remain under dockview's layout rules.
          const stale = Object.keys(saved.panels ?? {}).filter((name) => {
            const owner = this.ownerOfAgent(name);
            return owner !== undefined && owner !== taskId && owners[name] !== owner;
          });
          if (stale.length) this.dock.closeAgents(stale);
          for (const [name, joined] of moves) {
            if (typeof joined !== "boolean") throw new Error("invalid pending tab move");
            // A later ownership write can survive without updating this older join marker.
            if (joined && this.ownerOfAgent(name) === taskId) this.dock.openAgents([name]);
            else if (!joined) this.dock.closeAgents([name]);
          }
          repaired = stale.length > 0 || moves.length > 0;
        } catch (e) {
          const why = e instanceof Error ? e.message : String(e);
          this.onError(tr(`布局没能恢复，已按标签重开: ${why}`, `Couldn't restore the layout; reopened the tabs: ${why}`));
          this.dock.clear();
          json = null;
        }
      }
      if (json === null) this.dock.openAgents(agents);
      await this.dock.settled();
      this.owner = taskId;
      if (repaired) {
        this.enqueue(taskId, this.dock.toJSON());
        await this.writes;
      }
    });
  }

  /** Persist a tab move even for layouts not opened before the app quits. Dockview applies the pending changes
   *  on load, so empty groups, splits and file tabs stay under its own layout rules. Once applied the marker is
   *  gone: deliberately sharing the agent in another task later still works. Resolves false when a layout could not
   *  be saved, or the destination has no saved layout yet, so a placement from the CLI stays pending until it is
   *  really in a layout. */
  moveAgent(name: string, toId: string, taskIds: readonly string[], behind = false): Promise<boolean> {
    let ok = true;
    const failed = (e: unknown) => {
      ok = false;
      this.onError(e);
    };
    return this.run(async () => {
      this.writeFailed = false;
      if (this.owner !== null) {
        if (this.owner === toId) this.dock.openAgents([name], behind);
        else this.dock.closeAgents([name], behind);
        await this.dock.settled();
        clearTimeout(this.timer);
        this.enqueue(this.owner, this.dock.toJSON());
      }
      await this.writes;
      if (this.writeFailed) ok = false;
      for (const id of taskIds) {
        if (id === this.owner) continue;
        // A task being deleted has no layout to keep in step (`drop`).
        if (this.dropped.has(id)) continue;
        // One task's layout that cannot be read or written must not keep the move out of the others (#317).
        try {
          const json = await this.store.load(id);
          if (json === null) {
            // No saved layout: show() opens the task's own agents. A Team task opens only its lead, so the request
            // stays pending and show() opens the placed tab too (`Workspace.show`); it is acknowledged after that.
            if (id === toId) ok = false;
            continue;
          }
          const saved = JSON.parse(json);
          if (id !== toId && !(name in (saved.panels ?? {})) && !(name in (saved.shifuPendingMoves ?? {}))) continue;
          saved.shifuPendingMoves = { ...saved.shifuPendingMoves, [name]: id === toId };
          // Its delete may have started during the read: writing now would bring the removed file back.
          if (this.dropped.has(id)) continue;
          await this.store.save(id, JSON.stringify(saved));
        } catch (e) {
          failed(e);
        }
      }
    }).then(() => ok);
  }

  /** A conversation that just started in `taskId` gets its tab there, wherever the user is by now (#317). While
   *  that task is on screen, `open` adds the tab and the usual save follows. Otherwise the tab is noted in the
   *  task's saved layout as joining, the way a moved-in tab is, and appears when the user returns; a task without
   *  a saved layout opens all its conversations anyway. Runs in turn with the switches, so "on screen" is settled.
   *  Resolves true when the tab was opened now. */
  placeAgent(taskId: string, name: string, open: () => void): Promise<boolean> {
    let opened = false;
    return this.run(async () => {
      if (this.owner === taskId) {
        open();
        await this.dock.settled();
        opened = true;
        return;
      }
      if (this.dropped.has(taskId)) return;
      await this.writes;
      try {
        const json = await this.store.load(taskId);
        if (json === null) return;
        const saved = JSON.parse(json);
        if (name in (saved.panels ?? {})) return;
        saved.shifuPendingMoves = { ...saved.shifuPendingMoves, [name]: true };
        // Its delete may have started during the read: writing now would bring the removed file back.
        if (this.dropped.has(taskId)) return;
        await this.store.save(taskId, JSON.stringify(saved));
      } catch (e) {
        // A layout that cannot be read: show() reports it and reopens the task's tabs, this one included.
        this.onError(e);
      }
    }).then(() => opened);
  }

  /** Empty the dock without saving its layout, for a task that is being deleted. With `only`: when that task is
   *  the one on screen once this gets its turn (the user clicked into it while it was being deleted), else nothing
   *  happens. Resolves true when the dock was emptied. */
  detach(only?: string): Promise<boolean> {
    let emptied = false;
    return this.run(async () => {
      if (only !== undefined && this.owner !== only) return;
      await this.release(false);
      emptied = true;
    }).then(() => emptied);
  }

  /** `taskId` is being deleted: from here on nothing is written for it, also when the user clicks into it and
   *  away again meanwhile. Otherwise a save landing after the backend removed the layout file would bring the
   *  file back (#317). */
  drop(taskId: string): void {
    this.dropped.add(taskId);
  }

  /** The delete failed: `taskId` is saved again, starting with its layout if it is the one on screen. */
  keep(taskId: string): void {
    if (!this.dropped.delete(taskId)) return;
    if (this.owner !== taskId) return;
    clearTimeout(this.timer);
    this.enqueue(taskId, this.dock.toJSON());
  }

  private run(step: () => Promise<void>): Promise<void> {
    const next = this.queue.then(step);
    this.queue = next.catch(this.onError);
    return next;
  }

  /** From here until the next `show` the dock belongs to nobody, so its changes are ignored. */
  private async release(save: boolean): Promise<void> {
    clearTimeout(this.timer);
    const id = this.owner;
    this.owner = null;
    if (id !== null && save) this.enqueue(id, this.dock.toJSON());
    this.dock.clear();
    await this.dock.settled();
    // The next task's layout may be in a file that is still being written.
    await this.writes;
  }

  private enqueue(id: string, json: string): void {
    if (this.dropped.has(id)) return;
    const saved = JSON.parse(json);
    // Record ownership at capture time, not when the asynchronous write eventually runs.
    // This distinguishes a deliberate cross-task view from a tab whose agent has since moved away.
    saved.shifuAgentOwners = Object.fromEntries(Object.keys(saved.panels ?? {}).flatMap((name) => {
      const owner = this.ownerOfAgent(name);
      return owner === undefined ? [] : [[name, owner]];
    }));
    const snapshot = JSON.stringify(saved);
    // Checked again when its turn comes: the delete may have started while this waited behind another write.
    this.writes = this.writes.then(() => (this.dropped.has(id) ? undefined : this.store.save(id, snapshot))).catch((e) => {
      this.writeFailed = true;
      this.onError(e);
    });
  }
}
