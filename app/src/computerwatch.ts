/** The watch view of Shifu computer use (docs/design/computer-use.md, PR E): who is acting on this Mac, what they
 *  did, and Stop.
 *
 *  - The button, in the window's top-right corner on every screen (watchspot.ts): a quiet icon while nothing happens.
 *    While a conversation of the task on screen (of any task, when none is on screen) acted in the last few seconds, a
 *    glowing orb giving off a few motes, the conversation's name and the app. An amber orb while requests wait, a grey
 *    one and "Stopped" while computer use is stopped, a red one when a Stop failed, whatever is on screen. A click
 *    opens the panel, another closes it.
 *  - The panel, over the right of the task area: a large Stop (and Resume), whether ⌃⌥⌘. works, the agent-cursor
 *    switch, the requests for apps that wait for the person (PR D) and the record: newest first, by conversation, with
 *    the screenshots from before and after each action, and what the person approved and denied.
 *
 *  Everything comes from the backend (computerwatch.rs), pushed as `computer` whenever the files change. */
import { listen } from "@tauri-apps/api/event";
import { computerControlSet, computerGrantAnswer, computerShot, computerWatchGet } from "./api";
import {
  type Answer, type ComputerAction, type Control, type GrantRequest, type Hotkey, type WatchSnapshot, actingNow, answerText, durationText,
  groupByConversation, reasonOf, toActions, toControl, toRequests,
} from "./computerfeed";
import { tr } from "./i18n";
import { MoteCanvas } from "./motes";
import { MOVED, SETTLE_MS, bindPress, noteMovedAround, takePress, watchRows } from "./onetap";
import { setRows, setText } from "./settext";

/** The combination the backend registers (computerwatch.rs `register_hotkey`). */
export const HOTKEY = "⌃⌥⌘.";
/** Who the notification about a hotkey Stop that failed is from (computerwatch.rs `STOP_NOTICE`): a click opens the panel. */
export const STOP_NOTICE = "@computer";
/** A conversation's actions shown before "N earlier". */
const PER_GROUP = 30;
/** Screenshots kept loaded while the panel is open. */
const SHOT_CACHE = 80;
/** How long Stop's burst takes to land in the button (motes.ts `emitBurst` lives). */
const BURST_MS = 640;

const reducedMotion = () => typeof matchMedia === "function" && matchMedia("(prefers-reduced-motion: reduce)").matches;

export interface WatchHooks {
  /** The task on screen: its id and its conversations; null when none is (nor under the Progress page). */
  currentTask(): { id: string; agents: readonly string[] } | null;
  /** A conversation's name as the sidebar shows it (its own name when it is gone). */
  label(name: string): string;
  /** The button says something else: the row it sits in has to leave it another width. */
  chipChanged(): void;
  /** Something went wrong that the person should hear about. */
  report(error: unknown): void;
}

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className: string, text = ""): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  node.className = className;
  node.textContent = text;
  return node;
}

/** 14:02:09: a fixed width, so the record's times line up. */
const clock = (ms: number) => new Date(ms).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", second: "2-digit", hourCycle: "h23" });

/** "Verified", "Refused", …: the badge of an action. */
export function outcomeLabel(action: ComputerAction): string {
  switch (action.outcome) {
    case "verified": return tr("已核对", "Verified");
    case "done": return action.verification ? tr("未核对", "Unverified") : tr("完成", "Done");
    case "failed": return tr("失败", "Failed");
    case "refused": return tr("已拒绝", "Refused");
  }
}

/** The orb: a soft sphere with motes around it. */
class Orb {
  readonly element = el("span", "watch-orb");
  private readonly core = el("span", "watch-orb-core");
  readonly motes: MoteCanvas;

  constructor(extra = "") {
    if (extra) this.element.classList.add(extra);
    const canvas = el("canvas", "watch-motes");
    canvas.setAttribute("aria-hidden", "true");
    this.element.append(canvas, this.core);
    // Motes rise from the core, which sits at the canvas's centre-bottom third.
    this.motes = new MoteCanvas(canvas, () => ({ x: canvas.clientWidth / 2, y: canvas.clientHeight * 0.62 }));
  }
}

/** The button's icon while nothing happens: a pointer, drawn like Split and + beside it. */
const pointerIcon =
  '<svg class="watch-chip-icon" width="14" height="14" viewBox="0 0 14 14" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linejoin="round" aria-hidden="true"><path d="M3 2.5l8.5 3.4-3.7 1.4-1.4 3.7z"/></svg>';

export class ComputerWatch {
  /** The button, for the window's top-right corner. It stays in the page and is never hidden or replaced, whatever it
   *  says: a press on it always ends in a click (#406, #552). */
  readonly chip = el("button", "watch-chip");
  private readonly chipOrb = new Orb();
  private readonly chipName = el("span", "watch-chip-name");
  private readonly chipApp = el("span", "watch-chip-app");
  /** The panel, for the task area. */
  readonly panel = el("aside", "watch-panel");
  private readonly headOrb = new Orb("large");
  private readonly headState = el("div", "watch-head-state");
  private readonly stopButton = el("button", "watch-stop");
  private readonly stopLabel = el("span", "watch-stop-label");
  private readonly stopKeys = el("kbd", "watch-stop-keys", HOTKEY);
  private readonly stopCanvas = el("canvas", "watch-burst");
  private readonly burst = new MoteCanvas(this.stopCanvas, () => ({ x: 0, y: 0 }));
  private readonly stopNote = el("div", "watch-stop-note");
  private readonly hotkeyLine = el("div", "watch-hotkey");
  private readonly overlaySwitch = el("button", "watch-switch");
  private readonly approvals = el("section", "watch-approvals");
  private readonly approvalsEmpty = el("div", "watch-approvals-empty");
  private readonly approvalsList = el("div", "watch-requests");
  /** The last answer took effect, but the record has no line of it: said here, where it was given, since the sidebar
   *  with its notices may be hidden. */
  private readonly answerNote = el("div", "watch-answer-note");
  /** Requests for apps waiting for the person (PR D), oldest first. */
  private requests: GrantRequest[] = [];
  /** Requests whose answer is on its way: their buttons wait. */
  private answering = new Set<string>();
  private readonly timeline = el("div", "watch-timeline");
  private readonly empty = el("div", "watch-empty");
  private readonly skippedNote = el("div", "watch-skipped");
  private readonly lightbox = el("div", "watch-lightbox");
  private actions: ComputerAction[] = [];
  /** What the person answered to requests: listed with the actions, never counted as one. */
  private answers: Answer[] = [];
  private control: Control = { stopped: false, readable: true, stopGeneration: 0, stoppedAt: null, overlay: false };
  /** Every snapshot applied counts one: a command's answer older than a pushed snapshot is not applied over it. */
  private applied = 0;
  /** Stop could not take every permission back: said beside Resume until the next Stop or Resume works. */
  private revokeError: string | null = null;
  /** The last Stop (button or hotkey) could not write the switch: said in the chip and the panel until a Stop works. */
  private stopFailure: string | null = null;
  /** Why the last Resume did not work: said in the panel until one does or another Stop comes, or it is closed. */
  private resumeFailure: string | null = null;
  /** When Stop turned to Resume in front of the person (`performance.now()`). */
  private turnedAt = -Infinity;
  private panelExpiry: number | undefined;
  private controlError: string | null = null;
  private hotkey: Hotkey = { registered: false, error: null };
  private skipped = 0;
  /** What the button said at the last look. */
  private chipSaid = "";
  private expiry: number | undefined;
  /** A Stop or Resume under way: its button waits for the answer. */
  private busy = false;
  /** Resumed in this window since the last Stop: say that tasks ask again. */
  private resumed = false;
  /** Rows by action id, kept between renders so their screenshots stay loaded and new ones can be told apart. */
  private rows = new Map<string, HTMLElement>();
  /** How many steps each conversation's group shows, once "earlier steps" was pressed; forgotten on close. */
  private shownPerGroup = new Map<string, number>();
  /** Raised by each zoom and by closing: a screenshot that loads after either is not shown. */
  private zoomSeq = 0;
  private rendered = false;
  private shots = new Map<string, Promise<string>>();
  private shotObserver: IntersectionObserver | null = null;
  /** What had the keyboard before a screenshot was made large; it gets it back. */
  private zoomedFrom: HTMLElement | null = null;

  constructor(private readonly hooks: WatchHooks, private readonly now: () => number = Date.now) {
    this.buildChip();
    this.buildPanel();
  }

  /** Reads the record once and follows it from then on. */
  async start(): Promise<void> {
    await listen<WatchSnapshot>("computer", ({ payload }) => this.apply(payload));
    // The hotkey stopped everything from another app: show it the way the button does.
    await listen<string>("computer-stopped", ({ payload }) => {
      this.resumed = false;
      this.playStop();
      // Stopped, but a permission could not be taken back: the person should know before resuming.
      this.revokeError = payload || null;
      this.stopFailure = this.resumeFailure = null;
      if (payload) this.hooks.report(payload);
    });
    // The hotkey was pressed but the switch could not be written (the backend also sent a system notification).
    await listen<string>("computer-stop-failed", ({ payload }) => {
      this.stopFailure = payload || tr("没能停止电脑操作", "Computer use was not stopped");
      this.render();
    });
    await this.fetchApply(computerWatchGet());
  }

  /** Applies a command's answer unless a pushed snapshot came while it was under way: the push is newer, since the
   *  backend pushes only after the files changed. */
  private async fetchApply(request: Promise<WatchSnapshot>): Promise<WatchSnapshot> {
    const before = this.applied;
    const snapshot = await request;
    if (this.applied === before) this.apply(snapshot);
    else this.render();
    return snapshot;
  }

  /** What the permanent ways in (the task menu; the app menu says the same from computerwatch.rs) show beside
   *  their name: "Stopped" while Stop is on, else how many requests wait for the person. */
  badge(): string | null {
    if (this.control.stopped) return tr("已停止", "Stopped");
    const waiting = this.requests.length;
    return waiting ? tr(`${waiting} 个待批准`, `${waiting} waiting`) : null;
  }

  get panelOpen(): boolean {
    return !this.panel.hidden;
  }

  apply(snapshot: WatchSnapshot | null): void {
    // A backend without computer use (an older one, a test's) answers nothing: nothing to show.
    if (!snapshot || typeof snapshot !== "object") return;
    this.applied++;
    const { actions, answers, dropped } = toActions(snapshot.actions ?? []);
    this.actions = actions;
    this.answers = answers;
    this.skipped = (snapshot.skipped ?? 0) + dropped;
    const control = toControl(snapshot.control, snapshot.controlError);
    if (control.stopped) this.resumed = false;
    // Stopped by some other way (the CLI, a later hotkey press): the failure is over.
    if (control.stopped && control.readable) this.stopFailure = null;
    // Resumed by the command line, or the switch cannot be read and the button is Stop again.
    else this.resumeFailure = null;
    this.control = control;
    this.controlError = snapshot.controlError ?? null;
    this.hotkey = snapshot.hotkey ?? { registered: false, error: null };
    this.requests = toRequests(snapshot.requests);
    this.render();
  }

  /** Brings button and panel up to date; cheap enough for every change of the task on screen. */
  render(): void {
    this.renderChip();
    if (this.panelOpen) this.renderPanel();
  }

  // ---------- the button ----------

  private buildChip(): void {
    this.chip.type = "button";
    this.chip.innerHTML = pointerIcon;
    this.chip.append(this.chipOrb.element, this.chipName, this.chipApp);
    this.chip.addEventListener("click", () => (this.panelOpen ? this.close() : this.open()));
  }

  private renderChip(): void {
    window.clearTimeout(this.expiry);
    const now = this.now();
    const stopped = this.control.stopped;
    const failed = this.stopFailure !== null && !(stopped && this.control.readable);
    const acting = stopped ? null : actingNow(this.actions, this.hooks.currentTask(), now);
    const waiting = this.requests.length;
    const waits = waiting ? tr(`${waiting} 个请求待批准`, waiting === 1 ? "1 request waiting" : `${waiting} requests waiting`) : "";
    let state = "idle";
    let name = "";
    let app = "";
    // The title's first line is also the button's name for assistive technology.
    let title = tr("电脑操作\n点开看记录和停止", "Computer use\nClick for the record and Stop");
    if (failed) {
      state = "failed";
      name = tr("没能停止", "Stop failed");
      title = tr(`停止没有生效：${this.stopFailure}\n点开再试`, `Stop did not take effect: ${this.stopFailure}\nClick to try again`);
    } else if (stopped) {
      state = "stopped";
      name = tr("电脑操作已停止", "Computer use stopped");
      title = tr("电脑操作已停止：所有 agent 都不能操作这台 Mac，直到你恢复\n点开看记录和恢复",
        "Computer use stopped: no agent can act on this Mac until you resume\nClick for the record and Resume");
    } else if (acting) {
      state = "acting";
      const more = acting.conversations > 1 ? tr(` 等 ${acting.conversations} 个`, ` +${acting.conversations - 1}`) : "";
      name = `${this.hooks.label(acting.latest.conversation)}${more}`;
      app = acting.latest.app;
      title = tr(`${name} 正在操作 ${app}：${acting.latest.summary}\n点开看记录和停止`,
        `${name} is acting on ${app}: ${acting.latest.summary}\nClick for the record and Stop`);
      // The icon again once it has been quiet for the window, unless something newer comes first.
      this.expiry = window.setTimeout(() => this.render(), Math.max(50, acting.until - now + 20));
    } else if (waiting) {
      state = "asking";
      name = waits;
      title = tr(`电脑操作：${waits}\n有 agent 在等你批准它操作某些 App。点开批准或拒绝`,
        `Computer use: ${waits}\nAn agent is waiting for you to let it operate some apps. Click to approve or deny`);
    }
    // Something else is on the button while requests wait: its name says so all the same.
    if (waits && state !== "asking") title = title.replace("\n", `${tr("；", "; ")}${waits}\n`);
    this.chip.dataset.state = state;
    setText(this.chipName, name);
    setText(this.chipApp, app);
    this.chip.title = title;
    this.chip.setAttribute("aria-label", title.split("\n")[0]);
    this.chip.setAttribute("aria-expanded", String(this.panelOpen));
    this.chipOrb.motes.setEmitting(state === "acting");
    const said = [state, name, app].join("\n");
    if (said === this.chipSaid) return;
    this.chipSaid = said;
    this.hooks.chipChanged();
    // The orb may have just appeared.
    requestAnimationFrame(() => this.chipOrb.motes.wake());
  }

  // ---------- panel ----------

  private buildPanel(): void {
    this.panel.hidden = true;
    this.panel.setAttribute("role", "dialog");
    this.panel.setAttribute("aria-label", tr("电脑操作", "Computer use"));
    const head = el("header", "watch-head");
    const titles = el("div", "watch-titles");
    titles.append(el("div", "watch-title", tr("电脑操作", "Computer use")), this.headState);
    const close = el("button", "watch-close", "×");
    close.type = "button";
    close.title = tr("关上", "Close");
    close.setAttribute("aria-label", tr("关上", "Close"));
    close.addEventListener("click", () => this.close());
    head.append(this.headOrb.element, titles, close);

    this.stopButton.type = "button";
    this.stopButton.append(this.stopCanvas, el("span", "watch-stop-icon"), this.stopLabel, this.stopKeys);
    // Stop always stops. Resume needs a press that began on this same Resume, once it had been there for a moment: the
    // hotkey can stop everything under a press on Stop, another Stop can come under one on Resume, and the second
    // click of a double click on Stop lands on Resume. A click with no press and no click count comes from assistive
    // technology (WebKit until October 2026; since then it sends a mouse's events), and counts.
    let press: { by: string; on: string } | null = null;
    const begin = (by: string) => {
      press = { by, on: performance.now() - this.turnedAt < SETTLE_MS ? "just turned" : this.switchTo() };
    };
    // After the click it ends in, if any; a press begun since is another one.
    const end = (by: string) => {
      const ended = press;
      if (ended?.by === by) window.setTimeout(() => { if (press === ended) press = null; });
    };
    this.stopButton.addEventListener("pointerdown", () => begin("pointer"));
    for (const over of ["pointerup", "pointercancel"]) window.addEventListener(over, () => end("pointer"), true);
    // Only the keys that press a button: the hotkey's own come and go while one of them is held. One held since before
    // the keyboard came here is no press: Enter on the button in the corner opens the panel, which moves the keyboard to
    // this button, and the key's repeats would click it.
    this.stopButton.addEventListener("keydown", (e) => {
      if (e.key !== " " && e.key !== "Enter") return;
      if (e.repeat) e.preventDefault();
      else begin(e.key);
    });
    this.stopButton.addEventListener("keyup", (e) => end(e.key));
    // Not a press of the mouse: WebKit takes the keyboard from a button as the mouse goes down on it.
    this.stopButton.addEventListener("blur", () => { if (press?.by !== "pointer") press = null; });
    this.stopButton.addEventListener("click", (e) => {
      const now = this.switchTo();
      // Nor does the second click of a slow double click on Stop resume, which begins once Resume has settled (#406).
      if (now === "stop" || (e.detail <= 1 && (press ? press.on === now : !e.detail))) void this.toggleStop();
    });
    this.stopCanvas.setAttribute("aria-hidden", "true");

    const overlayRow = el("div", "watch-row");
    const overlayText = el("div", "watch-row-text");
    overlayText.append(el("div", "watch-row-title", tr("屏幕上显示 agent 光标", "Show the agent cursor on screen")),
      el("div", "watch-row-hint", tr("agent 操作的位置亮一圈；截图里不会有它", "A soft ring where an agent acts; never in screenshots")));
    this.overlaySwitch.type = "button";
    this.overlaySwitch.setAttribute("role", "switch");
    this.overlaySwitch.append(el("span", "watch-switch-knob"));
    this.overlaySwitch.addEventListener("click", () => void this.setOverlay(!this.control.overlay));
    overlayRow.append(overlayText, this.overlaySwitch);
    this.overlaySwitch.setAttribute("aria-label", tr("屏幕上显示 agent 光标", "Show the agent cursor on screen"));

    const controls = el("div", "watch-controls");
    controls.append(this.stopButton, this.stopNote, this.hotkeyLine, overlayRow);

    // The requests agents make for apps (shifu computer request), each a card to approve or deny.
    this.approvals.dataset.slot = "approvals";
    this.approvalsEmpty.textContent = tr("没有等你批准的请求", "No requests waiting for you");
    this.approvals.append(el("h3", "watch-section-title", tr("待批准", "Requests")), this.approvalsEmpty, this.approvalsList, this.answerNote);
    this.answerNote.setAttribute("role", "status");
    this.answerNote.hidden = true;

    const record = el("section", "watch-record");
    record.append(el("h3", "watch-section-title", tr("记录", "Activity")), this.empty, this.timeline, this.skippedNote);
    this.empty.textContent = tr("还没有操作记录。agent 用 shifu computer 点按、输入的每一步，和你对请求的每次答复，都会出现在这里。",
      "Nothing yet. Each step an agent takes with shifu computer, and each answer you give to a request, shows up here.");

    const body = el("div", "watch-body");
    body.append(controls, this.approvals, record);
    // The cards also move when a note comes or goes above them, and when they scroll. The panel opening shows them, and
    // counts as well: they had no size before.
    watchRows(this.approvalsList, [body, controls]);
    this.lightbox.hidden = true;
    this.lightbox.tabIndex = -1;
    this.lightbox.setAttribute("role", "dialog");
    this.lightbox.addEventListener("click", () => this.unzoom());
    this.panel.append(head, body, this.lightbox);
    this.panel.addEventListener("keydown", (e) => {
      if (e.key !== "Escape") return;
      e.stopPropagation();
      if (!this.lightbox.hidden) this.unzoom();
      else this.close();
    });
  }

  open(): void {
    if (this.panelOpen) return;
    this.panel.hidden = false;
    this.rendered = false;
    this.renderPanel();
    // A Resume it opens with did not turn in front of anyone.
    this.turnedAt = -Infinity;
    this.chip.setAttribute("aria-expanded", "true");
    requestAnimationFrame(() => {
      this.panel.classList.add("open");
      this.headOrb.motes.wake();
      this.stopButton.focus({ preventScroll: true });
    });
  }

  close(): void {
    if (!this.panelOpen) return;
    const hadFocus = this.panel.contains(document.activeElement);
    this.panel.classList.remove("open");
    this.panel.hidden = true;
    this.lightbox.hidden = true;
    this.headOrb.motes.stop();
    window.clearTimeout(this.panelExpiry);
    this.burst.stop();
    this.shotObserver?.disconnect();
    this.shotObserver = null;
    for (const url of this.shots.values()) void url.then((u) => u && URL.revokeObjectURL(u));
    this.shots.clear();
    this.rows.clear();
    this.shownPerGroup.clear();
    this.zoomSeq++;
    this.zoomedFrom = null;
    this.timeline.replaceChildren();
    this.forgetPress();
    this.resumeFailure = null;
    this.chip.setAttribute("aria-expanded", "false");
    if (hadFocus) this.chip.focus({ preventScroll: true });
  }

  private renderPanel(): void {
    const stopped = this.control.stopped;
    const acting = stopped ? null : actingNow(this.actions, null, this.now());
    const failed = this.stopFailure !== null && !(stopped && this.control.readable);
    this.panel.dataset.state = failed ? "failed" : stopped ? "stopped" : acting ? "acting" : "idle";
    if (failed) {
      // An unreadable switch already counts as stopped for the relay; a readable one that says running does not.
      this.headState.textContent = stopped
        ? tr("停止没能写下；开关读不了，relay 按已停止处理", "Stop could not be written; the switch is unreadable, so the relay counts it as stopped")
        : tr("停止没有生效，agent 仍可能在操作这台 Mac", "Stop did not take effect; agents may still act on this Mac");
    } else if (stopped) {
      const at = this.control.stoppedAt;
      this.headState.textContent = at
        ? tr(`${clock(at)} 停下了。恢复之前，没有 agent 能操作这台 Mac`, `Stopped at ${clock(at)}. No agent can act on this Mac until you resume`)
        : tr("已停下。恢复之前，没有 agent 能操作这台 Mac", "Stopped. No agent can act on this Mac until you resume");
    } else if (acting) {
      this.headState.textContent = tr(`${this.hooks.label(acting.latest.conversation)} 正在操作 ${acting.latest.app}`,
        `${this.hooks.label(acting.latest.conversation)} is acting on ${acting.latest.app}`);
    } else {
      this.headState.textContent = tr("现在没有 agent 在操作这台 Mac", "No agent is acting on this Mac right now");
    }
    this.headOrb.motes.setEmitting(!!acting);
    // Quiet again once the window passes, whatever task is on screen.
    window.clearTimeout(this.panelExpiry);
    if (acting) this.panelExpiry = window.setTimeout(() => this.render(), Math.max(50, acting.until - this.now() + 20));
    // An unreadable switch counts as stopped, but only Stop can rewrite it: the button stays Stop until then.
    const resume = stopped && this.control.readable;
    const notResumed = resume && this.resumeFailure !== null;
    if (resume && this.panelOpen && !this.stopButton.classList.contains("resume")) this.turnedAt = performance.now();
    this.stopButton.classList.toggle("resume", resume);
    this.stopButton.disabled = this.busy;
    setText(this.stopLabel, resume ? tr("恢复电脑操作", "Resume computer use") : tr("停止电脑操作", "Stop computer use"));
    this.stopKeys.hidden = resume || !this.hotkey.registered;
    this.stopButton.title = resume
      ? tr("agent 又能操作这台 Mac；之前批准的权限不会回来，每个任务要重新申请", "Agents may act on this Mac again; earlier permissions stay withdrawn, so each task asks again")
      : tr("马上停下所有 agent 的电脑操作，并收回所有批准过的权限；agent 本身照常运行", "Stop every agent's computer use at once and withdraw every permission given; the agents keep running");
    this.stopNote.hidden = !(stopped || this.resumed || failed);
    this.stopNote.classList.toggle("warn", stopped && !!this.revokeError && !notResumed);
    this.stopNote.classList.toggle("fail", failed || notResumed);
    this.stopNote.textContent = failed
      ? tr(`停止没有生效：${this.stopFailure}。再按一次上面的按钮；还不行就在终端运行 shifu computer stop-all`,
        `Stop did not take effect: ${this.stopFailure}. Press the button above again; if that fails too, run shifu computer stop-all in Terminal`)
      : notResumed
      ? tr(`恢复没有生效：${this.resumeFailure}。电脑操作仍然停着。再按一次上面的按钮；还不行就在终端运行 shifu computer resume`,
        `Resume did not take effect: ${this.resumeFailure}. Computer use is still stopped. Press the button above again; if that fails too, run shifu computer resume in Terminal`)
        // Permissions that Stop could not withdraw are said all the same: the person should know before resuming.
        + (this.revokeError ? `\n${this.revokeError}` : "")
      : stopped && this.revokeError
      ? this.revokeError
      : stopped
        ? tr("停止也收回了所有批准过的权限。恢复以后，每个任务都要重新申请。", "Stopping also withdrew every permission given. After you resume, each task has to ask again.")
        : tr("已恢复。之前批准的权限不会回来，每个任务要重新申请。", "Resumed. Earlier permissions stay withdrawn; each task has to ask again.");
    this.hotkeyLine.classList.toggle("unavailable", !this.hotkey.registered);
    this.hotkeyLine.replaceChildren();
    if (this.hotkey.registered) {
      this.hotkeyLine.textContent = tr(`在任何 App 里按 ${HOTKEY} 都能停止电脑操作，Shifu 在后台也行`,
        `Press ${HOTKEY} in any app to stop computer use, even with Shifu in the background`);
    } else {
      this.hotkeyLine.textContent = tr(`快捷键 ${HOTKEY} 用不了${this.hotkey.error ? `：${this.hotkey.error}` : ""}；请用上面的按钮`,
        `The ${HOTKEY} hotkey is unavailable${this.hotkey.error ? `: ${this.hotkey.error}` : ""}; use the button above`);
    }
    if (this.controlError) {
      this.hotkeyLine.append(el("div", "watch-control-error", tr(`读不了开关文件（${this.controlError}），按已停止处理，和 relay 一样；按停止会把它重写好，然后才能恢复`,
        `Could not read the switch (${this.controlError}), so it counts as stopped, as the relay reads it. Stop rewrites it; then you can resume`)));
    }
    this.overlaySwitch.setAttribute("aria-checked", String(this.control.overlay));
    this.renderApprovals();
    this.skippedNote.hidden = this.skipped === 0;
    this.skippedNote.textContent = tr(`${this.skipped} 行记录读不了，已跳过`, `${this.skipped} unreadable ${this.skipped === 1 ? "line" : "lines"} skipped`);
    this.renderTimeline();
  }

  /** One card per waiting request: who asks, for which apps, foreground or not, for how long and why. Only here can
   *  a grant be given: there is no command for it, and agents cannot reach Shifu's windows. */
  private renderApprovals(): void {
    this.approvalsEmpty.hidden = this.requests.length > 0;
    const stopped = this.control.stopped;
    setRows(this.approvalsList, this.requests.map((request) => {
      const card = el("div", "watch-request");
      card.dataset.id = request.id;
      const head = el("div", "watch-request-head");
      // Who asks, from the launch record Shifu wrote when it started the agent: never this window's conversation of
      // the same name, which may be another home's namesake.
      const who = el("span", "watch-request-who", request.standalone
        ? tr("不是 Shifu 启动的 MCP 客户端", "MCP client not started by Shifu")
        : request.title ?? request.conversation);
      who.title = request.task ? `${request.conversation} · ${request.task}` : request.conversation;
      head.append(who);
      if (request.home) head.append(el("span", "watch-request-home", tr(`Shifu 目录 ${request.home}`, `Shifu home ${request.home}`)));
      if (request.standalone) head.append(el("span", "watch-request-home", tr("不限任务", "not tied to a task")));
      head.append(el("span", "watch-request-age", clock(request.createdAt)));
      const apps = el("div", "watch-request-apps");
      for (const app of request.apps) apps.append(el("span", "watch-request-app", app));
      const terms = el("div", "watch-request-terms", [
        tr(`${durationText(request.durationSeconds)}`, `For ${durationText(request.durationSeconds)}`),
        request.foreground ? tr("可以占用前台（切换 App、剪贴板）", "May take the foreground (switch apps, clipboard)") : tr("只在后台", "Background only"),
      ].join(" · "));
      if (request.foreground) terms.classList.add("foreground");
      // The menu bar strip shows what is not any one app's: said plainly, so the person knows what approving shows.
      const menubar = request.menubar ? el("div", "watch-request-menubar", tr(
        "拍屏幕最上面菜单栏这一条：这一条里有什么都会拍到，包括所有 App 的菜单栏图标、时钟、通知提示，以及伸进这一条的任何窗口的顶边（拍不到这一条以下的内容）",
        "Screenshots of the menu bar strip at the top of the screen: whatever is in it, including every app's menu bar icons, the clock, notification indicators and the top edge of any window that reaches into it (nothing below the strip)",
      )) : null;
      const reason = el("div", "watch-request-reason", request.reason);
      const actions = el("div", "watch-request-actions");
      const busy = this.answering.has(request.id);
      const approve = el("button", "watch-approve", tr("批准", "Approve"));
      approve.type = "button";
      approve.disabled = busy || stopped;
      approve.title = stopped ? tr("电脑操作已停止：先恢复，再批准", "Computer use is stopped: resume first, then approve")
        : request.menubar
          ? tr("只允许它做上面写的这些（App 和菜单栏截图），到期自动收回；你随时可以按停止", "Lets it do only what is listed above (the apps and menu bar screenshots), until it expires; you can press Stop at any time")
          : tr("只允许它操作上面这些 App，到期自动收回；你随时可以按停止", "Lets it operate only the apps above, until it expires; you can press Stop at any time");
      const deny = el("button", "watch-deny", tr("拒绝", "Deny"));
      deny.type = "button";
      deny.disabled = busy;
      const moved = el("div", "watch-request-moved");
      moved.setAttribute("role", "status");
      // A press answers the request it began on and no other: answering one brings the next card up under the pointer
      // (onetap.ts). Nor does the second click of a double click answer, however long after the first it comes.
      for (const [button, yes] of [[approve, true], [deny, false]] as const) {
        bindPress(button, () => request.id);
        button.addEventListener("click", (e) => {
          if (takePress(button, e) !== MOVED && e.detail <= 1) return void this.answer(request.id, yes);
          moved.textContent = tr("列表刚刚变了，没有答复", "The list just changed. Nothing was answered.");
        });
      }
      actions.append(moved, deny, approve);
      card.append(head);
      if (request.apps.length > 0) card.append(apps);
      if (menubar) card.append(menubar);
      card.append(terms);
      if (request.reason) card.append(reason);
      card.append(actions);
      return card;
    }));
  }

  /** Takes back what the panel said of the last press on a card. */
  private forgetPress(): void {
    this.answerNote.hidden = true;
    this.approvalsList.querySelectorAll(".watch-request-moved").forEach((moved) => { moved.textContent = ""; });
  }

  private async answer(id: string, approve: boolean): Promise<void> {
    if (this.answering.has(id)) return;
    this.answering.add(id);
    this.forgetPress();
    this.renderApprovals();
    try {
      const snapshot = await this.fetchApply(computerGrantAnswer(id, approve));
      if (snapshot?.recordError && this.panelOpen) {
        this.answerNote.textContent = snapshot.recordError;
        this.answerNote.hidden = false;
        // The card's buttons may have been at the top of what shows, and this is where the card began.
        this.answerNote.scrollIntoView({ block: "nearest" });
      } else if (snapshot?.recordError) this.hooks.report(snapshot.recordError);
    } catch (e) {
      this.hooks.report(e);
    } finally {
      this.answering.delete(id);
      this.render();
    }
  }

  private renderTimeline(): void {
    const groups = groupByConversation(this.actions, this.answers);
    this.empty.hidden = groups.length > 0;
    const seen = new Set<string>();
    const fresh = this.rendered;
    /** The row of `id`, built once. */
    const kept = (id: string, build: () => HTMLElement): HTMLElement => {
      seen.add(id);
      let row = this.rows.get(id);
      if (!row) {
        row = build();
        if (fresh) row.classList.add("arrived");
        this.rows.set(id, row);
      }
      return row;
    };
    const nodes = groups.map((group) => {
      const box = el("div", "watch-group");
      const head = el("div", "watch-group-head");
      const apps = [...new Set(group.actions.map((a) => a.app).filter(Boolean))].slice(0, 3).join(", ");
      head.append(el("span", "watch-group-name", this.hooks.label(group.conversation)), el("span", "watch-group-apps", apps));
      if (group.actions.length) head.append(el("span", "watch-group-count", String(group.actions.length)));
      head.title = group.conversation;
      // Thirty at first; each press of "earlier steps" adds thirty more, so a long record is built only as it is read.
      const shown = this.shownPerGroup.get(group.conversation) ?? PER_GROUP;
      const steps = group.actions.slice(0, shown);
      const rest = group.actions.length - steps.length;
      // The person's answers are always there, each at its time: those older than the last step shown come below the
      // button that brings the steps between.
      const oldest = rest ? steps[steps.length - 1].at : -Infinity;
      const above = group.answers.filter((answer) => answer.at >= oldest);
      const list = (entries: { at: number; row: () => HTMLElement }[]) => {
        const items = el("ol", "watch-items");
        items.append(...entries.sort((a, b) => b.at - a.at).map((entry) => entry.row()));
        return items;
      };
      const answerRow = (answer: Answer) => ({ at: answer.at, row: () => kept(`answer ${answer.id}`, () => this.answerRow(answer)) });
      box.append(head, list([...steps.map((action) => ({ at: action.at, row: () => kept(action.id, () => this.row(action)) })), ...above.map(answerRow)]));
      if (rest) {
        const next = Math.min(rest, PER_GROUP);
        const more = el("button", "watch-more", rest > next
          ? tr(`显示更早的 ${next} 步（还有 ${rest} 步）`, `Show ${next} earlier steps (${rest} in all)`)
          : tr(`显示更早的 ${rest} 步`, `Show ${rest} earlier ${rest === 1 ? "step" : "steps"}`));
        more.type = "button";
        more.addEventListener("click", () => {
          this.shownPerGroup.set(group.conversation, shown + PER_GROUP);
          // Older steps are not new arrivals: no arrival animation for them.
          this.rendered = false;
          this.renderTimeline();
          // The keyboard stays in the group, on the first step just shown.
          const first = group.actions[shown];
          const row = first && this.rows.get(first.id);
          if (row) { row.tabIndex = -1; row.focus({ preventScroll: true }); }
        });
        box.append(more);
        const below = group.answers.filter((answer) => answer.at < oldest);
        if (below.length) box.append(list(below.map(answerRow)));
      }
      return box;
    });
    for (const id of [...this.rows.keys()]) if (!seen.has(id)) this.rows.delete(id);
    this.timeline.replaceChildren(...nodes);
    this.rendered = true;
  }

  /** When, as every row of the record begins. */
  private when(at: number): HTMLElement {
    const when = el("time", "watch-when", clock(at));
    when.dateTime = new Date(at).toISOString();
    when.title = new Date(at).toLocaleString();
    return when;
  }

  /** "You approved Finder and Notes for 60 minutes", with the apps' IDs on hover. */
  private answerRow(answer: Answer): HTMLElement {
    const item = el("li", `watch-item watch-answer ${answer.approved ? "a-approved" : "a-denied"}`);
    item.dataset.id = answer.id;
    const what = el("span", "watch-what", answerText(answer));
    what.title = [...answer.apps.map((app) => app.bundleId), ...(answer.inApp ? [tr("你在 App 里答复的", "Answered by you, in the app")] : [])].join("\n");
    const line = el("div", "watch-item-line");
    line.append(el("span", "watch-node"), this.when(answer.at), what);
    item.append(line);
    if (answer.approved && answer.foreground) {
      const meta = el("div", "watch-item-meta");
      meta.append(el("span", "watch-app", tr("可以占用前台（切换 App、剪贴板）", "May take the foreground (switch apps, clipboard)")));
      item.append(meta);
    }
    return item;
  }

  private row(action: ComputerAction): HTMLElement {
    const item = el("li", `watch-item o-${action.outcome}`);
    item.dataset.id = action.id;
    const line = el("div", "watch-item-line");
    const what = el("span", "watch-what", action.summary);
    what.title = action.summary;
    const badge = el("span", `watch-badge b-${action.outcome}`, outcomeLabel(action));
    line.append(el("span", "watch-node"), this.when(action.at), what, badge);
    item.append(line);
    const meta = el("div", "watch-item-meta");
    if (action.app) meta.append(el("span", "watch-app", action.app));
    if (action.error && action.outcome !== "done" && action.outcome !== "verified") {
      // A known refusal in words, its code on hover; anything else as the record wrote it.
      const reason = action.outcome === "refused" ? reasonOf(action.error) : null;
      const error = el("span", reason ? "watch-error watch-reason" : "watch-error", reason ?? action.error);
      error.title = action.error;
      meta.append(error);
    }
    if (meta.childNodes.length) item.append(meta);
    // Only the screenshots there are: both with an arrow between, one on its own, none without a row.
    const frames = [
      action.before ? this.thumb(action.before, tr("之前", "Before")) : null,
      action.after ? this.thumb(action.after, tr("之后", "After")) : null,
    ];
    if (frames[0] || frames[1]) {
      const shots = el("div", "watch-shots");
      if (frames[0] && frames[1]) shots.append(frames[0], el("span", "watch-arrow", "→"), frames[1]);
      else shots.append((frames[0] ?? frames[1])!);
      item.append(shots);
    }
    return item;
  }

  /** A screenshot, loaded when it scrolls into view. */
  private thumb(name: string, caption: string): HTMLElement {
    const frame = el("button", "watch-thumb");
    frame.type = "button";
    frame.append(el("span", "watch-thumb-caption", caption));
    frame.dataset.shot = name;
    frame.title = `${caption} · ${name}`;
    frame.addEventListener("click", () => void this.zoom(name, caption));
    this.observer().observe(frame);
    return frame;
  }

  private observer(): IntersectionObserver {
    this.shotObserver ??= new IntersectionObserver((entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        const frame = entry.target as HTMLElement;
        this.shotObserver?.unobserve(frame);
        const name = frame.dataset.shot;
        if (name) void this.loadInto(frame, name);
      }
    }, { root: this.panel.querySelector(".watch-body"), rootMargin: "200px 0px" });
    return this.shotObserver;
  }

  private shotUrl(name: string): Promise<string> {
    let url = this.shots.get(name);
    if (!url) {
      url = computerShot(name).then((bytes) => URL.createObjectURL(new Blob([bytes], { type: /\.png$/i.test(name) ? "image/png" : "image/jpeg" })));
      this.shots.set(name, url);
      // Oldest out first; one still on screen keeps showing what it decoded.
      while (this.shots.size > SHOT_CACHE) {
        const [oldest, gone] = this.shots.entries().next().value as [string, Promise<string>];
        this.shots.delete(oldest);
        void gone.then((u) => URL.revokeObjectURL(u)).catch(() => {});
      }
    }
    return url;
  }

  private async loadInto(frame: HTMLElement, name: string): Promise<void> {
    try {
      const url = await this.shotUrl(name);
      const img = el("img", "watch-thumb-img");
      img.alt = "";
      img.decoding = "async";
      img.src = url;
      img.addEventListener("load", () => frame.classList.add("loaded"), { once: true });
      frame.prepend(img);
    } catch {
      this.shots.delete(name);
      frame.classList.add("missing");
      frame.title = tr(`截图不在了：${name}`, `Screenshot gone: ${name}`);
    }
  }

  private async zoom(name: string, caption: string): Promise<void> {
    const seq = ++this.zoomSeq;
    try {
      const url = await this.shotUrl(name);
      // The panel closed (or another screenshot was asked for) while this one loaded.
      if (seq !== this.zoomSeq || !this.panelOpen) return;
      const img = el("img", "watch-lightbox-img");
      img.alt = caption;
      img.src = url;
      this.lightbox.replaceChildren(img, el("div", "watch-lightbox-caption", `${caption} · ${name}`));
      this.lightbox.setAttribute("aria-label", `${caption} · ${name}`);
      this.zoomedFrom = document.activeElement instanceof HTMLElement ? document.activeElement : null;
      this.lightbox.hidden = false;
      this.lightbox.focus({ preventScroll: true });
    } catch (error) {
      if (seq === this.zoomSeq && this.panelOpen) this.hooks.report(error);
    }
  }

  private unzoom(): void {
    this.lightbox.hidden = true;
    // It lay over the cards: a click there right after was aimed at it, not at them.
    noteMovedAround(this.approvalsList);
    if (this.zoomedFrom?.isConnected) this.zoomedFrom.focus({ preventScroll: true });
    this.zoomedFrom = null;
  }

  // ---------- Stop, Resume, overlay ----------

  /** Stop's burst: motes drawn in to the button from around it. */
  private playStop(): void {
    if (!this.panelOpen) return;
    const w = this.stopCanvas.clientWidth;
    const h = this.stopCanvas.clientHeight;
    this.burst.burst(w / 2, h / 2, w * 0.5, h * 0.75);
    this.stopButton.classList.remove("pulse");
    void this.stopButton.offsetWidth;
    this.stopButton.classList.add("pulse");
  }

  /** What the button does now: stop, or resume from the Stop it shows. */
  private switchTo(): string {
    return this.control.stopped && this.control.readable ? `resume ${this.control.stopGeneration}` : "stop";
  }

  private async toggleStop(): Promise<void> {
    if (this.busy) return;
    // An unreadable switch counts as stopped but is rewritten by Stop, never by Resume.
    const stop = !this.control.stopped || !this.control.readable;
    this.busy = true;
    if (stop) this.playStop();
    this.renderPanel();
    // The switch is written at once; the button turns to Resume once the burst has landed in it.
    const landed = stop && this.panelOpen && !reducedMotion() ? new Promise((done) => window.setTimeout(done, BURST_MS)) : null;
    const before = this.applied;
    try {
      const change = stop ? { stopped: true } : { stopped: false, generation: this.control.stopGeneration };
      const [snapshot] = await Promise.all([computerControlSet(change), landed]);
      this.resumed = !stop;
      // Stop's answer says which permissions it could not withdraw; the switch itself is on.
      this.revokeError = stop ? snapshot.revokeError ?? null : null;
      if (stop) this.stopFailure = null;
      if (this.revokeError) this.hooks.report(this.revokeError);
      this.busy = false;
      // The watcher may have pushed a newer state meanwhile (another Stop, the CLI): that one stands.
      if (this.applied === before) this.apply(snapshot);
      else this.render();
    } catch (error) {
      this.busy = false;
      // Stop's error means the switch was not written: nothing stopped. Nor did a Resume's error resume anything.
      if (stop) this.stopFailure = String(error);
      else this.resumeFailure = String(error);
      this.render();
      this.hooks.report(error);
      // A Stop whose permissions were not all taken back is still a Stop: show the switch as it is now.
      void this.fetchApply(computerWatchGet()).catch(() => {});
    }
  }

  private async setOverlay(on: boolean): Promise<void> {
    this.overlaySwitch.setAttribute("aria-checked", String(on));
    try {
      await this.fetchApply(computerControlSet({ overlay: on }));
    } catch (error) {
      this.render();
      this.hooks.report(error);
    }
  }
}
