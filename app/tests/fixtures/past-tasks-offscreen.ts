import "../../src/style.css";
import { mockIPC } from "@tauri-apps/api/mocks";
import { ORIGINAL_RESUME_KINDS_KEY, PastTasks, resumeOriginal } from "../../src/pasttasks";
import { Sidebar } from "../../src/sidebar";
import { setTheme } from "../../src/theme";
import { setChinese } from "../../src/i18n";
import { getTasks, getAgents, getCurrentId, setTaskFile, setAgents, setCurrent, initPinnedTasks, drafts } from "../../src/store";
import { agentResumeOriginal, pastTasksCheck } from "../../src/api";

const result = (message: string) => (window as any).webkit.messageHandlers.result.postMessage(message);
const wait = async () => { for (let step = 0; step < 20; step++) await Promise.resolve(); };
const assert = (value: unknown, message: string) => { if (!value) throw Error(message); };
const names = ["manager", "librarian", "mentor", "business", "data"];
const task = { id: "t-original", project: "/fixture/project", name: "Same task", auto_name: false, created_at: 1, agents: names, mode: "team" };
const members = names.map(name => ({ name, kind: "codex", cwd: "/fixture/project", dir_name: "project", branch: null, title: name,
  status: "exited" as const, status_since: 1, last_message: null, exited: true, asleep: true, session_id: `original-${name}`, rev: 1, turn_done: true }));
let resumes = 0, opens = 0, ordinaryOpen = 0, deliverables = 0, fileMissing = false, resumeFails = false;
const calls: string[] = [];
mockIPC(async (command, args: any) => {
  calls.push(command);
  if (command === "app_name") return "Shifu";
  if (command === "pasttasks_check") return { fingerprint: "local-original", reasons: [], unclear: [] };
  if (command === "search_conversations") return [];
  if (command === "task_record") return [{ at: 1, kind: "reported", from: "data", to: "manager", text: "Checked rows. [Handoff](/fixture/HANDOFF.md) [Result](/fixture/result.csv)" }];
  if (command === "pasttasks_open_deliverable") { if (fileMissing) throw Error("file missing"); deliverables++; return; }
  if (command === "agent_resume_original") {
    assert(args.taskId === task.id && args.name === "data" && args.sessionId === "original-data" && args.cwd === task.project && args.kind === "codex", "wrong resume identity");
    if (resumeFails) throw Error("Original session not ready");
    resumes++; return;
  }
  if (/agent_(resume|retry|restart|new)$/.test(command)) throw Error("ordinary launch was called");
  return null;
});
async function run() {
  setChinese(false);
  localStorage.clear();
  localStorage.setItem(ORIGINAL_RESUME_KINDS_KEY, JSON.stringify(["codex"]));
  setTaskFile({ current: task.id, tasks: [task] }); setAgents(members); setCurrent(task.id); initPinnedTasks([task.id], () => {});
  const before = JSON.stringify({ tasks: getTasks(), agents: getAgents(), current: getCurrentId() });
  const state = () => ({ tasks: getTasks(), agents: getAgents(), drafts: drafts() });
  const past = new PastTasks(localStorage, pastTasksCheck, () => sidebar.refreshPastTasks());
  const actions: any = new Proxy({
    selectTask: () => { ordinaryOpen++; }, focusAgent: () => { ordinaryOpen++; },
    listBots: async () => [], loadRoles: async () => ({ roles: [], save: false }), saveRoles: async () => {},
    isPastTask: (id: string) => past.has(id),
    movePastTask: (id: string) => void past.move(getTasks().find(task => task.id === id)!, getAgents(), drafts(), state),
    returnPastTask: (id: string) => past.returnToList(id), revealPath: () => {}, showAllTasks: () => past.setEnabled(false),
    resumePastMember: async (task: any, agent: any) => resumeOriginal(task, agent, {
      returnToList: id => past.returnToList(id), resume: agentResumeOriginal, refresh: async () => {}, current: state,
      open: async (id, name) => { assert(id === task.id && name === "data", "opened another member"); opens++; },
    }),
  }, { get: (target, key) => target[key as keyof typeof target] ?? (() => {}) });
  const sidebar = new Sidebar(actions);
  sidebar.setBotsRoot("/fixture/bots"); sidebar.setRoleDir("pm", "/fixture/pm"); sidebar.setRoleDir("daily", "/fixture/daily");
  sidebar.element.style.cssText = "width:360px;height:740px;position:relative;flex:none";
  document.getElementById("app")!.append(sidebar.element);
  for (const theme of ["light", "dark"]) {
    setTheme(theme === "dark" ? { bg: "#0a0b0c", text: "#eeeeef", accent: "#5b9cf5" } : { bg: "#ffffff", text: "#111111", accent: "#296bb6" });
    for (let round = 0; round < 5; round++) {
      const heading = sidebar.element.querySelector<HTMLElement>(`[data-task-id="${task.id}"] .task-row`)!;
      heading.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, clientX: 160, clientY: 80 }));
      const move = [...document.querySelectorAll<HTMLButtonElement>(".popup-item")].find(button => button.textContent === "Move to Past Tasks");
      assert(move, "Move to Past Tasks menu missing"); move!.click(); await wait();
      assert(getCurrentId() === task.id, "current task moved");
      const project = sidebar.element.querySelector(".project")!;
      assert(!project.classList.contains("no-tasks"), "project became removable");
      const group = project.querySelector<HTMLDetailsElement>(".past-tasks")!; group.open = true;
      const entry = group.querySelector<HTMLDetailsElement>(".past-task")!; assert(entry, "history entry missing"); entry.open = true; entry.dispatchEvent(new Event("toggle")); await wait();
      assert(entry.textContent!.includes("Checked rows"), "existing handoff missing");
      const files = [...entry.querySelectorAll<HTMLButtonElement>("button")].filter(button => button.textContent === "Open Deliverable");
      assert(files.length === 2, "existing deliverable links missing"); files[1].click(); await wait();
      assert(ordinaryOpen === 0 && resumes === 0 && opens === 0, "read/deliverable started conversation");
      assert(entry.getBoundingClientRect().width > 120 && entry.getBoundingClientRect().right <= 362, "history overflows sidebar");
      [...entry.querySelectorAll<HTMLButtonElement>("button")].find(button => button.textContent === "Return to Task List")!.click(); await wait();
      assert(!past.has(task.id), "return failed");
      assert(JSON.stringify({ tasks: getTasks(), agents: getAgents(), current: getCurrentId() }) === before, "move changed original data");
    }
  }
  // Missing files and resume failures leave readable records and restore the original row.
  await past.move(task, getAgents(), [], state);
  let group = sidebar.element.querySelector<HTMLDetailsElement>(".past-tasks")!; group.open = true;
  let entry = group.querySelector<HTMLDetailsElement>(".past-task")!; entry.open = true; entry.dispatchEvent(new Event("toggle")); await wait();
  fileMissing = true;
  [...entry.querySelectorAll<HTMLButtonElement>("button")].find(button => button.textContent === "Open Deliverable")!.click(); await wait();
  assert(entry.textContent!.includes("Could not open"), "missing file not explained");
  resumeFails = true;
  const lastResume = [...entry.querySelectorAll<HTMLButtonElement>("button")].filter(button => button.textContent === "Resume Original Conversation").at(-1)!;
  lastResume.click(); await wait(); assert(!past.has(task.id) && opens === 0 && resumes === 0, "failed resume opened a member");
  resumeFails = false;
  await past.move(task, getAgents(), [], state);
  group = sidebar.element.querySelector<HTMLDetailsElement>(".past-tasks")!; group.open = true;
  entry = group.querySelector<HTMLDetailsElement>(".past-task")!; entry.open = true; entry.dispatchEvent(new Event("toggle")); await wait();
  const resume = [...entry.querySelectorAll<HTMLButtonElement>("button")].filter(button => button.textContent === "Resume Original Conversation").at(-1)!;
  resume.click(); await wait(); assert(resumes === 1 && opens === 1 && ordinaryOpen === 0, "exact member was not resumed once");
  assert(deliverables === 10, "five cycles per theme changed deliverable counts");
  await past.move(task, getAgents(), [], state);
  group = sidebar.element.querySelector<HTMLDetailsElement>(".past-tasks")!; group.open = true;
  entry = group.querySelector<HTMLDetailsElement>(".past-task")!; entry.open = true; entry.dispatchEvent(new Event("toggle")); await wait();
  const search = sidebar.element.querySelector<HTMLInputElement>(".side-search-input")!;
  search.value = "data"; search.dispatchEvent(new Event("input", { bubbles: true })); await wait();
  const found = sidebar.element.querySelector<HTMLElement>(".search-row")!;
  assert(found?.textContent?.includes("Past Tasks") && found.textContent.includes("project"), "search lost project or historical status");
  found.click(); await wait();
  const openedResult = sidebar.element.querySelector(".search-results .past-task");
  assert(openedResult, "historical search did not open read-only detail");
  sidebar.refreshPastTasks(); assert(sidebar.element.querySelector(".search-results .past-task") === openedResult, "search refresh replaced an open handoff");
  assert(ordinaryOpen === 0 && resumes === 1, "search started a conversation");
  search.value = ""; search.dispatchEvent(new Event("input", { bubbles: true })); await wait();
  if (new URLSearchParams(location.search).get("theme") === "light") setTheme({ bg: "#ffffff", text: "#111111", accent: "#296bb6" });
  result(`PASS Past Tasks light/dark; ten cycles; 5 members; handoff and deliverable zero launches; missing-file and failed-resume checks; exact data-member resume once; ${calls.length} fixture IPC calls`);
}
run().catch(error => result(`FAIL ${error.stack ?? error}`));
