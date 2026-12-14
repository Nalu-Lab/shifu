import { describe, expect, it } from "vitest";
import { type DockPort, type LayoutStore, TaskDock } from "./taskdock";

const wait = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

/** Behaves like dockview where it matters here: layout-change events arrive in a microtask after the change. */
class FakeDock implements DockPort {
  panels: string[] = [];
  onChange: () => void = () => {};
  private touch() {
    queueMicrotask(() => this.onChange());
  }
  toJSON = () => JSON.stringify({ panels: Object.fromEntries(this.panels.map((n) => [n, {}])) });
  clear() {
    this.panels = [];
    this.touch();
  }
  fromJSON(json: string) {
    this.panels = Object.keys(JSON.parse(json).panels);
    this.touch();
  }
  openAgents(names: readonly string[]) {
    this.panels = [...new Set([...this.panels, ...names])];
    this.touch();
  }
  closeAgents(names: readonly string[], _quiet?: boolean) {
    this.panels = this.panels.filter((n) => !names.includes(n));
    this.touch();
  }
  settled = () => wait(0);
  /** What the user does: open or close tabs. */
  edit(panels: string[]) {
    this.panels = panels;
    this.touch();
  }
}

class FakeStore implements LayoutStore {
  files = new Map<string, string>();
  writes: { id: string; json: string }[] = [];
  async load(id: string) {
    await wait(2);
    return this.files.get(id) ?? null;
  }
  async save(id: string, json: string) {
    await wait(3);
    this.files.set(id, json);
    this.writes.push({ id, json });
  }
}

function setup(owners = new Map<string, string>()) {
  const dock = new FakeDock();
  const store = new FakeStore();
  const errors: unknown[] = [];
  const td = new TaskDock(dock, store, (e) => errors.push(e), (name) => owners.get(name), 4);
  dock.onChange = () => td.changed();
  return { dock, store, td, errors };
}

/** Makes loads (or saves) of `id` wait, each after it has read (or before it writes), until the returned function
 *  is called. */
function pause(store: FakeStore, what: "load" | "save", id: string): () => void {
  let go!: () => void;
  const gate = new Promise<void>((resolve) => { go = resolve; });
  if (what === "load") {
    const load = store.load.bind(store);
    store.load = async (task) => {
      const json = await load(task);
      if (task === id) await gate;
      return json;
    };
  } else {
    const save = store.save.bind(store);
    store.save = async (task, json) => {
      if (task === id) await gate;
      return save(task, json);
    };
  }
  return go;
}

const panelsOf = (store: FakeStore, id: string) => Object.keys(JSON.parse(store.files.get(id)!).panels);

describe("TaskDock", () => {
  it("applies background CLI moves to the open tabs and the next restored layout", async () => {
    const owners = new Map([["moving", "A"], ["stay", "A"]]);
    const { dock, td, errors } = setup(owners);
    await td.show("B", ["b"]);
    await td.show("A", ["stay", "moving"]);
    owners.set("moving", "B");
    await td.moveAgent("moving", "B", ["A", "B"], true);
    expect(dock.panels).toEqual(["stay"]);
    await td.show("B", ["b"]);
    expect(dock.panels).toEqual(["b", "moving"]);
    owners.set("new", "B");
    let behind = false;
    const open = dock.openAgents.bind(dock);
    dock.openAgents = (names, background = false) => { behind = background; open(names); };
    await td.moveAgent("new", "B", ["A", "B"], true);
    expect(behind).toBe(true);
    expect(dock.panels).toEqual(["b", "moving", "new"]);
    await td.show("A", ["stay"]);
    expect(dock.panels).toEqual(["stay"]);
    expect(errors).toEqual([]);
  });

  it("a CLI move closes the tab quietly; a person's drag does not; a failed save leaves the placement unapplied", async () => {
    const owners = new Map([["moving", "A"], ["dragged", "A"]]);
    const { dock, store, td, errors } = setup(owners);
    await td.show("B", ["b"]);
    await td.show("A", ["moving", "dragged"]);
    const quiet: (boolean | undefined)[] = [];
    const close = dock.closeAgents.bind(dock);
    dock.closeAgents = (names: readonly string[], q?: boolean) => { quiet.push(q); close(names); };
    owners.set("moving", "B");
    expect(await td.moveAgent("moving", "B", ["A", "B"], true)).toBe(true);
    owners.set("dragged", "B");
    expect(await td.moveAgent("dragged", "B", ["A", "B"])).toBe(true);
    expect(quiet).toEqual([true, false]);
    // B's saved layout cannot be written: the move reports it, so the CLI's request is not acknowledged.
    store.save = async () => { throw new Error("disk full"); };
    owners.set("b", "A");
    expect(await td.moveAgent("b", "A", ["A", "B"], true)).toBe(false);
    expect(errors.length).toBeGreaterThan(0);
  });

  it("a CLI move into a task that has no saved layout yet stays unacknowledged", async () => {
    const owners = new Map([["moving", "A"]]);
    const { td, errors } = setup(owners);
    await td.show("A", ["moving"]);
    owners.set("moving", "B");
    // B was never opened: nothing holds the tab yet, so the request must stay pending for B's first show.
    expect(await td.moveAgent("moving", "B", ["A", "B"], true)).toBe(false);
    expect(errors).toEqual([]);
  });

  it("keeps both tasks' layouts through several switches, even with edits right before a switch", async () => {
    const { dock, store, td, errors } = setup();
    await td.show("A", ["a1"]);
    dock.edit(["a1", "a2"]);
    await td.show("B", ["b1"]);
    dock.edit(["b1", "b2", "b3"]);
    await td.show("A", ["a1"]); // edit above is still inside the save delay
    expect(dock.panels).toEqual(["a1", "a2"]);
    dock.edit(["a2", "a3"]);
    await td.show("B", ["b1"]);
    expect(dock.panels).toEqual(["b1", "b2", "b3"]);
    await td.show("A", ["a1"]);
    await td.show("B", ["b1"]);
    await wait(60); // let any stale debounced save fire

    expect(panelsOf(store, "A")).toEqual(["a2", "a3"]);
    expect(panelsOf(store, "B")).toEqual(["b1", "b2", "b3"]);
    // Clearing the dock for a switch must never reach a file as an empty layout.
    expect(store.writes.filter((w) => Object.keys(JSON.parse(w.json).panels).length === 0)).toEqual([]);
    expect(errors).toEqual([]);
  });

  it("saves a quiet edit after the delay, for the task that was shown", async () => {
    const { dock, store, td } = setup();
    await td.show("A", ["a1"]);
    dock.edit(["a1", "a9"]);
    await wait(60);
    expect(panelsOf(store, "A")).toEqual(["a1", "a9"]);
  });

  it("survives switches asked for without waiting for the previous one", async () => {
    const { dock, store, td } = setup();
    await td.show("A", ["a1"]);
    dock.edit(["a1", "a2"]);
    const all = [td.show("B", ["b1"]), td.show("A", ["a1"]), td.show("B", ["b1"]), td.show("A", ["a1"])];
    await Promise.all(all);
    await wait(60);
    expect(td.shown).toBe("A");
    expect(dock.panels).toEqual(["a1", "a2"]);
    expect(panelsOf(store, "A")).toEqual(["a1", "a2"]);
    // B was only passed over on the way back to A (#317): it was never put on screen, so nothing was saved for it.
    expect(store.files.has("B")).toBe(false);
  });

  it("goes straight to the last task asked for: the ones clicked on the way are neither loaded nor saved", async () => {
    const { dock, store, td, errors } = setup();
    await td.show("A", ["a1"]);
    const loads: string[] = [];
    const load = store.load.bind(store);
    store.load = (id) => { loads.push(id); return load(id); };
    const b = td.show("B", ["b1"]);
    await wait(1); // B's switch is under way (A is being put away) when C and D are asked for
    const c = td.show("C", ["c1"]);
    const d = td.show("D", ["d1"]);
    await Promise.all([b, c, d]);
    expect(loads).toEqual(["D"]);
    expect(td.shown).toBe("D");
    expect(dock.panels).toEqual(["d1"]);
    await wait(60);
    expect(store.files.has("C")).toBe(false);
    expect(errors).toEqual([]);
  });

  it("does not mount a task that another was asked for after, while its layout was still loading", async () => {
    const { dock, store, td, errors } = setup();
    await td.show("A", ["a1"]);
    const mounted: string[] = [];
    const open = dock.openAgents.bind(dock);
    dock.openAgents = (names) => { mounted.push(...names); open(names); };
    const loaded = pause(store, "load", "B");
    const b = td.show("B", ["b1"]);
    await wait(20); // B's layout has been read and is on its way back
    const c = td.show("C", ["c1"]);
    loaded();
    await Promise.all([b, c]);
    await wait(60);
    expect(mounted).toEqual(["c1"]); // B's terminals were never put on screen
    expect(td.shown).toBe("C");
    expect(store.files.has("B")).toBe(false);
    expect(errors).toEqual([]);
  });

  it("does not load a task that another was asked for after, while the task before it was still being saved", async () => {
    const { dock, store, td } = setup();
    await td.show("A", ["a1"]);
    dock.edit(["a1", "a2"]);
    const loads: string[] = [];
    const load = store.load.bind(store);
    store.load = (id) => { loads.push(id); return load(id); };
    const saved = pause(store, "save", "A");
    const b = td.show("B", ["b1"]); // waits for A's layout to be written
    await wait(20);
    const c = td.show("C", ["c1"]);
    saved();
    await Promise.all([b, c]);
    expect(loads).toEqual(["C"]);
    expect(dock.panels).toEqual(["c1"]);
    expect(panelsOf(store, "A")).toEqual(["a1", "a2"]);
  });

  it("does not write a layout back when its task's delete starts while a just-started conversation is being placed", async () => {
    const owners = new Map([["a1", "A"], ["b1", "B"], ["new", "A"]]);
    const { store, td } = setup(owners);
    await td.show("A", ["a1"]);
    await td.show("B", ["b1"]);
    const loaded = pause(store, "load", "A");
    const placing = td.placeAgent("A", "new", () => {});
    await wait(20); // A's layout has been read
    td.drop("A"); // the delete starts; the backend removes the file
    store.files.delete("A");
    loaded();
    await placing;
    expect(store.files.has("A")).toBe(false);
  });

  it("does not write a layout back when its task's delete starts while a moved conversation is being recorded", async () => {
    const owners = new Map([["a1", "A"], ["b1", "B"], ["c1", "C"]]);
    const { dock, store, td } = setup(owners);
    await td.show("A", ["a1"]);
    await td.show("B", ["b1"]);
    await td.show("C", ["c1"]);
    dock.edit(["c1", "a1"]); // C's layout shows a1 too, so a move of a1 touches A's and B's files from here
    await td.show("C", ["c1"]);
    const loaded = pause(store, "load", "A");
    owners.set("a1", "B");
    const moving = td.moveAgent("a1", "B", ["A", "B", "C"]);
    await wait(30); // A's layout has been read
    td.drop("A");
    store.files.delete("A");
    loaded();
    await moving;
    expect(store.files.has("A")).toBe(false);
    expect(JSON.parse(store.files.get("B")!).shifuPendingMoves).toEqual({ a1: true });
    // A task already being deleted when the move starts is not read at all.
    const loads: string[] = [];
    const load = store.load.bind(store);
    store.load = (id) => { loads.push(id); return load(id); };
    td.drop("B");
    await td.moveAgent("a1", "C", ["A", "B", "C"]);
    expect(loads).toEqual([]);
  });

  it("opens a just-started conversation's tab in its task while that task is on screen, and saves it", async () => {
    const owners = new Map([["a1", "A"], ["new", "A"]]);
    const { dock, store, td } = setup(owners);
    await td.show("A", ["a1"]);
    const opened = await td.placeAgent("A", "new", () => dock.openAgents(["new"]));
    expect(opened).toBe(true);
    await wait(60);
    expect(panelsOf(store, "A")).toEqual(["a1", "new"]);
  });

  it("notes a conversation that started while the user was in another task, so its tab is there on return", async () => {
    const owners = new Map([["a1", "A"], ["b1", "B"], ["new", "A"]]);
    const { dock, store, td, errors } = setup(owners);
    await td.show("A", ["a1"]);
    await td.show("B", ["b1"]);
    let openedHere = false;
    const opened = await td.placeAgent("A", "new", () => { openedHere = true; });
    expect(opened).toBe(false);
    expect(openedHere).toBe(false);
    expect(dock.panels).toEqual(["b1"]); // not in the task the user is looking at
    await td.show("A", ["a1", "new"]);
    expect(dock.panels).toEqual(["a1", "new"]);
    await td.show("B", ["b1"]);
    expect(panelsOf(store, "B")).toEqual(["b1"]);
    expect(panelsOf(store, "A")).toEqual(["a1", "new"]);
    expect(errors).toEqual([]);
  });

  it("places two conversations started in a row, the first one too, when the user left before either was ready", async () => {
    const owners = new Map([["a1", "A"], ["b1", "B"], ["first", "A"], ["second", "A"]]);
    const { dock, td } = setup(owners);
    await td.show("A", ["a1"]);
    const leaving = td.show("B", ["b1"]);
    // Both land while the switch is under way: each waits its turn and is noted in A's layout.
    const first = td.placeAgent("A", "first", () => dock.openAgents(["first"]));
    const second = td.placeAgent("A", "second", () => dock.openAgents(["second"]));
    await Promise.all([leaving, first, second]);
    expect(dock.panels).toEqual(["b1"]);
    await td.show("A", ["a1", "first", "second"]);
    expect(dock.panels).toEqual(["a1", "first", "second"]);
  });

  it("leaves a task without a saved layout alone when a conversation starts in it: showing it opens them all", async () => {
    const owners = new Map([["a1", "A"], ["b1", "B"], ["new", "B"]]);
    const { dock, store, td } = setup(owners);
    await td.show("A", ["a1"]);
    expect(await td.placeAgent("B", "new", () => {})).toBe(false);
    expect(store.files.has("B")).toBe(false);
    await td.show("B", ["b1", "new"]);
    expect(dock.panels).toEqual(["b1", "new"]);
  });

  it("reports a layout it cannot read when placing a conversation, and showing the task still opens its tabs", async () => {
    const { dock, store, td, errors } = setup(new Map([["new", "B"]]));
    await td.show("A", ["a1"]);
    store.files.set("B", "{not json");
    expect(await td.placeAgent("B", "new", () => {})).toBe(false);
    expect(errors).toHaveLength(1);
    await td.show("B", ["b1", "new"]);
    expect(dock.panels).toEqual(["b1", "new"]);
  });

  it("records a move in the other tasks' layouts when one of them cannot be read", async () => {
    const owners = new Map([["a", "A"], ["b", "B"], ["c", "C"]]);
    const { store, td, errors } = setup(owners);
    await td.show("B", ["b"]);
    await td.show("C", ["c"]);
    await td.show("A", ["a"]);
    store.files.set("B", "{not json");
    owners.set("a", "C");
    await td.moveAgent("a", "C", ["A", "B", "C"]);
    expect(errors).toHaveLength(1);
    expect(JSON.parse(store.files.get("C")!).shifuPendingMoves).toEqual({ a: true });
  });

  it("does not write the layout of a task that was detached (deleted)", async () => {
    const { dock, store, td } = setup();
    await td.show("A", ["a1"]);
    dock.edit(["a1", "a2"]);
    await td.detach();
    await wait(60);
    expect(store.files.has("A")).toBe(false);
    expect(td.shown).toBeNull();
    expect(dock.panels).toEqual([]);
  });

  it("never writes a layout for a task that is being deleted, also when the user clicks into it and away again", async () => {
    const { dock, store, td } = setup();
    await td.show("A", ["a1"]);
    await td.show("D", ["d1"]);
    dock.edit(["d1", "d2"]);
    await td.show("A", ["a1"]);
    expect(store.files.has("D")).toBe(true);
    td.drop("D"); // the delete starts; the backend removes the file
    store.files.delete("D");
    await td.show("D", ["d1"]); // clicked into it meanwhile
    dock.edit(["d1", "d3"]);
    await wait(60);
    await td.show("A", ["a1"]); // and away: this would have saved D
    expect(store.files.has("D")).toBe(false);
    // Placing a conversation that finished starting there writes nothing either.
    store.files.set("D", JSON.stringify({ panels: {} }));
    await td.placeAgent("D", "new", () => {});
    expect(JSON.parse(store.files.get("D")!).shifuPendingMoves).toBeUndefined();
  });

  it("empties the dock for a deleted task only if that task is the one on screen when its turn comes", async () => {
    const { dock, td } = setup();
    await td.show("A", ["a1"]);
    expect(await td.detach("D")).toBe(false);
    expect(dock.panels).toEqual(["a1"]);
    // A switch to D was asked for just before: the detach waits behind it, then empties the dock.
    const switching = td.show("D", ["d1"]);
    const emptied = td.detach("D");
    await switching;
    expect(await emptied).toBe(true);
    expect(td.shown).toBeNull();
    expect(dock.panels).toEqual([]);
  });

  it("saves a task again after its delete failed, starting with the layout on screen", async () => {
    const { dock, store, td } = setup();
    await td.show("D", ["d1"]);
    td.drop("D");
    dock.edit(["d1", "d2"]);
    await wait(60);
    expect(store.files.has("D")).toBe(false);
    td.keep("D");
    await wait(20);
    expect(panelsOf(store, "D")).toEqual(["d1", "d2"]);
    dock.edit(["d2"]);
    await wait(60);
    expect(panelsOf(store, "D")).toEqual(["d2"]);
  });

  it("remembers a move across restart, including another task's old copy, without banning later shared views", async () => {
    const owners = new Map([["a", "A"], ["b", "B"], ["c", "C"]]);
    const { dock, store, td, errors } = setup(owners);
    await td.show("A", ["a", "file:notes"]);
    await td.show("B", ["b"]);
    await td.show("C", ["c"]);
    dock.edit(["c", "a"]); // an older layout also shows a
    await td.show("A", ["a"]);
    owners.set("a", "B");
    await td.moveAgent("a", "B", ["A", "B", "C"]);
    expect(dock.panels).toEqual(["file:notes"]);
    expect(td.shown).toBe("A");

    const fresh = new FakeDock();
    const restarted = new TaskDock(fresh, store, (e) => errors.push(e), (name) => owners.get(name), 4);
    fresh.onChange = () => restarted.changed();
    await restarted.show("C", ["c"]);
    expect(fresh.panels).toEqual(["c"]);
    await restarted.show("B", ["b", "a"]);
    expect(fresh.panels).toEqual(["b", "a"]);
    await restarted.show("A", []);
    expect(fresh.panels).toEqual(["file:notes"]);
    await restarted.show("C", ["c"]);
    fresh.edit(["c", "a"]); // explicitly share it again after the move
    await restarted.show("A", []);
    await restarted.show("C", ["c"]);
    expect(fresh.panels).toEqual(["c", "a"]);
    expect(errors).toEqual([]);
  });

  it("keeps only the last destination when an agent moves twice before either destination is opened", async () => {
    const owners = new Map([["a", "A"], ["b", "B"], ["c", "C"]]);
    const { dock, store, td } = setup(owners);
    await td.show("B", ["b"]);
    await td.show("C", ["c"]);
    await td.show("A", ["a"]);
    owners.set("a", "B");
    await td.moveAgent("a", "B", ["A", "B", "C"]);
    owners.set("a", "C");
    await td.moveAgent("a", "C", ["A", "B", "C"]);
    const fresh = new TaskDock(dock, store, () => {}, (name) => owners.get(name), 4);
    dock.onChange = () => fresh.changed();
    await fresh.show("B", ["b"]);
    expect(dock.panels).toEqual(["b"]);
    await fresh.show("C", ["c", "a"]);
    expect(dock.panels).toEqual(["c", "a"]);
  });

  it("opens the task's agents as tabs when its saved layout cannot be read", async () => {
    const { dock, store, td, errors } = setup();
    store.files.set("A", "{not json");
    await td.show("A", ["a1", "a2"]);
    expect(dock.panels).toEqual(["a1", "a2"]);
    expect(errors).toHaveLength(1);
  });

  it("repairs a legacy layout with three tabs when the task owns only two of them", async () => {
    const owners = new Map([["work-claude", "work"], ["work-codex", "work"], ["moved-codex", "shifu"]]);
    const { dock, store, td, errors } = setup(owners);
    store.files.set("work", JSON.stringify({ panels: {
      "work-claude": { contentComponent: "terminal" },
      "work-codex": { contentComponent: "terminal" },
      "moved-codex": { contentComponent: "terminal" },
    } }));
    await td.show("work", ["work-claude", "work-codex"]);
    expect(dock.panels).toEqual(["work-claude", "work-codex"]);
    // Persist the repair before another task switch or app restart.
    expect(panelsOf(store, "work")).toEqual(["work-claude", "work-codex"]);
    expect(errors).toEqual([]);
  });

  it("keeps an intentional cross-task view across restart while its recorded owner is unchanged", async () => {
    const owners = new Map([["a", "A"], ["b", "B"]]);
    const { dock, store, td, errors } = setup(owners);
    await td.show("A", ["a"]);
    dock.edit(["a", "b", "file:notes"]); // explicitly open another task's agent
    await td.show("B", ["b"]);
    expect(JSON.parse(store.files.get("A")!).shifuAgentOwners).toEqual({ a: "A", b: "B" });

    const fresh = new FakeDock();
    const restarted = new TaskDock(fresh, store, (e) => errors.push(e), (name) => owners.get(name), 4);
    fresh.onChange = () => restarted.changed();
    await restarted.show("A", ["a"]);
    expect(fresh.panels).toEqual(["a", "b", "file:notes"]);
    expect(errors).toEqual([]);
  });

  it("drops a saved tab after its owner changed without a pending move, leaving files and closed tabs alone", async () => {
    const owners = new Map([["a", "A"], ["closed", "A"], ["b", "B"]]);
    const { dock, store, td, errors } = setup(owners);
    await td.show("A", ["a", "closed"]);
    dock.edit(["a", "file:notes"]); // closed stays hidden
    await td.show("B", ["b"]);
    owners.set("a", "B"); // ownership changed, but layout cleanup was interrupted

    const fresh = new FakeDock();
    const restarted = new TaskDock(fresh, store, (e) => errors.push(e), (name) => owners.get(name), 4);
    fresh.onChange = () => restarted.changed();
    await restarted.show("A", ["closed"]);
    expect(fresh.panels).toEqual(["file:notes"]);
    expect(panelsOf(store, "A")).toEqual(["file:notes"]);
    expect(errors).toEqual([]);
  });

  it.each([false, true])("ignores an older pending join after interrupted moves (tab already present: %s)", async (alreadyPresent) => {
    const owners = new Map([["a", "origin"], ["b", "B"]]);
    const { dock, store, td, errors } = setup(owners);
    await td.show("A", ["file:notes"]);
    if (alreadyPresent) dock.edit(["file:notes", "a"]);
    await td.show("B", ["b"]);
    owners.set("a", "A");
    await td.moveAgent("a", "A", ["origin", "A", "B"]);
    expect(JSON.parse(store.files.get("A")!).shifuPendingMoves.a).toBe(true);
    // The later ownership write survived, but the app exited before its layout cleanup.
    owners.set("a", "B");

    const fresh = new FakeDock();
    const restarted = new TaskDock(fresh, store, (e) => errors.push(e), (name) => owners.get(name), 4);
    fresh.onChange = () => restarted.changed();
    await restarted.show("A", []);
    expect(fresh.panels).toEqual(["file:notes"]);
    const repaired = JSON.parse(store.files.get("A")!);
    expect(Object.keys(repaired.panels)).toEqual(["file:notes"]);
    expect(repaired.shifuAgentOwners).toEqual({});
    expect(repaired.shifuPendingMoves).toBeUndefined();

    const again = new FakeDock();
    const afterRestart = new TaskDock(again, store, (e) => errors.push(e), (name) => owners.get(name), 4);
    again.onChange = () => afterRestart.changed();
    await afterRestart.show("A", []);
    expect(again.panels).toEqual(["file:notes"]);
    expect(errors).toEqual([]);
  });
});
