import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const live = vi.hoisted(() => ({ agents: [] as import("./format").AgentView[] }));
vi.mock("./store", async (original) => ({ ...await original<typeof import("./store")>(), getAgents: () => live.agents }));
/** What is noted as moved though it is not on the page: it would be kept in the list of them for good. */
const stray = vi.hoisted(() => [] as unknown[]);
vi.mock("./onetap", async (original) => {
  const real = await original<typeof import("./onetap")>();
  return { ...real, noteMoved: (list: Element, at?: number) => { if (!list.isConnected) stray.push(list); real.noteMoved(list, at); } };
});
import { invoke } from "@tauri-apps/api/core";
import { AskReply, askIdentity } from "./askreply";
import { type AgentView, menuUp, shownAsk } from "./format";
import { setChinese } from "./i18n";
import { resetPresses } from "./onetap";
import { keepDrafts, saveDrafts } from "./keptdrafts";
import { type Draft, addDraftSource, onError } from "./store";
import { TabAsk } from "./tabask";

setChinese(false);

/** What was changed on the page: a card that is up to date is not touched. */
let touched = 0;
/** What a card needs of its pane, by what shows in it; what a press said has room of its own (style.css). */
const roomOf = (card: FakeElement): number => card.hidden ? 0 : 10 + card.children.reduce((sum, part) =>
  sum + (part.hidden || part.className === "ask-status" || part.className === "ask-open" ? 0 : 20 + part.textContent.length), 0);
/** Just enough of the DOM for the cards. Nothing here can take the keyboard: there is no `focus`. */
class FakeElement {
  className = ""; title = ""; type = ""; placeholder = ""; value = ""; disabled = false;
  scrollTop = 0;
  dataset: Record<string, string> = {};
  parent: FakeElement | null = null;
  readonly children: FakeElement[] = [];
  private text = "";
  private gone = false;
  private readonly listeners = new Map<string, ((e: unknown) => void)[]>();
  readonly classList = { toggle() {}, contains: () => false };
  private readonly styles = { height: "", visibility: "" };
  readonly style = new Proxy(this.styles, { set: (styles, key, value) => { touched++; styles[key as "height"] = value; return true; } });
  constructor(readonly tagName: string) {}
  get hidden(): boolean { return this.gone; }
  set hidden(on: boolean) { if (on !== this.gone) touched++; this.gone = on; }
  get textContent(): string { return this.text + this.children.map((child) => child.textContent).join(""); }
  set textContent(text: string) { if (text !== this.textContent) this.replaceChildren(text); }
  get isConnected(): boolean { return this === page || !!this.parent?.isConnected; }
  get parentElement(): FakeElement | null { return this.parent; }
  /** Of a card's place: what it is held at, or what its card needs. */
  getBoundingClientRect() { return { height: this.style.height ? parseFloat(this.style.height) : this.children.reduce((sum, card) => sum + roomOf(card), 0) }; }
  /** Shown, as far as the cards have a say. */
  get seen(): boolean { return this.isConnected && !this.hidden && this.style.visibility !== "hidden" && (this.parent?.seen ?? true); }
  contains(node: FakeElement | null): boolean { return node === this || (!!node?.parent && this.contains(node.parent)); }
  closest(selector: string): FakeElement | null {
    return selector.split(", ").some((s) => s === this.tagName.toLowerCase() || s === `.${this.className}`) ? this : this.parent?.closest(selector) ?? null;
  }
  append(...nodes: FakeElement[]): void { for (const node of nodes) { node.remove(); node.parent = this; this.children.push(node); } }
  remove(): void {
    if (!this.parent) return;
    touched++;
    this.parent.children.splice(this.parent.children.indexOf(this), 1);
    this.parent = null;
  }
  replaceChildren(...nodes: (FakeElement | string)[]): void {
    touched++;
    for (const node of this.children) node.parent = null;
    this.children.length = 0;
    this.append(...nodes.filter((node) => typeof node !== "string"));
    this.text = nodes.filter((node) => typeof node === "string").join("");
  }
  setAttribute(): void {}
  addEventListener(type: string, fn: (e: unknown) => void): void { this.listeners.set(type, [...this.listeners.get(type) ?? [], fn]); }
  fire(type: string, event: Record<string, unknown> = {}): void {
    for (const fn of this.listeners.get(type) ?? []) fn({ target: this, preventDefault() {}, stopPropagation() {}, ...event });
  }
  querySelectorAll(selector: string): FakeElement[] {
    return this.children.flatMap((c) => [...(c.tagName === selector.toUpperCase() ? [c] : []), ...c.querySelectorAll(selector)]);
  }
  blur(): void { if (keyboard.activeElement === this) { keyboard.activeElement = null; this.fire("blur"); } }
}
const page = new FakeElement("BODY");
/** Where the keyboard is: a terminal, a card's field, or nowhere. */
const terminal = new FakeElement("TEXTAREA");
const keyboard = { activeElement: terminal as FakeElement | null };
/** The browser draws its next frame: a field that is out of use or out of sight does not have the keyboard any more. */
const frame = () => {
  const at = keyboard.activeElement;
  if (at?.tagName === "INPUT" && (at.disabled || !at.seen)) at.blur();
};
let clock = 0;
/** What the page hears of every key first (askreply.ts `dropRepeats`). */
let keys = new EventTarget();
/** A key goes down or up, wherever the keyboard is; whether it reaches what has the keyboard. */
const key = (type: "keydown" | "keyup", code: string, repeat = false) => keys.dispatchEvent(Object.assign(new Event(type, { cancelable: true }), { code, repeat }));
/** The pauses before an answer on its way is asked after again. They end when a test says so. */
const pauses: { ends: () => void; ms: number }[] = [];
const soon = globalThis.setTimeout;
/** What the calls that have returned set off is done, and what a field left empty puts off (`timers`). */
const flush = async (timers = false) => {
  for (let i = 0; i < 8; i++) await null;
  if (timers) await new Promise((resolve) => setTimeout(resolve, 0));
};

const question = (n: number, options = ["Yes", "Not yet"]) => ({ id: `ask-you-${n}`, question: `Question ${n}?`, options, at: n });
const conversation = (name: string, kind: string, over: Partial<AgentView> = {}): AgentView => ({ name, kind, cwd: "/w", dir_name: "w", branch: null,
  title: `Chat ${name}`, status: "needs_reply", status_since: 1, last_message: "Done.", exited: false, session_id: `s-${name}`, pane_id: "%1", wait_id: `${name}-1`,
  wait_kind: "turn_done", turn_done: true, ask: null, ...over });

/** What is told where errors are. */
const told: string[] = [], notices: string[] = [];
onError((message, keep) => { told.push(message); if (keep) notices.push(message); });
/** What a restart now would find: the texts of the card and of the notices, as the window writes them down. */
const disk = new Map<string, string>();
let inCards: () => Draft[] = () => [];
addDraftSource(() => inCards());
addDraftSource(() => notices.map((text, i) => ({ field: "notice", of: String(i), label: "a notice", text })));

const part = (card: FakeElement, cls: string) => card.children.find((c) => c.className === cls)!;
const labels = (card: FakeElement) => part(card, "ask-options").children.filter((c) => c.tagName === "BUTTON").map((b) => b.textContent);
const optionOf = (card: FakeElement, label: string) => part(card, "ask-options").children.find((c) => c.textContent === label)!;
const field = (card: FakeElement) => part(card, "ask-other").children[0];

/** The window: the tabs of each split, the one each shows, whether the drawer lies over them, and the cards. */
function open(agents: AgentView[], splits = [agents.map((a) => a.name)]) {
  live.agents = agents;
  pauses.length = 0;
  const at = {
    /** The list is brought up to date, for the keyboard to go to a terminal. */
    look: async () => true,
    splits, shown: splits.map((tabs) => tabs[0] as string | null), active: 0, drawer: false,
    /** The tab in front: that of the split the person is in. */
    get front() { return this.shown[this.active]; },
    set front(name: string | null) {
      if (name !== null) this.active = this.splits.findIndex((tabs) => tabs.includes(name));
      this.shown[this.active] = name;
    },
  };
  const find = (name: string) => live.agents.find((a) => a.name === name);
  const changed = vi.fn();
  /** What a tab's terminal and card are in, kept while the tab is closed (terminal.ts `parked`). */
  const panels = Object.fromEntries(agents.map(({ name }) => [name, new FakeElement("DIV")]));
  const terminals = Object.fromEntries(agents.map(({ name }, i) => [name, i ? new FakeElement("TEXTAREA") : terminal]));
  for (const panel of Object.values(panels)) page.append(panel);
  const tab = new TabAsk({
    panes: () => at.splits.flatMap((tabs, i) => tabs.filter(find).map((name) => ({ name, element: panels[name] as unknown as HTMLElement, shown: at.shown[i] === name }))),
    front: () => at.front, drawerOpen: () => at.drawer, find, changed,
    look: () => at.look(),
    // As in main.ts.
    toTerminal: () => { if (keyboard.activeElement?.tagName !== "INPUT") keyboard.activeElement = terminals[at.front!]; },
  });
  const place = (name: string) => panels[name].children.find((c) => c.className === "tab-ask");
  /** How much of its pane the card of `name` takes from the terminal. */
  const taken = (name: string) => place(name)?.getBoundingClientRect().height ?? 0;
  /** The card of `name`, when it can be seen. */
  const card = (name = at.front) => {
    const shown = name !== null && at.shown.includes(name) ? place(name)?.children[0] : undefined;
    return shown?.seen ? shown : undefined;
  };
  const set = (name: string, over: Partial<AgentView>) => { live.agents = live.agents.map((a) => a.name === name ? { ...a, ...over } : a); tab.render(); };
  const press = (button: FakeElement, between: () => void = () => {}) => {
    // One out of use is let through by the pointer (style.css): the press began on what is behind it, and is no click here.
    const began = !button.disabled;
    if (began) button.fire("pointerdown");
    between();
    if (began && !button.disabled && button.seen) button.fire("click", { detail: 1 });
  };
  const type = (text: string, name = at.front!) => {
    const input = field(card(name)!);
    keyboard.activeElement = input;
    // Its split is the one the person is in from then on.
    at.front = name;
    tab.render();
    input.value = text;
    input.fire("input");
  };
  tab.render();
  return { tab, at, find, changed, set, press, type, card, place, taken, panels, terminals };
}

beforeEach(() => {
  keys = new EventTarget();
  vi.stubGlobal("document", { createElement: (tag: string) => new FakeElement(tag.toUpperCase()), body: page, get activeElement() { return keyboard.activeElement; },
    addEventListener: (type: string, fn: () => void, how: AddEventListenerOptions) => { if (type.startsWith("key")) keys.addEventListener(type, fn, how); } });
  vi.stubGlobal("performance", { now: () => clock });
  pauses.length = 0;
  vi.stubGlobal("setTimeout", (ends: () => void, ms = 0) => ms < 500 ? soon(ends, ms) : void pauses.push({ ends, ms }));
  resetPresses();
  for (const child of [...page.children]) child.remove();
  told.length = notices.length = stray.length = 0;
  inCards = () => [];
  keyboard.activeElement = terminal;
  clock += 10_000;
  vi.mocked(invoke).mockImplementation((() => new Promise(() => {})) as never);
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.mocked(invoke).mockReset();
  expect(stray).toEqual([]);
});
const answers = () => vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "answer_ask").map(([, args]) => args as { name: string; askId: string; text: string });

describe("the question of a conversation on screen, under its terminal", () => {
  it("shows its buttons as soon as the list has it, read or not, keeps the keyboard where it is, and answers once however often it is pressed", () => {
    const { set, press, card, place } = open([conversation("a", "claude")]);
    expect(place("a")).toBeUndefined();
    set("a", { ask: question(1) });
    expect([card()!.hidden, part(card()!, "ask-question").textContent, labels(card()!)]).toEqual([false, "Question 1?", ["Yes", "Not yet"]]);
    set("a", { mark: "parked" });
    expect(card()!.hidden).toBe(false);
    expect(keyboard.activeElement).toBe(terminal);
    clock += 1000;
    const yes = optionOf(card()!, "Yes");
    press(yes);
    press(yes);
    expect(answers()).toEqual([expect.objectContaining({ name: "a", askId: "ask-you-1", text: "Yes" })]);
  });

  it("a press on a button, or beside one, leaves the keyboard in the terminal; one in the field takes it there", () => {
    const { card, place } = open([conversation("a", "claude", { ask: question(1) })]);
    const kept = (target: FakeElement) => { const preventDefault = vi.fn(); place("a")!.fire("mousedown", { target, preventDefault }); return preventDefault.mock.calls.length; };
    expect([kept(optionOf(card()!, "Yes")), kept(card()!), kept(field(card()!)), kept(part(card()!, "ask-question"))]).toEqual([1, 1, 0, 0]);
  });

  it("a refresh that brings the same question, or a turn that begins or ends under it, touches nothing: the terminal keeps its size", () => {
    const { set } = open([conversation("a", "claude", { ask: question(1) }), conversation("b", "codex")]);
    touched = 0;
    set("a", { ask: question(1) });
    set("a", { status: "running", wait_id: undefined, pane_id: undefined, wait_kind: undefined });
    set("a", { status: "needs_reply", wait_id: "a-2", pane_id: "%1", wait_kind: "turn_done", last_message: "All green." });
    set("b", { ask: question(2) });
    expect(touched).toBe(0);
  });

  it("not for a file or an empty area in front, nor under the drawer, which has its own", () => {
    const { tab, at, card } = open([conversation("a", "claude", { ask: question(1) })]);
    for (const [front, drawer, shown] of [[null, false, false], ["a", true, false], ["a", false, true]] as const) {
      Object.assign(at, { front, drawer });
      tab.render();
      expect(!!card("a"), `${front}, ${drawer}`).toBe(shown);
    }
  });

  it("stands in the pane of its own conversation: a click into another one, the drawer and approvals leave every terminal its size", () => {
    const { tab, at, set, card, taken } = open([conversation("a", "claude", { ask: question(1) }), conversation("b", "codex"), conversation("c", "claude", { ask: question(2) })], [["a", "b"], ["c"]]);
    const sizes = () => ["a", "b", "c"].map(taken);
    const first = sizes();
    expect(first.map((height) => height > 0)).toEqual([true, false, true]);
    touched = 0;
    for (const name of ["c", "a", "c"]) {
      at.front = name;
      tab.render();
      expect([!!card("a"), !!card("c")]).toEqual([true, true]);
    }
    expect(touched).toBe(0);
    for (let i = 0; i < 5; i++) {
      set("a", { status: "needs_approval", wait_kind: "approval" });
      expect([card("a"), sizes()]).toEqual([undefined, first]);
      set("a", { status: "needs_reply", wait_kind: "turn_done" });
      expect([!!card("a"), sizes()]).toEqual([true, first]);
    }
    for (const drawer of [true, false]) {
      at.drawer = drawer;
      tab.render();
      expect(sizes()).toEqual(first);
    }
    // A question that comes or goes behind another tab has its place once its tab is shown.
    at.front = "b";
    tab.render();
    set("a", { ask: question(1000) });
    set("a", { ask: null });
    expect(sizes()).toEqual(first);
    at.front = "a";
    tab.render();
    expect(sizes()).toEqual([0, 0, first[2]]);
  });

  it("is not in the panel of a tab that was closed, which the drawer may show; the text typed there is a draft, and back with the tab", () => {
    const { tab, at, type, card, place } = open([conversation("a", "claude", { ask: question(1) }), conversation("b", "codex")]);
    type("After lunch");
    at.splits = [["b"]];
    at.front = "b";
    tab.render();
    expect([place("a"), tab.drafts.map((d) => d.text)]).toEqual([undefined, ["After lunch"]]);
    at.splits = [["b", "a"]];
    at.front = "a";
    tab.render();
    expect(field(card()!).value).toBe("After lunch");
  });

  /** A typed answer on its way: what its call returns, and then what is said of it each time it is asked after. */
  const typedAnswer = () => {
    const window = open([conversation("a", "claude", { ask: question(1) }), conversation("b", "codex", { ask: question(2) })], [["a"], ["b"]]);
    let take!: (v: unknown) => void, fail!: (e: unknown) => void, tell!: (phase: string) => void;
    vi.mocked(invoke).mockImplementation(((cmd: string) => new Promise((...of) => { if (cmd === "answer_ask") [take, fail] = of; else [tell] = of; })) as never);
    vi.mocked(invoke).mockClear();
    window.type("After lunch");
    const input = field(window.card()!), form = part(window.card()!, "ask-other");
    key("keyup", "Enter");
    input.fire("keydown", { key: "Enter", code: "Enter" });
    form.fire("keydown", { key: "Enter", code: "Enter" });
    form.fire("submit");
    expect(answers().map((a) => a.text)).toEqual(["After lunch"]);
    const settled = async () => { await flush(true); };
    return { ...window, input,
      take: async (phase = "received") => { take({ phase, input: "answer-1" }); await settled(); },
      fail: async () => { fail("no route"); await settled(); },
      /** What is said of it now; it is asked after again once the pause after the last time is over. */
      says: async (phase: string) => { for (const { ends } of pauses.splice(0)) ends(); await settled(); tell(phase); await settled(); },
    };
  };
  const approval = { status: "needs_approval", wait_kind: "approval", wait_id: "a-P" } as const;

  it("once a typed answer has gone in, and not before, the keyboard goes to the terminal of its conversation, whatever the list and the browser did first", async () => {
    for (const before of [() => {}, frame]) for (const listFirst of [false, true]) for (const phases of [["received"], ["queued", "queued", "written"], ["queued", "delivering", "received"]]) {
      const { set, terminals, take, says, at } = typedAnswer(), way = `${phases}, ${listFirst}`;
      at.front = "a";
      before();
      if (listFirst) set("a", { ask: null });
      const [first, ...later] = phases;
      await take(first);
      for (const phase of later) {
        // Asked after soon, not in ten seconds: the person waits to type on.
        expect([keyboard.activeElement === terminals.a, pauses.map(({ ms }) => ms).filter((ms) => ms > 500)], way).toEqual([false, []]);
        await says(phase);
      }
      expect(keyboard.activeElement, way).toBe(terminals.a);
    }
  });

  it("not when it did not go in, nor when the person has put the keyboard elsewhere or has another conversation in front by then; an answer that failed keeps its text and its field", async () => {
    const search = new FakeElement("INPUT");
    const elsewhere: ((window: ReturnType<typeof typedAnswer>) => FakeElement | null)[] = [
      ({ terminals }) => terminals.b,
      () => search,
      ({ type, card }) => { type("Another", "b"); return field(card("b")!); },
      // The words of the question are being selected.
      ({ place }) => place("a")!,
      ({ at, tab }) => { at.front = "b"; tab.render(); return null; },
      ({ at, tab }) => { at.drawer = true; tab.render(); return null; },
    ];
    for (const goes of elsewhere) for (const when of ["before its call returns", "while it is queued", "while the list is looked at"]) {
      const window = typedAnswer();
      page.append(search);
      frame();
      let to: FakeElement | null = null;
      const go = () => { to = keyboard.activeElement = goes(window); };
      if (when.startsWith("before")) go();
      await window.take("queued");
      if (when.includes("queued")) go();
      if (when.includes("looked")) window.at.look = async () => { go(); return true; };
      await window.says("written");
      expect(keyboard.activeElement, when).toBe(to);
    }
    for (const phase of ["unknown", "cancelled"]) {
      const { take, says } = typedAnswer();
      await take("queued");
      frame();
      await says(phase);
      expect(keyboard.activeElement, phase).toBe(null);
    }
    const { tab, input, fail } = typedAnswer();
    await fail();
    expect([tab.drafts.map((d) => d.text), input.value, input.disabled, keyboard.activeElement]).toEqual([["After lunch"], "After lunch", false, input]);
  });

  it("not under an approval or a menu, which would take the next key for its answer: one that came before the call returned, while the answer was queued, or that the list has not heard of", async () => {
    const menus: Partial<AgentView>[] = [approval, { wait_kind: "question_tool" }, { pending_questions: ["Which one?"] }];
    for (const up of menus) for (const when of ["before its call returns", "while it is queued", "unheard of"]) {
      const { at, set, take, says, terminals } = typedAnswer(), look = vi.fn(async () => { set("a", up); return true; });
      if (when.startsWith("before")) set("a", up);
      await take("queued");
      if (when.includes("queued")) set("a", up);
      if (when.startsWith("unheard")) at.look = look;
      frame();
      await says("written");
      expect([keyboard.activeElement, look.mock.calls.length], `${JSON.stringify(up)} ${when}`).toEqual([null, when.startsWith("unheard") ? 1 : 0]);
      // It is over: nothing moves by itself any more.
      set("a", { status: "running", wait_kind: "none", pending_questions: [] });
      await says("received");
      expect(keyboard.activeElement).toBe(null);
      expect(Object.values(terminals)).not.toContain(keyboard.activeElement);
    }
    // One that came and went while the answer was queued is no more in the way.
    const { set, take, says, terminals } = typedAnswer();
    await take("queued");
    set("a", approval);
    await says("queued");
    set("a", { status: "running", wait_kind: "none", ask: null });
    frame();
    await says("written");
    expect(keyboard.activeElement).toBe(terminals.a);
  });

  it("not to another conversation that took the name, nor when the list cannot be had", async () => {
    for (const heard of [true, false]) {
      const { at, set, take, says } = typedAnswer(), replaced = () => set("a", { session_id: "s-another", ask: null });
      await take("queued");
      if (heard) replaced();
      else at.look = async () => { replaced(); return true; };
      frame();
      await says("received");
      expect(keyboard.activeElement, `heard of: ${heard}`).toBe(null);
    }
    const { at, take } = typedAnswer();
    at.look = async () => false;
    frame();
    await take();
    expect(keyboard.activeElement).toBe(null);
  });

  it("the Enter that sent the answer repeats into nothing until it is let go, whatever other key is pressed meanwhile", async () => {
    const { take, terminals } = typedAnswer();
    await take();
    expect(keyboard.activeElement).toBe(terminals.a);
    const reaches = [key("keydown", "Enter", true), key("keydown", "ShiftLeft"), key("keyup", "ShiftLeft"), key("keydown", "Enter", true),
      key("keydown", "KeyY"), key("keydown", "KeyY", true), key("keyup", "KeyY"), key("keydown", "Enter", true)];
    expect(reaches).toEqual([false, true, true, false, true, true, true, false]);
    key("keyup", "Enter");
    expect([key("keydown", "Enter"), key("keydown", "Enter", true)]).toEqual([true, true]);
    // Let go in another app, it is pressed anew here.
    typedAnswer();
    expect([key("keydown", "Enter", true), key("keydown", "Enter"), key("keydown", "Enter", true)]).toEqual([false, true, true]);
  });

  it("an answer that did not go in while its card was out of sight is told where errors are, one that was typed too, whose text stays in its field", async () => {
    const hides: Record<string, (window: ReturnType<typeof open>) => void> = {
      "behind a tab": ({ at, tab }) => { at.front = "b"; tab.render(); },
      "under the drawer": ({ at, tab }) => { at.drawer = true; tab.render(); },
      "under an approval": ({ set }) => set("a", approval),
      "in sight": () => {},
    };
    for (const [where, hide] of Object.entries(hides)) for (const typed of [false, true]) {
      let fail = (_: unknown) => {};
      vi.mocked(invoke).mockImplementation(((cmd: string) => new Promise((_, no) => { if (cmd === "answer_ask") fail = no; })) as never);
      const window = open([conversation("a", "claude", { ask: question(1) }), conversation("b", "codex")]), card = window.card()!;
      told.length = 0;
      clock += 1000;
      if (typed) { window.type("After lunch"); part(card, "ask-other").fire("submit"); }
      else window.press(optionOf(card, "Yes"));
      hide(window);
      fail("no luck");
      await flush();
      const said = part(card, "ask-status").textContent, way = `${where}, typed: ${typed}`;
      expect([told.length, told[0] ?? said], way).toEqual([where === "in sight" ? 0 : 1, expect.stringContaining("no luck")]);
      expect(window.tab.drafts.map((d) => d.text), way).toEqual(typed ? ["After lunch"] : []);
    }
  });

  it("another question is read from its first line; the same one stays where it was scrolled to", () => {
    const { set, place } = open([conversation("a", "claude", { ask: question(1) })]);
    place("a")!.scrollTop = 40;
    set("a", { ask: question(1), wait_id: "a-2" });
    expect(place("a")!.scrollTop).toBe(40);
    set("a", { ask: question(2) });
    expect(place("a")!.scrollTop).toBe(0);
  });

  it("a conversation that is gone, or whose tab is closed, leaves nothing behind in the list of what moved", () => {
    const { tab, at, set, place } = open([conversation("a", "claude", { ask: question(1) }), conversation("b", "codex", { ask: question(2) })]);
    at.splits[0] = ["b"];
    at.front = "b";
    tab.render();
    set("a", { ask: question(3) });
    live.agents = [];
    tab.render();
    // `stray` is looked at after each test.
    expect([place("a"), place("b")]).toEqual([undefined, undefined]);
  });

  it("what is left of a question that went goes as its text is emptied, not as the keyboard leaves", async () => {
    const { tab, set, type, card, taken } = open([conversation("a", "claude", { ask: question(1) })]);
    type("After lunch");
    set("a", { ask: null });
    const left = taken("a");
    expect(left).toBeGreaterThan(0);
    keyboard.activeElement!.blur();
    await flush(true);
    expect(taken("a")).toBe(left);
    // An input method puts in what it composed by taking it away first.
    for (const value of ["", "午饭后"]) { Object.assign(field(card()!), { value }); field(card()!).fire("input"); }
    await flush(true);
    expect([taken("a"), tab.drafts.map((d) => d.text)]).toEqual([left, ["午饭后"]]);
    type("");
    await flush(true);
    expect([taken("a"), card(), told]).toEqual([0, undefined, []]);
    // With nothing typed there is nothing to keep, wherever the keyboard is.
    set("a", { ask: question(2) });
    type("");
    set("a", { ask: null });
    expect([taken("a"), keyboard.activeElement]).toEqual([0, null]);
  });

  it("a press aimed at the question before is not taken for the next one, with the same buttons in the same place", () => {
    const { set, press, card } = open([conversation("a", "claude", { ask: question(1) })]);
    clock += 1000;
    press(optionOf(card()!, "Yes"), () => set("a", { ask: question(2) }));
    clock += 100;
    press(optionOf(card()!, "Yes"));
    expect(answers()).toEqual([]);
    clock += 1000;
    press(optionOf(card()!, "Yes"));
    expect(answers().map((a) => a.askId)).toEqual(["ask-you-2"]);
  });

  it("an answer half typed is a draft of its conversation, also behind another tab or under the drawer, and is back with its tab", () => {
    const { tab, at, type, card } = open([conversation("a", "claude", { ask: question(1) }), conversation("b", "codex", { ask: question(2) })]);
    type("After lunch");
    const draft = [{ field: "tab", of: "a", label: "Chat a", text: "After lunch" }];
    for (const over of [{}, { front: "b" }, { front: null }, { front: "a", drawer: true }, { drawer: false }]) {
      Object.assign(at, over);
      tab.render();
      expect(tab.drafts, JSON.stringify(over)).toEqual(draft);
    }
    expect(field(card()!).value).toBe("After lunch");
    at.front = "b";
    tab.render();
    expect(field(card()!).value).toBe("");
    // Its conversation ended while another tab is in front: a notice has the text.
    live.agents = live.agents.filter((a) => a.name !== "a");
    tab.render();
    expect([tab.drafts, told]).toEqual([[], ["Your draft “After lunch” for “a” was not sent."]]);
  });
});

/** A small seeded generator (mulberry32), so that a failure can be run again. */
const seeded = (seed: number) => () => {
  seed = (seed + 0x6d2b79f5) | 0;
  let t = Math.imul(seed ^ (seed >>> 15), 1 | seed);
  t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};

// While a conversation on screen waits on a question, its buttons stand under its terminal until the question is answered,
// withdrawn or gone; showing them never takes the keyboard, never covers an approval or a menu of the agent's own, and no
// typed answer is lost or sent to another question or conversation.
// A terminal changes size only when a question of a conversation on screen comes, goes or is replaced, and never by a click
// into another pane. After a typed answer the keyboard goes to the terminal only once the answer has gone in, and only if at that
// moment the person has not put the keyboard anywhere else, the same conversation is still in front, and no approval or menu is
// up there, whether the list has heard of it or not. Otherwise it stays nowhere.
describe("whatever the person and the agents do", () => {
  const reached: Record<string, number> = {};
  const saw = (state: string, when = true) => { reached[state] = (reached[state] ?? 0) + (when ? 1 : 0); };

  const walk = async (seed: number, steps: number) => {
    const next = seeded(seed);
    const pick = <T>(list: readonly T[]): T => list[Math.floor(next() * list.length)];
    resetPresses();
    for (const child of [...page.children]) child.remove();
    told.length = notices.length = 0;
    keyboard.activeElement = terminal;
    let asks = 0, words = 0, waits = 0;
    const kinds: Record<string, string> = { a: "claude", b: "codex", c: "kimi", d: "claude" };
    const names = Object.keys(kinds);
    const { tab, at, find, set, press, type, card, place, taken: room, terminals } = open(names.map((name) => conversation(name, kinds[name])), [["a", "b"], ["d", "c"]]);
    inCards = () => tab.drafts;
    /** The rows of Waiting for you, whose buttons answer the same questions. */
    const list = new FakeElement("DIV");
    page.append(list);
    const rows = Object.fromEntries(names.map((name) => [name, new AskReply(() => {}, false)]));
    for (const row of Object.values(rows)) list.append(row.element as unknown as FakeElement);
    /** Every text typed under a tab: whose question it was typed for, and whether the person cleared it. */
    const texts = new Map<string, { name: string; ask: string; dropped: boolean }>();
    /** The answers sent, whose call or delivery is not over, and which question took which. */
    type Call = { name: string; askId: string; sessionId: string; text: string; take: (v: unknown) => void; fail: (e: unknown) => void; over?: boolean; covered?: boolean };
    const calls: Call[] = [], polls: { call: Call; take: (phase: string) => void }[] = [];
    const taken = new Map<string, Call>();
    /** The texts among those that did not go in after all. */
    const cancelled = new Set<string>();
    /** The question a claimed answer took off the list, to be put back if its delivery is cancelled. */
    const claimed = new Map<string, AgentView["ask"]>();
    /** What has come up in a conversation that the list has not heard of yet. It does by the time it has been looked at. */
    const unheard = new Map<string, () => void>();
    const hear = (name: string) => { const tell = unheard.get(name); unheard.delete(name); tell?.(); };
    /** The looks at the list that are not over, each for the keyboard to go to the terminal of an answer that went in. */
    const looks: { call: Call; over: (had: boolean) => void }[] = [];
    at.look = () => new Promise((over) => looks.push({ call: wentIn!, over }));
    let wentIn: Call | null = null;
    vi.mocked(invoke).mockImplementation(((cmd: string, args: { name: string; askId: string; sessionId: string; text: string; input: string }) => new Promise((take, fail) => {
      if (cmd === "answer_ask") calls.push({ ...args, take, fail });
      else polls.push({ call: taken.get(args.input)!, take });
    })) as never);
    const walked: string[] = [];
    const why = () => `seed ${seed}, step ${walked.length}: ${walked.slice(-8).join("; ")}`;
    /** The conversations on screen whose panes can be reached: not with the drawer over them. */
    const onScreen = () => at.drawer ? [] : at.shown.filter((name) => name !== null && !!find(name)) as string[];
    /** The card the person uses: one of those on screen. */
    const used = () => { const name = pick(onScreen().filter((name) => card(name))); return [name, name && card(name)] as [string, FakeElement | undefined]; };
    const draw = () => { tab.render(); for (const name of names) rows[name].update(find(name)); };
    const becomes = (name: string, over: Partial<AgentView>) => { hear(name); if (find(name)) set(name, over); draw(); };
    /** It happens, and as often as not the list hears of it only later. */
    const comesUp = (name: string, over: Partial<AgentView>) => {
      // One thing at a time.
      if (unheard.has(name)) return hear(name);
      for (const call of taken.values()) if (call.name === name && !call.over) call.covered = true;
      if (next() < 0.5) unheard.set(name, () => becomes(name, over));
      else becomes(name, over);
    };
    const newQuestion = () => question(++asks, pick([["Yes", "Not yet"], ["Yes", "Not yet"], ["A", "B", "C"], []]));
    const idle = () => ({ status: "needs_reply", wait_kind: "turn_done", wait_id: `w-${++waits}`, pane_id: "%1", exited: false, asleep: false }) as Partial<AgentView>;
    /** Presses what `act` does and says which question the answers it sent went to. */
    const sends = (act: () => void) => { const before = calls.length; act(); return calls.slice(before); };
    /** The question last shown under each tab: what is typed there is for that one. */
    const last: Record<string, string> = {};

    const agentDoes: Record<string, (name: string) => void> = {
      "asks": (name) => {
        saw("another question took a field with text", tab.drafts.some((d) => d.of === name) && !!find(name)?.ask);
        becomes(name, { ...idle(), ask: newQuestion() });
      },
      "takes its question back": (name) => becomes(name, { ask: null }),
      "goes to work": (name) => becomes(name, { status: "running", wait_id: undefined, wait_kind: undefined, pane_id: undefined }),
      "ends a turn": (name) => becomes(name, idle()),
      "asks for an approval": (name) => comesUp(name, { ...idle(), status: "needs_approval", wait_kind: "approval" }),
      "shows a menu": (name) => comesUp(name, { ...idle(), wait_kind: "question_tool" }),
      "falls asleep": (name) => becomes(name, { status: "exited", exited: true, asleep: true, wait_id: undefined, wait_kind: undefined }),
      "is replaced by another that takes its name": (name) => comesUp(name, { ...idle(), session_id: `s-${name}-${++waits}`, ask: null }),
      "ends": (name) => {
        unheard.delete(name);
        saw("a conversation ended with a draft", tab.drafts.some((d) => d.of === name));
        live.agents = live.agents.filter((a) => a.name !== name);
        draw();
      },
      "is started again": (name) => {
        if (!find(name)) live.agents = [...live.agents, conversation(name, kinds[name], { session_id: `s-${name}-${++waits}` })];
        draw();
      },
      "is listed again as it is": () => {
        for (const name of names) hear(name);
        live.agents = live.agents.map((a) => ({ ...a, ask: a.ask && { ...a.ask } }));
        touched = 0;
        draw();
        expect(touched, why()).toBe(0);
      },
    };
    draw();
    /** Half of what happens, happens to the conversation in front. */
    const someone = () => at.front && next() < 0.5 ? at.front : pick(names);
    const often = ["asks", "asks", "asks", "takes its question back", "goes to work", "ends a turn", "is started again", "is started again"];
    const happens = () => { const what = pick([...Object.keys(agentDoes), ...often]), name = someone(); walked.push(`${name} ${what}`); agentDoes[what](name); };

    const personDoes: Record<string, () => void> = {
      "goes to a tab": () => {
        const name = pick([...names, ...names, ...names, null]);
        if (name !== null && !at.splits.some((tabs) => tabs.includes(name))) at.splits[at.active].push(name);
        keyboard.activeElement?.blur();
        at.front = name;
        draw();
        keyboard.activeElement = name && find(name) ? terminals[name] : null;
      },
      // ⌘J or a notification: the keyboard stays where it was until the tab is there.
      "jumps to a conversation": () => {
        const name = pick(at.splits.flat().filter(find)), from = at.front;
        if (!name) return;
        const typing = keyboard.activeElement?.tagName === "INPUT" && from !== name && at.shown.includes(name);
        at.front = name;
        draw();
        saw("a jump out of a field, to a pane beside it", typing);
        if (keyboard.activeElement?.tagName !== "INPUT") keyboard.activeElement = terminals[name];
        if (from !== name) expect(keyboard.activeElement, why()).toBe(terminals[name]);
      },
      "closes a tab": () => {
        const name = pick(at.splits[at.active].filter((name) => name !== at.front));
        if (name && next() < 0.3) at.splits[at.active].splice(at.splits[at.active].indexOf(name), 1);
        draw();
      },
      "drags a tab to the other split": () => {
        const from = at.active, name = at.front;
        if (name === null || at.splits[from].length < 2) return;
        at.splits[from] = at.splits[from].filter((tab) => tab !== name);
        at.shown[from] = at.splits[from][0];
        at.splits[1 - from] = [...at.splits[1 - from], name];
        at.front = name;
        draw();
        keyboard.activeElement = find(name) ? terminals[name] : null;
      },
      "opens the drawer, or closes it": () => { at.drawer = !at.drawer && next() < 0.3; keyboard.activeElement?.blur(); draw(); keyboard.activeElement = terminals[at.front!] ?? null; },
      // Into the pane beside, as often as not.
      "clicks in a terminal": () => {
        const name = pick(onScreen());
        if (!name) return;
        if (keyboard.activeElement !== terminals[name]) { keyboard.activeElement?.blur(); keyboard.activeElement = terminals[name]; }
        saw("a click into the pane beside, with a question open", at.front !== name && onScreen().some((name) => card(name)));
        at.front = name;
        draw();
      },
      "types in the terminal": () => {
        if (!at.front || at.drawer || !find(at.front) || menuUp(find(at.front)!) || unheard.has(at.front)) return;
        keyboard.activeElement?.blur();
        keyboard.activeElement = terminals[at.front];
        saw("answered in the terminal", !!shownAsk(find(at.front)));
        becomes(at.front, { ask: null, status: "running", wait_id: undefined, wait_kind: undefined, pane_id: undefined });
      },
      "types in Other…": () => {
        const [name, c] = used();
        if (!c || part(c, "ask-other").hidden || field(c).disabled) return;
        const text = `words ${++words}.`, before = field(c).value;
        if (texts.has(before)) texts.get(before)!.dropped = true;
        texts.set(text, { name, ask: last[name], dropped: false });
        saw("text typed in the pane beside", name !== at.front);
        if (keyboard.activeElement !== field(c)) keyboard.activeElement?.blur();
        type(text, name);
        if (next() < 0.5) personDoes["sends Other…"]();
      },
      "clears Other…": () => {
        const [name, c] = used();
        if (!c || part(c, "ask-other").hidden || field(c).disabled) return;
        const before = field(c).value;
        if (texts.has(before)) texts.get(before)!.dropped = true;
        type("", name);
        // The keyboard stays in the field for now: what comes next may be a click into another pane.
        saw("an empty field with the keyboard in it", c.seen);
      },
      "sends Other…": () => {
        const typed = onScreen().filter((name) => card(name) && field(card(name)!).value), [name, c] = typed.length ? [typed[0], card(typed[0])] : used();
        if (!c || part(c, "ask-other").hidden) return;
        const asking = shownAsk(find(name))?.id, text = field(c).value;
        // Sent from the field, which has the keyboard.
        if (text && !field(c).disabled) { keyboard.activeElement = field(c); at.front = name; draw(); }
        const sent = sends(() => { for (let i = 0; i < 2; i++) { field(c).fire("keydown", { key: "Enter" }); part(c, "ask-other").fire("submit"); } });
        saw("a typed answer was sent", sent.length > 0);
        saw("text kept for a question that left was not sent", !!text && !sent.length && asking === undefined);
        expect(sent.map(({ name, askId, text }) => [name, askId, text]), why()).toEqual(sent.length ? [[name, asking, text]] : []);
        // And goes on at once.
        if (sent.length && next() < 0.3) personDoes["clicks in a terminal"]();
      },
      "presses a button": () => {
        const [name, c] = used(), button = c && pick(part(c, "ask-options").children.filter((b) => b.tagName === "BUTTON"));
        if (!button || part(c, "ask-options").hidden) return;
        saw("a button pressed in the pane beside", name !== at.front);
        const asking = askIdentity(find(name)), ready = !button.disabled, change = next() < 0.4;
        const sent = sends(() => {
          press(button, change ? happens : undefined);
          press(button);
        });
        const still = asking === askIdentity(find(name));
        saw("a double press sent once", ready && !change && sent.length === 1);
        saw("a press on a question that changed under it sent nothing", ready && !still && sent.length === 0);
        if (ready && !change) expect(sent, why()).toHaveLength(1);
        expect(sent.length, why()).toBeLessThanOrEqual(1);
        for (const { name, askId } of sent) expect([name, askId], why()).toEqual([JSON.parse(asking!)[0], JSON.parse(asking!)[2]]);
      },
      "presses a button in Waiting for you": () => {
        const row = rows[pick(names)].element as unknown as FakeElement, button = pick(row.querySelectorAll("button").filter((b) => b.className === "ask-option"));
        if (!button || row.hidden || part(row, "ask-options").hidden || button.disabled) return;
        saw("answered in Waiting for you", sends(() => button.fire("click", { detail: 0 })).length === 1);
      },
    };
    /** The backend hears an answer: the first one a question gets counts, and one for a question that is gone is refused. */
    const settles = () => {
      const nth = Math.floor(next() * calls.length);
      // One thing at a time.
      if (unheard.has(calls[nth].name)) return hear(calls[nth].name);
      const [call] = calls.splice(nth, 1), agent = find(call.name);
      if (agent?.ask?.id !== call.askId || next() < 0.15) {
        saw("an answer was refused");
        return call.fail(agent?.ask?.id === call.askId ? "no route" : claimed.has(call.askId) ? "already_answered" : "stale_wait");
      }
      const input = `answer-${call.askId}-${++waits}`;
      taken.set(input, call);
      claimed.set(call.askId, agent.ask);
      saw("answered in Waiting for you with a draft under the tab", !texts.has(call.text) && tab.drafts.some((d) => d.of === call.name));
      // The list and the call's return come in either order.
      const gone = () => becomes(call.name, { ask: null });
      if (next() < 0.5) { gone(); call.take({ phase: "queued", input }); } else { call.take({ phase: "queued", input }); return gone; }
    };
    /** What is said of an answer that was asked after: still queued, given back, or gone in. That one is returned. */
    const delivers = (): Call | null => {
      const [{ call, take }] = polls.splice(Math.floor(next() * polls.length), 1), agent = find(call.name);
      const back = claimed.get(call.askId);
      if (!call.over && next() < 0.4) { take(pick(["queued", "delivering"])); return null; }
      if (!call.over && next() < 0.3 && agent && !agent.ask && back && !unheard.has(call.name)) {
        saw("an answer was given back");
        becomes(call.name, { ask: back });
        cancelled.add(call.text);
        call.over = true;
        take("cancelled");
        return null;
      }
      const first = !call.over;
      call.over = true;
      take(pick(["written", "received"]));
      return first && texts.has(call.text) ? call : null;
    };
    /** Whether the keyboard may go to the terminal of an answer that went in, as far as the person is concerned. */
    const waited = (call: Call) => keyboard.activeElement === null && !at.drawer && at.front === call.name;

    /** What asks for room under the terminal of `name`: its question, with buttons or, asleep, with the text typed for it alone,
     *  and once that went the answer just given, until its turn ends, or that text. */
    const needs = (name: string) => {
      const ask = shownAsk(find(name)), c = place(name)?.children[0];
      // The buttons of one that fell asleep with an answer on its way go only when that is over.
      return ask ? `${ask.id} ${askIdentity(find(name)) !== null || c && !part(c, "ask-other").hidden && (part(c, "ask-options").hidden ? "text" : "buttons")}` : !c || c.hidden ? "" : part(c, "ask-options").hidden ? "text" : "answer";
    };
    /** For each open tab, as the step before left it: whether it was shown, the room its card took, and what for when it was last
     *  seen with no approval or menu. */
    const was = new Map<string, { shown: boolean; room: number; needs: string }>();
    for (let step = 0; step < steps; step++) {
      clock += 1000;
      const before = keyboard.activeElement, front = at.front;
      /** Who has sent an answer and put the keyboard nowhere since mostly waits for it to go in. */
      const awaited = before === null && !at.drawer && !!front && !!find(front) && [...calls, ...taken.values()].some((call) => call.name === front && !call.over && texts.has(call.text));
      if (calls.length && next() < 0.3) { walked.push("an answer is heard"); const then = settles(); await flush(); then?.(); }
      else if (polls.length && next() < 0.4) {
        walked.push("an answer is delivered, or not yet");
        const asked = looks.length;
        wentIn = delivers();
        const may = wentIn && waited(wentIn);
        await flush();
        // The list is looked at first, however much it has heard.
        expect(looks.length - asked, why()).toBe(may ? 1 : 0);
        saw("a typed answer went in after the person moved the keyboard", !!wentIn && before !== null && before !== terminals[wentIn.name]);
      } else if (looks.length && next() < 0.5) {
        walked.push("the list is looked at");
        const [{ call, over }] = looks.splice(0, 1), late = unheard.has(call.name), had = next() < 0.95;
        if (had) for (const name of names) hear(name);
        const agent = find(call.name), same = agent?.session_id === call.sessionId, may = waited(call), to = had && may && same && !menuUp(agent) ? terminals[call.name] : keyboard.activeElement;
        over(had);
        await flush();
        expect(keyboard.activeElement, why()).toBe(to);
        saw("the keyboard back in the terminal", may && to !== null);
        saw("so after an approval or a menu that came and went while the answer was queued", may && to !== null && !!call.covered);
        saw("an approval or a menu kept the keyboard out of the terminal", had && may && same && menuUp(agent) && !late);
        saw("one that the list had not heard of did", had && may && same && menuUp(agent) && late);
        saw("another conversation that took the name did", had && may && !!agent && !same);
        saw("the person moved the keyboard while the list was looked at", !may);
      } else if (pauses.length && next() < 0.4) { walked.push("answers on their way are asked after again"); for (const { ends } of pauses.splice(0)) ends(); await flush(); }
      else if (unheard.size && next() < (awaited ? 0.1 : 0.3)) { walked.push("the list hears of it"); for (const name of names) hear(name); }
      else if (awaited && !unheard.has(front!) && next() < 0.5) {
        const what = menuUp(find(front!)!) ? "goes to work" : pick(["asks for an approval", "asks for an approval", "shows a menu", "is replaced by another that takes its name"]);
        walked.push(`${front} ${what}`);
        agentDoes[what](front!);
      } else if (next() < (awaited ? 0.1 : 0.5)) {
        const what = pick([...Object.keys(personDoes), "types in Other…", "types in Other…", "sends Other…", "presses a button", "clicks in a terminal", ...(at.front && !at.drawer ? [] : ["opens the drawer, or closes it", "goes to a tab"])]);
        walked.push(`the person ${what}`);
        personDoes[what]();
        await flush(/clears/.test(what));
      } else happens();
      // Nothing the agents do, nor a card that comes or goes, nor an answer that is taken or goes in, puts the keyboard anywhere: at
      // most a field that goes loses it. But for the one thing, told above.
      const walk = walked.at(-1)!;
      if (!walk.startsWith("the person") && walk !== "the list is looked at") expect([before, null], why()).toContain(keyboard.activeElement);
      if (Object.values(terminals).includes(before!) && !walk.startsWith("the person")) expect(keyboard.activeElement, why()).toBe(before);
      await flush();
      draw();
      frame();

      // The sizes of the terminals: what a card takes, its terminal gives.
      const moves = /^the person (goes|jumps|opens|clicks|closes|presses)/.test(walked.at(-1)!);
      for (const name of names) {
        const open = !!find(name) && at.splits.some((tabs) => tabs.includes(name)), shown = open && at.shown.includes(name), old = was.get(name);
        if (!open) {
          expect(place(name), why()).toBeUndefined();
          // The terminal of a closed tab keeps its size (terminal.ts `parked`); one that ended has none.
          if (!find(name)) was.delete(name);
          continue;
        }
        const covered = menuUp(find(name)!), now = { shown, room: room(name), needs: shown && !covered ? needs(name) : old?.needs ?? "" };
        if (old && old.room !== now.room) {
          expect(shown && !covered, `${name} behind a tab or under an approval, ${why()}`).toBe(true);
          expect(now.needs === old.needs, `${name} for nothing, ${why()}`).toBe(false);
          if (old.shown) expect(moves, `${name} by a click, ${why()}`).toBe(false);
          saw("a terminal that came on screen and made room", !old.shown);
          saw("a terminal that changed size on screen", old.shown);
        }
        // On screen it takes what its card needs, no more and no less.
        if (shown && !covered && place(name)) expect(now.room, why()).toBe(roomOf(place(name)!.children[0]));
        saw("a question that came or went behind a tab", !shown && !!old && (place(name)?.children[0].hidden === false) !== !!shownAsk(find(name)) && !covered);
        saw("an approval over a card that keeps its room", shown && covered && now.room > 0);
        was.set(name, now);
      }

      const drafts = tab.drafts;
      saveDrafts();
      const written = [...disk.values()];
      saw("under the drawer, or with no conversation in front", at.drawer || front === null);
      for (const name of names) if (!onScreen().includes(name)) {
        // Out of sight: in no use, and without the keyboard.
        expect(card(name) && !at.drawer, why()).toBeFalsy();
        if (at.drawer) expect(place(name)?.children[0].seen ?? false, why()).toBe(false);
        expect(place(name)?.contains(keyboard.activeElement) && !at.shown.includes(name), why()).toBeFalsy();
      }
      for (const agent of onScreen().map((name) => find(name)!)) { const ask = shownAsk(agent), c = card(agent.name);
      if (menuUp(agent)) expect(c, why()).toBeUndefined();
      else if (ask) {
        last[agent.name] = ask.id;
        expect([part(c!, "ask-question").textContent, labels(c!)], why()).toEqual([ask.question, ask.options]);
        const answerable = askIdentity(agent) !== null;
        if (answerable) {
          const enabled = part(c!, "ask-options").children.every((b) => !b.disabled) && !field(c!).disabled;
          // Out of use only while an answer given here is on its way, or was taken.
          if (!enabled) expect([...calls, ...taken.values()].some(({ askId }) => askId === ask.id), why()).toBe(true);
          saw("a question with its buttons", enabled);
          saw("an answer on its way", !enabled);
        } else {
          saw("a question without buttons");
          expect(part(c!, "ask-options").hidden || part(c!, "ask-options").children.every((b) => b.disabled), why()).toBe(true);
        }
      } else if (c) {
        // Only what is left of a question: the answer just given here, or text typed for it.
        saw("text kept for a question that left", drafts.some((d) => d.of === agent.name));
      }
      saw("an approval or a menu over a draft", menuUp(agent) && drafts.some((d) => d.of === agent.name));
      saw("two questions side by side", onScreen().length === 2 && onScreen().every((name) => card(name)));
      }
      saw("a draft behind another tab", drafts.some((d) => d.of !== at.front));
      for (const [text, { name, ask: of, dropped }] of texts) {
        const sent = [...calls, ...taken.values()].filter((call) => call.text === text);
        const held = drafts.filter((d) => d.text === text);
        for (const call of sent) expect([call.name, call.askId], `${text}, ${why()}`).toEqual([name, of]);
        expect(held.map((d) => d.of), `${text}, ${why()}`).toEqual(held.length ? [name] : []);
        if (dropped) continue;
        // One that was given back is in no call any more: a notice has it.
        const going = sent.filter((call) => !cancelled.has(call.text));
        expect(going.length + held.length + told.filter((message) => message.includes(text)).length, `${text} is lost, ${why()}`).toBeGreaterThan(0);
        // Shifu can end at any moment: until its answer is taken, every text is written down for the next start.
        const accepted = going.some((call) => !calls.includes(call));
        if (!accepted) expect(written.some((line) => line.includes(text)), `${text} would be lost in a restart, ${why()}`).toBe(true);
        saw("a restart with an answer on its way", !accepted && going.length > 0);
        saw("a restart after an answer was given back", cancelled.has(text));
      }
    }
    for (const call of calls) call.take({ phase: "received", input: "" });
    for (const { take } of polls) take("received");
    await flush();
    for (const { over } of looks) over(false);
    await flush();
  };

  it("the buttons of a question on screen stand under its terminal, which changes size for nothing else, and no typed answer is lost or goes elsewhere", async () => {
    vi.stubGlobal("window", { setInterval() {} });
    keepDrafts({ get length() { return disk.size; }, key: (i) => [...disk.keys()][i] ?? null, getItem: (key) => disk.get(key) ?? null,
      setItem: (key, value) => void disk.set(key, value), removeItem: (key) => void disk.delete(key) });
    for (let seed = 1; seed <= 90; seed++) await walk(seed, 1000);
    // Each state was reached, and more than by chance.
    expect(Object.entries(reached).filter(([, times]) => times < 10)).toEqual([]);
    expect(Object.keys(reached)).toHaveLength(37);
  }, 60_000);
});
