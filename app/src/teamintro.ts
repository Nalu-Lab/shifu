/** Team mode, introduced (Eddie, 2026-12-08: "default to simple and team can be popped up to show new features").
 *  Every task is Simple unless turned on (`isTeam`), so once after updating a quiet card in the bottom-right notices
 *  says what Team mode adds and offers to turn it on: per task for the tasks of several conversations (listed
 *  first, ticked, each with its stored lead preselected, so one click brings back what they had since 0.4.17), or
 *  for all tasks and new ones. "Not now" closes it. It never takes focus from a terminal and blocks nothing; that it
 *  was shown is saved (`team_intro_seen` in settings.json, like `guide_done`), and Shifu → Team Mode… shows it
 *  again. "Choose Lead…" on a Team task's menu is a smaller card here: a picker of its conversations. */
import { type AgentView, agentLabel } from "./format";
import { tr } from "./i18n";
import { reportError, subscribe } from "./store";
import { type Task, isTeam, leadFirst, taskLabel } from "./tasks";
import { onTeamDailyChange, teamDailyOffered } from "./teamdaily";

/** One task whose lead can be chosen: its conversations as the sidebar lists them, the lead first. */
export interface LeadChoice {
  task: string;
  label: string;
  lead: string;
  options: { name: string; label: string }[];
}

export type TaskState = { tasks: readonly Task[]; agents: readonly AgentView[]; orders: Readonly<Record<string, readonly string[]>> };

/** The tasks of several conversations, with the lead their stored order names. A setup checklist's install task is
 *  not work, so it is left out. `kindName` names an agent kind, so two conversations with the same title can still be
 *  told apart. */
export function leadChoices(
  tasks: readonly Task[],
  agents: readonly AgentView[],
  orders: Readonly<Record<string, readonly string[]>>,
  kindName: (kind: string) => string = (kind) => kind,
): LeadChoice[] {
  const out: LeadChoice[] = [];
  for (const task of tasks) {
    if (task.setup) continue;
    const mine = leadFirst(task, agents, orders[task.id]);
    if (mine.length < 2) continue;
    const said = mine.map((agent) => `${agentLabel(agent)} · ${kindName(agent.kind)}`);
    out.push({
      task: task.id,
      label: taskLabel(task, agents),
      lead: mine[0].name,
      // Two with the same title and agent are told apart by their own names (what `shifu status` shows).
      options: mine.map((agent, i) => ({ name: agent.name, label: said.indexOf(said[i]) === said.lastIndexOf(said[i]) ? said[i] : `${said[i]} (${agent.name})` })),
    });
  }
  return out;
}

/** What this start does about the pop-up. `seen` is the saved flag; only an explicit `false` counts as not seen (a
 *  preview with no backend answers null, and a failed read must not show it again and again).
 *  - "show": someone updating, with tasks from before (`tasks` counts their own).
 *  - "settle": a new person (the welcome guide offers Team itself) or nothing made yet, so it is saved as seen and
 *    does not turn up later, when it would no longer be news.
 *  - "none": already seen. */
export function teamIntroAtStart(seen: unknown, guideShown: boolean, tasks: number): "show" | "settle" | "none" {
  if (seen !== false) return "none";
  return !guideShown && tasks > 0 ? "show" : "settle";
}

export const leadExplanation = (): string =>
  tr("组长是任务里其他对话向它汇报的那个，打开任务时先到它。", "The lead is the conversation the others report to, and where the task opens.");

/** What Team mode adds, in the pop-up and the welcome guide. */
export const teamExplanation = (): string =>
  tr("团队模式下，任务里有一个组长，其他对话向它汇报；组长的标签页标着「组长」，上方一条团队栏列出没开成标签页的对话；在团队栏打开「自动汇报」后，交出去的事做完会自动汇报回来；其他对话在组长旁边的抽屉里打开。",
    "In Team mode a task has a lead the others report to, whose tab is marked Lead, a team bar listing the conversations that have no tab, results that come back to whoever handed the work out once Reports back is turned on there, and teammates that open in a drawer beside the lead.");

/** What "Turn On Team Mode" does: Team on for `tasks` (with `leads[task]` made lead first where the person picked
 *  another one than stored), and, with `all`, for every task and as the default for new ones. */
export interface TeamPlan {
  tasks: string[];
  leads: Record<string, string>;
  all: boolean;
}

/** The plan from the card's rows. With `all` every own task is in it, ticked or not; a lead pick counts only for a
 *  task that is turned on, and only when it differs from the stored lead. */
export function teamPlan(rows: readonly { task: string; on: boolean; lead: string; stored: string }[], all: boolean, everyTask: readonly string[]): TeamPlan {
  const on = new Set(all ? everyTask : rows.filter((r) => r.on).map((r) => r.task));
  const leads: Record<string, string> = {};
  for (const row of rows) if (on.has(row.task) && row.lead !== row.stored) leads[row.task] = row.lead;
  return { tasks: [...on], leads, all };
}

export const TEAM_CARD = "team-card";

function el<K extends keyof HTMLElementTagNameMap>(tag: K, className: string, text = ""): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  e.className = className;
  if (text) e.textContent = text;
  return e;
}

/** A lead picker: the task's conversations, its stored lead preselected. */
function leadSelect(choice: LeadChoice): HTMLSelectElement {
  const select = el("select", "pick-select lead-card-select");
  select.setAttribute("aria-label", tr(`「${choice.label}」的组长`, `Lead of ${choice.label}`));
  select.append(...choice.options.map((o) => {
    const option = el("option", "", o.label);
    option.value = o.name;
    return option;
  }));
  select.value = choice.lead;
  return select;
}

function wrapped(select: HTMLSelectElement): HTMLElement {
  const pick = el("span", "select-wrap lead-card-pick");
  pick.append(select);
  return pick;
}

/** One card at a time in `host`: a new one closes the one there. */
function mount(host: HTMLElement, card: HTMLElement, close: () => void): void {
  host.querySelector(`.${TEAM_CARD}`)?.dispatchEvent(new Event("team-card-close"));
  card.classList.add(TEAM_CARD);
  card.addEventListener("team-card-close", close);
  card.addEventListener("keydown", (e) => {
    if (e.key === "Escape") close();
  });
  host.append(card);
}

export interface TeamIntroOptions {
  read: () => TaskState;
  kindName: (kind: string) => string;
  turnOn: (plan: TeamPlan) => Promise<void>;
  /** Opened from the menu, so its first control takes focus; the one after updating never does. */
  focus?: boolean;
}

/** The "New: Team mode" pop-up. Returns a function that closes it. */
export function showTeamIntro(host: HTMLElement, opts: TeamIntroOptions): () => void {
  if (!teamDailyOffered()) return () => {};
  const card = el("section", "lead-card team-intro");
  const title = tr("新功能：团队模式", "New: Team mode");
  card.setAttribute("role", "region");
  card.setAttribute("aria-label", title);
  const { tasks, agents, orders } = opts.read();
  const own = tasks.filter((t) => !t.setup);
  // The tasks of several conversations (they worked as a team since 0.4.17), ticked. One already in Team mode
  // (reopened from the menu) shows as on, and its lead can still be changed; it is turned off on its own menu.
  const choices = leadChoices(own, agents, orders, opts.kindName);
  const team = new Set(own.filter(isTeam).map((t) => t.id));
  const sub = (team.size === 0 ? tr("现在每个任务都是简单模式，和以前一样。", "Every task is in Simple mode now, as before. ") : "") + teamExplanation();
  card.append(el("div", "lead-card-title", title), el("p", "lead-card-sub", sub));

  const rows = choices.map((choice) => {
    const row = el("div", "lead-card-row team-intro-row");
    const already = team.has(choice.task);
    const box = Object.assign(el("input", "team-intro-on"), { type: "checkbox", checked: true, disabled: already });
    box.setAttribute("aria-label", tr(`「${choice.label}」用团队模式`, `Team mode for ${choice.label}`));
    if (already) box.title = tr("已经是团队模式；在任务的右键菜单里关掉", "Already in Team mode; turn it off on the task's menu");
    const select = leadSelect(choice);
    box.addEventListener("change", () => (select.disabled = !box.checked || allBox.checked));
    const name = el("label", "lead-card-task", choice.label);
    name.title = choice.label;
    name.prepend(box);
    row.append(name, wrapped(select));
    return { choice, row, box, select };
  });
  if (rows.length > 0) {
    card.append(el("div", "lead-card-note", tr("有几个对话的任务，组长照旧：", "Your tasks of several conversations, with their lead as before:")));
    const list = el("div", "lead-card-rows");
    list.append(...rows.map((r) => r.row));
    card.append(list);
  }
  const allBox = Object.assign(el("input", "team-intro-all"), { type: "checkbox", checked: rows.length === 0 });
  const all = el("label", "lead-card-all");
  all.append(allBox, tr("所有任务，以及以后新建的任务", "All tasks, and new tasks from now on"));
  allBox.addEventListener("change", () => {
    for (const r of rows) {
      r.box.disabled = allBox.checked || team.has(r.choice.task);
      r.select.disabled = allBox.checked ? false : !r.box.checked;
    }
  });
  card.append(all);

  const later = el("button", "btn", tr("以后再说", "Not now"));
  const on = el("button", "btn primary", tr("打开团队模式", "Turn On Team Mode"));
  later.type = on.type = "button";
  const foot = el("div", "lead-card-foot");
  foot.append(later, on);
  card.append(foot);

  let closed = false;
  const close = () => {
    if (closed) return;
    closed = true;
    stop();
    card.remove();
  };
  const stop = onTeamDailyChange(() => { if (!teamDailyOffered()) close(); });
  later.addEventListener("click", close);
  on.addEventListener("click", () => {
    // The card stays open while work goes on: the tasks as they are now, a task made meanwhile included and one
    // deleted meanwhile left out.
    const now = opts.read().tasks.filter((t) => !t.setup).map((t) => t.id);
    const listed = rows.filter((r) => now.includes(r.choice.task));
    const plan = teamPlan(listed.map((r) => ({ task: r.choice.task, on: r.box.checked, lead: r.select.value, stored: r.choice.lead })),
      allBox.checked, now);
    if (!plan.all && plan.tasks.length === 0) return close();
    on.disabled = later.disabled = true;
    opts.turnOn(plan).then(close, (e) => {
      reportError(e);
      on.disabled = later.disabled = false;
    });
  });
  mount(host, card, close);
  // From the menu: its first control that takes the keyboard (a task already in Team has its tick locked, so its
  // lead picker). The card after updating never takes it.
  if (opts.focus) card.querySelector<HTMLElement>("input:enabled, select:enabled, button:enabled")?.focus();
  return close;
}

export interface LeadCardOptions {
  /** The task to choose the lead of. */
  task: string;
  read: () => TaskState;
  kindName: (kind: string) => string;
  /** Makes `name` the lead of `task`; refused when it is no longer in that task. */
  makeLead: (task: string, name: string) => Promise<void>;
}

/** "Choose Lead…" on a Team task's menu: its conversations in a picker, which has focus (the person asked); a pick
 *  goes through the same command as Make Lead. Follows the task while open, and closes when it has no choice left. */
export function showLeadCard(host: HTMLElement, opts: LeadCardOptions): () => void {
  const card = el("section", "lead-card");
  const title = tr("选组长", "Choose the lead");
  card.setAttribute("role", "region");
  card.setAttribute("aria-label", title);
  const done = el("button", "btn", tr("完成", "Done"));
  done.type = "button";
  const foot = el("div", "lead-card-foot");
  foot.append(done);
  const row = el("label", "lead-card-row");
  card.append(el("div", "lead-card-title", title), el("p", "lead-card-sub", leadExplanation()), row, foot);

  let select: HTMLSelectElement | null = null;
  let shown = "";
  const paint = () => {
    if (closed) return;
    const { tasks, agents, orders } = opts.read();
    const choice = leadChoices(tasks.filter((t) => t.id === opts.task && isTeam(t)), agents, orders, opts.kindName)[0];
    if (!choice) return close();
    const now = JSON.stringify(choice);
    // The person may be picking: it is brought up to date when they leave it.
    if (now === shown || (select && document.activeElement === select)) return;
    const fresh = leadSelect(choice);
    fresh.addEventListener("change", () => {
      fresh.disabled = true;
      opts.makeLead(opts.task, fresh.value).catch(reportError).finally(() => {
        fresh.disabled = false;
        shown = "";
        paint();
      });
    });
    fresh.addEventListener("blur", () => paint());
    const hadFocus = select !== null && document.activeElement === select;
    row.replaceChildren(el("span", "lead-card-task", choice.label), wrapped(fresh));
    row.title = choice.label;
    select = fresh;
    shown = now;
    if (hadFocus) fresh.focus();
  };
  let closed = false;
  const stop = subscribe(paint);
  function close(): void {
    if (closed) return;
    closed = true;
    stop();
    card.remove();
  }
  done.addEventListener("click", close);
  mount(host, card, close);
  paint();
  // `paint` set it; TypeScript cannot see that through the closure.
  if (!closed) (select as HTMLSelectElement | null)?.focus();
  return close;
}
