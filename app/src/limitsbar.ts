import { listen } from "@tauri-apps/api/event";
import { limitsGet, limitsRefresh } from "./api";
import { arrangePanel, codebuddySegments, fullTime, resetCountdown, resetText, type LimitLine, type LimitSegment, type Limits, type Vendor, limitLines, staleMark } from "./limits";
import { tr } from "./i18n";
import { mascot } from "./mascots";
import { vendorIcon } from "./vendoricons";
import { antigravityLines } from "./antigravity";
import { findAgent, getActiveAgent, getAgents, reportError, subscribe } from "./store";
import { getClis, isInstalled, onClisChange } from "./models";
import { whileShown } from "./visibility";

const REFRESH_MS = 15000;
/** How long each vendor stays on the rotating line. Picked by hand. */
const TURN_MS = 4000;

/** The folded footer shows one usage entry at a time and pauses under the pointer. A click unfolds every entry; vendors
 *  without numbers stay behind one more click, and CLIs not installed here are not listed at all.
 *  Timer redraws let expired windows stop showing old usage even when no new data arrives. */
export class LimitsBar {
  readonly element = document.createElement("div");
  private limits: Limits = { claude: null, codex: null, kimi: null, codebuddy: null, antigravity: { groups: [], updated_at: 0, error: null }, qwen: null, qwen_quota: null };
  /** The vendor on the rotating line, by name: the next one is the one after it, even if a vendor came or went. */
  private current: string | null = null;
  private unfolded = false;
  private pointed = false;
  /** The unfolded panel also lists the vendors without numbers. */
  private showEmpty = false;

  constructor(onExpand: () => void) {
    this.element.className = "limits";
    this.element.hidden = true;
    void listen<Limits>("limits", ({ payload }) => this.set(payload)).catch(reportError);
    limitsGet().then((l) => this.set(l)).catch(reportError);
    // Usage is checked only while someone can read it (performance.md, row 9). The bar sits in the window's bottom bar,
    // so a shown window shows it: the backend hears `document.hidden` from `backendhidden.ts` and asks each CLI every 5
    // minutes while the window is shown, every 30 while it is hidden, and at once when it shows again with numbers over
    // 5 minutes old. The page asks for more only while the window is shown: at start, when it comes forward, and each
    // minute in front; the backend coalesces these to one round a minute.
    if (!document.hidden) this.refresh();
    window.addEventListener("focus", () => {
      if (!document.hidden) this.refresh();
    });
    // Shown again in front (focus may have come first, while the window still counted as hidden): the page asks too,
    // as when it comes forward. Shown behind another app's window it does not: the backend's own wake covers that.
    document.addEventListener("visibilitychange", () => {
      if (!document.hidden && document.hasFocus()) this.refresh();
    });
    window.setInterval(() => {
      if (!document.hidden && document.hasFocus()) this.refresh();
    }, 60_000);
    whileShown(() => this.render(), REFRESH_MS);
    whileShown(() => {
      if (this.unfolded || this.pointed) return;
      this.render(true);
    }, TURN_MS);
    this.element.addEventListener("pointerenter", () => (this.pointed = true));
    this.element.addEventListener("pointerleave", () => (this.pointed = false));
    this.element.addEventListener("click", () => {
      this.unfolded = !this.unfolded;
      if (this.unfolded) {
        onExpand();
        this.refresh();
      }
      this.render();
    });
    document.addEventListener("pointerdown", (event) => {
      if (event.target instanceof Node && !this.element.contains(event.target)) this.close();
    });
    document.addEventListener("keydown", (event) => {
      if (event.key === "Escape") this.close();
    });
    // Clawd moves more often as soon as a Claude agent starts running; the CodeBuddy and Kimi rows follow theirs, and
    // the conversation in front says whose usage leads. Any other change of the list leaves the bar as it is: a redraw
    // under a press loses the click (#552).
    let drawn = "";
    subscribe(() => {
      const kinds = new Set(getAgents().filter((a) => a.status === "running").map((a) => a.kind));
      const now = [findAgent(getActiveAgent() ?? "")?.kind, ...[...kinds].sort()].join();
      if (now === drawn) return;
      drawn = now;
      this.render();
    });
    // A CLI not installed is not listed; the report arrives after start and again once the login shell answers.
    onClisChange(() => this.render());
  }

  close(): void {
    if (!this.unfolded) return;
    this.unfolded = false;
    this.showEmpty = false;
    this.render();
  }

  private refresh(): void {
    // The backend wakes its existing readers and coalesces requests to one per minute.
    void limitsRefresh().catch(reportError);
  }

  private set(limits: Limits): void {
    this.limits = limits;
    this.render();
  }

  /** `turned`: the rotating line moves on to the next vendor, which slides in. */
  private render(turned = false): void {
    const now = Math.floor(Date.now() / 1000);
    const running = (kind: string) => getAgents().some((a) => a.kind === kind && a.status === "running");
    const blocks: Block[] = limitLines(this.limits, now).map((line) => vendorBlock(line, running(line.vendor), now, this.unfolded,
      line.vendor === "kimi" && /^Kimi (登录已过期|sign-in expired)/.test(this.limits.kimi?.error ?? "") ? tr("待登录", "Sign in needed") : undefined));
    const codebuddy = this.limits.codebuddy ? codebuddySegments(this.limits.codebuddy, now) : [];
    blocks.push({ ...agentsBlock("codebuddy", "CodeBuddy", codebuddy, now, this.unfolded), empty: codebuddy.length === 0 });
    if (!this.limits.kimi) blocks.push({ ...agentsBlock("kimi", "Kimi", [], now, this.unfolded), empty: true });
    for (const line of antigravityLines(this.limits.antigravity, now)) {
      const element = row(null, line.label, false, line.segments, now, line.message, this.unfolded);
      element.classList.add("limit-antigravity");
      element.title = `${line.label.replace(staleMark(), "")}\n${line.title}`;
      if (this.unfolded) element.setAttribute("aria-label", element.title);
      blocks.push({ key: line.key, vendor: "antigravity", element, empty: this.limits.antigravity.groups.length === 0 });
    }
    const active = findAgent(getActiveAgent() ?? "")?.kind ?? null;
    const { full, empty, turning } = arrangePanel(blocks, (kind) => isInstalled(getClis(), kind), active);
    let shown = [...full, ...(this.showEmpty ? empty : [])];
    if (!this.unfolded) {
      const at = turning.findIndex((b) => b.key === this.current);
      const index = at < 0 ? 0 : turned ? (at + 1) % turning.length : at;
      const current = turning[index] ?? null;
      this.current = current?.key ?? null;
      if (current && turned && turning.length > 1) current.element.classList.add("turn-in");
      shown = current ? [current] : [];
    }
    this.element.hidden = full.length + empty.length === 0;
    this.element.classList.toggle("unfolded", this.unfolded);
    this.element.title = this.unfolded ? tr("点一下收起", "Click to collapse") : tr("点一下看全部", "Click to see all");
    const children = shown.map((b) => b.element);
    if (this.unfolded) {
      const head = el("div", "limit-head");
      head.append(el("span", "", tr("用量", "Usage")), el("span", "", tr("周", "wk")), el("span", "", "5h"));
      children.unshift(head);
      if (empty.length > 0) {
        const more = el("button", "limit-nodata", this.showEmpty ? tr("收起暂无数据的", "Hide those without data")
          : tr(`另有 ${empty.length} 家暂无数据`, `${empty.length} more without data`));
        more.setAttribute("aria-expanded", String(this.showEmpty));
        more.addEventListener("click", (event) => {
          event.stopPropagation();
          this.showEmpty = !this.showEmpty;
          this.render();
        });
        children.splice(1 + full.length, 0, more);
      }
      const footer = el("div", "limit-footer");
      const updated = Math.max(this.limits.claude?.updated_at ?? 0, this.limits.codex?.updated_at ?? 0,
        this.limits.kimi?.updated_at ?? 0, this.limits.antigravity.updated_at, this.limits.qwen_quota?.updated_at ?? 0);
      footer.append(el("span", "limit-updated", updated > 0 ? tr(`最近更新 ${resetText(updated, now)}`, `Updated ${resetText(updated, now)}`) : tr("暂无更新", "No updates yet")));
      const refresh = el("button", "limit-refresh", tr("刷新", "Refresh"));
      refresh.setAttribute("aria-label", tr("刷新用量", "Refresh usage"));
      refresh.title = tr(`${updated > 0 ? `最近更新 ${resetText(updated, now)}。` : ""}查询最新额度，每家最多每分钟一次`,
        `${updated > 0 ? `Updated ${resetText(updated, now)}. ` : ""}Check the latest quota, at most once a minute per provider`);
      refresh.addEventListener("click", (event) => { event.stopPropagation(); this.refresh(); });
      footer.append(refresh);
      children.push(footer);
    }
    this.element.replaceChildren(...children);
  }
}

function el(tag: string, className: string, text?: string): HTMLElement {
  const e = document.createElement(tag);
  e.className = className;
  if (text !== undefined) e.textContent = text;
  return e;
}

interface Block {
  key: string;
  /** The agent kind whose CLI the numbers belong to. */
  vendor: string;
  element: HTMLElement;
  /** Nothing to say yet: left out of the turn, and in the unfolded panel listed only when asked for. */
  empty?: boolean;
}

function vendorBlock(line: LimitLine, busy: boolean, now: number, table: boolean, status?: string): Block {
  // The week first, then the 5 hours if the plan has them : the data lists the short window first.
  const bars = line.segments.filter((s) => s.fill !== undefined).reverse();
  const block = row(line.vendor, line.label, busy, bars, now, line.message, table, status);
  block.title = line.title;
  if (table) block.setAttribute("aria-label", line.title);
  const credits = line.segments.find((s) => s.credits);
  if (table && credits) block.append(el("div", "limit-more", tr(`${credits.label} 余额 ${credits.value}`, `${credits.label} balance ${credits.value}`)));
  return { key: line.vendor, vendor: line.vendor, element: block, empty: line.segments.length === 0 };
}

/** CodeBuddy has no plan limit: its free model's quota as the bar, or else the credits spent today. Kimi before its
 *  first answer has neither. */
function agentsBlock(kind: "codebuddy" | "kimi", label: string, segments: LimitSegment[], now: number, table: boolean): Block {
  const bar = segments.find((s) => s.fill !== undefined) ?? null;
  const spent = segments.find((s) => s.credits);
  const block = row(kind, label, getAgents().some((a) => a.kind === kind && a.status === "running"),
    bar ? [bar] : [], now, spent ? `${spent.label} ${spent.value}` : tr("暂无数据", "No data yet"), table);
  block.title = segments.map((s) => `${s.label} ${s.value ?? ""}${s.resetsAt ? tr(`，${fullTime(s.resetsAt)} 重置`, `, resets ${fullTime(s.resetsAt)}`) : ""}`)
    .join("\n") || tr(`还没有 ${label} 的用量`, `No ${label} usage yet`);
  if (table) block.setAttribute("aria-label", block.title);
  return { key: kind, vendor: kind, element: block };
}

/** Short names on the one line: "周" for the week (Claude and Kimi say 7天, Codex 本周), "5h" for five hours. */
const SHORT: Record<string, string> = { "7天": "周", 本周: "周", "5小时": "5h", "30天": "月", "7d": "wk", "This week": "wk", "30d": "mo" };

/** "[mark] Claude      周 13%  5h 35%" ; with no window, the text
 *  alone. A window at ACCENT_AT or more is in the accent colour. */
function row(kind: Vendor | "codebuddy" | null, label: string, busy: boolean, bars: LimitSegment[], now: number,
  text = "", table = false, status?: string): HTMLElement {
  const block = el("div", "limit-vendor");
  if (table) {
    block.tabIndex = 0;
    block.setAttribute("role", "group");
  }
  const line = el("div", "limit-row");
  const name = el("span", "limit-label");
  if (kind) name.append(mascot(kind, busy));
  else if (table) {
    name.append(vendorIcon("antigravity", "limit-brand"));
  }
  const stale = label.endsWith(staleMark());
  name.append(el("span", "limit-name", table ? label.replace(staleMark(), "") : label));
  if (table && (status || stale)) name.append(el("span", "limit-state", status || tr("旧数据", "Stale")));
  block.classList.toggle("limit-stale", stale);
  const resets = bars.flatMap(({ label, resetsAt }) => resetsAt === undefined ? [] : [{ label, at: resetsAt }]);
  if (table) {
    line.append(name);
    const week = bars.find((bar) => ["周", "本周", "7天", "wk", "This week", "7d"].includes(bar.label));
    const five = bars.find((bar) => ["5h", "5小时"].includes(bar.label));
    if (bars.length && bars.every((bar) => bar === week || bar === five)) {
      for (const [className, bar] of [["limit-week", week], ["limit-five", five]] as const) {
        line.append(el("span", `${className}${bar?.hot ? " hot" : ""}${bar ? "" : " limit-empty"}`, bar?.value ?? "—"));
      }
      block.append(line);
      // Each countdown sits under its own 周 / 5h column, so no window name is needed: "7天 11h" read as a
      // duration (Eddie 11-22).
      if (resets.length > 0) {
        const times = el("div", "limit-reset-cols");
        times.append(el("span", "", tr("重置", "Resets")));
        for (const bar of [week, five]) {
          times.append(el("span", "", bar?.resetsAt === undefined ? "" : resetCountdown(bar.resetsAt, now)));
        }
        block.append(times);
      }
      return block;
    } else {
      const other = el("span", "limit-other");
      line.classList.toggle("limit-row-many", bars.length > 1);
      for (const bar of bars) other.append(el("span", bar.hot ? "hot" : "", `${bar.label} ${bar.value ?? ""}`));
      if (!bars.length) other.textContent = kind === "codebuddy" ? text : "—";
      line.append(other);
    }
    block.append(line);
    if (resets.length > 0) {
      const times = el("div", "limit-resets");
      times.append(el("span", "", tr("重置", "Resets")));
      for (const reset of resets) {
        const countdown = resetCountdown(reset.at, now);
        times.append(el("span", "", resets.length === 1 ? countdown : `${SHORT[reset.label] ?? reset.label} ${countdown}`));
      }
      block.append(times);
    }
    return block;
  }
  const values = el("span", "limit-text");
  if (bars.length === 0) values.textContent = text;
  bars.forEach((bar) => {
    values.append(el("span", bar.hot ? "limit-num hot" : "limit-num", `${SHORT[bar.label] ?? bar.label} ${bar.value}`));
  });
  const next = resets.sort((a, b) => a.at - b.at)[0];
  if (next) values.append(el("span", "limit-next-reset", tr(`${resetCountdown(next.at, now)} 重置`, `resets in ${resetCountdown(next.at, now)}`)));
  line.append(name, values);
  block.append(line);
  return block;
}
