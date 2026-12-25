import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AgentView } from "./format";
import { loadHideRead } from "./hideread";
import { currentlyNeeding, nextNotices } from "./notify";
import { addPickedFolder, attentionCount, dismissWaitingFor, dropPickedFolder, findAgent, getAgents, getPickedFolders, getPinnedTasks, getWaitingList, initPinnedTasks, initSeen, initUnreadHold, initWaitingOpened, markRead, markUnread, onSeenChange, onWaitingOpenedChange, receiveAgents, setActiveAgent, setAgents, setCovered, setHideRead, setTaskFile, setTaskPinned, setWindowFocused, subscribe, windowRestored } from "./store";
import { nextWaiting } from "./tasks";
import type { WaitingSeen } from "./waitingseen";

const agent = (name: string): AgentView => ({
  name, kind: "codex", cwd: "/w", dir_name: "w", branch: null, title: name, status: "needs_reply",
  status_since: 100, last_message: "改好了。", waiting_for: null,
} as AgentView);

describe("which conversation counts as seen", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    initSeen({});
    initWaitingOpened({});
    setWindowFocused(true);
    setActiveAgent(null);
    setTaskFile({ current: null, tasks: [{ id: "career", project: "/w", name: "Career", auto_name: false, created_at: 1, agents: ["a", "b"] }] });
    setAgents([agent("a"), agent("b")]);
  });
  afterEach(() => vi.useRealTimers());

  it("records a finished turn left in front as opened; a question there, while they are still in it, only once the person opens it, and not its same-second replacement", () => {
    // The switch off: a question that was opened stays listed, as a seen row.
    setHideRead(false);
    let kept: WaitingSeen = {};
    onWaitingOpenedChange((next) => { kept = next; });
    const turn = { ...agent("a"), wait_id: "A", wait_kind: "turn_done" as const, session_id: "s" };
    setAgents([turn]);
    setActiveAgent("a");
    vi.advanceTimersByTime(5000);
    const finished = kept.a.keys;
    expect(finished).toHaveLength(1);
    const seen = () => getWaitingList().map((w) => !!w.seen);
    const question = { ...turn, wait_id: "B", wait_kind: "turn_question" as const, last_message: "Which branch?" };
    setAgents([question]);
    vi.advanceTimersByTime(5000);
    expect([kept.a.keys, seen()]).toEqual([finished, [false]]);
    dismissWaitingFor("a");
    expect(seen()).toEqual([true]);
    setAgents([{ ...question, wait_id: "C" }]);
    vi.advanceTimersByTime(5000);
    expect(seen()).toEqual([false]);
  });

  it("a panel passed through while another opens keeps its 在等你 row", () => {
    // Opening 'a' restores the task's layout, whose front panel was 'b', then brings 'a' forward (Eddie 11-22).
    setActiveAgent("b");
    setActiveAgent("a");
    vi.advanceTimersByTime(5000);
    expect(getWaitingList().map((w) => w.agent.name)).toEqual(["b"]);
  });

  it("a panel left in front is seen", () => {
    setActiveAgent("b");
    vi.advanceTimersByTime(5000);
    expect(getWaitingList()).toEqual([]);
  });

  it("a question that takes the place of a reply they read is new, and so is a turn that fails after it", () => {
    // As the hook records them, with no work seen in between: each a wait with an ID and a time of its own.
    const waits = (n: number, over: Partial<AgentView>) => setAgents([{ ...agent("b"), wait_id: `w-${n}`, status_since: 100 + n, ...over }]);
    waits(1, { wait_kind: "turn_done" });
    setActiveAgent("b");
    vi.advanceTimersByTime(5000);
    expect(getWaitingList()).toEqual([]);
    setWindowFocused(false);
    let notified = currentlyNeeding(getAgents());
    const comes = (n: number, over: Partial<AgentView>) => {
      waits(n, over);
      const next = nextNotices(notified, getAgents(), false);
      notified = next.notified;
      return [getWaitingList().length, next.notices.map((notice) => notice.body)];
    };
    expect(comes(2, { wait_kind: "question_tool", waiting_for: "Which region?" })).toEqual([1, ["Which region?"]]);
    setWindowFocused(true);
    vi.advanceTimersByTime(5000);
    setWindowFocused(false);
    expect(findAgent("b")?.mark).toBe("parked");
    expect(comes(3, { wait_kind: "turn_done", last_message: "API Error: overloaded" })).toEqual([1, ["API Error: overloaded"]]);
  });

  it("标为未读 brings a seen reply back, and it stays unread while it is still in front", () => {
    setActiveAgent("b");
    vi.advanceTimersByTime(5000);
    expect(findAgent("b")?.mark).toBe("parked");
    markUnread("b");
    vi.advanceTimersByTime(5000);
    expect(findAgent("b")?.mark).toBe("new");
    expect(getWaitingList().map((w) => w.agent.name)).toContain("b");
    // Opened again, in front all the while, it is read as usual: "Mark as Unread" is offered again (marks.ts).
    dismissWaitingFor("b");
    expect(findAgent("b")?.mark).toBe("parked");
    markUnread("b");
    // Looking at it again after switching away reads it as usual.
    setActiveAgent("a");
    setActiveAgent("b");
    vi.advanceTimersByTime(5000);
    expect(findAgent("b")?.mark).toBe("parked");
  });
});

describe("Mark all read", () => {
  const waits = (name: string, wait_id: string, over: Partial<AgentView> = {}): AgentView => ({ ...agent(name), kind: "claude", session_id: `s-${name}`, wait_id, wait_kind: "turn_done", ...over } as AgentView);
  const listed = () => getWaitingList().map((w) => w.agent.wait_id);

  it("puts the finished turns it was shown away as their opening would, and tells everything that shows them once", () => {
    vi.useFakeTimers();
    let stop = () => {};
    try {
      setWindowFocused(true);
      setCovered(false);
      // Whatever a test before this one had in front is forgotten.
      setActiveAgent(null);
      dismissWaitingFor("nobody");
      initSeen({});
      initWaitingOpened({});
      setHideRead(true);
      setTaskFile({ current: null, tasks: [{ id: "t", project: "/w", name: "T", auto_name: false, created_at: 1, agents: ["a", "b", "c", "d", "e", "f"] }] });
      const question = waits("d", "D", { wait_kind: "turn_question", last_message: "Which branch?" });
      const rest = [question, waits("e", "E", { status: "needs_approval", wait_kind: "approval", waiting_for: "Bash：git push" })];
      setAgents([waits("a", "A"), waits("b", "B"), waits("c", "C"), ...rest]);
      // The question is in front and read, which alone does not put it away (#583).
      setActiveAgent("d");
      vi.advanceTimersByTime(5000);
      const shown = getWaitingList().map((w) => w.agent).filter((a) => a.wait_kind === "turn_done");
      expect(shown.map((a) => a.wait_id)).toEqual(["A", "B", "C"]);
      // Between the press and what it does, one goes on to another turn and a new one ends.
      setAgents([waits("a", "A"), waits("b", "B2", { status_since: 200 }), waits("c", "C"), ...rest, waits("f", "F", { status_since: 201 })]);
      const told: unknown[] = [];
      let saved: WaitingSeen = {};
      stop = subscribe(() => told.push([listed(), attentionCount()]));
      onWaitingOpenedChange((next) => { saved = next; });
      const looked: string[][] = [];
      onSeenChange((next) => looked.push(Object.keys(next)));
      markRead(shown);
      expect(told).toEqual([[["E", "D", "B2", "F"], 4]]);
      expect(Object.entries(saved).map(([name, { keys }]) => [name, keys])).toEqual([["a", ["needs_reply:wait:A"]], ["b", ["needs_reply:wait:B"]], ["c", ["needs_reply:wait:C"]]]);
      // Nor do they count as new anywhere else; what was said since does.
      expect(looked).toEqual([["d", "a", "b", "c"]]);
      expect(["a", "b", "c", "f"].map((name) => findAgent(name)?.mark)).toEqual(["parked", "new", "parked", "new"]);
      markRead(shown);
      expect(told).toHaveLength(1);
      // A click records the same for its row. It also means that the person goes on, which lets the question they read go.
      const { a } = saved;
      dismissWaitingFor("a");
      expect([saved.a === a, listed()]).toEqual([true, ["E", "B2", "F"]]);
    } finally {
      stop();
      setActiveAgent(null);
      dismissWaitingFor("nobody");
      vi.useRealTimers();
    }
  });

  it("brings back no Codex question that was read before, asked while its conversation worked and still open as it finished", () => {
    initSeen({});
    initWaitingOpened({});
    setHideRead(true);
    setWindowFocused(true);
    setCovered(false);
    setActiveAgent(null);
    setTaskFile({ current: null, tasks: [{ id: "t", project: "/w", name: "T", auto_name: false, created_at: 1, agents: ["a"] }] });
    const asks = { kind: "codex", pending_questions: ["Which branch?", "Which tag?"], pending_question_ids: ["q:0", "q:1"] } as const;
    const works = waits("a", "A", { status: "running", wait_id: null, wait_kind: null, ...asks } as unknown as Partial<AgentView>);
    setAgents([works]);
    dismissWaitingFor("a");
    expect(listed()).toEqual([]);
    setAgents([waits("a", "A", { ...asks, status_since: 200 } as unknown as Partial<AgentView>)]);
    const finished = getWaitingList().map((w) => w.agent);
    expect(finished.map((a) => [a.wait_id, a.pending_questions])).toEqual([["A", []]]);
    markRead(finished);
    expect([listed(), attentionCount()]).toEqual([[], 0]);
    // One that is asked later is new all the same.
    setAgents([waits("a", "A", { ...asks, pending_questions: ["Which tag?", "Now?"], pending_question_ids: ["q:1", "q:2"], status_since: 200 } as unknown as Partial<AgentView>)]);
    expect(getWaitingList().map((w) => w.agent.pending_questions)).toEqual([["Now?"]]);
  });

  it("ends the mark set by hand on the conversation in front, as a click on its row does", () => {
    vi.useFakeTimers();
    const saved: (string | null)[] = [];
    try {
      initUnreadHold(null, (name) => saved.push(name));
      windowRestored();
      setWindowFocused(true);
      setActiveAgent("a");
      setAgents([waits("a", "A")]);
      vi.advanceTimersByTime(5000);
      expect(listed()).toEqual([]);
      markUnread("a");
      expect(listed()).toEqual(["A"]);
      const shown = getWaitingList().map((w) => w.agent);
      // Another turn took the place of the one that was listed as the button was pressed: that one stays, and the mark.
      setAgents([waits("a", "A1", { status_since: 200 })]);
      markRead(shown);
      expect([saved, listed()]).toEqual([["a"], ["A1"]]);
      markRead(getWaitingList().map((w) => w.agent));
      // Also after a restart: what it says next is read in front of the person again.
      expect(saved).toEqual(["a", null]);
      setAgents([waits("a", "A2", { status_since: 300 })]);
      expect(listed()).toEqual([]);
    } finally {
      initUnreadHold(null, () => {});
      windowRestored();
      setActiveAgent(null);
      vi.useRealTimers();
    }
  });
});

describe("a question the person has seen leaves once they open another conversation themselves", () => {
  const NAMES = ["a", "b", "c", "d"];
  const working = (name: string, over: Partial<AgentView> = {}): AgentView => ({ ...agent(name), kind: "claude", session_id: `s-${name}`, status: "running", last_message: null, ...over } as AgentView);
  const asking = (name: string, wait_id = `q-${name}`, over: Partial<AgentView> = {}) =>
    working(name, { status: "needs_reply", wait_id, wait_kind: "turn_question", last_message: "Which branch?", ...over });
  /** A question asked with `shifu ask --you`: open while its conversation works, and through its next turns. */
  const ask = { id: "ask-1", question: "Merge?", options: [], at: 1 } as unknown as AgentView["ask"];
  const ended = { ask, status: "needs_reply", wait_id: "f", wait_kind: "turn_done", last_message: "Done." } as const;
  /** The whole list, `changed` in place of the conversations of the same name. */
  const now = (...changed: AgentView[]) => setAgents(NAMES.map((name) => changed.find((a) => a.name === name) ?? findAgent(name) ?? working(name)));
  const listed = () => getWaitingList().map((w) => w.agent.name);
  const pass = (ms: number) => vi.advanceTimersByTime(ms);
  /** The person opens `name`, in each order the window tells the store (main.ts): a tab or a row of the task on screen, the
   *  drawer, and a row of another task, whose restored layout has `d` in front for a moment. */
  const opens = {
    tab: (name: string) => { setActiveAgent(name); dismissWaitingFor(name); },
    drawer: (name: string) => { dismissWaitingFor(name); setActiveAgent(name); },
    task: (name: string) => { setActiveAgent(null); pass(200); setActiveAgent("d"); pass(200); setActiveAgent(name); dismissWaitingFor(name); },
  };
  const each = Object.entries(opens);

  beforeEach(() => {
    vi.useFakeTimers();
    vi.stubGlobal("localStorage", { getItem: () => null });
    setWindowFocused(true);
    setCovered(false);
    setActiveAgent(null);
    // Whatever a test before this one had in front is forgotten.
    dismissWaitingFor("nobody");
    initSeen({});
    initWaitingOpened({});
    setTaskFile({ current: null, tasks: [{ id: "t", project: "/w", name: "T", auto_name: false, created_at: 1, agents: NAMES }] });
    setAgents([]);
    // Nothing is stored: as the switch is for everyone who never touched it.
    loadHideRead();
    opens.tab("a");
    now();
    pass(5000);
  });
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });

  it.each(each)("it stays while they are in its conversation, and leaves the list and the badge as they open another one (%s)", (_, open) => {
    now(asking("a"));
    pass(60_000);
    now(asking("a"));
    expect([listed(), attentionCount()]).toEqual([["a"], 1]);
    open("b");
    expect([listed(), attentionCount()]).toEqual([[], 0]);
    // Its next question is a new one.
    now(asking("a", "next"));
    expect(listed()).toEqual(["a"]);
  });

  it("one marked unread where they were is so again after a restart, until they go elsewhere and come back", () => {
    const kept: (string | null)[] = [];
    now(asking("b"));
    initUnreadHold("b", (name) => kept.push(name));
    // The window puts its task back, with another tab in front on the way.
    setActiveAgent("c");
    pass(200);
    setActiveAgent("b");
    windowRestored();
    pass(60_000);
    expect(kept).toEqual([]);
    opens.tab("c");
    expect([listed(), kept]).toEqual([["b"], [null]]);
    opens.tab("b");
    pass(60_000);
    opens.tab("c");
    expect(listed()).toEqual([]);
  });

  it("a Not now that ended while the Mac slept is back within 15 seconds after it wakes", () => {
    now(asking("b", "q-b", { snoozed_until: Date.now() / 1000 + 3600 }));
    pass(60_000);
    const told: string[][] = [];
    const stop = subscribe(() => told.push(listed()));
    // Timers stand still while it sleeps, and the clock goes on.
    vi.setSystemTime(Date.now() + 2 * 3600_000);
    pass(15_000);
    stop();
    expect(told.at(-1)).toEqual(["b"]);
  });

  it.each(each)("it stays when it came too late to be seen before they left, however long the next one takes to open (%s)", (_, open) => {
    pass(60_000);
    now(asking("a"));
    pass(1499);
    // The Mac's clock set an hour forward is no time before their eyes.
    vi.setSystemTime(Date.now() + 3600_000);
    open("b");
    pass(60_000);
    open("c");
    expect(listed()).toEqual(["a"]);
  });

  it.each(each)("it stays when it came while the window was in the background, and they come back straight into another one (%s)", (_, open) => {
    setWindowFocused(false);
    now(asking("a"));
    pass(60_000);
    setWindowFocused(true);
    open("b");
    expect(listed()).toEqual(["a"]);
  });

  it.each(each.flatMap(([way, open]) => [
    [way, "under a page that stays over it", open, (on: boolean) => setCovered(on)],
    [way, "as the window goes to the background", open, (on: boolean) => setWindowFocused(!on)],
  ] as const))("one they open where they cannot see it is still listed, and leaves once it was in front of them and they went on (%s, %s)", (_way, _where, open, hide) => {
    now(asking("b"), asking("c"));
    hide(true);
    open("b");
    pass(5000);
    open("c");
    pass(5000);
    expect([listed().sort(), attentionCount()]).toEqual([["b", "c"], 2]);
    hide(false);
    pass(1500);
    expect(listed().sort()).toEqual(["b", "c"]);
    open("a");
    expect(listed()).toEqual(["b"]);
  });

  it.each(each)("it leaves when they had seen it before the window went to the background (%s)", (_, open) => {
    now(asking("a"));
    pass(1500);
    setWindowFocused(false);
    pass(60_000);
    expect(listed()).toEqual(["a"]);
    setWindowFocused(true);
    open("b");
    expect(listed()).toEqual([]);
  });

  it.each([
    ["an agent opened or moved a tab", () => setActiveAgent("b")],
    ["its conversation's tab closed, with none left in front", () => setActiveAgent(null)],
    ["a layout came back", () => { setActiveAgent(null); setActiveAgent("b"); }],
    ["the list was read again", () => now(asking("a"))],
  ])("it stays when the move was not theirs: %s", (_, move) => {
    now(asking("a"));
    pass(5000);
    move();
    pass(5000);
    expect(listed()).toEqual(["a"]);
    // They have seen it: it leaves with the next conversation they open.
    opens.tab("c");
    expect(listed()).toEqual([]);
  });

  it.each(each)("it stays when they marked it as unread (%s)", (_, open) => {
    now(asking("a"));
    pass(5000);
    markUnread("a");
    pass(5000);
    open("b");
    expect(listed()).toEqual(["a"]);
    open("c");
    expect(listed()).toEqual(["a"]);
  });

  it.each([["a question", asking("a")], ["a finished turn", working("a", { ...ended, ask: null })]])("marked as unread in front, it stays when they mark another one too: %s", (_, view) => {
    now(view, asking("d"));
    pass(5000);
    markUnread("a");
    markUnread("d");
    pass(5000);
    opens.tab("b");
    expect(listed().sort()).toEqual(["a", "d"]);
  });

  it("it stays when they marked it as unread once the view had moved on without them", () => {
    now(asking("a"));
    pass(5000);
    setActiveAgent("d");
    markUnread("a");
    opens.tab("b");
    expect(listed()).toEqual(["a"]);
  });

  it.each(each)("put aside with Not now, it is back at its time (%s)", (_, open) => {
    now(asking("a"));
    pass(5000);
    now(asking("a", "q-a", { snoozed_until: Date.now() / 1000 + 3600 }));
    pass(5000);
    open("b");
    expect(listed()).toEqual([]);
    pass(3600_000);
    expect(listed()).toEqual(["a"]);
  });

  it.each(each)("it stays when it came up under a page that covers the conversation; one seen before that leaves (%s)", (_, open) => {
    now(asking("a", "seen"));
    pass(1500);
    setCovered(true);
    pass(60_000);
    setCovered(false);
    open("b");
    expect(listed()).toEqual([]);
    open("a");
    setCovered(true);
    now(asking("a", "under it"));
    pass(60_000);
    setCovered(false);
    open("b");
    expect(listed()).toEqual(["a"]);
  });

  it.each(each)("an approval stays until it is answered, and a finished turn leaves by being in front, as before (%s)", (_, open) => {
    now(working("a", { status: "needs_approval", wait_id: "p", waiting_for: "Bash：git push" }));
    pass(5000);
    open("b");
    now(working("b", { status: "needs_reply", wait_id: "f", wait_kind: "turn_done", last_message: "Done." }));
    expect(listed()).toEqual(["a", "b"]);
    pass(5000);
    expect(listed()).toEqual(["a"]);
    open("c");
    expect(listed()).toEqual(["a"]);
  });

  it("a question the conversation asks while it works leaves too; what its turn ended with while they were away does not", () => {
    now(working("a", { ask }), working("b", { kind: "codex", pending_questions: ["Which one?"], pending_question_ids: ["call:0"] }));
    pass(1500);
    setWindowFocused(false);
    now(working("a", ended));
    setWindowFocused(true);
    opens.tab("b");
    expect(getWaitingList().map((w) => [w.agent.name, !!w.agent.ask_seen])).toEqual([["a", true]]);
    now(working("b", { kind: "codex", pending_questions: ["And this?"], pending_question_ids: ["call:1"] }));
    pass(1500);
    opens.tab("a");
    expect(listed()).toEqual([]);
  });

  it.each(each)("no row stays for what a turn ended with in front of them just before they left, under a question they had read (%s)", (_, open) => {
    now(asking("a", "q", { ask }));
    pass(1500);
    now(working("a", ended));
    pass(1000);
    open("b");
    expect(listed()).toEqual([]);
  });

  it("nor does a row that left come back for it as they open yet another one", () => {
    now(working("a", { ask }));
    pass(1500);
    opens.drawer("b");
    now(working("a", ended));
    expect(listed()).toEqual(["a"]);
    // The drawer closes behind a page.
    setCovered(true);
    setActiveAgent("a");
    pass(1500);
    expect(listed()).toEqual([]);
    opens.tab("c");
    expect(listed()).toEqual([]);
  });

  it("what a turn ended with as they left is not taken for read with the question above it, where the view is settling again", () => {
    now(working("a", { ask }), asking("c", "q-c", { snoozed_until: Date.now() / 1000 + 3 }));
    // A wait put aside is back, in another conversation.
    pass(3100);
    now(working("a", ended));
    pass(100);
    opens.tab("b");
    expect(getWaitingList().map((w) => [w.agent.name, !!w.agent.ask_seen])).toEqual([["a", true], ["c", false]]);
  });

  it("of two, one that came as they left stays", () => {
    now(asking("a"));
    pass(5000);
    now(asking("a", "newer"));
    pass(1000);
    opens.tab("b");
    expect(getWaitingList().map((w) => w.agent.wait_id)).toEqual(["newer"]);
  });

  it("with the switch off nothing changes: it stays, not seen, so ⌘J still goes there first", () => {
    setHideRead(false);
    now(asking("a"), asking("c", "q-c", { status_since: 200 }));
    pass(5000);
    opens.tab("c");
    opens.tab("b");
    expect(getWaitingList().map((w) => [w.agent.name, !!w.seen])).toEqual([["a", false], ["c", true]]);
    expect(nextWaiting(getWaitingList(), "b")?.agent.name).toBe("a");
  });

  /** The rule by itself, with nothing of the store: what still waits for a person who looks at one conversation at a time. All
   *  times are in ms. */
  class Rule {
    /** What each conversation waits for, and until when it is put aside. */
    readonly waits = new Map<string, { id: string; kind: "question" | "approval" | "turn"; aside: number }>();
    /** What it asked while it worked (`shifu ask --you`): that stays open through its next turns. */
    readonly asks = new Map<string, string>();
    /** The waits that are over for the person, though nobody answered them. */
    private readonly over = new Set<string>();
    front: string | null = null;
    focused = true;
    covered = false;
    private held: string | null = null;
    private clock = 0;
    /** The questions before their eyes and how long they have been there; the last that were there for 1.5 seconds. */
    private look = { ids: "", ms: 0 };
    private saw = "";
    /** How long this conversation has been in front in this window: what a finished turn goes by, as before. */
    private view = 0;
    /** Questions that left because the person had moved on. */
    movedOn = 0;

    aside = (name: string) => (this.waits.get(name)?.aside ?? 0) > this.clock;
    private of = (name: string) => this.saw.startsWith(`${name}:`);
    /** What a conversation shows that it asks: nothing under an approval. */
    private questions(name: string): string[] {
      const wait = this.waits.get(name);
      return wait?.kind === "approval" ? [] : [this.asks.get(name) ?? "", wait?.kind === "question" ? wait.id : ""].filter(Boolean);
    }
    private follow(): void {
      const name = this.front !== null && this.focused && this.front !== this.held && !this.aside(this.front) ? this.front : "";
      const ids = this.covered ? "" : this.questions(name).join();
      if (ids !== this.look.ids) this.look = { ids, ms: 0 };
      if (ids && this.look.ms >= 1500) this.saw = ids;
      const wait = this.waits.get(name);
      if (wait?.kind === "turn" && this.view >= 1500) this.over.add(wait.id);
    }
    passes(ms: number): void {
      for (; ms > 0; ms -= 10) {
        this.look.ms += 10;
        this.view += 10;
        this.follow();
        this.clock += 10;
        // The view settles again when what was put aside is back.
        if ([...this.waits.values()].some((w) => w.aside === this.clock)) this.view = this.look.ms = 0;
        this.follow();
      }
    }
    set(change: Partial<Pick<Rule, "front" | "focused" | "covered">>): void {
      if (change.front !== undefined && change.front !== this.front) [this.held, this.view] = [null, 0];
      if (change.focused && !this.focused) this.view = 0;
      Object.assign(this, change);
      this.follow();
    }
    opened(name: string): void {
      if (this.saw && !this.of(name)) {
        const before = this.listed().length;
        this.saw.split(",").forEach((id) => this.over.add(id));
        this.movedOn += before - this.listed().length;
      }
      this.saw = "";
      if (this.focused && !this.covered && !this.aside(name)) {
        if (this.held === name) this.held = null;
        [this.waits.get(name)?.id ?? "", ...this.questions(name)].forEach((id) => this.over.add(id));
      }
      this.follow();
    }
    /** Marked unread, or put aside for so long. */
    again(name: string, aside?: number): void {
      const wait = this.waits.get(name);
      [wait?.id ?? "", ...(aside ? this.questions(name) : [this.asks.get(name) ?? ""])].forEach((id) => this.over.delete(id));
      if (aside) wait!.aside = this.clock + aside;
      else if (name === this.front) this.held = name;
      if (this.of(name)) this.saw = "";
      this.follow();
    }
    arrives(name: string, id: string, kind: "question" | "approval" | "turn"): void {
      this.waits.set(name, { id, kind, aside: 0 });
      this.follow();
    }
    asked(name: string, id: string): void {
      this.waits.delete(name);
      this.asks.set(name, id);
      this.follow();
    }
    answered(name: string, what: "waits" | "asks"): void {
      this[what].delete(name);
      this.follow();
    }
    /** What is in front as the view goes on from it, for the walk's count. */
    leaves(): string {
      const name = this.front ?? "";
      if (!this.waits.has(name) && !this.asks.has(name)) return "nothing";
      if (this.aside(name)) return "put aside";
      if (name === this.held) return "marked unread";
      if (!this.questions(name).length) return this.waits.get(name)!.kind;
      return !this.focused ? "question, window away" : this.covered ? "question, covered" : this.look.ms < 1500 ? "question, too short" : "question, seen";
    }
    /** The conversations that still wait for the person. */
    listed = () => NAMES.filter((name) => !this.aside(name) && (this.waits.get(name)?.kind === "approval"
      || [this.waits.get(name)?.id, this.asks.get(name)].some((id) => id && !this.over.has(id))));
  }

  it("holds whatever happens in whatever order: no question they have seen is listed once they moved on, and none they have not is missing", () => {
    let movedOn = 0;
    let unseen = 0;
    const reached: Record<string, number> = {};
    for (let seed = 1; seed <= 40; seed++) {
      let state = seed;
      /** A whole number below `n` (mulberry32). */
      const below = (n: number): number => {
        state = (state + 0x6d2b79f5) | 0;
        let t = Math.imul(state ^ (state >>> 15), 1 | state);
        t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
        return Math.floor((((t ^ (t >>> 14)) >>> 0) / 2 ** 32) * n);
      };
      const one = <T,>(of: readonly T[]): T => of[below(of.length)];
      setActiveAgent(null);
      dismissWaitingFor("nobody");
      initSeen({});
      initWaitingOpened({});
      setWindowFocused(true);
      setCovered(false);
      setAgents([]);
      pass(3000);
      now();
      const rule = new Rule();
      const steps: string[] = [];
      let turn = 0;
      const count = (who: string) => { const state = `${who}: ${rule.leaves()}`; reached[state] = (reached[state] ?? 0) + 1; };
      const wait = (ms: number) => { pass(ms); rule.passes(ms); };
      const front = (name: string | null) => { setActiveAgent(name); rule.set({ front: name }); };
      const opened = (name: string) => { dismissWaitingFor(name); rule.opened(name); };
      const cover = (covered: boolean) => { setCovered(covered); rule.set({ covered }); };
      /** The conversation as the backend sends it now, with what it asked that is still open. */
      const shows = (name: string, view: AgentView) => now({ ...view, ask: rule.asks.has(name) ? { id: rule.asks.get(name)!, question: "Merge?", options: [], at: 1 } : null } as AgentView);
      const act: Record<string, () => string | void> = {
        "time passes": () => { const ms = one([100, 500, 1400, 1500, 1600, 4000, 8000]); wait(ms); return `${ms} ms`; },
        "a wait comes up": () => {
          const [name, kind] = [one([rule.front ?? "a", one(NAMES)]), one(["question", "question", "question", "approval", "turn"] as const)];
          const id = `${name}:${++turn}`;
          rule.arrives(name, id, kind);
          shows(name, asking(name, id, { status_since: 1000 + turn, ...(kind === "turn" ? { wait_kind: "turn_done", last_message: "Done." }
            : kind === "approval" ? { status: "needs_approval", wait_kind: undefined, waiting_for: "Bash：git push" } : {}) }));
          return `${kind} ${id}`;
        },
        "it asks and works on": () => {
          const name = one([rule.front ?? "a", one(NAMES)]);
          rule.asked(name, `${name}:ask-${++turn}`);
          shows(name, working(name, { status_since: 1000 + turn }));
          return `${name}:ask-${turn}`;
        },
        "it is answered": () => { const name = one(NAMES); rule.answered(name, "waits"); shows(name, working(name, { status_since: 1000 + ++turn })); return name; },
        "what it asked is answered": () => { const name = one(NAMES); rule.answered(name, "asks"); shows(name, findAgent(name)!); return name; },
        "the person opens": () => {
          const name = one(NAMES);
          const other = one(NAMES);
          const way = one(["tab", "drawer", "drawer over another", "other task"]);
          count("the person");
          // The page that covers the conversations goes as one is opened (Progress), or stays over it (a guide).
          if (rule.covered && below(2)) cover(false);
          if ((rule.covered || !rule.focused) && rule.listed().includes(name)) unseen++;
          if (way === "other task") { front(null); wait(100 * below(20)); front(other); wait(100 * below(20)); }
          if (way === "drawer over another") front(other);
          if (way.startsWith("drawer")) opened(name);
          front(name);
          if (!way.startsWith("drawer")) opened(name);
          return `${name} (${way}${rule.covered ? ", under a page" : ""}${rule.focused ? "" : ", window away"})`;
        },
        "an agent brings forward": () => { const name = one([...NAMES, null]); count("an agent"); front(name); return String(name); },
        "the window comes and goes": () => { const focused = !rule.focused; setWindowFocused(focused); rule.set({ focused }); return focused ? "in front" : "away"; },
        "a page covers it, or goes": () => { cover(!rule.covered); return String(rule.covered); },
        "marked unread": () => {
          const name = one(NAMES);
          if (!(rule.waits.has(name) || rule.asks.has(name)) || rule.aside(name)) return;
          rule.again(name);
          markUnread(name);
          return name;
        },
        "Not now": () => {
          const name = one(NAMES);
          if (!rule.listed().includes(name) || !rule.waits.has(name)) return;
          // One at a time, and never two ends 1.5 seconds apart: then a finished turn goes by which timer runs first.
          if (NAMES.some(rule.aside)) return;
          // A finished turn that was seen under an open question does not come back once that is answered.
          if (rule.asks.has(name) && rule.waits.get(name)!.kind === "turn") return;
          const ms = one([2000, 4000, 20_000]);
          // The store wakes 50 ms after the time; the list is never compared in between.
          rule.again(name, ms - 10);
          now({ ...findAgent(name)!, snoozed_until: (Date.now() + ms - 60) / 1000 });
          return `${name} for ${ms} ms`;
        },
        "the list is read again": () => now(),
      };
      const weights = { "time passes": 9, "a wait comes up": 6, "the person opens": 6, "Not now": 2 } as Record<string, number>;
      const deck = Object.keys(act).flatMap((name) => Array<string>(weights[name] ?? 1).fill(name));
      for (let step = 0; step < 500; step++) {
        // The window is away, or covered, for a few steps at a time.
        const back = !rule.focused ? "the window comes and goes" : rule.covered ? "a page covers it, or goes" : null;
        const name = back && below(3) === 0 ? back : one(deck);
        steps.push(`${name}: ${act[name]() ?? "-"}`);
        const list = listed();
        const should = rule.listed();
        expect({ seenButListed: list.filter((name) => !should.includes(name)), unseenButMissing: should.filter((name) => !list.includes(name)) },
          `seed ${seed}, after\n  ${steps.slice(-12).join("\n  ")}`).toEqual({ seenButListed: [], unseenButMissing: [] });
      }
      movedOn += rule.movedOn;
    }
    // The walk does reach what it is for: whoever moves the view on, from each of these, and more than a few times.
    expect(movedOn).toBeGreaterThan(200);
    expect(unseen).toBeGreaterThan(50);
    const states = ["nothing", "approval", "turn", "marked unread", "put aside", "question, seen", "question, too short", "question, covered", "question, window away"];
    expect(Object.keys(reached).sort()).toEqual(["an agent", "the person"].flatMap((who) => states.map((state) => `${who}: ${state}`)).sort());
    expect(Math.min(...Object.values(reached)), JSON.stringify(reached)).toBeGreaterThan(5);
  });
});

describe("pinned tasks", () => {
  it("pin and unpin a task, telling whoever saves them", () => {
    const saved: string[][] = [];
    initPinnedTasks(["old"], (ids) => saved.push(ids));
    setTaskPinned("career", true);
    expect([...getPinnedTasks()].sort()).toEqual(["career", "old"]);
    setTaskPinned("old", false);
    expect([...getPinnedTasks()]).toEqual(["career"]);
    expect(saved).toEqual([["old", "career"], ["career"]]);
  });
});

describe("folders picked for a new task", () => {
  it("are kept newest first until a task is made in them, and each change redraws", () => {
    const redraw = vi.fn();
    const stop = subscribe(redraw);
    addPickedFolder("/w/one");
    addPickedFolder("/w/two");
    addPickedFolder("/w/one");
    expect(getPickedFolders()).toEqual(["/w/one", "/w/two"]);
    dropPickedFolder("/w/one");
    dropPickedFolder("/w/never-picked");
    expect(getPickedFolders()).toEqual(["/w/two"]);
    expect(redraw).toHaveBeenCalledTimes(4);
    stop();
    dropPickedFolder("/w/two");
  });
});

describe("agent lists arriving out of order (#317)", () => {
  it("drops a list read before the one already shown, whichever way each came", () => {
    // Module state: this suite's numbers start above anything applied before.
    expect(receiveAgents({ seq: 1001, agents: [agent("a")] })).toBe(true);
    // A watcher event with the conversation that just started...
    expect(receiveAgents({ seq: 1003, agents: [agent("a"), agent("new")] })).toBe(true);
    // ...then the reply of a list command that was read before it.
    expect(receiveAgents({ seq: 1002, agents: [agent("a")] })).toBe(false);
    expect(findAgent("new")).toBeDefined();
    expect(receiveAgents({ seq: 1003, agents: [agent("a")] })).toBe(false);
    expect(receiveAgents({ seq: 1004, agents: [agent("a")] })).toBe(true);
    expect(findAgent("new")).toBeUndefined();
  });

  it("takes lists without a number in the order they arrive", () => {
    expect(receiveAgents({ seq: null, agents: [agent("x")] })).toBe(true);
    expect(findAgent("x")).toBeDefined();
    expect(receiveAgents({ seq: null, agents: [] })).toBe(true);
    expect(findAgent("x")).toBeUndefined();
  });
});
