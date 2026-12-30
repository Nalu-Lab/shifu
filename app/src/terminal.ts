import { FitAddon } from "@xterm/addon-fit";
import { PtySize } from "./ptysize";
import { Terminal } from "@xterm/xterm";
import type { IBufferCellPosition, ILink } from "@xterm/xterm";
import type { GroupPanelPartInitParameters, IContentRenderer } from "dockview";
import { attachErrorText } from "./attacherror";
import { type CodexFileLink, agentLaunchFailure, clipboardWrite, codexFileLinkLabels, dropPaths, dropSave, fileLinkHostname, pathOpen, pathOpenWith, pathReveal, pathsResolve, ptyKill, ptyResize, ptyWrite, termAttach, termLeaveScroll, termShiftEnter } from "./api";
import { TerminalInput } from "./terminalinput";
import { decodeOsc52, osc52Allowed } from "./clipboard";
import { catchDroppedInput } from "./imeinput";
import { wrapComposition } from "./composition";
import { inPlaceText, saveDroppedFiles } from "./drops";
import { answerKind, answersApproval, automaticReport, inputKind, picksOption } from "./personinput";
import { mouseReport } from "./mousereport";
import { pageNotches, ScrollStrip, wheelNotches, wheelReport } from "./scrollstrip";
import { type Cell, type FileChoice, CodexFileLinkLabelCache, fileUris, glueRows, linkColumns, linkChoices, needsCodexFileLinkLabels, opensOutsideShifu, parseLinkTarget, pathCandidates, shellEscape, titleLinksAt, underlinedFileLinks } from "./links";
import { type MenuItem, closeMenu, showMenu } from "./menu";
import { cannotShow, wordFormat } from "./filekind";
import { openFile } from "./preview";
import { getTheme, isDark, onThemeChange, terminalTheme, type Theme } from "./theme";
import { getFontSizes, onFontSizesChange } from "./fontsize";
import { refitAfterDrag } from "./refits";
import { ensurePtyClaim, register, unregister } from "./ptybus";
import { findAgent, reportError, reportNotice, subscribe } from "./store";
import { paintBanner } from "./launchfailure";
import { tr } from "./i18n";

/** Keys the app owns through the native menu; the terminal must not turn them into input. */
const APP_KEYS = new Set(["t", "w", "j"]);

function terminalAppearance(theme: Theme) {
  return {
    theme: terminalTheme(theme),
    // A TUI can keep its own dark cells after Shifu switches to a light foreground.
    // xterm uses half this target for dim text, including the composer placeholder.
    minimumContrastRatio: isDark(theme.bg) ? 1 : 6,
  };
}

/**
 * How long a press on underlined Codex text may wait to learn whether it is a file link (`holdPress`). The answer
 * normally takes a few milliseconds; the limit is for when it does not come (a first read of a
 * long transcript, a backend that is busy). 300 ms is about the longest a click can lag before it feels unanswered,
 * and it is shorter than a double click's interval, so the second click of one is rarely the first to wait.
 */
const HOLD_LIMIT_MS = 300;

/** While a press waits and the transcript names no link under it, the transcript is read again this often, counted
 *  from the start of the read before; reads go one at a time, so after a slower one the next starts as it returns.
 *  Codex draws a reply 150–450 ms before it writes it there (#410). Each read takes in only what was added. */
const RELOOK_MS = 50;
/** Past `HOLD_LIMIT_MS`, while a click waits for a reply Codex is still writing (`waitForReply`), the transcript is read
 *  this often. Codex writes a reply there only once it has finished it: 0.6 s after drawing its title for a short one,
 *  8.5 s for a title at the start of a long one (#494). */
const WAIT_RELOOK_MS = 200;
/** A title the transcript still does not have this long after Codex's turn ended is no link it wrote: what Codex
 *  wrote last may reach the transcript just after the turn is reported over. */
const SETTLE_MS = 1000;
/** The releases of clicks that waited for their reply (`afterLimit`): the menus they open keep their Escape. */
const waitedClicks = new WeakSet<MouseEvent>();
/** What ends a held press as the person moving on (see `holdPress`). */
const MOVED_ON = ["pointerdown", "contextmenu", "focusin"] as const;

/** A run of underlined cells on one buffer line, 1-based as link ranges are: the text a press on Codex text hit. */
interface Underlined {
  y: number;
  start: number;
  text: string;
}

/** Buffer lines (0-based) as `provideLinks` reads them. */
type Rows = (i: number) => { cells: Cell[]; wrapped: boolean } | undefined;

interface HeldPress {
  at: IBufferCellPosition;
  /** The underlined text pressed. A press whose text is no longer there is never handed on. */
  title: Underlined;
  /** The lines on screen when it was pressed: its link is looked up in what the person clicked, also once the
   *  program has redrawn it (Codex moves a reply up a row as its turn ends). */
  rows: Rows;
  /** The conversation those lines are from; another one in the pane ends the lookup. */
  session: string | null | undefined;
  /** The attachment it was pressed on: the press is handed on to that one only. */
  pty: number | null;
  screen: HTMLElement;
  /** The press, the motion while its button is down, its release, and any further clicks on the same cell, as they
   *  came: what the program gets if it is no file link. */
  events: MouseEvent[];
  /** Set once the press is known to be on a file link; it then only waits for its release. */
  link?: ILink;
  /** The transcript's links, of any kind, whose title is the text pressed, as last read; unset while it has none. */
  named?: readonly CodexFileLink[];
  /** A click on a title Codex may still be writing, past `HOLD_LIMIT_MS` (`waitForReply`): Shifu's menu says it waits. */
  waiting?: boolean;
  /** The menu that says so is open; it goes with the press (`end`). */
  menu?: boolean;
  end: () => void;
}

/** A link target that is a web page, as the address to open (a space in it written as `%20`). */
const webPage = (target: string): string | undefined => {
  try {
    const url = new URL(target);
    return url.protocol === "http:" || url.protocol === "https:" ? url.href : undefined;
  } catch {
    return undefined;
  }
};

/** The press of a held press whose button is still down, if any. */
const pressDown = (held: HeldPress): MouseEvent | undefined => {
  for (let i = held.events.length - 1; i >= 0; i--) {
    if (held.events[i].type === "mousedown") return held.events[i];
    if (held.events[i].type === "mouseup") return undefined;
  }
  return undefined;
};

const inLink = (link: ILink, cell: IBufferCellPosition | undefined) => !!cell
  && (cell.y > link.range.start.y || (cell.y === link.range.start.y && cell.x >= link.range.start.x))
  && (cell.y < link.range.end.y || (cell.y === link.range.end.y && cell.x <= link.range.end.x));

/** An SGR report of the mouse moving with no button down (button bits 3, motion bit 32). */
function mouseMoved(data: string): boolean {
  const m = /^\x1b\[<(\d+);\d+;\d+M$/.exec(data);
  return !!m && (Number(m[1]) & 35) === 35;
}

/** A focus report (mode 1004, which Codex turns on): xterm saying the keyboard came or went, no input of the person's. */
const focusReport = (data: string) => data === "\x1b[I" || data === "\x1b[O";

/** While tabs close or open by themselves (`keepingKeyboard`). */
let keyboardStays = false;

/** Runs `change`, in which tabs close or open by themselves: something else ended their conversation (`shifu end`), an
 *  agent moved it (`shifu move`), or it was started here and is ready only after the person opened something else. The
 *  tab dockview then shows, the next one or one that opens as the only tab, must not take the keyboard, or keys typed
 *  meanwhile would go to another conversation. It hears that it is active before this returns, so nothing that the
 *  person opens before or after is held back. */
export function keepingKeyboard(change: () => void): void {
  keyboardStays = true;
  try {
    change();
  } finally {
    keyboardStays = false;
  }
}

/** A dockview panel holding one xterm.js bound to `tmux attach` for one agent. */
const personInputListeners = new Set<PersonInputListener>();
/** `input`: what it does to the program's input box (`inputKind`). */
type PersonInputListener = (name: string, input: "text" | "other") => void;
export const onTerminalPersonInput = (listener: PersonInputListener): (() => void) => {
  personInputListeners.add(listener);
  return () => { personInputListeners.delete(listener); };
};

export class TerminalPanel implements IContentRenderer {
  readonly element = document.createElement("div");
  private readonly banner = document.createElement("div");
  private readonly host = document.createElement("div");
  private readonly term = new Terminal({
    // Maple Mono NF CN draws CJK at exactly two cells ; Menlo leaves gaps between 汉字.
    fontFamily: '"Maple Mono NF CN", Menlo, monospace',
    fontSize: getFontSizes().terminal,
    lineHeight: 1.1,
    cursorBlink: true,
    ...terminalAppearance(getTheme()),
    linkHandler: {
      allowNonHttpProtocols: true,
      activate: (e, uri) => void this.openHyperlink(e, uri).catch(reportError),
    },
  });
  private readonly fit = new FitAddon();
  /** The attached client's PTY size, kept at the terminal's (see ptysize.ts). */
  private size: PtySize | null = null;
  private name = "";
  private readonly fileLinkLabels = new CodexFileLinkLabelCache();
  /** A held press is being handed to the program (see `holdPress`). */
  private replayingPress = false;
  private held: HeldPress | null = null;
  /** The dock group this terminal sits in; file tabs open beside it. */
  private group: unknown = undefined;
  private ptyId: number | null = null;
  private opened = false;
  private parkTimer: number | undefined;
  private parkedAt = 0;
  private dropsInFlight = 0;
  private writeUnconfirmed = false;
  private attaching = false;
  private needsReattach = false;
  /** Told about everything typed, so input-method text xterm.js dropped is sent once (see imeinput.ts). */
  private typed: { sent: () => void } | null = null;
  /** A wheel turn since the last key: tmux may be in scroll mode (see `leave_scroll` in session.rs). */
  private scrolled = false;
  /** Keys go out in order, also when one first waits for tmux to leave scroll mode. */
  private readonly outbox = new TerminalInput();
  private destroyed = false;
  /** When the user last clicked or typed in this terminal (see `osc52Allowed`). */
  private lastInput = -Infinity;
  /** When the person last sent the program something from here (`key`, `sentByPerson`): a key, text, a paste or a
   *  click it takes; not a wheel turn, the mouse merely moving, or what the terminal answers by itself. A message
   *  Shifu delivers goes in through tmux, not here. */
  private personSentAt = -Infinity;
  /** When the person last sent a message from here (Enter): what answers a question asked in text. */
  private personSubmittedAt = -Infinity;
  /** When the person last chose an option in a question tool's picker from here: a number, Space or Enter. */
  private personPickedAt = -Infinity;
  /** Since when the person has been typing a draft here (other keys than a choice), until Enter sends it or a new
   *  question is asked (`forgetDraft`): a number or a space in it ("release 2") is text, not a choice. */
  private draftSince: number | null = null;
  /** The person's inputs here in the order they reached the program, counted: the last that wrote text, the last Enter,
   *  the last choice in a picker, and the first key since the last question (`askedAnew`) that can answer an approval. */
  private inputs = 0;
  private typedNo = 0;
  private submittedNo = 0;
  private pickedNo = 0;
  private askedNo = 0;
  private approvalNo: number | null = null;
  /** The input that answered what was asked last (`answeredBy`). */
  private answeredNo = 0;
  /** When the person last pressed a key, clicked, pasted or committed input-method text in this terminal. */
  private domInputAt = -Infinity;
  /** The person's last input was no text, and nothing was drawn since (`tellInput`). */
  private inputUndrawn = false;
  /** Dockview's view of whether this panel is on screen (an inactive tab is not), read by the OSC 52 gate. */
  private dockVisible: () => boolean = () => true;
  /** The one reconnect check after the client exited; cancelled when the panel goes. */
  private retryTimer: number | undefined;
  /** The start time of the exited agent the banner was last painted for (null: running); a change repaints it. */
  private shownExited: number | null = null;
  /** Bumped per question to the backend, so an older answer never paints over a newer one. */
  private failureAsk = 0;
  private resizeObserver: ResizeObserver | null = null;
  private unsubscribe: (() => void) | null = null;
  private readonly strip = new ScrollStrip({
    wheel: (up, count) => this.wheel(up, count),
    latest: (back) => this.toLatest(back),
    page: () => pageNotches(this.term.rows, findAgent(this.name)?.kind === "claude"),
  });
  // Codex handles Ctrl+End in the transcript, including while a mouse selection holds it in place.
  private readonly followCodex = () => {
    if (this.ptyId !== null) this.key("\x1b[1;5F", false);
  };
  private readonly unsubscribeTheme = onThemeChange((t) => {
    this.term.options = terminalAppearance(t);
  });
  /** A new size changes how many cells fit: refit, which tells tmux the new size. */
  private readonly unsubscribeFontSize = onFontSizesChange((s) => {
    if (this.term.options.fontSize === s.terminal) return;
    this.term.options.fontSize = s.terminal;
    this.fitAndAttach();
  });

  constructor() {
    this.element.className = "term-panel";
    this.banner.className = "term-banner";
    this.banner.hidden = true;
    this.host.className = "term-host";
    this.host.append(this.strip.element);
    this.element.append(this.banner, this.host);
  }

  init(params: GroupPanelPartInitParameters): void {
    this.name = params.params?.agent ?? params.api.id;
    this.group = params.api.group;
    this.dockVisible = () => params.api.isVisible;
    params.api.onDidGroupChange(() => (this.group = params.api.group));
    if (!this.opened) this.open();
    this.unsubscribe ??= subscribe(() => this.onAgents());
    this.onAgents();
    params.api.onDidActiveChange(({ isActive }) => {
      if (isActive && !keyboardStays) this.focusWhenShown(params.api);
    });
    params.api.onDidVisibilityChange(({ isVisible }) => {
      if (isVisible) this.drawFromNextFrame();
    });
    // A panel born active (a task switch rebuilds the dock) never gets the change event; focus it here.
    if (params.api.isActive && !keyboardStays) this.focusWhenShown(params.api);
  }

  /** A terminal behind another tab is not drawn (`.dv-render-overlay` in style.css): xterm.js pauses, and by itself
   *  resumes only after the first frame it is seen in, which would show what was there when the tab was left, cleared
   *  or not. Dockview shows the tab in the next animation frame; resumed now, xterm.js repaints in that same frame.
   *  This is xterm.js's own handler but not its API: were it gone, that one old frame would be back, nothing else. */
  private drawFromNextFrame(): void {
    type Core = { _renderService?: { _handleIntersectionChange?(entry: { isIntersecting: boolean }): void } };
    (this.term as unknown as { _core?: Core })._core?._renderService?._handleIntersectionChange?.({ isIntersecting: true });
  }

  /** Dockview schedules its overlay visibility after activation; queue behind that layout frame, otherwise focusing
   *  a still-hidden xterm does nothing. A newer selection, or a text field being typed in, keeps its focus. */
  private focusWhenShown(api: GroupPanelPartInitParameters["api"]): void {
    queueMicrotask(() => requestAnimationFrame(() => {
      if (api.isActive && this.element.isConnected && !(document.activeElement instanceof HTMLInputElement))
        this.term.focus();
    }));
  }

  /** Once per xterm: a panel taken back from the pool (see `parked`) already has all of this. */
  private open(): void {
    this.opened = true;
    this.term.loadAddon(this.fit);
    this.term.open(this.host);
    wrapComposition(this.term);
    // Let xterm's screen linkifier see the click, but keep it from reaching the root's PTY mouse reporter:
    // Codex also opens links on mouse input, so forwarding the same click opens a second browser tab.
    const screen = this.host.querySelector<HTMLElement>(".xterm-screen")!;
    screen.addEventListener("mousedown", (e) => {
      if (this.replayingPress) return;
      const claim = () => {
        e.preventDefault();
        this.term.focus();
        e.stopPropagation();
      };
      if (this.held && this.joinsHeld(e, screen)) return claim();
      if (e.button !== 0 || this.term.modes.mouseTrackingMode === "none") return;
      const known = screen.classList.contains("xterm-cursor-pointer");
      const press = known ? undefined : this.codexTitleAt(e, screen);
      if (!known && !press) return;
      claim();
      if (press) this.holdPress(e, press.at, press.title, screen);
    });
    this.term.attachCustomKeyEventHandler((e) => this.onKey(e));
    // The OSC 52 arrives after the mouse button is up, outside any click or key, so the page may not be allowed
    // to write the clipboard itself; the backend can.
    // Only the terminal the user is working in may write the clipboard (see `osc52Allowed`).
    for (const type of ["pointerdown", "pointerup", "keydown"])
      this.host.addEventListener(type, () => (this.lastInput = Date.now()), true);
    for (const type of ["pointerdown", "pointerup", "keydown", "paste", "drop", "compositionend", "input"])
      this.host.addEventListener(type, (e) => {
        if (e.isTrusted) this.domInputAt = Date.now();
      }, true);
    this.term.parser.registerOscHandler(52, (data) => {
      const text = decodeOsc52(data);
      const visibility = this.dockVisible() ? getComputedStyle(this.host).visibility : "hidden";
      if (text !== null && osc52Allowed(document, this.host, visibility, Date.now() - this.lastInput))
        void clipboardWrite(text).catch(reportError);
      return true;
    });
    this.term.registerLinkProvider({ provideLinks: (y, done) => void this.provideLinks(y).then(done, () => done(undefined)) });
    if (this.term.textarea) {
      this.typed = catchDroppedInput(this.host, this.term.textarea, (data) => this.key(data));
      // xterm.js marks its textarea aria-multiline="false", which Chromium reports as a text field; WebKit still
      // reports a text area unless the role is set too. Doubao's voice input (hold fn) only opens on a text field
      // (11-09: it opened in Orca, never in Shifu).
      this.term.textarea.setAttribute("role", "textbox");
    }
    this.term.onData((data) => this.key(data));
    // The right button opens Shifu's menu. Caught before xterm.js sees it, so it is not reported to tmux, which has
    // `mouse on` and would draw its own menu, and a selection survives the click.
    for (const type of ["mousedown", "mouseup", "pointerdown", "pointerup"])
      this.host.addEventListener(type, (e) => {
        if ((e as MouseEvent).button === 2) e.stopPropagation();
      }, true);
    this.host.addEventListener("contextmenu", (e) => {
      e.preventDefault();
      e.stopPropagation();
      this.contextMenu(e);
    }, true);
    // A file dropped here goes in as its path, as in Terminal.app; Claude and Codex attach an image path as the image.
    this.element.addEventListener("dragover", (e) => {
      if (!e.dataTransfer?.types.includes("Files")) return;
      e.preventDefault();
      e.dataTransfer.dropEffect = "copy";
    });
    this.element.addEventListener("drop", (e) => {
      const data = e.dataTransfer;
      if (!data?.types.includes("Files")) return;
      e.preventDefault();
      e.stopPropagation();
      // The DataTransfer is emptied once this handler returns; take what is needed now.
      this.dropsInFlight++;
      void this.dropFiles(fileUris(data.getData("text/uri-list")), Array.from(data.files))
        .catch(reportError).finally(() => { this.dropsInFlight--; });
    });
    this.term.onResize(({ cols, rows }) => this.size?.want(cols, rows));
    // A hidden panel has no size; fit and attach only once it is laid out. While an edge is dragged, once the drag
    // ends (refits.ts).
    this.resizeObserver = new ResizeObserver(() => refitAfterDrag(this.refit));
    this.resizeObserver.observe(this.host);
  }

  private onKey(e: KeyboardEvent): boolean {
    // Shift+Enter means "new line" to Claude and Codex; the backend writes it into the pane (see
    // `term_shift_enter`). Other programs get Enter, as in a plain terminal. The keypress that follows the
    // keydown must be swallowed too, or xterm.js sends its own CR for it and the message is submitted.
    if (e.key === "Enter" && e.shiftKey) {
      if (e.type === "keydown") {
        this.flushHeld();
        const kind = findAgent(this.name)?.kind;
        if (kind === "claude" || kind === "codex" || kind === "codebuddy") this.afterScroll(() => termShiftEnter(this.name, this.ptyId ?? undefined).then(() => this.tellInput("other")).catch(reportError));
        // Kimi and Antigravity take Ctrl-J as a new line.
        else if (kind === "kimi" || kind === "antigravity") this.key("\n");
        else this.key("\r");
      }
      return false;
    }
    // Doubao's voice input delivers a whole sentence as one synthetic key: keydown/keypress with `key` set to the
    // text (keyCode 65, charCode its first character). xterm.js sends only `charCode`, i.e. the first character, and
    // ignores the input event that follows. A keypress only ever names a character or "Enter", so several code
    // points here are text.
    if (e.type === "keypress" && e.key !== "Enter" && [...e.key].length > 1) {
      this.key(e.key);
      return false;
    }
    if (e.type !== "keydown") return true;
    if (e.metaKey && e.key === "c" && this.term.hasSelection()) {
      void navigator.clipboard.writeText(this.term.getSelection());
      return false;
    }
    return !(e.metaKey && APP_KEYS.has(e.key.toLowerCase()));
  }

  /**
   * Links on buffer line `y` (1-based). A path a TUI wrapped continues on the next rows, so those are read together
   * (see `glueRows`); each character keeps the cell it came from. `fresh` reads a Codex transcript again rather
   * than take the answer shared for this reply (`CodexFileLinkLabelCache`); `rowAt` is where the lines come from,
   * the screen as it is unless a held press brings the one it was made on. `seen` is given what the transcript
   * named, the titles of other links included, unless the conversation moved on meanwhile.
   */
  private async provideLinks(y: number, fresh = false, rowAt: Rows = this.liveRows(), seen?: (labels: readonly CodexFileLink[]) => void): Promise<ILink[] | undefined> {
    const agent = findAgent(this.name);
    const sourceMessage = agent?.kind === "codex" ? agent.last_message : undefined;
    const columns = agent?.kind === "codex" ? linkColumns(rowAt, y - 1) : [undefined];
    const blocks = columns.map((column) => {
      const block = glueRows(rowAt, y - 1, column);
      return { ...block, split: columns.length > 1, directChoices: linkChoices(block.text, block.breaks, block.soft, sourceMessage) };
    });
    const renderedFileLink = blocks.some((block) => needsCodexFileLinkLabels(block.text, block.directChoices) || block.cells.some((cell) => cell.underlined));
    const named = await this.fileLinkLabels.get(agent, renderedFileLink, codexFileLinkLabels, fresh);
    const current = findAgent(this.name);
    if (agent && (this.name !== agent.name || current?.session_id !== agent.session_id || current?.status_since !== agent.status_since || current?.last_message !== agent.last_message)) return undefined;
    seen?.(named);
    const labels = named.filter((entry) => !entry.other);
    const labelNames = labels.map((entry) => entry.label);
    const choices = blocks.flatMap(({ text, cells, breaks, soft, directChoices, split }) => {
      const explicitPaths = labels.length ? linkChoices(text, breaks, soft, sourceMessage, labelNames) : directChoices;
      const titles = underlinedFileLinks(text, cells, labels).filter(([title]) => {
        const overlapsPath = directChoices.some((alternatives) => alternatives.some((path) =>
          path.start < title.end && path.end > title.start));
        return !overlapsPath;
      });
      return [
        ...explicitPaths.map((links) => ({ links, titled: false })),
        ...titles.map((links) => ({ links, titled: true })),
      ].map(({ links, titled }) => ({
        titled,
        alternatives: links
          .filter((link) => cells[link.start].y <= y && cells[link.end - 1].y >= y)
          .map((link) => ({ link, cells, split })),
      })).filter(({ alternatives }) => alternatives.length > 0);
    });
    if (choices.length === 0) return undefined;
    const cwd = agent?.cwd ?? "";
    // A title from the transcript is still a link if its destination has moved. Check it on click, so
    // the press stays in Shifu even when the file is missing or the filesystem is slow.
    const paths = choices.filter(({ titled }) => !titled)
      .flatMap(({ alternatives }) => alternatives.filter(({ link }) => link.kind === "path"));
    const resolved = paths.length ? await pathsResolve(paths.map(({ link }) => link.target), cwd) : [];
    const links: ILink[] = [];
    for (const { alternatives, titled } of choices) {
      const found = titled ? alternatives[0]
        : alternatives.find((candidate) => candidate.link.kind === "url" || resolved[paths.indexOf(candidate)]);
      if (!found) continue;
      const l = found.link;
      // In a split, a multirow range would also make the neighboring pane clickable.
      const linkCells = found.cells.slice(l.start, l.end);
      const visible = found.split ? linkCells.filter((cell) => cell.y === y) : linkCells;
      if (visible.length === 0) continue;
      const start: IBufferCellPosition = { x: visible[0].x, y: visible[0].y };
      const tail = visible[visible.length - 1];
      const range = { start, end: { x: tail.x + tail.w - 1, y: tail.y } };
      if (l.kind === "url") {
        links.push({ range, text: l.target, activate: () => void pathOpen(l.target).catch(reportError) });
        continue;
      }
      if (titled) {
        const files = l.files;
        links.push({
          range,
          text: l.target,
          activate: (e) => void (files
            ? this.filesMenu(e, files, cwd)
            : this.resolvePathMenu(e, l.target, cwd, l.line)).catch(reportError),
        });
        continue;
      }
      const hit = resolved[paths.indexOf(found)]!;
      links.push({ range, text: hit.path, activate: (e) => this.pathMenu(e, hit.path, hit.is_dir, l.line) });
    }
    return links;
  }

  /** The buffer's lines as they are when read. */
  private liveRows(): Rows {
    const buffer = this.term.buffer.active;
    const cols = this.term.cols;
    return (i) => {
      const line = i >= 0 ? buffer.getLine(i) : undefined;
      if (!line) return undefined;
      const cells: Cell[] = [];
      for (let x = 0; x < cols; x++) {
        const cell = line.getCell(x);
        cells.push({ chars: cell?.getChars() ?? "", width: cell?.getWidth() ?? 1, underlined: !!cell?.isUnderline() });
      }
      return { cells, wrapped: line.isWrapped };
    };
  }

  /** The lines on screen now, kept as they are. */
  private screenRows(): Rows {
    const live = this.liveRows();
    const top = this.term.buffer.active.viewportY;
    const kept = new Map<number, ReturnType<Rows>>();
    for (let i = top; i < top + this.term.rows; i++) kept.set(i, live(i));
    return (i) => kept.get(i);
  }

  /** The cell under the mouse (1-based, as link ranges are). */
  private cellAt(e: MouseEvent, screen: HTMLElement): IBufferCellPosition | undefined {
    const box = screen.getBoundingClientRect();
    const x = Math.floor((e.clientX - box.left) * this.term.cols / box.width) + 1;
    const row = Math.floor((e.clientY - box.top) * this.term.rows / box.height);
    if (x < 1 || x > this.term.cols || row < 0 || row >= this.term.rows) return undefined;
    return { x, y: row + this.term.buffer.active.viewportY + 1 };
  }

  /** Where a press lands on underlined text in a Codex conversation, which may be a file title (see `holdPress`). */
  private codexTitleAt(e: MouseEvent, screen: HTMLElement): { at: IBufferCellPosition; title: Underlined } | undefined {
    if (findAgent(this.name)?.kind !== "codex") return undefined;
    const at = this.cellAt(e, screen);
    const title = at && this.underlinedAt(at.y, at.x);
    return at && title ? { at, title } : undefined;
  }

  /** The run of underlined cells on buffer line `y` through column `x` (both 1-based), if that cell is underlined. */
  private underlinedAt(y: number, x: number): Underlined | undefined {
    const line = this.term.buffer.active.getLine(y - 1);
    if (!line?.getCell(x - 1)?.isUnderline()) return undefined;
    let start = x - 1;
    let end = x - 1;
    while (start > 0 && line.getCell(start - 1)?.isUnderline()) start--;
    while (end + 1 < this.term.cols && line.getCell(end + 1)?.isUnderline()) end++;
    let text = "";
    for (let i = start; i <= end; i++) text += line.getCell(i)?.getChars() ?? "";
    return { y, start: start + 1, text };
  }

  /** Whether the pressed text is still where it was pressed. */
  private titleInPlace(title: Underlined): boolean {
    const now = this.underlinedAt(title.y, title.start);
    return now?.start === title.start && now.text === title.text;
  }

  /**
   * A press on underlined Codex text that xterm has no link for. xterm learns a row's links when the mouse enters
   * the row, and the answer for a file title comes from the backend: a press can arrive before it does (a tap right
   * after the pointer moves), and a title drawn on the row the pointer was already in is not asked about again.
   * Codex opens such a title in its own reader inside the terminal (#335), so the press waits here for a fresh
   * answer, at most `HOLD_LIMIT_MS`: a file link opens Shifu's menu on release, and anything else gets the press,
   * and what followed it, in order (`releaseHeld`), once the wait is over: the reply may reach the transcript only
   * meanwhile (`linkAt`). The one exception is a plain click on a title Codex may still be writing, which waits for
   * the reply (`waitForReply`). One press is held at a time. Until the answer, its release and further clicks on the
   * same cell (a double click) wait with it; any other input sends it on first, but not a focus report (#410), and a
   * press elsewhere in the window drops it.
   */
  private holdPress(down: MouseEvent, at: IBufferCellPosition, title: Underlined, screen: HTMLElement): void {
    const onUp = (e: MouseEvent) => {
      // Only the release of the press waiting last; `releaseHeld` has ended the hold before its copies go out.
      if (e.button !== 0 || !pressDown(held)) return;
      held.events.push(e);
      if (held.link) this.activateHeld(held);
    };
    // The window losing focus ends the hold: nothing is sent and no menu opens over where the person went. While a
    // button is down, so does the mouse moving with no button down (the release went elsewhere). Moved out of the
    // cell pressed and further than a cell from the press before the answer, it is a drag, such as a selection, which
    // is no click on a title: the program gets the press now, so that it sees the motion that follows (xterm reports
    // a drag only once it has seen the press). A hand's tremor stays a click on a title; on anything else, the
    // program gets that motion too, after the press, when the hold ends.
    const lost = (e: Event) => {
      if (e.type === "blur") return held.end();
      const press = pressDown(held);
      if (!press) return;
      const move = e as MouseEvent;
      if (move.buttons === 0) return held.end();
      if (held.link || !(move.buttons & 1)) return;
      const cell = this.cellAt(move, held.screen);
      const box = held.screen.getBoundingClientRect();
      const across = ((move.clientX - press.clientX) * this.term.cols) / box.width;
      const down = ((move.clientY - press.clientY) * this.term.rows) / box.height;
      if ((cell?.x !== held.at.x || cell.y !== held.at.y) && Math.hypot(across, down) > 1) return this.releaseHeld();
      held.events.push(move);
    };
    // The person moved on before the answer: a press anywhere else in the window, the right button (Shifu's own
    // menu), or the keyboard going to a field outside the terminal. Nothing is sent and no menu opens, least of all
    // over one they opened there. (A panel around the terminal taking the keyboard is not moving on.)
    const elsewhere = (e: Event) => {
      const target = e.target instanceof Node ? e.target : null;
      const inside = !!target && (this.element.contains(target) || (e.type === "focusin" && target.contains(this.element)));
      if (e.type === "contextmenu" || !inside) held.end();
    };
    const timer = window.setTimeout(() => {
      if (this.held !== held || held.link) return;
      if (this.plainClick(held) && this.writing(held)) this.waitForReply(held);
      else this.releaseHeld();
    }, HOLD_LIMIT_MS);
    const held: HeldPress = {
      at, title, rows: this.screenRows(), session: findAgent(this.name)?.session_id, pty: this.ptyId, screen, events: [down],
      end: () => {
        window.clearTimeout(timer);
        document.removeEventListener("mouseup", onUp, true);
        document.removeEventListener("mousemove", lost, true);
        for (const type of MOVED_ON) document.removeEventListener(type, elsewhere, true);
        window.removeEventListener("blur", lost);
        if (this.held === held) this.held = null;
        if (held.menu) {
          held.menu = false;
          closeMenu();
        }
      },
    };
    this.held = held;
    document.addEventListener("mouseup", onUp, true);
    document.addEventListener("mousemove", lost, true);
    for (const type of MOVED_ON) document.addEventListener(type, elsewhere, true);
    window.addEventListener("blur", lost);
    this.linkAt(held).then((link) => {
      if (this.held !== held) return;
      if (!link) return this.releaseHeld();
      held.link = link;
      window.clearTimeout(timer);
      if (held.events.some((e) => e.type === "mouseup")) this.activateHeld(held);
    }, () => {
      // A click waiting for its reply is not handed to the program for want of an answer: Shifu's menu says it can't
      // tell what it is.
      if (this.held === held) held.waiting ? this.notOpened(held) : this.releaseHeld();
    });
  }

  /** Whether the held press is one plain click: pressed once and released, every event of it in the cell pressed,
   *  as on the screen now. What the program would get of it is one press and one release in that cell. */
  private plainClick(held: HeldPress): boolean {
    const { events, screen } = held;
    if (events.filter((e) => e.type === "mousedown").length !== 1 || events.at(-1)?.type !== "mouseup") return false;
    const box = screen.getBoundingClientRect();
    const cell = (e: MouseEvent) =>
      `${Math.floor(((e.clientX - box.left) * this.term.cols) / box.width)},${Math.floor(((e.clientY - box.top) * this.term.rows) / box.height)}`;
    return events.every((e) => cell(e) === cell(events[0]));
  }

  /** Whether the held press may be on a title Codex is still writing: the conversation is in a turn, and the
   *  transcript, as last read, has no link of any kind with that title. */
  private writing(held: HeldPress): boolean {
    return !held.named && findAgent(this.name)?.status === "running";
  }

  /**
   * A plain click (`plainClick`) on a title Codex may still be writing (`writing`), with no file link found in
   * `HOLD_LIMIT_MS`. Codex writes a reply to its transcript only once it has finished it (#494), and would open a file
   * title in its own reader. So the click stays in Shifu, whose menu says that it waits for the reply, and the
   * transcript is read on (`linkAt`) until it has it: then the file menu opens in its place (`activateHeld`), or the
   * menu says what else the title is (`notOpened`). It is never handed to the program afterwards. Any new input but
   * the mouse merely moving and what the terminal answers by itself ends the wait with nothing sent for it, as Escape
   * does: a press anywhere (the menu closes on it), a wheel turn, a key, the window losing focus, a task switch. The
   * new input is then taken as it would be with nothing held. Anything else held (a press still down, a drag, a
   * double click) went to the program at `HOLD_LIMIT_MS`, as it always did.
   */
  private waitForReply(held: HeldPress): void {
    held.waiting = true;
    held.menu = true;
    const release = held.events.find((e) => e.type === "mouseup")!;
    // Its Escape goes no further, nor that of the menu that comes in its place: in a turn, Codex takes it as "stop".
    showMenu(release.clientX, release.clientY, [{
      label: tr("Codex 还在写这段回复", "Codex is still writing this reply"),
      hint: tr("写完后这里会打开文件菜单", "The file menu opens here once it has finished"),
      run: () => {},
    }], {
      ownEscape: true,
      onClose: () => {
        if (!held.menu) return;
        held.menu = false;
        held.end();
      },
    });
  }

  /** The transcript's links, of any kind, whose title is the text held, in the lines it was pressed on. */
  private namedAt(held: HeldPress, labels: readonly CodexFileLink[]): readonly CodexFileLink[] | undefined {
    const named = linkColumns(held.rows, held.at.y - 1).flatMap((column) => {
      const { text, cells } = glueRows(held.rows, held.at.y - 1, column);
      return titleLinksAt(text, cells, labels, held.at);
    });
    return named.length ? named : undefined;
  }

  /** A click that waited for its reply (`waitForReply`) and is no file link Shifu can open: the transcript links its
   *  title to something else, to a file and to something else (an `other` link with no target), or has no such
   *  title a while after the turn ended. Shifu's menu says so, and offers a web page it links to; nothing goes to the
   *  program. */
  private notOpened(held: HeldPress): void {
    const release = held.events.find((e) => e.type === "mouseup")!;
    const named = (held.named ?? []).filter((link) => link.other);
    const both = named.some((link) => !link.target);
    const others = both ? [] : [...new Set(named.map((link) => link.target))];
    held.end();
    const nothing = () => {};
    const cannotTell = {
      label: tr("认不出这是哪个文件", "Shifu can't tell which file this is"),
      hint: both
        ? tr("Codex 的回复里，这个标题既链接到文件，也链接到别处", "Codex's reply uses this title for a file and for something else")
        : tr("Codex 的回复里，这个标题没有链接到文件", "Codex's reply does not link this title to a file"),
      run: nothing,
    };
    showMenu(release.clientX, release.clientY, others.length
      ? others.map((target) => {
        const page = webPage(target);
        return page
          ? { label: tr("打开链接", "Open Link"), hint: target, run: () => pathOpen(page).catch(reportError) }
          : { label: tr("不是文件链接", "Not a file link"), hint: target, run: nothing };
      })
      : [cannotTell], { ownEscape: true });
  }

  /** The link under the held press, in the lines it was made on, asked afresh, and asked again (see `RELOOK_MS`) for
   *  as long as the press waits: Codex draws a reply before it writes it to the transcript the labels come from
   *  (#410). When the conversation moved on during an answer, `provideLinks` gives none, and it is asked again at
   *  once; when another conversation took the pane, the press is dropped: what it was on belongs to the one before.
   *  A click that waits for its reply (`waitForReply`) is asked about every `WAIT_RELOOK_MS` until the transcript has
   *  its title, or until `SETTLE_MS` after Codex's turn ended (`notOpened`). */
  private async linkAt(held: HeldPress): Promise<ILink | undefined> {
    let idleSince: number | undefined;
    for (let fresh = false; this.held === held; fresh = true) {
      const before = findAgent(this.name);
      if (before?.session_id !== held.session) return void held.end();
      const asked = performance.now();
      let labels: readonly CodexFileLink[] | undefined;
      const links = await this.provideLinks(held.at.y, fresh, held.rows, (seen) => (labels = seen));
      const link = links?.find((candidate) => inLink(candidate, held.at));
      const now = findAgent(this.name);
      if (now?.session_id !== held.session) return void held.end();
      if (link) return link;
      if (labels) held.named = this.namedAt(held, labels);
      if (held.waiting && this.held === held) {
        if (now?.status === "running") idleSince = undefined;
        else idleSince ??= asked;
        if (held.named || (labels && idleSince !== undefined && asked - idleSince >= SETTLE_MS)) return void this.notOpened(held);
      }
      const changed = now?.status_since !== before?.status_since || now?.last_message !== before?.last_message;
      const pause = held.waiting ? WAIT_RELOOK_MS : RELOOK_MS;
      if (!changed) await new Promise((resolve) => window.setTimeout(resolve, pause - (performance.now() - asked)));
    }
    return undefined;
  }

  /** Whether a press while another is held belongs with it: a left press on the same cell, before the answer. Any
   *  other press sends the held one on first, so the program sees them in the order they were made. */
  private joinsHeld(e: MouseEvent, screen: HTMLElement): boolean {
    const held = this.held!;
    // A press while a click waits for its reply ends the wait, with nothing sent for it (`waitForReply`).
    if (held.waiting) {
      held.end();
      return false;
    }
    const at = e.button === 0 && !held.link ? this.cellAt(e, screen) : undefined;
    // Another click on the same cell joins it (a double click), unless what was clicked there is gone.
    if (at?.x === held.at.x && at.y === held.at.y && this.titleInPlace(held.title)) {
      held.events.push(e);
      return true;
    }
    // A link still waiting for its release here lost it (the button came up outside the window).
    this.releaseHeld();
    return false;
  }

  /** The held press was on a file link and has been released: one menu, however many clicks waited with it. A click
   *  that waited for its reply was a plain click on the cell pressed, wherever the screen has moved since; its menu
   *  keeps its Escape (`waitForReply`). */
  private activateHeld(held: HeldPress): void {
    const release = held.events.find((e) => e.type === "mouseup")!;
    held.end();
    if (held.waiting) waitedClicks.add(release);
    if (held.link && (held.waiting || inLink(held.link, this.cellAt(release, held.screen)))) held.link.activate(release, held.link.text);
  }

  /** Later input goes after a press still waiting to be sent on. It ends a click waiting for its reply instead, with
   *  nothing sent for it, and its menu closes (`waitForReply`). */
  private flushHeld(): void {
    if (!this.held || this.held.link || this.replayingPress) return;
    if (this.held.waiting) return this.held.end();
    this.releaseHeld();
  }

  /** Give the program the held press and what waited with it, through xterm so each report keeps its encoding.
   *  A button still down is released by the hand: xterm listens for that once it has seen the press. */
  private releaseHeld(): void {
    const held = this.held;
    if (!held) return;
    held.end();
    // Never a click that waited for its reply (`waitForReply`): it ends in Shifu's menu, or with nothing sent.
    if (held.waiting) return;
    // Never from a screen that is off the page or has no size (a parked panel): xterm would measure nothing and
    // write NaN coordinates to the pane, which the program reads as typed text starting with Esc.
    const box = held.screen.getBoundingClientRect();
    if (held.link || !held.screen.isConnected || box.width <= 0 || box.height <= 0) return;
    // Nor once the keyboard has gone elsewhere in the window (a click on the sidebar's search, #410): xterm takes
    // the keyboard on a press, and the person has moved on. A window in the background keeps its focused element.
    const keyboard = document.activeElement;
    if (!keyboard || !this.element.contains(keyboard)) return;
    // Nor when the text pressed is no longer there, or no longer under the place pressed (the terminal moved), or
    // another conversation has the pane: the press would land on something else.
    const cell = this.cellAt(held.events[0], held.screen);
    if (!this.titleInPlace(held.title) || cell?.x !== held.at.x || cell.y !== held.at.y) return;
    if (findAgent(this.name)?.session_id !== held.session) return;
    // Only into the attachment it was pressed on, still live: never into the next one (#475 review).
    if (held.pty === null || this.ptyId !== held.pty) return;
    this.replayingPress = true;
    try {
      for (const e of held.events) (e.type === "mousedown" ? held.screen : document).dispatchEvent(new MouseEvent(e.type, e));
    } finally {
      this.replayingPress = false;
    }
  }

  /** OSC 8 labels in Codex/Claude output use the same file menu as visible paths, rather than window.open. */
  private async openHyperlink(e: MouseEvent, uri: string): Promise<void> {
    let link = parseLinkTarget(uri, true);
    // Only a rejected file URL needs the Mac's name. Web links and already-local paths need no extra IPC.
    if (!link && uri.startsWith("file://")) link = parseLinkTarget(uri, true, await fileLinkHostname());
    if (!link) return;
    if (link.kind === "url") return pathOpen(link.target);
    return this.resolvePathMenu(e, link.target, findAgent(this.name)?.cwd ?? "", link.line);
  }

  private async resolvePathMenu(e: MouseEvent, target: string, cwd: string, line?: number): Promise<void> {
    const paths = await pathsResolve(pathCandidates(target), cwd);
    const hit = paths.find((p) => p !== null);
    if (!hit) throw new Error(tr(`文件不存在：${target}`, `File not found: ${target}`));
    this.pathMenu(e, hit.path, hit.is_dir, line);
  }

  /** Real paths when the drop names them; otherwise WebKit only hands over bytes, so save a copy and use its path, or,
   *  for a file over the copy cap, its own path from the drag pasteboard (drops.ts). */
  private async dropFiles(paths: string[], files: File[]): Promise<void> {
    const dropped = paths.length ? { paths, inPlace: [] } : await saveDroppedFiles(files, dropSave, dropPaths);
    if (dropped.paths.length === 0) return;
    this.term.paste(dropped.paths.map(shellEscape).join(" ") + " ");
    this.term.focus();
    if (dropped.inPlace.length) reportNotice(inPlaceText(dropped.inPlace));
  }

  /** Session id: what `claude --resume` / `codex resume` take. Terminal id: the agent's name, as in SHIFU_ID and
   *  the `shifu` command line. */
  private contextMenu(e: MouseEvent): void {
    const copy = (text: string) => clipboardWrite(text).catch(reportError);
    const items: MenuItem[] = [];
    if (this.term.hasSelection()) {
      const selection = this.term.getSelection();
      items.push({ label: tr("复制", "Copy"), run: () => copy(selection) });
    }
    const session = findAgent(this.name)?.session_id;
    // Antigravity starts its conversation, and so sends its ID, only with the first message; say so rather than
    // leave the item out.
    items.push(session
      ? { label: tr("复制会话 ID", "Copy Session ID"), run: () => copy(session) }
      : { label: tr("复制会话 ID", "Copy Session ID"), hint: tr("发出第一条消息后才有", "Available after the first message"), run: () => {} });
    const name = this.name;
    items.push({ label: tr("复制终端 ID", "Copy Terminal ID"), run: () => copy(name) });
    showMenu(e.clientX, e.clientY, items);
  }

  /** Resolve ambiguous titles before offering the same actions as a direct link. */
  private async filesMenu(e: MouseEvent, files: readonly FileChoice[], cwd: string): Promise<void> {
    const resolved = await pathsResolve(files.flatMap((file) => file.paths), cwd);
    let at = 0;
    const found = files.flatMap(({ paths, line }) => {
      const hits = resolved.slice(at, at += paths.length);
      const hit = hits.find((h) => h !== null && !h.is_dir);
      return hit ? [{ path: hit.path, line }] : [];
    });
    if (!found.length) throw new Error(tr("找不到链接指向的文件", "No linked file found"));
    showMenu(e.clientX, e.clientY, found.map(({ path, line }) => ({
      label: path.split("/").pop() ?? path,
      hint: line === undefined ? path : path + "#L" + line,
      run: () => this.pathMenu(e, path, false, line),
    })), { ownEscape: waitedClicks.has(e) });
  }

  private pathMenu(e: MouseEvent, path: string, isDir: boolean, line?: number): void {
    const view = () => openFile(path, line, this.group);
    showMenu(e.clientX, e.clientY, [
      ...(isDir || cannotShow(path) || opensOutsideShifu(path) ? [] : [{ label: tr("在 Shifu 里查看", "View in Shifu"), run: view }]),
      { label: isDir ? tr("在 Finder 中打开", "Open in Finder") : tr("用默认程序打开", "Open with Default App"), run: () => pathOpen(path).catch(reportError) },
      ...(isDir ? [] : [{ label: tr("选择其他应用…", "Open With…"), run: () => pathOpenWith(path).catch(reportError) }]),
      ...(!isDir && opensOutsideShifu(path) && wordFormat(path) !== null ? [{ label: tr("在 Shifu 中预览", "Preview in Shifu"), run: view }] : []),
      { label: tr("在 Finder 中显示", "Show in Finder"), run: () => pathReveal(path).catch(reportError) },
    ], { ownEscape: waitedClicks.has(e) });
  }

  /** Typed or mouse input from xterm.js. The first key after a wheel turn takes tmux out of scroll mode first, so
   *  it reaches the program: CodeBuddy does not take the mouse, and its pickers ignored Enter after a scroll. */
  private key(data: string, fromPerson = true): void {
    // Keys, wheel turns and other presses do not overtake a press still waiting; the mouse merely moving may, and so
    // may a focus report: the keyboard leaving is no reason to give Codex a click on a file title (#410). Nor does
    // anything else the terminal answers by itself (a cursor position report) end a click waiting for its reply.
    if (!mouseMoved(data) && !(this.held?.waiting ? automaticReport(data) : focusReport(data))) this.flushHeld();
    this.typed?.sent(); // now, not when it goes out: the input-method check runs before a queued key leaves
    const mouse = mouseReport(data);
    // Shifu's own buttons ("back to latest") send keys too; those are no answer to anything.
    const kind = fromPerson ? answerKind(data, Date.now() - this.domInputAt) : "none";
    const input = fromPerson ? inputKind(data) : null;
    // Counted once it reached the program: a key dropped with an attachment that went away answered nothing.
    const send = () => this.send(data).then((wrote) => {
      if (!wrote) return;
      const no = ++this.inputs;
      if (input === "text") this.typedNo = no;
      if (kind === "submit") this.submittedNo = no;
      if (kind === "submit" || (kind === "act" && picksOption(data))) this.pickedNo = no;
      if (kind !== "none" && answersApproval(data)) this.approvalNo ??= no;
      if (input) this.tellInput(input);
      if (kind === "none") return;
      this.personSentAt = Date.now();
      if (kind === "submit") this.personSubmittedAt = this.personSentAt;
      if (kind === "submit" || (picksOption(data) && this.draftSince === null)) this.personPickedAt = this.personSentAt;
      if (kind === "submit") this.draftSince = null;
      // A click (as one that gives the terminal the keyboard) is no typing.
      else if (!picksOption(data) && !mouse) this.draftSince ??= this.personSentAt;
    });
    if (mouse) {
      if (mouse === "wheel") {
        this.scrolled = true;
        this.strip.noteWheel(wheelNotches(data));
      }
      this.afterScroll(send, false);
      return;
    }
    // Sending a message takes the program back to its latest output.
    if (data.includes("\r")) this.strip.reset();
    // A focus change or a reply to a terminal query does not end the person's reading.
    this.afterScroll(send, !automaticReport(data));
  }

  /** What anything but text did to its input box the program draws after the key: told once more with its next output. */
  private tellInput(input: "text" | "other", drawn = false): void {
    this.inputUndrawn = input === "other" && !drawn;
    personInputListeners.forEach((listener) => listener(this.name, input));
  }

  /** Wheel turns from the scroll bar: the same reports a mouse over the middle of the terminal sends. */
  private wheel(up: boolean, count: number): void {
    const report = wheelReport(up, Math.ceil(this.term.cols / 2), Math.ceil(this.term.rows / 2));
    this.flushHeld();
    this.scrolled = true;
    this.strip.noteWheel(up ? count : -count);
    this.afterScroll(() => this.send(report.repeat(count)), false);
  }

  /** Back to the latest output: scroll down past where the bar went up, and leave tmux's scroll mode. Claude also
   *  gets its own jump key (Ctrl+End), which a Mac keyboard cannot send. */
  private toLatest(back: number): void {
    this.wheel(false, back + 20);
    if (findAgent(this.name)?.kind === "claude") this.key("\x1b[1;5F", false);
    else this.afterScroll(() => undefined);
  }

  private afterScroll(run: () => unknown, leave = true): void {
    const scrolled = leave && this.scrolled;
    if (leave) this.scrolled = false;
    const name = this.name;
    void this.outbox.enqueue(async (current, id) => {
      if (scrolled) await termLeaveScroll(name, id).catch(reportError);
      if (current()) await run();
    }).catch(reportError);
  }

  /** Writes `data` to the attached client; true once it was written. */
  private async send(data: string): Promise<boolean> {
    if (this.ptyId === null || !data) return false;
    // A timeout can leave the native write queued. The next successful write through the
    // same pane gate confirms that the earlier job has finished. Never retry its bytes here.
    this.writeUnconfirmed = true;
    await ptyWrite(this.ptyId, data);
    this.writeUnconfirmed = false;
    return true;
  }

  private readonly refit = () => {
    if (this.destroyed) return;
    this.fitAndAttach();
    this.strip.layout();
  };

  private fitAndAttach(): void {
    if (this.host.clientWidth <= 0 || this.host.clientHeight <= 0) return;
    this.fit.fit();
    if (this.ptyId === null && !this.attaching && !this.needsReattach) void this.attach();
  }

  private onAgents(): void {
    const agent = findAgent(this.name);
    // A press held on the conversation before this one is dropped at once: no menu for its file, no click joining it.
    if (this.held && agent?.session_id !== this.held.session) this.held.end();
    this.element.classList.toggle("codex-terminal", agent?.kind === "codex");
    this.syncScrollStrip(agent);
    this.banner.hidden = !agent?.exited;
    // A retry that dies again before the next poll never shows as running; its new start time still asks again.
    const exitedSince = agent?.exited ? agent.status_since : null;
    if (exitedSince !== this.shownExited) {
      this.shownExited = exitedSince;
      if (exitedSince !== null) this.explainExit();
    }
    // The session was gone when the client died; once the agent is running again, connect to the new one.
    if (agent && !agent.exited && this.needsReattach && this.ptyId === null) {
      this.needsReattach = false;
      this.term.reset();
      this.fitAndAttach();
    }
  }

  /** Plain "已退出" first; if it ended right at launch, why and what to run (see launchfailure.ts). */
  private explainExit(): void {
    const ask = ++this.failureAsk;
    const name = this.name;
    paintBanner(this.banner, name, null);
    agentLaunchFailure(name)
      .then((failure) => {
        if (failure && ask === this.failureAsk && this.shownExited !== null && !this.destroyed) paintBanner(this.banner, name, failure);
      })
      .catch(reportError);
  }

  private syncScrollStrip(agent = findAgent(this.name)): void {
    this.strip.setConnection(this.ptyId !== null && !agent?.exited, agent?.kind === "codex" ? this.followCodex : null);
  }

  private async attach(): Promise<void> {
    this.attaching = true;
    try {
      const [cols, rows] = [this.term.cols, this.term.rows];
      await ensurePtyClaim();
      const id = await termAttach(this.name, cols, rows);
      if (this.destroyed) {
        unregister(id);
        void ptyKill(id).catch(() => undefined);
        return;
      }
      this.ptyId = id;
      this.writeUnconfirmed = false;
      this.size = new PtySize((c, r) => ptyResize(id, c, r), reportError, cols, rows);
      this.size.want(this.term.cols, this.term.rows);
      this.outbox.attach(id);
      this.syncScrollStrip();
      register(id, {
        data: (data, done) => this.term.write(data, () => {
          done();
          if (this.inputUndrawn) this.tellInput("other", true);
        }),
        exit: (code) => {
          if (this.ptyId !== id) return;
          // A press held on this attachment goes nowhere: what it was on has gone with it.
          this.held?.end();
          this.outbox.invalidate();
          this.ptyId = null;
          if (TerminalPanel.parked.get(this.name) === this) return this.destroy();
          this.size = null;
          this.strip.setConnection(false, null);
          this.strip.reset();
          this.needsReattach = true;
          this.term.write(tr(`\r\n[已断开 ${code ?? "?"}]\r\n`, `\r\n[Disconnected ${code ?? "?"}]\r\n`));
          // One retry for a client that died while its agent is still running.
          window.clearTimeout(this.retryTimer);
          this.retryTimer = window.setTimeout(() => {
            if (!this.destroyed) this.onAgents();
          }, 1000);
        },
      });
    } catch (e) {
      // During startup recovery the saved conversation may not have its new pane yet.
      // Drop keys intended for the failed attachment and reconnect on a live-agent update.
      this.outbox.invalidate();
      this.needsReattach = true;
      if (!this.destroyed && !findAgent(this.name)?.exited) reportError(attachErrorText(this.name, e instanceof Error ? e.message : String(e)));
    } finally {
      this.attaching = false;
    }
  }

  /** When the person last sent the program a key or click that is no mere navigation (`Date.now()`), `-Infinity`
   *  if never: what answers an approval. */
  get lastSentByPerson(): number {
    return this.personSentAt;
  }

  /** When the person last sent a message (Enter) from this terminal, `-Infinity` if never: what answers a question
   *  asked in text. Typing a draft and erasing it, or going back to the latest output, is not that. */
  get lastSubmittedByPerson(): number {
    return this.personSubmittedAt;
  }

  /** When the person last chose an option from here (a number, Space or Enter), `-Infinity` if never: what answers a
   *  question asked with a question tool's picker (#457). */
  get lastPickedByPerson(): number {
    return this.personPickedAt;
  }

  /** A new question is being asked here: what was typed before it is not a draft of its answer. */
  forgetDraft(): void {
    this.draftSince = null;
  }

  /** A question is asked here from now on: what answers it comes after this. */
  askedAnew(): void {
    this.askedNo = this.inputs;
    this.approvalNo = null;
  }

  /** What was asked is answered: by an approval's key, a choice in a picker, a message, or a button outside the terminal.
   *  Text written after that is a next message (`typing`). */
  answeredBy(how: "approval" | "choice" | "message" | "button"): void {
    this.answeredNo = how === "approval" ? this.approvalNo ?? this.askedNo : how === "choice" ? this.pickedNo
      : how === "message" ? this.submittedNo : this.askedNo;
  }

  /** The person is in the middle of a next message: text written since the answer and not sent, a key still on its way,
   *  or text that an input method is composing. Text erased again counts: this does not read the input box. */
  get typing(): boolean {
    return this.typedNo > Math.max(this.answeredNo, this.submittedNo) || this.outbox.busy
      || !!this.term.element?.querySelector(".composition-view.active");
  }

  focus(): void {
    this.term.focus();
  }

  /**
   * The dock is cleared and rebuilt on every task switch. Destroying the xterm and its `tmux attach` each time made
   * switching back slow (new client, full repaint) and lost keys typed meanwhile. A removed panel is parked instead:
   * still attached, taken back by the next panel for the same agent (see `TerminalPanel.create`). Orca keeps hidden
   * terminals the same way, a few for a few minutes.
   */
  private static readonly parked = new Map<string, TerminalPanel>();
  private static readonly PARK_LIMIT = 6;
  private static readonly PARK_MS = 10 * 60_000;

  private get inUse(): boolean {
    return this.draftSince !== null || this.scrolled || this.outbox.busy || this.writeUnconfirmed || this.dropsInFlight > 0;
  }

  /** Keep quick task switches warm even under pressure. At warning spare the two newest views,
   *  at critical consider all. Only the tmux client goes away. Its conversation stays running. */
  static trimParked(critical: boolean, now = performance.now()): void {
    const pool = TerminalPanel.parked;
    let older = pool.size - (critical ? 0 : 2);
    for (const panel of pool.values()) {
      if (older-- <= 0) break;
      if (now - panel.parkedAt >= 30_000 && !panel.inUse) panel.destroy();
    }
  }

  /** The parked panel for `agent` if there is one, else a new panel. */
  static create(agent: string): TerminalPanel {
    const panel = TerminalPanel.parked.get(agent);
    if (!panel) return new TerminalPanel();
    TerminalPanel.parked.delete(agent);
    window.clearTimeout(panel.parkTimer);
    return panel;
  }

  dispose(): void {
    // A press still waiting belongs to a screen that is leaving the page: it is dropped, not sent on later.
    this.held?.end();
    const pool = TerminalPanel.parked;
    if (!this.opened || this.ptyId === null || pool.has(this.name) || (findAgent(this.name)?.exited && !this.inUse)) {
      this.destroy();
      return;
    }
    // A failed pane lookup can briefly say "exited". Only the client's final read retires
    // a parked view on disconnect. Refresh the banner and agent state on reuse in init().
    this.unsubscribe?.();
    this.unsubscribe = null;
    this.group = undefined;
    this.dockVisible = () => false;
    window.clearTimeout(this.retryTimer);
    pool.set(this.name, this);
    this.parkedAt = performance.now();
    this.parkTimer = window.setTimeout(() => {
      if (pool.get(this.name) === this) this.destroy();
    }, TerminalPanel.PARK_MS);
    // Over the limit: the longest parked goes (a Map iterates in insertion order).
    while (pool.size > TerminalPanel.PARK_LIMIT) pool.values().next().value!.destroy();
  }

  private destroy(): void {
    if (TerminalPanel.parked.get(this.name) === this) TerminalPanel.parked.delete(this.name);
    window.clearTimeout(this.parkTimer);
    this.destroyed = true;
    this.held?.end();
    window.clearTimeout(this.retryTimer);
    this.outbox.invalidate();
    this.unsubscribe?.();
    this.unsubscribeTheme();
    this.unsubscribeFontSize();
    this.resizeObserver?.disconnect();
    if (this.ptyId !== null) {
      unregister(this.ptyId);
      void ptyKill(this.ptyId).catch(() => {
        // The client may already have exited on its own; nothing left to kill.
      });
      this.ptyId = null;
      this.size = null;
    }
    this.term.dispose();
  }
}
