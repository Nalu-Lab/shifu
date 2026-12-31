import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const live = vi.hoisted(() => ({ agents: [] as import("./format").AgentView[] }));
vi.mock("./store", async (original) => ({ ...await original<typeof import("./store")>(), getAgents: () => live.agents }));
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
/** Just enough of the DOM for the cards. Nothing here can take the keyboard: there is no `focus`. */
class FakeElement {
  className = ""; title = ""; type = ""; placeholder = ""; value = ""; disabled = false;
  dataset: Record<string, string> = {};
  parent: FakeElement | null = null;
  readonly children: FakeElement[] = [];
  private text = "";
  private gone = false;
  private readonly listeners = new Map<string, ((e: unknown) => void)[]>();
  readonly classList = { toggle() {}, contains: () => false };
  constructor(readonly tagName: string) {}
  get hidden(): boolean { return this.gone; }
  set hidden(on: boolean) { if (on !== this.gone) touched++; this.gone = on; }
  get textContent(): string { return this.text + this.children.map((child) => child.textContent).join(""); }
  set textContent(text: string) { if (text !== this.textContent) this.replaceChildren(text); }
  get isConnected(): boolean { return this === page || !!this.parent?.isConnected; }
  contains(node: FakeElement | null): boolean { return node === this || (!!node?.parent && this.contains(node.parent)); }
  closest(selector: string): FakeElement | null {
    return selector.split(", ").some((s) => s === this.tagName.toLowerCase() || s === `.${this.className}`) ? this : this.parent?.closest(selector) ?? null;
  }
  append(...nodes: FakeElement[]): void { for (const node of nodes) { node.parent = this; this.children.push(node); } }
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
  blur(): void { keyboard.activeElement = null; this.fire("blur"); }
}
const page = new FakeElement("BODY");
/** Where the keyboard is: the terminal, a card's field, or nowhere. */
const terminal = new FakeElement("TEXTAREA");
const keyboard = { activeElement: terminal as FakeElement | null };
let clock = 0;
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

/** The window: which tab is in front, whether the drawer lies over it, and the cards. */
function open(agents: AgentView[]) {
  live.agents = agents;
  const at = { front: agents[0].name as string | null, drawer: false };
  const find = (name: string) => live.agents.find((a) => a.name === name);
  const changed = vi.fn();
  const tab = new TabAsk({ front: () => at.drawer ? null : at.front, find, changed });
  const host = tab.element as unknown as FakeElement;
  page.append(host);
  const set = (name: string, over: Partial<AgentView>) => { live.agents = live.agents.map((a) => a.name === name ? { ...a, ...over } : a); tab.render(); };
  const press = (button: FakeElement, between: () => void = () => {}) => {
    if (!button.disabled) button.fire("pointerdown");
    between();
    if (!button.disabled && host.contains(button)) button.fire("click", { detail: 1 });
  };
  const type = (text: string) => { const input = field(host.children[0]); keyboard.activeElement = input; input.value = text; input.fire("input"); };
  tab.render();
  return { tab, host, at, find, changed, set, press, type, card: () => host.children[0] as FakeElement | undefined };
}

beforeEach(() => {
  vi.stubGlobal("document", { createElement: (tag: string) => new FakeElement(tag.toUpperCase()), addEventListener() {}, get activeElement() { return keyboard.activeElement; } });
  vi.stubGlobal("performance", { now: () => clock });
  resetPresses();
  page.children.length = told.length = notices.length = 0;
  inCards = () => [];
  keyboard.activeElement = terminal;
  clock += 10_000;
  vi.mocked(invoke).mockImplementation((() => new Promise(() => {})) as never);
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.mocked(invoke).mockReset();
});
const answers = () => vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "answer_ask").map(([, args]) => args as { name: string; askId: string; text: string });

describe("the question of the tab in front, under its terminal", () => {
  it("shows its buttons as soon as the list has it, read or not, keeps the keyboard where it is, and answers once however often it is pressed", () => {
    const { set, press, card, host } = open([conversation("a", "claude")]);
    expect(host.children).toEqual([]);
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
    const { card, host } = open([conversation("a", "claude", { ask: question(1) })]);
    const kept = (target: FakeElement) => { const preventDefault = vi.fn(); host.fire("mousedown", { target, preventDefault }); return preventDefault.mock.calls.length; };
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
    const { tab, at, host } = open([conversation("a", "claude", { ask: question(1) })]);
    for (const [front, drawer, shown] of [[null, false, 0], ["a", true, 0], ["a", false, 1]] as const) {
      Object.assign(at, { front, drawer });
      tab.render();
      expect(host.children.length, `${front}, ${drawer}`).toBe(shown);
    }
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

// While the conversation in front waits on a question, its buttons stand under its terminal until the question is answered,
// withdrawn or gone; showing them never takes the keyboard, never covers an approval or a menu of the agent's own, and no
// typed answer is lost or sent to another question or conversation.
describe("whatever the person and the agents do", () => {
  const reached: Record<string, number> = {};
  const saw = (state: string, when = true) => { reached[state] = (reached[state] ?? 0) + (when ? 1 : 0); };

  const walk = async (seed: number, steps: number) => {
    const next = seeded(seed);
    const pick = <T>(list: readonly T[]): T => list[Math.floor(next() * list.length)];
    resetPresses();
    page.children.length = told.length = notices.length = 0;
    keyboard.activeElement = terminal;
    let asks = 0, words = 0, waits = 0;
    const kinds: Record<string, string> = { a: "claude", b: "codex", c: "kimi" };
    const names = Object.keys(kinds);
    const { tab, at, find, set, press, type, card } = open(names.map((name) => conversation(name, kinds[name])));
    inCards = () => tab.drafts;
    /** The rows of Waiting for you, whose buttons answer the same questions. */
    const list = new FakeElement("DIV");
    page.append(list);
    const rows = Object.fromEntries(names.map((name) => [name, new AskReply(() => {}, false)]));
    for (const row of Object.values(rows)) list.append(row.element as unknown as FakeElement);
    /** Every text typed under a tab: whose question it was typed for, and whether the person cleared it. */
    const texts = new Map<string, { name: string; ask: string; dropped: boolean }>();
    /** The answers sent, whose call or delivery is not over, and which question took which. */
    type Call = { name: string; askId: string; text: string; take: (v: unknown) => void; fail: (e: unknown) => void };
    const calls: Call[] = [], polls: { call: Call; take: (phase: string) => void }[] = [];
    const taken = new Map<string, Call>();
    /** The texts among those that did not go in after all. */
    const cancelled = new Set<string>();
    /** The question a claimed answer took off the list, to be put back if its delivery is cancelled. */
    const claimed = new Map<string, AgentView["ask"]>();
    vi.mocked(invoke).mockImplementation(((cmd: string, args: { name: string; askId: string; text: string; input: string }) => new Promise((take, fail) => {
      if (cmd === "answer_ask") calls.push({ ...args, take, fail });
      else polls.push({ call: taken.get(args.input)!, take });
    })) as never);
    const walked: string[] = [];
    const why = () => `seed ${seed}, step ${walked.length}: ${walked.slice(-8).join("; ")}`;
    const shown = () => { const c = card(); return c && !c.hidden ? c : undefined; };
    const draw = () => { tab.render(); for (const name of names) rows[name].update(find(name)); };
    const becomes = (name: string, over: Partial<AgentView>) => { if (find(name)) set(name, over); draw(); };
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
      "asks for an approval": (name) => becomes(name, { ...idle(), status: "needs_approval", wait_kind: "approval" }),
      "shows a menu": (name) => becomes(name, { ...idle(), wait_kind: "question_tool" }),
      "falls asleep": (name) => becomes(name, { status: "exited", exited: true, asleep: true, wait_id: undefined, wait_kind: undefined }),
      "ends": (name) => {
        saw("a conversation ended with a draft", tab.drafts.some((d) => d.of === name));
        live.agents = live.agents.filter((a) => a.name !== name);
        draw();
      },
      "is started again": (name) => {
        if (!find(name)) live.agents = [...live.agents, conversation(name, kinds[name], { session_id: `s-${name}-${++waits}` })];
        draw();
      },
      "is listed again as it is": () => {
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
      "goes to a tab": () => { at.front = pick([...names, ...names, ...names, null]); keyboard.activeElement = terminal; draw(); },
      "opens the drawer, or closes it": () => { at.drawer = !at.drawer && next() < 0.3; keyboard.activeElement = terminal; draw(); },
      "clicks in the terminal": () => { const was = keyboard.activeElement; if (was !== terminal) { was?.blur(); keyboard.activeElement = terminal; } },
      "types in the terminal": () => {
        if (!at.front || at.drawer || !find(at.front) || menuUp(find(at.front)!)) return;
        saw("answered in the terminal", !!shownAsk(find(at.front)));
        becomes(at.front, { ask: null, status: "running", wait_id: undefined, wait_kind: undefined, pane_id: undefined });
      },
      "types in Other…": () => {
        const c = shown();
        if (!c || part(c, "ask-other").hidden || field(c).disabled) return;
        const text = `words ${++words}.`, before = field(c).value;
        if (texts.has(before)) texts.get(before)!.dropped = true;
        texts.set(text, { name: at.front!, ask: last[at.front!], dropped: false });
        type(text);
      },
      "clears Other…": () => {
        const c = shown();
        if (!c || part(c, "ask-other").hidden || field(c).disabled) return;
        const before = field(c).value;
        if (texts.has(before)) texts.get(before)!.dropped = true;
        type("");
        field(c).blur();
      },
      "sends Other…": () => {
        const c = shown();
        if (!c || part(c, "ask-other").hidden) return;
        const asking = shownAsk(find(at.front!))?.id, text = field(c).value;
        const sent = sends(() => { for (let i = 0; i < 2; i++) { field(c).fire("keydown", { key: "Enter" }); part(c, "ask-other").fire("submit"); } });
        saw("a typed answer was sent", sent.length > 0);
        saw("text kept for a question that left was not sent", !!text && !sent.length && asking === undefined);
        expect(sent.map(({ name, askId, text }) => [name, askId, text]), why()).toEqual(sent.length ? [[at.front, asking, text]] : []);
      },
      "presses a button": () => {
        const c = shown(), button = c && pick(part(c, "ask-options").children.filter((b) => b.tagName === "BUTTON"));
        if (!button || part(c, "ask-options").hidden) return;
        const asking = askIdentity(find(at.front!)), ready = !button.disabled, change = next() < 0.4;
        const sent = sends(() => {
          press(button, change ? happens : undefined);
          press(button);
        });
        const still = asking === askIdentity(find(at.front!));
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
      const [call] = calls.splice(Math.floor(next() * calls.length), 1), agent = find(call.name);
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
    const delivers = () => {
      const [{ call, take }] = polls.splice(Math.floor(next() * polls.length), 1), agent = find(call.name);
      const back = claimed.get(call.askId);
      if (next() < 0.4 && agent && !agent.ask && back) {
        saw("an answer was given back");
        becomes(call.name, { ask: back });
        cancelled.add(call.text);
        take("cancelled");
      } else take("received");
    };

    for (let step = 0; step < steps; step++) {
      clock += 1000;
      const before = keyboard.activeElement;
      if (calls.length && next() < 0.3) { walked.push("an answer is heard"); const then = settles(); await flush(); then?.(); }
      else if (polls.length && next() < 0.3) { walked.push("an answer is delivered"); delivers(); }
      else if (next() < 0.5) {
        const what = pick([...Object.keys(personDoes), "types in Other…", "types in Other…", "sends Other…", "presses a button", ...(at.front && !at.drawer ? [] : ["opens the drawer, or closes it", "goes to a tab"])]);
        walked.push(`the person ${what}`);
        personDoes[what]();
        await flush(/clears|clicks/.test(what));
      } else happens();
      // Nothing the agents do, nor a card that comes or goes, puts the keyboard anywhere: at most a field that goes loses it.
      if (!walked.at(-1)!.startsWith("the person")) expect([before, null], why()).toContain(keyboard.activeElement);
      if (before === terminal && !/Other…/.test(walked.at(-1)!)) expect(keyboard.activeElement, why()).toBe(terminal);
      await flush();
      draw();

      const agent = at.drawer || !at.front ? undefined : find(at.front), ask = shownAsk(agent), c = shown();
      const drafts = tab.drafts;
      saveDrafts();
      const written = [...disk.values()];
      saw("under the drawer, or with no conversation in front", !agent);
      if (!agent || menuUp(agent)) expect(c, why()).toBeUndefined();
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
      saw("an approval or a menu over a draft", !!agent && menuUp(agent) && drafts.some((d) => d.of === agent.name));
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
  };

  it("the buttons of the question in front stand under its terminal, and no typed answer is lost or goes elsewhere", async () => {
    vi.stubGlobal("window", { setInterval() {} });
    keepDrafts({ get length() { return disk.size; }, key: (i) => [...disk.keys()][i] ?? null, getItem: (key) => disk.get(key) ?? null,
      setItem: (key, value) => void disk.set(key, value), removeItem: (key) => void disk.delete(key) });
    for (let seed = 1; seed <= 20; seed++) await walk(seed, 1000);
    // Each state was reached, and more than by chance.
    expect(Object.entries(reached).filter(([, times]) => times < 10)).toEqual([]);
    expect(Object.keys(reached)).toHaveLength(20);
  }, 60_000);
});
