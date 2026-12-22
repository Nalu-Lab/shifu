import { afterEach, describe, expect, it, vi } from "vitest";
import { resourcesGet, resourcesHost } from "./api";
import type { Status } from "./format";
import { type HostFigures, MemoryBar, type Resources } from "./memory";

/** The conversations the page knows, as `findAgent` answers; a test changes them to stand for a store update. */
const known: { name: string; label: null; title: null; status: Status; exited: boolean; rev: number; session_id: string; turn_done: boolean }[] = [];

vi.mock("./api", () => ({ resourcesGet: vi.fn(), resourcesHost: vi.fn(), agentCloseIdle: vi.fn() }));
/** Errors the bar reported; unless a test collects them, a reported error fails it. */
let reported: unknown[] | null = null;
vi.mock("./store", () => ({
  findAgent: (name: string) => known.find((a) => a.name === name),
  getTasks: () => [],
  reportError: (e: unknown) => {
    if (!reported) throw e;
    reported.push(e);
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
const host = (over: Partial<HostFigures> = {}): HostFigures => ({
  host_total: 24 * GB, host_used_percent: 70, pressure: 1, swap_used: 0, swap_total: 0, warn: false, ...over,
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

/** A bar with its list open, after its first fetch and the one unfolding makes; `tick` is the 5-second poll firing
 *  once. */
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
  await settle();
  const tick = async () => {
    polls.forEach((poll) => poll());
    await settle();
  };
  return { root: bar.element as unknown as Element, dom, tick };
}

/** A bar under a clock the test moves (#524): the window shown or hidden, the list folded or unfolded. Counts the
 *  backend calls its page makes from the moment the scene is set. */
function timedBar(notify: (title: string, body: string) => void = () => {}, firstScan: () => Promise<Resources> = async () => res()) {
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
  vi.mocked(resourcesGet).mockReset().mockImplementation(async () => res()).mockImplementationOnce(firstScan);
  vi.mocked(resourcesHost).mockReset().mockImplementation(async () => host());
  const bar = new MemoryBar({ focusAgent: () => {}, openAgent: () => {}, notify, visibleAgents: () => [] });
  return {
    root: bar.element as unknown as Element,
    hide(hidden: boolean) { dom.hidden = hidden; visibility.forEach((f) => f()); },
    /** The backend calls made from `scene` on (the bar's first fetch is not counted) for `ms`: full scans
     *  (`resources_get`, each a `ps`, a `pgrep` and three `tmux`) and reads of the Mac's figures alone
     *  (`resources_host`, no process). */
    async calls(ms: number, scene: () => void = () => {}) {
      await vi.advanceTimersByTimeAsync(0);
      vi.mocked(resourcesGet).mockClear();
      vi.mocked(resourcesHost).mockClear();
      scene();
      await vi.advanceTimersByTimeAsync(ms);
      return { scans: vi.mocked(resourcesGet).mock.calls.length, host: vi.mocked(resourcesHost).mock.calls.length };
    },
  };
}

describe("memory bar's backend calls a minute", () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    reported = null;
  });

  it("folded, scans once a minute and reads the Mac's figures alone every 5 s in between", async () => {
    const bar = timedBar();
    expect(await bar.calls(60_000)).toEqual({ scans: 1, host: 11 });
    expect(await bar.calls(60_000)).toEqual({ scans: 1, host: 11 });
  });

  it("unfolded, scans at once and then every 5 s", async () => {
    const bar = timedBar();
    expect(await bar.calls(0, () => bar.root.find("membar-line")[0].click())).toEqual({ scans: 1, host: 0 });
    expect(await bar.calls(60_000)).toEqual({ scans: 12, host: 0 });
    // Folded again: the next scan a minute after the last, the Mac's figures alone until then.
    expect(await bar.calls(60_000, () => bar.root.find("membar-line")[0].click())).toEqual({ scans: 1, host: 11 });
  });

  it("hidden, scans once a minute", async () => {
    const bar = timedBar();
    expect(await bar.calls(60_000, () => bar.hide(true))).toEqual({ scans: 1, host: 0 });
    expect(await bar.calls(120_000)).toEqual({ scans: 2, host: 0 });
  });

  it("folded, shows the Mac's figures and sends the low-memory warning within 5 s, naming the conversations as last measured", async () => {
    const warned: string[] = [];
    const bar = timedBar((title, body) => warned.push(`${title}: ${body}`));
    await vi.advanceTimersByTimeAsync(0);
    expect(bar.root.find("membar-host")[0].textContent).toBe("本机 70%");
    vi.mocked(resourcesHost).mockImplementationOnce(async () => host({ host_used_percent: 93, pressure: 2, warn: true }));
    await vi.advanceTimersByTimeAsync(5000);
    expect(vi.mocked(resourcesGet).mock.calls.length).toBe(1);
    expect(warned).toEqual(["Mac 内存紧张: 最占内存：a 1.0 GB。点这条通知打开进程监控，看每个对话占多少。"]);
    expect(bar.root.find("membar-host")[0].textContent).toBe("内存紧张 93%");
    // The count and total on the line are still the last scan's.
    expect(bar.root.find("membar-text")[0].text()).toBe("1 个对话 · 1.0 GB");
  });

  it("tries a scan that failed again at the next tick, not a minute later", async () => {
    reported = [];
    const bar = timedBar(undefined, async () => { throw new Error("ps did not answer"); });
    await vi.advanceTimersByTimeAsync(0);
    expect(reported).toHaveLength(1);
    expect(bar.root.hidden).toBe(true);
    expect(await bar.calls(5000)).toEqual({ scans: 1, host: 0 });
    expect(bar.root.hidden).toBe(false);
  });

  it("a scan that hangs holds up neither the Mac's figures nor the warning", async () => {
    const warned: string[] = [];
    const bar = timedBar((title) => warned.push(title));
    await vi.advanceTimersByTimeAsync(0);
    vi.mocked(resourcesGet).mockImplementation(() => new Promise(() => {}));
    // The scan a minute in never answers.
    await vi.advanceTimersByTimeAsync(60_000);
    vi.mocked(resourcesHost).mockImplementation(async () => host({ host_used_percent: 95, pressure: 4, warn: true }));
    await vi.advanceTimersByTimeAsync(5000);
    expect(warned).toEqual(["Mac 内存告急"]);
    expect(bar.root.find("membar-host")[0].textContent).toBe("内存告急 95%");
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
    const { root, dom, tick } = await openBar([res(), res(), res({ host_used_percent: 81 })]);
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
