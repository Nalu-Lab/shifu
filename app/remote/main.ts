import { Terminal } from "@xterm/xterm";
import "./style.css";
import { cloudHost, cloudStatus, startCloud, pairFromLink, cloudAgents, terminalSocket, forgetCloud, type TerminalSocket } from "./link";
import { loginFailure } from "./channel";

interface Agent { name: string; title: string; kind: string; task: string | null; status: string; cwd: string; wait_kind?: string; ask?: unknown }
const el = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const workspace = el("workspace"), loginView = el("login-view"), rows = el("session-rows");
const loginForm = el<HTMLFormElement>("login-form"), codeInput = el<HTMLInputElement>("access-code");
const loginError = el("login-error"), listError = el("list-error"), pane = el("terminal-pane");
const viewport = el("terminal-viewport"), host = el("terminal"), connection = el("connection"), notice = el("notice");
const askBox = el("ask"), reply = el<HTMLTextAreaElement>("reply"), send = el<HTMLButtonElement>("send");
const statusNames: Record<string, string> = { needs_approval: "等你批准", needs_reply: "等你回复", running: "运行中", idle: "空闲", starting: "启动中", exited: "已退出" };
const term = new Terminal({ cols: 100, rows: 24, fontSize: 14, lineHeight: 1.2, fontFamily: "Menlo, Consolas, monospace", cursorBlink: true, screenReaderMode: true, scrollback: 5000, theme: { background: "#171d20", foreground: "#e5e8e5", cursor: "#b8d4c9", selectionBackground: "#3b5351" } });
let mounted = false, authenticated = false, refreshing = false, selected: Agent | null = null;
let socket: TerminalSocket | null = null, reconnectTimer = 0, retryDelay = 800, ready = false, ended = false;
let nextId = 0, pending: { id: number; text: string } | null = null, acknowledgmentTimer = 0;

function setNotice(text: string) { notice.textContent = text; notice.hidden = !text; }
function setConnection(text: string, state = "") { connection.textContent = text; connection.dataset.state = state; }
function controls() {
  const enabled = ready && !pending;
  send.disabled = !enabled || !reply.value.trim();
  document.querySelectorAll<HTMLButtonElement>("#keys button").forEach(button => button.disabled = !enabled);
}
function discardPending() {
  if (pending) setNotice("发送结果未确认，请查看终端后再决定是否重发。");
  pending = null; clearTimeout(acknowledgmentTimer); controls();
}
/** What was typed goes only when it is sent, erased by hand, or the person says yes here (#602). */
function mayClearReply() { return !reply.value.trim() || confirm("还没有发送的回复会被清空，继续吗？"); }
function disconnect() {
  clearTimeout(reconnectTimer);
  const old = socket; socket = null; ready = false;
  old?.close(); discardPending(); controls();
}
function loginScreen() {
  authenticated = false; disconnect();
  workspace.hidden = true; loginView.hidden = false;
}
function fitRows() {
  if (!mounted || !viewport.clientHeight) return;
  const count = Math.min(200, Math.max(6, Math.floor((viewport.clientHeight - 24) / 17)));
  term.resize(term.cols, count);
  const screen = host.querySelector<HTMLElement>(".xterm-screen");
  if (screen) host.style.width = `${screen.offsetWidth + 18}px`;
  // A question leaves it less height than the fewest rows may need: its last ones are where the agent asks and types.
  if (!askBox.hidden) viewport.scrollTop = viewport.scrollHeight;
  if (ready && socket?.readyState === WebSocket.OPEN) socket.send(JSON.stringify({ type: "resize", cols: term.cols, rows: count }));
}

/** The question `agent` has open to the person (`shifu ask --you`), from its row of the Mac's list: it is there until the
 *  question is answered, taken back or replaced. Null when there is none, or the Mac's Shifu is too old to send it. */
function openAsk(agent: Agent | undefined) {
  const ask = agent?.ask as { id?: unknown; question?: unknown; options?: unknown; cut?: unknown } | null | undefined;
  if (typeof ask?.question !== "string" || !ask.question.trim()) return null;
  const options = (Array.isArray(ask.options) ? ask.options : []).filter((option): option is string => typeof option === "string");
  return { id: ask.id, question: ask.question, options, cut: ask.cut === true };
}
let askDrawn = "";
/** The open conversation's question above its terminal, whole and as text. Nothing in it can be pressed or takes the
 *  keyboard. The same question is not drawn again, so it stays where it was scrolled to; another one, or one that an
 *  approval now comes before, starts at its top. */
function showAsk(agent: Agent | undefined) {
  const ask = openAsk(agent);
  // Sending presses Enter, which in an approval or a menu can choose what is marked there.
  const menu = agent?.status === "needs_approval" || agent?.wait_kind === "question_tool";
  const drawn = ask ? JSON.stringify([agent!.name, ask, menu]) : "";
  if (drawn === askDrawn) return;
  askDrawn = drawn; askBox.hidden = !ask;
  const line = (tag: string, name: string, text: string) => {
    const element = document.createElement(tag); element.className = name; element.textContent = text; element.dir = "auto";
    return element;
  };
  if (!ask) {askBox.replaceChildren(); return;}
  const page = document.createElement("div");
  page.append(line("h3", "ask-head", "在问你"));
  if (menu) page.append(line("p", "ask-note", "终端里有批准或菜单在等你：先处理它，再回答这个问题。现在发送会按回车，可能直接选中那里的选项。"));
  page.append(line("p", "ask-question", ask.question));
  if (ask.options.length) {
    const list = document.createElement("ul"); list.setAttribute("aria-label", "选项");
    list.append(...ask.options.map(option => line("li", "", option))); page.append(list);
  }
  if (ask.cut) page.append(line("p", "ask-note", "问题太长，这里只有前面一部分，完整的请在 Mac 上看。"));
  askBox.replaceChildren(page);
}

function connectTerminal() {
  if (!selected || !authenticated || ended) return;
  const name = selected.name;
  const ws = terminalSocket(name);
  socket = ws; ws.binaryType = "arraybuffer";
  setConnection("连接中"); ready = false; controls();
  ws.onmessage = event => {
    if (socket !== ws) return;
    if (event.data instanceof ArrayBuffer) { term.write(new Uint8Array(event.data)); return; }
    let message;
    try { message = JSON.parse(event.data); } catch { return; }
    if (!message || typeof message !== "object") return;
    if (message.type === "ready") {
      term.reset(); term.resize(message.cols, message.rows); ready = true; retryDelay = 800;
      setConnection("已连接", "ready"); fitRows(); controls();
    } else if (message.type === "sent" && pending && pending.id === message.id) {
      if (reply.value === pending.text) reply.value = "";
      pending = null; clearTimeout(acknowledgmentTimer); setNotice(""); controls();
    } else if (message.type === "error") {
      setNotice(message.message); ended = true; ready = false; controls();
    } else if (message.type === "ended") {
      ended = true; ready = false; setConnection("会话已结束"); controls();
    }
  };
  ws.onclose = () => {
    if (socket !== ws) return;
    socket = null; ready = false; discardPending(); controls();
    if (ended) {setConnection("会话已结束"); return;}
    if (!authenticated || selected?.name !== name) return;
    setConnection("重新连接中");
    reconnectTimer = window.setTimeout(connectTerminal, retryDelay);
    retryDelay = Math.min(10000, retryDelay * 2);
    void refreshAgents();
  };
}

function openAgent(agent: Agent) {
  if (selected?.name === agent.name && socket) {workspace.classList.add("has-terminal"); return;}
  // Only its connection is gone: what was typed for it stays, and so does a notice that it may have been sent. Once it
  // has ended, its name can be another conversation's.
  const same = selected?.name === agent.name && !ended;
  if (!same && !mayClearReply()) return;
  disconnect(); selected = agent; ended = false; retryDelay = 800;
  if (!same) {reply.value = ""; setNotice("");}
  pane.hidden = false; el("empty-selection").hidden = true; workspace.classList.add("has-terminal");
  el("terminal-title").textContent = agent.title;
  if (!mounted) {term.open(host); mounted = true;}
  showAsk(agent); fitRows();
  document.querySelectorAll<HTMLElement>(".session-row").forEach(row => row.setAttribute("aria-current", String(row.dataset.name === agent.name)));
  connectTerminal();
}

async function refreshAgents(): Promise<void> {
  if (refreshing) return; refreshing = true;
  try {
    let agents: Agent[];
    if (cloudHost) agents = await cloudAgents();
    else {
      const response = await fetch("/api/agents", { cache: "no-store" });
      if (response.status === 401) {loginScreen(); return;}
      if (!response.ok) throw new Error("读取对话失败");
      agents = await response.json();
    }
    authenticated = true; loginView.hidden = true; workspace.hidden = false; listError.hidden = true;
    rows.replaceChildren();
    if (!agents.length) {const p = document.createElement("p"); p.textContent = "电脑上还没有 Shifu 对话"; p.className = "task-heading"; rows.append(p);}
    const groups = new Map<string, { title: string; project: string; cwd: string; agents: Agent[] }>();
    for (const agent of agents) {
      const project = agent.cwd.split("/").filter(Boolean).at(-1) || "其他对话";
      const key = `${agent.cwd}\0${agent.task || ""}`;
      const group = groups.get(key) || { title: agent.task || project, project: agent.task ? project : "", cwd: agent.cwd, agents: [] };
      group.agents.push(agent); groups.set(key, group);
    }
    for (const { title, project, cwd, agents } of groups.values()) {
      const heading = document.createElement("h2"); heading.className = "task-heading"; heading.title = cwd;
      const taskName = document.createElement("span"); taskName.textContent = title; heading.append(taskName);
      if (project && project !== title) {const folder = document.createElement("span"); folder.className = "project-name"; folder.textContent = project; heading.append(folder);}
      rows.append(heading);
      for (const agent of agents) {
        const button = document.createElement("button"); button.className = "session-row"; button.dataset.name = agent.name;
        button.setAttribute("aria-current", String(selected?.name === agent.name)); button.disabled = agent.status === "exited";
        const name = document.createElement("span"); name.className = "session-title"; name.textContent = agent.title;
        const meta = document.createElement("span"); meta.className = "session-meta";
        const kind = document.createElement("span"); kind.textContent = agent.kind;
        const state = document.createElement("span"); state.className = `session-state${agent.status.startsWith("needs_") ? " waiting" : ""}`; state.textContent = statusNames[agent.status] || agent.status;
        meta.append(kind, state);
        if (openAsk(agent)) {const mark = document.createElement("span"); mark.className = "session-ask"; mark.textContent = "有问题等你答"; meta.append(mark);}
        button.append(name, meta); button.onclick = () => openAgent(agent); rows.append(button);
        if (selected?.name === agent.name) {
          selected = agent; el("terminal-title").textContent = agent.title;
          if (agent.status === "exited") {ended = true; disconnect(); setConnection("会话已结束");}
        }
      }
    }
    showAsk(agents.find(agent => agent.name === selected?.name));
  } catch (error) {
    if (cloudHost) {loginError.textContent = error instanceof Error ? error.message : "连接未成功"; loginError.hidden = false; return;}
    if (authenticated) {listError.textContent = "电脑暂时无法连接，正在重试。"; listError.hidden = false;}
    else {loginError.textContent = "电脑暂时无法连接，请稍后重试。"; loginError.hidden = false;}
  } finally { refreshing = false; }
}

loginForm.onsubmit = async event => {
  event.preventDefault();
  const button = loginForm.querySelector<HTMLButtonElement>("button")!; button.disabled = true; loginError.hidden = true;
  try {
    if (cloudHost) { pairFromLink(codeInput.value.trim()); codeInput.value = ""; await refreshAgents(); return; }
    const response = await fetch("/api/login", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ code: codeInput.value.trim() }) });
    if (!response.ok) throw new Error(loginFailure(response.status, response.status === 401 ? await response.text().catch(() => "") : ""));
    codeInput.value = ""; await refreshAgents();
    if (authenticated && selected && !socket && !ended) connectTerminal();
  } catch (error) {loginError.textContent = error instanceof Error ? error.message : "连接失败"; loginError.hidden = false;}
  finally {button.disabled = false;}
};
el("logout").onclick = async () => {
  if (!mayClearReply()) return;
  // The answer can take long on a phone. Until it is there nothing can be typed, so what is cleared then is what the
  // person said yes to; and one sign-out at a time, so that no second one clears what was typed after the first.
  const button = el<HTMLButtonElement>("logout"); reply.disabled = button.disabled = true;
  try {
    if (cloudHost) forgetCloud();
    else { const response = await fetch("/api/logout", { method: "POST" }); if (!response.ok) throw new Error(); }
    loginScreen(); selected = null; showAsk(undefined); reply.value = ""; setNotice(""); workspace.classList.remove("has-terminal"); pane.hidden = true;
  } catch {listError.textContent = "退出未完成，请连接电脑后重试。"; listError.hidden = false;}
  finally {reply.disabled = button.disabled = false;}
};
el("back").onclick = () => {workspace.classList.remove("has-terminal");};
el("refresh").onclick = () => {void refreshAgents();};
reply.oninput = controls;
el<HTMLFormElement>("reply-form").onsubmit = event => {
  event.preventDefault();
  if (!ready || pending || !reply.value.trim() || socket?.readyState !== WebSocket.OPEN) return;
  if (new TextEncoder().encode(reply.value).length > 16 * 1024) {setNotice("每次回复请控制在 16 KB 以内。"); return;}
  pending = { id: ++nextId, text: reply.value }; controls();
  socket.send(JSON.stringify({ type: "paste", ...pending }));
  acknowledgmentTimer = window.setTimeout(discardPending, 5000);
};
reply.onkeydown = event => {if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) {event.preventDefault(); el<HTMLFormElement>("reply-form").requestSubmit();}};
const keys: Record<string, string> = { escape: "\x1b", tab: "\t", up: "\x1b[A", down: "\x1b[B", enter: "\r", interrupt: "\x03" };
function write(data: string) {if (ready && !pending && socket?.readyState === WebSocket.OPEN) socket.send(JSON.stringify({ type: "input", data }));}
document.querySelectorAll<HTMLButtonElement>("#keys button").forEach(button => button.onclick = () => write(keys[button.dataset.key!]));
term.onData(write);
new ResizeObserver(fitRows).observe(viewport);
window.visualViewport?.addEventListener("resize", () => {
  workspace.style.height = `${window.visualViewport!.height}px`; fitRows();
});
window.addEventListener("online", () => {if (authenticated && selected && !socket && !ended) {clearTimeout(reconnectTimer); connectTerminal();}});
setInterval(() => {void refreshAgents();}, 3000);
if (cloudHost) {
  el("network-button").hidden = true;
  document.querySelector('label[for="access-code"]')!.textContent = "配对地址";
  loginForm.querySelector("button")!.textContent = "申请配对";
  document.querySelector(".login-help")!.textContent = "在远端 Mac 的 Shifu 远程连接页生成二维码或配对地址。";
  el("logout").textContent = "忘记此设备";
  cloudStatus((text, reset) => {if (reset) {loginScreen(); selected = null; showAsk(undefined); workspace.classList.remove("has-terminal"); pane.hidden = true;} loginError.textContent = text; loginError.hidden = !text;});
  startCloud();
}
void refreshAgents(); controls();

const networkPanel = el("network-panel"), networkError = el("network-error");
let qrBlob: string | null = null;
async function networkAction(action: unknown) {
  const response = await fetch("/api/network", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify(action) });
  if (!response.ok) throw new Error(await response.text());
  return response.json();
}
async function networkRefresh() {
  if (cloudHost || networkPanel.hidden || !authenticated) return;
  try {
    const response = await fetch("/api/network", { cache: "no-store" });
    if (!response.ok) throw new Error("无法读取远程连接设置");
    const state = await response.json();
    el("network-state").textContent = state.status?.state === "online" ? "中继已连接" : state.relay ? state.status?.error || "正在连接中继" : "尚未配置中继";
    const address = el<HTMLInputElement>("relay-address"); if (!address.value && state.relay) address.value = state.relay;
    el<HTMLButtonElement>("new-pair").disabled = !state.relay;
    for (const [target, list] of [["pending-devices", state.pending], ["trusted-devices", state.devices]] as const) {
      const container = el(target); container.replaceChildren();
      for (const device of list) {
        const row = document.createElement("div"); row.className = "device-row";
        const name = document.createElement("span"); name.textContent = `${device.name}${device.revoked ? "（已撤销）" : ""}`;
        const action = document.createElement("button"); action.textContent = target === "pending-devices" ? "批准" : "撤销"; action.disabled = !!device.revoked;
        action.onclick = async () => {try {await networkAction({ action: target === "pending-devices" ? "approve" : "revoke", id: device.id }); await networkRefresh();} catch (error) {networkError.textContent = String(error); networkError.hidden = false;}};
        row.append(name, action); container.append(row);
      }
    }
  } catch (error) {networkError.textContent = String(error); networkError.hidden = false;}
}
el("network-button").onclick = () => {networkPanel.hidden = !networkPanel.hidden; void networkRefresh();};
el("network-close").onclick = () => {networkPanel.hidden = true;};
el<HTMLFormElement>("network-form").onsubmit = async event => {
  event.preventDefault(); networkError.hidden = true;
  try {await networkAction({ action: "configure", relay: el<HTMLInputElement>("relay-address").value.trim(), token: el<HTMLInputElement>("relay-token").value.trim() }); el<HTMLInputElement>("relay-token").value = ""; await networkRefresh();}
  catch (error) {networkError.textContent = String(error); networkError.hidden = false;}
};
el("new-pair").onclick = async () => {
  networkError.hidden = true;
  try {
    const pair = await networkAction({ action: "pair" });
    if (qrBlob) URL.revokeObjectURL(qrBlob);
    qrBlob = URL.createObjectURL(new Blob([pair.svg], { type: "image/svg+xml" }));
    el<HTMLImageElement>("pair-qr").src = qrBlob; el<HTMLInputElement>("pair-link").value = pair.url; el("pair-details").hidden = false;
  } catch (error) {networkError.textContent = String(error); networkError.hidden = false;}
};
setInterval(() => void networkRefresh(), 2000);
