import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const live = vi.hoisted(() => ({ agents: [] as import("./format").AgentView[] }));
vi.mock("./store", async (original) => ({ ...await original<typeof import("./store")>(), getAgents: () => live.agents }));
import { invoke } from "@tauri-apps/api/core";
import { AskReply, MAX_OPTIONS, askIdentity, visibleOptions } from "./askreply";
import { onError } from "./store";
import { type AgentView, shownAsk } from "./format";
import { setChinese } from "./i18n";
import { rowKey, taskStatus, waitingList, waitingSummary, type Task } from "./tasks";
import { recordWaitingOpened } from "./waitingseen";
import { buttonAnswerAt } from "./answered";
import { resetPresses } from "./onetap";

setChinese(false);
const ask = { id: "ask-you-1", question: "Merge PR 12?", options: ["Yes, merge", "Not yet"] };
const agent: AgentView = { name: "a", kind: "codex", cwd: "/w", dir_name: "w", branch: null, title: null,
  status: "needs_reply", status_since: 1, last_message: "I asked you about the merge.", exited: false,
  session_id: "s", pane_id: "%1", wait_id: "A", wait_kind: "turn_done", turn_done: true, ask };

/** Just enough of the DOM for the panel: elements with children, attributes, listeners and a click. */
class FakeElement {
  className = ""; title = ""; type = ""; placeholder = ""; value = "";
  hidden = false; disabled = false; isConnected = true;
  /** The row's empty place, once it has gone from under the pointer. */
  place: string | null = null;
  closest(selector: string) { return selector === this.place ? this : null; }
  dataset: Record<string, string> = {};
  private text = "";
  get textContent(): string { return this.text + this.children.map((child) => child.textContent).join(""); }
  set textContent(text: string) { this.replaceChildren(text); }
  readonly children: FakeElement[] = [];
  readonly attrs = new Map<string, string>();
  private readonly listeners = new Map<string, ((e: unknown) => void)[]>();
  readonly classList = {
    set: new Set<string>(),
    toggle(name: string, on: boolean) { if (on) this.set.add(name); else this.set.delete(name); },
    contains(name: string) { return this.set.has(name); },
  };
  constructor(readonly tagName: string) {}
  append(...nodes: FakeElement[]): void { this.children.push(...nodes); }
  /** Words come alone. */
  replaceChildren(...nodes: (FakeElement | string)[]): void {
    this.children.splice(0, this.children.length, ...nodes.filter((node) => typeof node !== "string"));
    this.text = nodes.filter((node) => typeof node === "string").join("");
  }
  setAttribute(k: string, v: string): void { this.attrs.set(k, v); }
  addEventListener(type: string, fn: (e: unknown) => void): void { this.listeners.set(type, [...this.listeners.get(type) ?? [], fn]); }
  fire(type: string, event: Record<string, unknown> = {}): void {
    for (const fn of this.listeners.get(type) ?? []) fn({ preventDefault() {}, stopPropagation() {}, ...event });
  }
  /** Only what the panel asks for: its buttons. */
  querySelectorAll(selector: string): FakeElement[] {
    const all = this.children.flatMap((c) => [c, ...c.querySelectorAll(selector)]);
    return all.filter((c) => c.tagName === selector.toUpperCase());
  }
  click(): void { if (!this.disabled) this.fire("click"); }
  blur(): void { (globalThis.document as unknown as { activeElement: unknown }).activeElement = null; }
  press(): void { this.fire("pointerdown"); }
}

const buttons = (panel: AskReply) => (panel.element as unknown as FakeElement).querySelectorAll("button");
const option = (panel: AskReply, label: string) => buttons(panel).find((b) => b.textContent === label)!;
const part = (panel: AskReply, cls: string) => (panel.element as unknown as FakeElement).children.find((c) => c.className === cls)!;
const status = (panel: AskReply) => part(panel, "ask-status").textContent;
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

/** At work: the backend then gives a row no pane and no wait. */
const atWork = { status: "running", pane_id: undefined, wait_id: undefined, wait_kind: undefined, turn_done: undefined } as Partial<AgentView>;
const asleep = { ...atWork, status: "exited", exited: true, asleep: true } as Partial<AgentView>;

describe("which questions get buttons", () => {
  it("one from Claude or Codex, by its conversation, session and id: the waits and turns it outlives are no part of it", () => {
    expect(JSON.parse(askIdentity(agent)!)).toEqual(["a", "s", "ask-you-1"]);
    for (const since of [{ kind: "claude" }, { wait_id: "B" }, { wait_id: undefined }, { pane_id: undefined }, { turn_done: false },
      { wait_kind: "turn_question" }, atWork, { ...atWork, status: "idle" }] as Partial<AgentView>[]) {
      expect(askIdentity({ ...agent, ...since }), JSON.stringify(since)).toBe(askIdentity(agent));
    }
    for (const other of [{ name: "b" }, { session_id: "s2" }, { ask: { ...ask, id: "ask-you-2" } }]) {
      expect(askIdentity({ ...agent, ...other }), JSON.stringify(other)).not.toBe(askIdentity(agent));
    }
  });

  it("no buttons for other kinds, an asleep conversation, or one without a session; the question still shows", () => {
    for (const extra of [{ kind: "kimi" }, { kind: "antigravity" }, asleep, { session_id: null }] as Partial<AgentView>[]) {
      expect([askIdentity({ ...agent, ...extra }), shownAsk({ ...agent, ...extra })], JSON.stringify(extra)).toEqual([null, ask]);
    }
  });

  // The states of the asking conversation that the backend sends a question in, and those that cover or end it
  // (docs/design/decision-queue.md, "When a question to the person ends").
  it("in every state of its conversation there is one row: the question, or only the approval or menu that is up", () => {
    const t: Task = { id: "t", project: "/w", name: "T", auto_name: false, created_at: 1, agents: ["a"] };
    const question = ["asked", "Merge PR 12?"];
    const states: [string, Partial<AgentView>, string[][], boolean][] = [
      ["waits, its turn over", {}, [question], true],
      ["works on another turn", atWork, [question], true],
      ["waits for an approval", { status: "needs_approval", wait_kind: "approval", waiting_for: "Bash：git push" }, [["needs_approval", "Run: git push"]], false],
      ["on a menu of its own", { wait_kind: "question_tool", waiting_for: "Which branch?" }, [["asked", "Which branch?"]], false],
      ["at work, a Codex question open", { ...atWork, wait_kind: "question_tool", pending_questions: ["Which branch?"], pending_question_ids: ["q"] }, [["asked", "Which branch?"]], false],
      ["a later turn has ended", { wait_id: "B", waiting_for: "All green.", last_message: "All green." }, [question], true],
      ["a later turn ended in front", { wait_id: "B", mark: "parked" }, [question], true],
      ["a later turn was stopped", { wait_id: "B", turn_done: false }, [question], true],
      ["reopened, starting", { ...atWork, status: "starting" }, [question], true],
      ["reopened, idle", { ...atWork, status: "idle" }, [question], true],
      ["asleep", asleep, [question], false],
      ["ended", { ...asleep, asleep: false }, [], false],
      ["at work, the question answered or taken back", { ...atWork, ask: null }, [], false],
    ];
    for (const [state, over, rows, answerable] of states) {
      const now = { ...agent, ...over };
      const listed = waitingList([t], [now]).map((w) => { const { status, line } = waitingSummary(w.agent); return [status, line]; });
      expect([listed, askIdentity(now) !== null], state).toEqual([rows, answerable]);
    }
    // Its own row in the sidebar says that it asks, and its task that it works.
    expect([rowKey({ ...agent, ...atWork }), taskStatus(t, [{ ...agent, ...atWork }])]).toEqual(["asked", "running"]);
  });

  it("shows at most four options and counts the rest", () => {
    const many = { ...ask, options: ["1", "2", "3", "4", "5", "6"] };
    expect(visibleOptions(many)).toEqual({ shown: ["1", "2", "3", "4"], more: 2 });
    expect(MAX_OPTIONS).toBe(4);
    expect(visibleOptions({ ...ask, options: [] })).toEqual({ shown: [], more: 0 });
  });

  it("a row on an ask is a question on the Waiting list: its line is the question, and it stays once opened", () => {
    const t: Task = { id: "t", project: "/w", name: "T", auto_name: false, created_at: 1, agents: ["a"] };
    expect(waitingSummary(agent).status).toBe("asked");
    expect(waitingSummary({ ...agent, ask: { ...ask, question: "Merge\n  PR 12?" } }).line).toBe("Merge PR 12?");
    // Opened: a finished turn that asks nothing leaves; one waiting on a question to the person stays, seen.
    const done = { ...agent, ask: null, last_message: "Done." };
    expect(waitingList([t], [done], recordWaitingOpened({}, done))).toEqual([]);
    expect(waitingList([t], [agent], recordWaitingOpened({}, agent)).map((w) => [w.agent.name, w.seen])).toEqual([["a", true]]);
    // Its own row says that it asks, however it was read: it is found there while such rows are hidden from the list.
    for (const a of [{ ...agent, mark: "parked" as const }, { ...agent, ...asleep }]) expect([rowKey(a), taskStatus(t, [a])]).toEqual(["asked", "asked"]);
    expect(rowKey({ ...agent, mark: "parked", ask: null, last_message: "Done.", waiting_for: null })).toBe("parked");
  });
});

describe("the panel", () => {
  beforeEach(() => {
    vi.stubGlobal("document", { createElement: (tag: string) => new FakeElement(tag.toUpperCase()), addEventListener() {} });
    live.agents = [agent];
    resetPresses();
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.mocked(invoke).mockReset();
  });

  it("draws one button per option with the label as its tooltip, the free-text field and Open", () => {
    const opened = vi.fn();
    const panel = new AskReply(opened);
    const long = "Merge it now, then tag the release and write the notes for everyone who reads them";
    live.agents = [{ ...agent, ask: { ...ask, options: [long, "2", "3", "4", "5"] } }];
    panel.update(live.agents[0]);
    expect(panel.element.hidden).toBe(false);
    expect(part(panel, "ask-question").textContent).toBe("Merge PR 12?");
    const opts = part(panel, "ask-options").children;
    expect(opts.filter((c) => c.tagName === "BUTTON").map((b) => b.textContent)).toEqual([long, "2", "3", "4"]);
    expect(opts[0].title).toBe(long);
    expect(opts.at(-1)!.textContent).toBe("+1 more");
    expect(part(panel, "ask-other").hidden).toBe(false);
    expect(panel.answering).toBe(true);
    option(panel, "Open").click();
    expect(opened).toHaveBeenCalledOnce();
    expect(invoke).not.toHaveBeenCalled();
  });

  it("a kind Shifu cannot answer shows the question and Open only", () => {
    const panel = new AskReply(() => {});
    live.agents = [{ ...agent, kind: "kimi" }];
    panel.update(live.agents[0]);
    expect(panel.element.hidden).toBe(false);
    expect(part(panel, "ask-options").hidden).toBe(true);
    expect(part(panel, "ask-other").hidden).toBe(true);
    expect(panel.answering).toBe(false);
    expect(option(panel, "Open").hidden).toBe(false);
  });

  it("a tap answers through answer_ask with the question and the wait it was pressed on, once", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => (cmd === "answer_ask" ? { phase: "queued", input: "answer-ask-you-1-1" } : "queued") as never);
    const panel = new AskReply(() => {});
    panel.update(agent);
    const yes = option(panel, "Yes, merge");
    yes.press();
    yes.click();
    expect(invoke).toHaveBeenCalledWith("answer_ask", { name: "a", askId: "ask-you-1", sessionId: "s", paneId: "%1", waitId: "A", text: "Yes, merge" });
    // Taken at once: a second tap sends nothing.
    option(panel, "Not yet").click();
    await flush();
    expect(vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "answer_ask")).toHaveLength(1);
    expect(status(panel)).toBe("Answer queued");
    // Claimed, the question leaves the list; its wait keeps the panel, with what happened, and no plain Reply.
    live.agents = [{ ...agent, ask: null }];
    panel.update(live.agents[0]);
    expect(panel.element.hidden).toBe(false);
    expect(panel.answering).toBe(true);
    expect(status(panel)).toBe("Answer queued");
    // The conversation went back to work: the panel goes.
    live.agents = [{ ...agent, ask: null, status: "running", wait_id: undefined }];
    panel.update(live.agents[0]);
    expect(panel.element.hidden).toBe(true);
  });

  it("ticks the option answered on its own question only: the turn's next question on the same wait is offered, not ticked", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => (cmd === "answer_ask" ? { phase: "queued", input: "answer-ask-you-1-1" } : "queued") as never);
    const panel = new AskReply(() => {});
    panel.update(agent);
    const ticked = () => buttons(panel).filter((b) => b.classList.contains("ask-chosen")).map((b) => b.textContent);
    option(panel, "Yes, merge").click();
    expect(ticked()).toEqual(["Yes, merge"]);
    await flush();
    // Claimed, the first question leaves; the same turn asks another on the same wait, with the same words offered.
    live.agents = [{ ...agent, ask: { ...ask, id: "ask-you-2", question: "Tag it too?" } }];
    panel.update(live.agents[0]);
    expect(ticked()).toEqual([]);
    expect([option(panel, "Yes, merge").disabled, status(panel)]).toEqual([false, ""]);

    // Claimed, the question leaves the list while its answer is on its way: its options stay, ticked.
    live.agents = [agent];
    const claimed = new AskReply(() => {});
    claimed.update(agent);
    option(claimed, "Not yet").click();
    await flush();
    live.agents = [{ ...agent, ask: null }];
    claimed.update(live.agents[0]);
    expect(buttons(claimed).filter((b) => b.classList.contains("ask-chosen")).map((b) => b.textContent)).toEqual(["Not yet"]);
  });

  it("the free-text answer is sent trimmed, as one line", async () => {
    vi.mocked(invoke).mockImplementation(async () => ({ phase: "queued", input: "answer-ask-you-1-1" }) as never);
    const panel = new AskReply(() => {});
    panel.update(agent);
    const form = part(panel, "ask-other");
    const [input] = form.children;
    input.value = "line\nbreak";
    input.fire("input");
    form.fire("submit");
    expect(invoke).not.toHaveBeenCalled();
    input.value = "  Merge after the release  ";
    input.fire("input");
    form.fire("submit");
    expect(vi.mocked(invoke).mock.calls[0][1]).toMatchObject({ askId: "ask-you-1", waitId: "A", text: "Merge after the release" });
  });

  it("a press whose question changed before the click sends nothing, and the row says so", () => {
    const panel = new AskReply(() => {});
    panel.update(agent);
    const yes = option(panel, "Yes, merge");
    yes.press();
    live.agents = [{ ...agent, ask: { ...ask, id: "ask-you-2" } }];
    panel.update(live.agents[0]);
    yes.click();
    expect(invoke).not.toHaveBeenCalled();
    expect(status(panel)).toMatch(/wait changed\. nothing was sent/i);
    // Typed for one question, sent on the next: nothing goes either.
    const form = part(panel, "ask-other");
    const [input] = form.children;
    input.value = "Later";
    input.fire("input");
    live.agents = [{ ...agent, ask: { ...ask, id: "ask-you-3" } }];
    panel.update(live.agents[0]);
    expect(input.value).toBe("");
  });

  it("a press and an answer half typed outlive a turn that begins or ends, and go to the wait the row then shows, or to none (#563)", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => (cmd === "answer_ask" ? { phase: "queued", input: "answer-1" } : "queued") as never);
    const list = (panel: AskReply, over: Partial<AgentView>) => { live.agents = [{ ...agent, ...over }]; panel.update(live.agents[0]); };
    const sent = () => vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "answer_ask").map(([, args]) => args);
    const answer = { name: "a", askId: "ask-you-1", sessionId: "s" };
    const pressed = new AskReply(() => {});
    pressed.update(agent);
    option(pressed, "Yes, merge").press();
    list(pressed, atWork);
    option(pressed, "Yes, merge").click();
    expect(sent()).toEqual([{ ...answer, paneId: "", waitId: "", text: "Yes, merge" }]);
    await flush();
    expect(status(pressed)).toBe("Answer queued");

    vi.mocked(invoke).mockClear();
    const typed = new AskReply(() => {});
    list(typed, {});
    const form = part(typed, "ask-other");
    const [input, send] = form.children;
    input.value = "After the release";
    input.fire("input");
    for (const over of [atWork, { wait_id: "B" }, atWork, { wait_id: "C" }] as Partial<AgentView>[]) {
      list(typed, over);
      expect([input.value, send.disabled, status(typed)]).toEqual(["After the release", false, ""]);
    }
    form.fire("submit");
    expect(sent()).toEqual([{ ...answer, paneId: "%1", waitId: "C", text: "After the release" }]);
  });

  it("an approval or a menu shows alone, and the keyboard leaves the field, empty or not; its text is back with the question, unsent", () => {
    const covers: Partial<AgentView>[] = [{ status: "needs_approval", wait_id: "P", wait_kind: "approval" }, { wait_id: "P", wait_kind: "question_tool" },
      { ...atWork, wait_kind: "question_tool", pending_questions: ["Which branch?"] }];
    for (const cover of covers) for (const text of ["", "After the release"]) {
      const label = JSON.stringify([cover, text]);
      const panel = new AskReply(() => {});
      live.agents = [agent];
      panel.update(agent);
      const form = part(panel, "ask-other");
      const [input, send] = form.children;
      input.value = text;
      input.fire("input");
      (document as unknown as { activeElement: unknown }).activeElement = input;
      live.agents = [{ ...agent, ...cover }];
      panel.update(live.agents[0]);
      expect([panel.element.hidden, document.activeElement, input.value, panel.draftHidden], label).toEqual([true, null, text, !!text]);
      form.fire("submit");
      option(panel, "Yes, merge").click();
      expect(invoke, label).not.toHaveBeenCalled();
      live.agents = [{ ...agent, ...atWork }];
      panel.update(live.agents[0]);
      expect([panel.element.hidden, input.value, send.disabled, status(panel), panel.draftHidden], label).toEqual([false, text, !text, "", false]);
    }
  });

  it("a question taken back while an approval covers it: the draft shows after the approval, and is not sent", () => {
    const panel = new AskReply(() => {});
    live.agents = [agent];
    panel.update(agent);
    const [input, send] = part(panel, "ask-other").children;
    input.value = "After the release";
    input.fire("input");
    const approval: AgentView = { ...agent, status: "needs_approval", wait_id: "P", wait_kind: "approval" };
    for (const [now, hidden] of [[approval, true], [{ ...approval, ask: null }, true], [{ ...agent, ...atWork, ask: null }, false]] as [AgentView, boolean][]) {
      live.agents = [now];
      panel.update(now);
      expect([panel.element.hidden, input.value, send.disabled]).toEqual([hidden, "After the release", true]);
    }
    expect(status(panel)).toBe("The conversation moved on. Your draft is kept and will not be sent.");
  });

  it("the next question of a conversation at work is offered, also when the first was not seen to leave", async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => (cmd === "answer_ask" ? { phase: "queued", input: "answer-1" } : "queued") as never);
    const panel = new AskReply(() => {});
    live.agents = [{ ...agent, ...atWork }];
    panel.update(live.agents[0]);
    option(panel, "Yes, merge").click();
    // A search hides the list, so the panel is not drawn: the first leaves, and a later turn, with no wait id either, asks
    // another before the answer's call returns.
    live.agents = [{ ...agent, ...atWork, ask: { ...ask, id: "ask-you-2" } }];
    await flush();
    expect([option(panel, "Yes, merge").disabled, status(panel)]).toEqual([false, ""]);
  });

  it("already answered, or stale at the backend: nothing sent, said on the row, and the question stays", async () => {
    vi.mocked(invoke).mockRejectedValueOnce("stale_wait");
    const panel = new AskReply(() => {});
    panel.update(agent);
    option(panel, "Yes, merge").click();
    await flush();
    expect(status(panel)).toMatch(/nothing was sent/i);
    expect(panel.element.hidden).toBe(false);
    expect(option(panel, "Yes, merge").disabled).toBe(false);
    vi.mocked(invoke).mockRejectedValueOnce("already_answered");
    option(panel, "Not yet").click();
    await flush();
    expect(status(panel)).toMatch(/already answered\. nothing was sent/i);
    expect(option(panel, "Yes, merge").disabled).toBe(true);
    expect(vi.mocked(invoke).mock.calls).toHaveLength(2);
  });

  it("Space held on a button and released on a new question sends nothing", () => {
    const panel = new AskReply(() => {});
    panel.update(agent);
    const yes = option(panel, "Yes, merge");
    yes.fire("keydown", { key: " " });
    live.agents = [{ ...agent, wait_id: "B", ask: { ...ask, id: "ask-you-2" } }];
    panel.update(live.agents[0]);
    yes.fire("keyup", { key: " " });
    // The keyboard's click has no click count.
    yes.fire("click", { detail: 0 });
    expect(invoke).not.toHaveBeenCalled();
    expect(status(panel)).toMatch(/nothing was sent/i);
  });

  it("an answer given elsewhere and then given back offers the buttons again", async () => {
    vi.mocked(invoke).mockRejectedValueOnce("already_answered");
    const panel = new AskReply(() => {});
    panel.update(agent);
    option(panel, "Yes, merge").click();
    await flush();
    expect(option(panel, "Not yet").disabled).toBe(true);
    live.agents = [{ ...agent, ask: null }];
    panel.update(live.agents[0]);
    live.agents = [agent];
    panel.update(agent);
    expect(option(panel, "Not yet").disabled).toBe(false);
    expect(status(panel)).toBe("");
  });

  it("what became of an answer is not said under the next question", async () => {
    let fail: (e: string) => void = () => {};
    vi.mocked(invoke).mockImplementationOnce(() => new Promise((_, reject) => { fail = reject; }) as never);
    const panel = new AskReply(() => {});
    panel.update(agent);
    option(panel, "Yes, merge").click();
    live.agents = [{ ...agent, wait_id: "B", ask: { ...ask, id: "ask-you-2" } }];
    panel.update(live.agents[0]);
    fail("already_answered");
    await flush();
    expect(status(panel)).not.toMatch(/already answered/i);
    expect(option(panel, "Yes, merge").disabled).toBe(false);
  });

  it("an Other answer outlives a pane that cannot be read or a Codex question, and goes to its own question after", () => {
    const panel = new AskReply(() => {});
    panel.update(agent);
    const form = part(panel, "ask-other");
    const [input, send] = form.children;
    input.value = "Merge after the release";
    input.fire("input");
    for (const gone of [{ exited: true }, { pending_questions: ["Which branch?"] }]) {
      live.agents = [{ ...agent, ...gone }];
      panel.update(live.agents[0]);
      expect([input.value, send.disabled, panel.draftOf, form.dataset.agent]).toEqual(["Merge after the release", true, "a", "a"]);
      expect(status(panel)).toMatch(/draft is kept/i);
      live.agents = [agent];
      panel.update(agent);
      expect([input.value, send.disabled, status(panel)]).toEqual(["Merge after the release", false, ""]);
    }
    input.value = "";
    input.fire("input");
    expect(panel.draftOf).toBeNull();
  });

  it("a field kept while its question is away stays bound to it, also emptied and typed in again", () => {
    const away = { ...agent, exited: true };
    const another = { ...agent, wait_id: "B", ask: { ...ask, id: "ask-you-2" } };
    for (const [first, back, left] of [["Yes", agent, "No, wait"], ["Yes", another, ""], ["", agent, "No, wait"], ["", another, ""]] as const) {
      const panel = new AskReply(() => {});
      live.agents = [agent];
      panel.update(agent);
      const [input, send] = part(panel, "ask-other").children;
      // Typed in, or only with the keyboard in it, when the question goes.
      (globalThis.document as unknown as { activeElement: unknown }).activeElement = input;
      const type = (text: string) => { input.value = text; input.fire("input"); };
      type(first);
      live.agents = [away];
      panel.update(away);
      type("");
      expect(status(panel)).toBe("");
      panel.update(away);
      type("No, wait");
      expect([send.disabled, panel.draftOf]).toEqual([true, "a"]);
      expect(status(panel)).toMatch(/draft is kept/i);
      live.agents = [back];
      panel.update(back);
      expect([input.value, send.disabled]).toEqual([left, left === ""]);
      input.blur();
    }
    expect(invoke).not.toHaveBeenCalled();
  });

  /** What is told where errors are, and whether it stays until closed. */
  const told: [string, boolean | undefined][] = [];
  onError((message, keep) => told.push([message, keep]));
  /** Types `text` in a new panel on `agent` and sends it; the call returns, and its poll says the outcome, when told. */
  const send = (text = "Later") => {
    told.length = 0;
    let [take, fail, outcome]: ((said: string) => void)[] = [];
    const call = new Promise((resolve, reject) => { take = (phase) => resolve({ phase, input: "answer-1" }); fail = reject; });
    vi.mocked(invoke).mockImplementation(((cmd: string) => cmd === "answer_ask" ? call
      : new Promise((resolve) => { outcome = resolve; })) as never);
    live.agents = [agent];
    const panel = new AskReply(() => {});
    panel.update(agent);
    const form = part(panel, "ask-other");
    const [input, button] = form.children;
    input.value = text;
    input.fire("input");
    form.fire("submit");
    const list = (over: Partial<AgentView>) => { live.agents = [{ ...agent, ...over }]; panel.update(live.agents[0]); };
    const held = () => [input.value, panel.draftOf, button.disabled];
    return { panel, form, input, list, held, take: (phase = "received") => { take(phase); return flush(); },
      fail: (e: string) => { fail(e); return flush(); }, outcome: (phase: string) => { outcome(phase); return flush(); } };
  };
  const working = { status: "running", wait_id: undefined, ask: null } as Partial<AgentView>;
  const another = { ask: { ...ask, id: "ask-you-2" } } as Partial<AgentView>;

  it("a sent answer is no draft, whichever comes first: the list or the call's return", async () => {
    for (const listFirst of [true, false]) {
      const { panel, form, input, take, list, held } = send();
      expect(held()).toEqual(["Later", null, true]);
      if (listFirst) {
        list(working);
        expect(held()).toEqual(["Later", null, true]);
        expect(input.disabled).toBe(true);
        expect(status(panel)).toMatch(/submitting/i);
        form.fire("submit");
      }
      await take();
      expect(held()).toEqual(["", null, true]);
      if (!listFirst) list(working);
      expect([panel.element.hidden, panel.draftOf, panel.isSending]).toEqual([true, null, false]);
      expect(vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "answer_ask")).toHaveLength(1);
      vi.mocked(invoke).mockClear();
    }
  });

  it("an answer that failed is a draft again with the reason, whichever comes first", async () => {
    for (const listFirst of [true, false]) {
      const { panel, input, fail, list, held } = send();
      if (listFirst) list(working);
      await fail("no route");
      if (!listFirst) {
        // Its question is still there: it can be sent again.
        expect(held()).toEqual(["Later", "a", false]);
        expect(status(panel)).toBe("The answer was not sent: no route");
        list(working);
      }
      expect(held()).toEqual(["Later", "a", true]);
      expect(status(panel)).toBe("The answer was not sent: no route Your draft is kept.");
      expect([panel.element.hidden, input.disabled]).toEqual([false, false]);
      // Typed on: the reason is of the text before.
      input.value = "Later, then";
      input.fire("input");
      expect(status(panel)).toMatch(/moved on/i);
      list({});
      expect(held()).toEqual(["Later, then", "a", false]);
    }
  });

  it("no second answer goes while one is on its way, also when its question goes and comes back meanwhile", async () => {
    const { panel, form, take, list, held } = send();
    for (const over of [{ ask: null }, {}, { exited: true }, {}]) {
      list(over);
      expect(held()).toEqual(["Later", null, true]);
      form.fire("submit");
      option(panel, "Yes, merge").click();
    }
    expect(vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "answer_ask")).toHaveLength(1);
    await take();
    expect(held()).toEqual(["", null, true]);
    // Taken only now: that the question was away before says nothing of this answer.
    expect(option(panel, "Yes, merge").disabled).toBe(true);
  });

  it("an answer taken and then cancelled never comes back into the field: a notice has it, once, whatever the panel shows by then", async () => {
    const lost = ["Your answer “Later” to “a” did not go in. Open the conversation to check.", true];
    type Sending = ReturnType<typeof send>;
    const byThen: Record<string, (s: Sending) => void> = {
      "still queued": () => {},
      "the question away": ({ list }) => list({ ask: null }),
      "asked again": ({ list }) => { list({ ask: null }); list({}); },
      "another question": ({ list }) => list(another),
      "another question, not drawn during a search": () => { live.agents = [{ ...agent, ...another }]; },
      "the conversation at work, its row gone": ({ list, panel }) => { list(working); (panel.element as unknown as FakeElement).isConnected = false; },
      "another conversation in the drawer": ({ panel }) => { live.agents = [agent, { ...agent, name: "b", ask: null }]; panel.update(live.agents[1]); },
      "the drawer closed": ({ panel }) => panel.update(null),
    };
    for (const [label, change] of Object.entries(byThen)) {
      const sending = send();
      const { panel, take, outcome, list, held } = sending;
      await take("queued");
      change(sending);
      expect(held(), label).toEqual(["", null, true]);
      await outcome("cancelled");
      expect(told, label).toEqual([lost]);
      expect(held().slice(0, 2), label).toEqual(["", null]);
      // Asked again: it is offered, with nothing in the field.
      (panel.element as unknown as FakeElement).isConnected = true;
      list({});
      expect([held(), option(panel, "Yes, merge").disabled], label).toEqual([["", null, true], false]);
      expect(told, label).toEqual([lost]);
    }
  });

  it("text left in Other when an option is pressed was not sent: a draft, until it is cleared", async () => {
    const { panel, input, take, list, held } = send("");
    const type = (text: string) => { input.value = text; input.fire("input"); };
    type("Later");
    option(panel, "Yes, merge").click();
    expect(held()).toEqual(["Later", "a", true]);
    await take();
    list(working);
    expect(held()).toEqual(["Later", "a", true]);
    expect(status(panel)).toMatch(/will not be sent/i);
    type("");
    expect(panel.draftOf).toBeNull();
    expect(vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "answer_ask").map(([, args]) => (args as { text: string }).text)).toEqual(["Yes, merge"]);
  });

  it("the words are quoted as they are, whatever they say, also when the call itself says cancelled", async () => {
    const { take, held } = send("workbench-only: {}");
    await take("cancelled");
    expect(told).toEqual([["Your answer “workbench-only: {}” to “a” did not go in. Open the conversation to check.", true]]);
    expect(held()).toEqual(["", null, true]);
  });

  it("an older typed answer that did not go in is told also when a later one was sent, and leaves that one alone", async () => {
    const { panel, form, input, take, outcome, list } = send();
    await take("queued");
    list({ ask: null });
    list({});
    // Its poll is still out when the next answer is taken.
    vi.mocked(invoke).mockImplementation(((cmd: string) => cmd === "answer_ask" ? Promise.resolve({ phase: "queued", input: "answer-2" })
      : new Promise(() => {})) as never);
    input.value = "Now";
    input.fire("input");
    form.fire("submit");
    await flush();
    await outcome("cancelled");
    expect(told).toEqual([["Your answer “Later” to “a” did not go in. Open the conversation to check.", true]]);
    expect([input.value, option(panel, "Yes, merge").disabled, status(panel)]).toEqual(["", true, "Answer queued"]);
    expect(buttonAnswerAt("a", "A")).toBeGreaterThan(0);
  });

  it("text whose field was taken before its call failed is told, not put under another question or in a row that is gone", async () => {
    const taken: Record<string, (s: ReturnType<typeof send>) => void> = {
      "another question": ({ list }) => list(another),
      "another question, then at work and its row gone": ({ list, panel }) => { list(another); list(working); (panel.element as unknown as FakeElement).isConnected = false; },
      "another question, not drawn during a search": () => { live.agents = [{ ...agent, ...another }]; },
      "another question, then its own again": ({ list }) => { list(another); list({}); },
      "the drawer closed": ({ panel }) => panel.update(null),
    };
    for (const [label, take] of Object.entries(taken)) {
      const sending = send();
      take(sending);
      await sending.fail("no route");
      expect(told, label).toEqual([["Your answer “Later” to “a” was not sent (no route). Open the conversation to check.", true]]);
      expect(sending.held(), label).toEqual(["", null, true]);
      expect(status(sending.panel), label).toBe("");
    }
  });

  /** What takes the field from the text in it, without the person's word. */
  const takes: Record<string, (s: ReturnType<typeof send>) => void> = {
    "another question": ({ list }) => list(another),
    "another question after some work": ({ list }) => { list(working); list({ ...another, wait_id: "B" }); },
    "another conversation in the drawer": ({ panel }) => { live.agents = [agent, { ...agent, name: "b" }]; panel.update(live.agents[1]); },
    "the drawer closed": ({ panel }) => panel.update(null),
    "the drawer closed after some work": ({ list, panel }) => { list(working); panel.update(null); },
    "the conversation gone": ({ panel }) => { live.agents = []; panel.update(undefined); },
    "the drawer's ×, an approval keeping it out of sight": ({ list, panel }) => {
      list({ status: "needs_approval", wait_id: "P", wait_kind: "approval" });
      panel.dropDraft();
      panel.update(null);
    },
  };

  it("text not sent, or refused, is quoted in a notice when the panel takes its field away, once", async () => {
    for (const refused of [false, true]) for (const [how, take] of Object.entries(takes)) {
      const label = `${refused ? "refused" : "a draft"}, ${how}`;
      const sending = send(refused ? "Later" : "");
      const { input, fail, list, held } = sending;
      if (refused) await fail("stale_wait");
      else { input.value = " Later "; input.fire("input"); }
      expect([held()[1], told], label).toEqual(["a", []]);
      take(sending);
      expect(told, label).toEqual([["Your draft “Later” for “a” was not sent.", true]]);
      expect(held(), label).toEqual(["", null, true]);
      list(another);
      list({});
      sending.panel.update(null);
      expect(told, label).toHaveLength(1);
    }
  });

  it("text the person dropped, or that was on its way and went in, gives no notice whatever takes its field", async () => {
    for (const [how, take] of Object.entries(takes)) {
      const dropped = send("");
      dropped.input.value = "Later";
      dropped.input.fire("input");
      dropped.panel.dropDraft();
      take(dropped);
      expect([told, dropped.held()], how).toEqual([[], ["", null, true]]);
      const delivered = send();
      // On its way it is no draft to drop: only its outcome tells.
      delivered.panel.dropDraft();
      expect(delivered.held()[0], how).toBe("Later");
      take(delivered);
      await delivered.take();
      delivered.list(another);
      delivered.panel.update(null);
      expect([told, delivered.held()], how).toEqual([[], ["", null, true]]);
    }
  });

  it("text refused because another answer won can be sent again once the question is asked again, also when that came first", async () => {
    for (const againFirst of [true, false]) {
      const { panel, fail, input, list, held } = send();
      const again = () => { list({ ask: null }); list({}); };
      if (againFirst) again();
      await fail("already_answered");
      if (!againFirst) again();
      expect([...held(), input.disabled], String(againFirst)).toEqual(["Later", "a", false, false]);
      expect(option(panel, "Yes, merge").disabled).toBe(false);
      expect(status(panel)).toMatch(/already answered\. nothing was sent/i);
      expect(told).toEqual([]);
    }
  });

  it("a question asked again on the same wait was not answered: the Answer drawer does not count it, before any poll says so", async () => {
    for (const typed of [true, false]) {
      const { panel, take, list } = typed ? send() : send("");
      if (!typed) option(panel, "Yes, merge").click();
      await take("queued");
      expect(buttonAnswerAt("a", "A"), String(typed)).toBeGreaterThan(0);
      list({ ask: null });
      list({});
      expect(buttonAnswerAt("a", "A"), String(typed)).toBe(-Infinity);
    }
  });

  it("a non-empty Other answer marks its conversation so it is not put to sleep", () => {
    const panel = new AskReply(() => {});
    panel.update(agent);
    const form = part(panel, "ask-other");
    const [input] = form.children;
    input.value = "Later";
    input.fire("input");
    expect(form.dataset.agent).toBe("a");
    input.value = "";
    input.fire("input");
    expect(form.dataset.agent).toBeUndefined();
  });

  it("the Other field loses the keyboard when the question changes, so typing on cannot answer the next one", () => {
    const panel = new AskReply(() => {});
    panel.update(agent);
    const [input] = part(panel, "ask-other").children;
    (document as unknown as { activeElement: unknown }).activeElement = input;
    input.value = "Do NOT ";
    input.fire("input");
    live.agents = [{ ...agent, wait_id: "B", ask: { ...ask, id: "ask-you-2" } }];
    panel.update(live.agents[0]);
    expect(input.value).toBe("");
    expect((document as unknown as { activeElement: unknown }).activeElement).toBeNull();
  });

  it("a draft in Other keeps its text and the keyboard when the conversation goes to work, and is not sent (#393)", () => {
    const panel = new AskReply(() => {});
    panel.update(agent);
    const form = part(panel, "ask-other");
    const [input, send] = form.children;
    (document as unknown as { activeElement: unknown }).activeElement = input;
    input.value = "Merge after";
    input.fire("input");
    // A report delivered to it: it works on, with no question shown.
    live.agents = [{ ...agent, status: "running", wait_id: undefined, ask: null }];
    panel.update(live.agents[0]);
    expect(input.value).toBe("Merge after");
    expect((document as unknown as { activeElement: unknown }).activeElement).toBe(input);
    expect(panel.element.hidden).toBe(false);
    expect(form.hidden).toBe(false);
    expect(input.disabled).toBe(false);
    expect(send.disabled).toBe(true);
    expect(status(panel)).toMatch(/draft is kept/i);
    form.fire("submit");
    expect(invoke).not.toHaveBeenCalled();
    // Typing on: still not sendable, still said.
    input.value = "Merge after the fix";
    input.fire("input");
    expect(send.disabled).toBe(true);
    expect(status(panel)).toMatch(/draft is kept/i);
    form.fire("submit");
    expect(invoke).not.toHaveBeenCalled();
  });

  it("a kept draft stays with its own conversation: another one shown, or none, does not get it (#393)", () => {
    const panel = new AskReply(() => {});
    panel.update(agent);
    const [input] = part(panel, "ask-other").children;
    (document as unknown as { activeElement: unknown }).activeElement = input;
    input.value = "Merge after";
    input.fire("input");
    live.agents = [{ ...agent, status: "running", wait_id: undefined, ask: null }, { ...agent, name: "b", status: "running", wait_id: undefined, ask: null }];
    panel.update(live.agents[0]);
    expect(input.value).toBe("Merge after");
    // The drawer now shows conversation b, which asks nothing.
    panel.update(live.agents[1]);
    expect(input.value).toBe("");
    expect(panel.element.hidden).toBe(true);
    // And a drawer that closed shows nothing either.
    panel.update(live.agents[0]);
    panel.update(null);
    expect(panel.element.hidden).toBe(true);
  });

  it("an answer that failed once its row had left the list is told as an error, not on the row", async () => {
    const errors: string[] = [];
    onError((text) => errors.push(String(text)));
    vi.mocked(invoke).mockRejectedValue("stale_wait");
    const panel = new AskReply(() => {});
    panel.update(agent);
    option(panel, "Yes, merge").click();
    await flush();
    expect(status(panel)).toMatch(/Nothing was sent/);
    expect(errors).toEqual([]);
    // Read, and hidden from the list once the pointer has left (sidebar.ts); while the pointer is there its place is kept.
    for (const left of [{ isConnected: false }, { isConnected: true, place: ".gone" }]) {
      panel.update(agent);
      option(panel, "Yes, merge").click();
      Object.assign(panel.element, left);
      await flush();
      expect(errors.splice(0).join()).toMatch(/Your answer to “a” was not sent/);
      Object.assign(panel.element, { isConnected: true, place: null });
    }
  });

  it("an answer by button counts for the Answer drawer, and one that did not go in is taken back (#393)", async () => {
    const panel = new AskReply(() => {});
    panel.update(agent);
    vi.mocked(invoke).mockResolvedValueOnce({ phase: "queued", input: "answer-1" } as never);
    option(panel, "Yes, merge").click();
    expect(buttonAnswerAt("a", "A")).toBeGreaterThan(-Infinity);
    expect(buttonAnswerAt("a", "B")).toBe(-Infinity);
    await flush();
    expect(buttonAnswerAt("a", "A")).toBeGreaterThan(-Infinity);
    const refused = new AskReply(() => {});
    live.agents = [{ ...agent, wait_id: "R" }];
    refused.update(live.agents[0]);
    vi.mocked(invoke).mockRejectedValueOnce("stale_wait");
    option(refused, "Yes, merge").click();
    await flush();
    expect(buttonAnswerAt("a", "R")).toBe(-Infinity);
  });

  it("an older answer's outcome does not undo a newer answer from the same panel", async () => {
    vi.useFakeTimers();
    try {
      let n = 0;
      vi.mocked(invoke).mockImplementation(async (cmd, args) => {
        if (cmd === "answer_ask") return { phase: "queued", input: `answer-ask-you-1-${++n}` } as never;
        return ((args as { input: string }).input.endsWith("-1") ? "cancelled" : "queued") as never;
      });
      const panel = new AskReply(() => {});
      panel.update(agent);
      option(panel, "Yes, merge").click();
      await vi.advanceTimersByTimeAsync(10001);
      // The first was cancelled: answered again, the second is queued.
      option(panel, "Not yet").click();
      await vi.advanceTimersByTimeAsync(0);
      expect(status(panel)).toBe("Answer queued");
      // The first one's poll has stopped; a stray result for it changes nothing.
      await vi.advanceTimersByTimeAsync(20001);
      expect(option(panel, "Yes, merge").disabled).toBe(true);
      expect(status(panel)).toBe("Answer queued");
    } finally {
      vi.useRealTimers();
    }
  });

  it("an answer has the panel from its press on: an older one that is cancelled or fails meanwhile does not free the question, nor its mark for the drawer", async () => {
    // Each answer's call and poll are settled by hand, in the order they were made.
    const calls: { take: (v: unknown) => void; fail: (e: unknown) => void }[] = [];
    const polls: ((phase: string) => void)[] = [];
    const press = (panel: AskReply, how: string) => {
      const [input] = part(panel, "ask-other").children;
      if (how === "option") return option(panel, "Yes, merge").click();
      input.value = how;
      input.fire("input");
      part(panel, "ask-other").fire("submit");
    };
    for (const first of ["Later", "option"]) for (const second of ["Now", "option"]) for (const order of ["poll", "return", "failure"]) {
      const label = `${first}, ${second}, ${order}`;
      calls.length = polls.length = told.length = 0;
      vi.mocked(invoke).mockImplementation(((cmd: string) => new Promise((take, fail) => {
        if (cmd === "answer_ask") calls.push({ take, fail });
        else polls.push(take);
      })) as never);
      const list = (over: Partial<AgentView>) => { live.agents = [{ ...agent, ...over }]; panel.update(live.agents[0]); };
      const panel = new AskReply(() => {});
      list({});
      press(panel, first);
      // Asked again: the first was taken and queued. Or the same turn's next question: the first's call is still out.
      if (order === "poll") calls[0].take({ phase: "queued", input: "answer-1" });
      await flush();
      list({ ask: null });
      list(order === "poll" ? {} : another);
      press(panel, second);
      expect(calls, label).toHaveLength(2);
      if (order === "poll") polls[0]("cancelled");
      else if (order === "return") calls[0].take({ phase: "cancelled", input: "answer-1" });
      else calls[0].fail("no route");
      await flush();
      expect([option(panel, "Yes, merge").disabled, status(panel)], label).toEqual([true, "Submitting answer"]);
      calls[1].take({ phase: "queued", input: "answer-2" });
      await flush();
      expect([option(panel, "Yes, merge").disabled, status(panel)], label).toEqual([true, "Answer queued"]);
      expect(buttonAnswerAt("a", "A"), label).toBeGreaterThan(0);
      // The older one is told all the same where main tells it, and always when it was typed.
      expect(told.map(([message]) => message), label).toEqual(first === "option" && order === "poll" ? [] : [expect.stringMatching(first === "option" ? /^Your answer to “a”/ : /^Your answer “Later” to “a”/)]);
    }
  });

  it("a delivery the guard cancels gives the buttons back", async () => {
    vi.useFakeTimers();
    try {
      vi.mocked(invoke).mockImplementation(async (cmd) => (cmd === "answer_ask" ? { phase: "queued", input: "answer-ask-you-1-1" } : "cancelled") as never);
      const panel = new AskReply(() => {});
      panel.update(agent);
      option(panel, "Yes, merge").click();
      await vi.advanceTimersByTimeAsync(10001);
      expect(invoke).toHaveBeenCalledWith("ask_answer_status", { name: "a", input: "answer-ask-you-1-1" });
      expect(status(panel)).toMatch(/can be answered again/i);
      expect(option(panel, "Yes, merge").disabled).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });
});
