import { afterEach, describe, expect, it, vi } from "vitest";
import { agentCloseIdle, resourcesGet } from "./api";
import type { Status } from "./format";
import { MemoryBar, type Resources } from "./memory";
import { reportError } from "./store";

/** The conversations the page knows, as `findAgent` answers; a test changes them to stand for a store update. */
const known: { name: string; label: null; title: null; status: Status; exited: boolean; rev: number; session_id: string; turn_done: boolean; status_since?: number }[] = [];

vi.mock("./api", () => ({ resourcesGet: vi.fn(), agentCloseIdle: vi.fn() }));
vi.mock("./store", () => ({
  findAgent: (name: string) => known.find((a) => a.name === name),
  getTasks: () => [],
  reportError: vi.fn((e: unknown) => {
    throw e;
  }),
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
  const trimTerminals = vi.fn();
  const bar = new MemoryBar({ focusAgent: () => {}, openAgent: () => {}, notify: () => {}, visibleAgents: () => [], trimTerminals });
  await settle();
  bar.unfold();
  const tick = async (count = 1) => {
    for (let i = 0; i < count; i++) polls.forEach((poll) => poll());
    await settle();
  };
  return { root: bar.element as unknown as Element, dom, tick, trimTerminals };
}

describe("memory bar", () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    vi.mocked(agentCloseIdle).mockReset();
    vi.mocked(resourcesGet).mockReset();
    known.length = 0;
  });

  it("uses accepted pressure readings to trim terminal views without closing conversations", async () => {
    const { tick, trimTerminals } = await openBar([res(), res({ pressure: 2 }), res({ pressure: 4 }), res()]);
    expect(trimTerminals).not.toHaveBeenCalled();
    await tick();
    await tick();
    await tick();
    expect(trimTerminals.mock.calls).toEqual([[false], [true]]);
    expect(agentCloseIdle).not.toHaveBeenCalled();
  });

  it("keeps only one slow scan across an hour of timer ticks and resumes without a backlog", async () => {
    const { tick } = await openBar([]);
    let finish!: (r: Resources) => void;
    const scan = new Promise<Resources>((resolve) => { finish = resolve; });
    const get = vi.mocked(resourcesGet).mockClear().mockReturnValue(scan);
    await tick();
    await tick(720);
    expect(get).toHaveBeenCalledTimes(1);
    finish(res());
    await scan;
    await new Promise((done) => setTimeout(done));
    expect(get).toHaveBeenCalledTimes(1);
    await tick();
    expect(get).toHaveBeenCalledTimes(2);
  });

  it("reports a failed reading once and tries again at the next tick", async () => {
    const { tick } = await openBar([]);
    const failure = new Error("scan failed");
    vi.mocked(reportError).mockImplementationOnce(() => {});
    const get = vi.mocked(resourcesGet).mockClear().mockRejectedValueOnce(failure);
    await tick();
    expect(reportError).toHaveBeenCalledWith(failure);
    await tick();
    expect(get).toHaveBeenCalledTimes(2);
  });

  it("tries a refused sleep again an hour later, its record unchanged (#513)", async () => {
    // Waiting on a reply for ten hours, well past the four-hour setting.
    const start = 10 * 3600 * 1000;
    let clock = start;
    vi.spyOn(Date, "now").mockImplementation(() => clock);
    known.push({ ...waiting("a"), status_since: 0 });
    vi.mocked(agentCloseIdle).mockRejectedValue("a holds a computer-use approval that is still live; it was left running");
    const { tick } = await openBar([]);
    expect(vi.mocked(agentCloseIdle).mock.calls).toEqual([[{ name: "a", session_id: "s-a", rev: 7, sleep: true }]]);
    // The polls go on, each look for sleep a minute or more after the last: within the hour it is left alone.
    for (const minutes of [2, 30, 59]) {
      clock = start + minutes * 60_000;
      await tick();
    }
    expect(agentCloseIdle).toHaveBeenCalledTimes(1);
    // An hour after the refusal, with nothing in its record changed: what kept it awake may have ended.
    vi.mocked(agentCloseIdle).mockResolvedValue(undefined);
    clock = start + 61 * 60_000;
    await tick();
    expect(agentCloseIdle).toHaveBeenCalledTimes(2);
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
