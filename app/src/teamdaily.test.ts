import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
import { invoke } from "@tauri-apps/api/core";
import type { PickerRole } from "./botpicker";
import { setChinese } from "./i18n";
import { modePicker } from "./newpopover";
import { showGuide } from "./onboarding";
import { Sidebar } from "./sidebar";
import { onError } from "./store";
import { onTeamDailyChange, setTeamDailyShown, teamDailyOffered } from "./teamdaily";
import { showTeamIntro } from "./teamintro";

/** Just enough of the DOM to build what offers Team mode: elements with a parent, children and listeners. */
class FakeElement {
  className = ""; textContent = ""; title = ""; type = ""; value = ""; hidden = false; disabled = false; checked = false;
  parent: FakeElement | null = null;
  children: FakeElement[] = [];
  private readonly listeners: [string, () => void][] = [];
  readonly classList = { add: (name: string) => { this.className += ` ${name}`; } };
  append(...nodes: unknown[]): void {
    for (const node of nodes) if (node instanceof FakeElement) { node.parent = this; this.children.push(node); }
  }
  prepend(...nodes: unknown[]): void { this.append(...nodes); }
  replaceChildren(...nodes: unknown[]): void { this.children = []; this.append(...nodes); }
  remove(): void { if (this.parent) this.parent.children = this.parent.children.filter((c) => c !== this); }
  setAttribute(): void {}
  addEventListener(type: string, listener: () => void): void { this.listeners.push([type, listener]); }
  fire(type: string): void { for (const [on, listener] of this.listeners) if (on === type) listener(); }
  /** By class, or null. */
  querySelector(selector: string): FakeElement | null {
    for (const child of this.children) {
      if (`.${child.className.split(" ").join(".")}.`.includes(`${selector}.`)) return child;
      const inside = child.querySelector(selector);
      if (inside) return inside;
    }
    return null;
  }
  get shown(): boolean { return !this.hidden && (this.parent?.shown ?? true); }
}

const flush = () => new Promise((resolve) => setTimeout(resolve));
let body: FakeElement;
/** What the backend has stored for new tasks, and whether it can save. */
let backend: { team: boolean; fails: boolean };

beforeEach(() => {
  setChinese(false);
  body = new FakeElement();
  backend = { team: false, fails: false };
  vi.stubGlobal("document", { createElement: () => new FakeElement(), body });
  vi.stubGlobal("Option", FakeElement);
  vi.mocked(invoke).mockImplementation(async (cmd, args) => {
    if (cmd === "team_default_get") return backend.team;
    if (cmd !== "team_default_set") return cmd === "projects_scan" ? { projects: [], protected_left: [], partial: false } : null;
    if (backend.fails) throw "settings.json is not valid JSON; left unchanged";
    backend.team = (args as { team: boolean }).team;
    return null;
  });
});
afterEach(() => {
  setTeamDailyShown(false);
  setChinese(true);
  vi.unstubAllGlobals();
});

describe("the switch for Team mode and the daily analysis", () => {
  it("off, leaves a control there only while what it controls is on; on, always", () => {
    expect([teamDailyOffered(), teamDailyOffered(true)]).toEqual([false, true]);
    setTeamDailyShown(true);
    expect([teamDailyOffered(), teamDailyOffered(true)]).toEqual([true, true]);
  });

  it("tells what is open of each change, until that has closed", () => {
    const told: boolean[] = [];
    const stop = onTeamDailyChange(() => told.push(teamDailyOffered()));
    setTeamDailyShown(true);
    setTeamDailyShown(false);
    stop();
    setTeamDailyShown(true);
    expect(told).toEqual([true, false]);
  });

  it("lists the daily analysis in the bot picker while it is offered or in My Bots; the Project Manager always", () => {
    const listed = (shown: string[], dir: string | null = "/h/daily") => {
      const pinned = { pm: { role: "pm", dir: "/h/pm" }, daily: { role: "daily", dir } };
      const { pickerRoles } = Sidebar.prototype as unknown as { pickerRoles(): PickerRole[] };
      return pickerRoles.call({ pinned, shownRoles: new Set(shown) } as never).map((role) => `${role.id}${role.joined ? " in My Bots" : ""}`);
    };
    expect(listed([])).toEqual(["pm"]);
    expect(listed(["pm", "daily"])).toEqual(["pm in My Bots", "daily in My Bots"]);
    setTeamDailyShown(true);
    expect(listed([])).toEqual(["pm", "daily"]);
    expect(listed(["daily"])).toEqual(["pm", "daily in My Bots"]);
    // Its folder is not known yet, as before.
    expect(listed([], null)).toEqual(["pm"]);
  });

  /** The new-task popover's mode choice, once the saved default is read. */
  const opened = async () => {
    const field = modePicker() as unknown as FakeElement;
    const before = field.shown;
    await flush();
    return { field, before, select: field.querySelector(".pick-select")! };
  };

  it("has the mode choice in the new-task popover while Team mode is offered", async () => {
    setTeamDailyShown(true);
    const { field, before, select } = await opened();
    expect([before, field.shown, select.value]).toEqual([true, true, "simple"]);
    select.value = "team";
    select.fire("change");
    await flush();
    expect([field.shown, backend.team]).toEqual([true, true]);
  });

  it("not offered, has the mode choice only while new tasks start in Team mode, and it goes once that is turned off", async () => {
    expect((await opened()).field.shown).toBe(false);
    backend.team = true;
    const { field, before, select } = await opened();
    // Not there until the default is known, so a Simple one never flashes it.
    expect([before, field.shown, select.value]).toEqual([false, true, "team"]);
    const errors: string[] = [];
    onError((message) => errors.push(message));
    backend.fails = true;
    select.value = "simple";
    select.fire("change");
    await flush();
    // Not saved: new tasks still start in Team mode, so the choice stays.
    expect([field.shown, backend.team, errors.length]).toEqual([true, true, 1]);
    backend.fails = false;
    select.fire("change");
    await flush();
    expect([field.shown, backend.team]).toEqual([false, false]);
  });

  it("has the welcome guide's modes while Team mode is offered, also when that changes with the guide open", () => {
    showGuide(async () => 0, async () => {});
    const modes = () => body.querySelector(".guide-modes")!;
    const picked = () => body.querySelector(".guide-step-note") !== null;
    expect(modes().shown).toBe(false);
    setTeamDailyShown(true);
    expect(modes().shown).toBe(true);
    modes().children[1].fire("click");
    expect(picked(), "Team is picked: the agent step is the lead's").toBe(true);
    setTeamDailyShown(false);
    expect([modes().shown, picked()]).toEqual([false, false]);
  });

  it("opens the Team mode pop-up only while Team mode is offered, and closes it when that ends", () => {
    const open = () => showTeamIntro(body as unknown as HTMLElement, { read: () => ({ tasks: [], agents: [], orders: {} }), kindName: (kind) => kind, turnOn: async () => {} });
    const there = () => body.querySelector(".team-intro") !== null;
    open();
    expect(there()).toBe(false);
    setTeamDailyShown(true);
    const close = open();
    expect(there()).toBe(true);
    setTeamDailyShown(false);
    expect(there()).toBe(false);
    close();
    setTeamDailyShown(true);
    expect(there()).toBe(false);
  });
});
