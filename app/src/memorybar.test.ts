import { afterEach, describe, expect, it, vi } from "vitest";
import { resourcesGet } from "./api";
import type { Status } from "./format";
import { MemoryBar, type Resources } from "./memory";

/** The conversations the page knows, as `findAgent` answers; a test changes them to stand for a store update. */
const known: { name: string; label: null; title: null; status: Status; exited: boolean; rev: number; session_id: string; turn_done: boolean }[] = [];

vi.mock("./api", () => ({ resourcesGet: vi.fn(), agentCloseIdle: vi.fn() }));
vi.mock("./store", () => ({
  findAgent: (name: string) => known.find((a) => a.name === name),
  getTasks: () => [],
  reportError: (e: unknown) => {
    throw e;
  },
}));

const GB = 1024 ** 3;
const res = (over: Partial<Resources> = {}): Resources => ({
  agents: [{ name: "a", bytes: GB, processes: 2, cpu: 0, resumable: true }],
  shifu: { app: 1, web: 1, tmux: 1, cpu: 0 },
  strays: [],
  host_total: 24 * GB,
  host_used_percent: 70,
  pressure: 1,
  swap_used: 0,
  swap_total: 0,
  warn: false,
  ...over,
});
const waiting = (name: string) => ({ name, label: null, title: null, status: "needs_reply" as Status, exited: false, rev: 7, session_id: `s-${name}`, turn_done: true });

/** The bar's DOM boundary; the tests exercise its real rendering and click handlers. */
class Element {
  className = "";
  id = "";
  textContent = "";
  title = "";
  hidden = false;
  disabled = false;
  tabIndex = -1;
  innerHTML = "";
  children: Element[] = [];
  attributes = new Map<string, string>();
  listeners = new Map<string, (event: unknown) => void>();
  append(...children: Element[]): void { this.children.push(...children); }
  replaceChildren(...children: Element[]): void {
    const dom = document as unknown as { activeElement: Element | null };
    if (this.children.some((c) => c.contains(dom.activeElement))) dom.activeElement = null;
    this.children = children;
  }
  contains(node: unknown): boolean { return node === this || this.children.some((c) => c.contains(node)); }
  focus(): void { (document as unknown as { activeElement: Element | null }).activeElement = this; }
  setAttribute(name: string, value: string): void { this.attributes.set(name, value); }
  addEventListener(name: string, handler: (event: unknown) => void): void { this.listeners.set(name, handler); }
  click(): void { this.listeners.get("click")!({ stopPropagation: () => {} }); }
  find(className: string): Element[] {
    return [...(this.className.split(" ").includes(className) ? [this] : []), ...this.children.flatMap((c) => c.find(className))];
  }
  text(): string { return this.textContent + this.children.map((c) => c.text()).join(""); }
}

/** A bar with its list open, after its first fetch; `tick` is the 5-second poll firing once. */
async function openBar(answers: Resources[]) {
  const dom = { activeElement: null as Element | null, hidden: false, createElement: () => new Element(), addEventListener: () => {} };
  const polls: (() => void)[] = [];
  vi.stubGlobal("document", dom);
  vi.stubGlobal("window", { addEventListener: () => {}, setInterval: (poll: () => void) => polls.push(poll) });
  vi.mocked(resourcesGet).mockImplementation(async () => answers.shift() ?? res());
  const settle = () => new Promise((done) => setTimeout(done));
  const bar = new MemoryBar({ focusAgent: () => {}, openAgent: () => {}, notify: () => {}, visibleAgents: () => [] });
  await settle();
  bar.unfold();
  const tick = async () => {
    polls.forEach((poll) => poll());
    await settle();
  };
  return { root: bar.element as unknown as Element, dom, tick };
}

/** A bar under a clock the test moves (#524): the window shown or hidden, the list folded or unfolded. Counts the
 *  backend calls its page makes from the moment the scene is set. */
function timedBar() {
  vi.useFakeTimers();
  const visibility: (() => void)[] = [];
  const dom = {
    activeElement: null as Element | null,
    hidden: false,
    createElement: () => new Element(),
    addEventListener: (type: string, f: () => void) => { if (type === "visibilitychange") visibility.push(f); },
  };
  vi.stubGlobal("document", dom);
  vi.stubGlobal("window", { addEventListener: () => {}, setInterval: (f: () => void, ms: number) => setInterval(f, ms) });
  vi.mocked(resourcesGet).mockReset().mockImplementation(async () => res());
  const bar = new MemoryBar({ focusAgent: () => {}, openAgent: () => {}, notify: () => {}, visibleAgents: () => [] });
  return {
    root: bar.element as unknown as Element,
    hide(hidden: boolean) { dom.hidden = hidden; visibility.forEach((f) => f()); },
    /** The backend calls made from `scene` on (the bar's first fetch is not counted) for `ms`: full scans
     *  (`resources_get`). */
    async calls(ms: number, scene: () => void = () => {}) {
      vi.mocked(resourcesGet).mockClear();
      scene();
      await vi.advanceTimersByTimeAsync(ms);
      return { scans: vi.mocked(resourcesGet).mock.calls.length };
    },
  };
}

describe("memory bar's backend calls a minute", () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
  });

  it("scans every 5 s while the window is shown, folded or unfolded, and once a minute while hidden", async () => {
    const folded = timedBar();
    expect(await folded.calls(60_000)).toEqual({ scans: 12 });
    const unfolded = timedBar();
    expect(await unfolded.calls(60_000, () => unfolded.root.find("membar-line")[0].click())).toEqual({ scans: 12 });
    const hidden = timedBar();
    expect(await hidden.calls(60_000, () => hidden.hide(true))).toEqual({ scans: 1 });
  });
});

describe("memory bar", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    known.length = 0;
  });

  it("offers no empty confirmation when the candidates are gone by the time of the click", async () => {
    known.push(waiting("a"));
    const { root } = await openBar([res()]);
    const ask = root.find("membar-free-ask");
    expect(ask.map((b) => b.textContent)).toEqual(["关掉 1 个在等回复的对话，约省 1.0 GB"]);
    // The person replied to it meanwhile; the bar has not rendered since.
    known[0] = { ...known[0], status: "running", turn_done: false };
    ask[0].click();
    expect(root.find("membar-free-names")).toEqual([]);
    expect(root.find("primary").map((b) => b.textContent)).toEqual([]);
    expect(root.text()).not.toContain("关掉这 0 个");
  });

  it("keeps the confirmation being read, and its focus, through the background poll", async () => {
    known.push(waiting("a"));
    const { root, dom, tick } = await openBar([res(), res({ host_used_percent: 81 })]);
    root.find("membar-free-ask")[0].click();
    const confirm = root.find("primary")[0];
    expect(confirm.textContent).toBe("关掉这 1 个");
    confirm.focus();
    await tick();
    // The figures on the line moved on; the confirmation is the same buttons, still focused.
    expect(root.find("membar-host")[0].textContent).toBe("本机 81%");
    expect(root.find("primary")[0]).toBe(confirm);
    expect(dom.activeElement).toBe(confirm);
    // Cancel puts the list back under the poll.
    root.find("btn")[0].click();
    expect(root.find("primary")).toEqual([]);
    expect(root.find("membar-free-ask")).toHaveLength(1);
  });
});
