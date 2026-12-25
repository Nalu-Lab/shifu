import { invoke } from "@tauri-apps/api/core";
import { afterEach, expect, it, vi } from "vitest";
import { setChinese } from "../src/i18n";
import { showMenu } from "../src/menu";
import { openFile } from "../src/preview";
import { onError, setAgents } from "../src/store";
import { TerminalPanel } from "../src/terminal";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("../src/menu", () => ({ showMenu: vi.fn() }));
vi.mock("../src/preview", () => ({ openFile: vi.fn() }));

afterEach(() => {
  vi.unstubAllGlobals();
  vi.clearAllMocks();
  setAgents([]);
  setChinese(true);
});

it("opens the file menu for a Codex OSC 8 link naming this Mac, preserving the path and line", async () => {
  setChinese(false);
  const path = "/tmp/项目 甲/汇报.docx";
  const panel = Object.create(TerminalPanel.prototype) as TerminalPanel;
  const group = {};
  panel["group"] = group;
  const click = { clientX: 5, clientY: 10 } as MouseEvent;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "file_link_hostname") return "Work-Mac.local";
    if (command === "paths_resolve") {
      expect(args).toMatchObject({ paths: [path] });
      return [{ path, is_dir: false }];
    }
    if (command === "path_open") return;
    throw new Error(String(command));
  });

  await panel["openHyperlink"](click, `file://work-mac.local${encodeURI(path)}#L12`);
  expect(showMenu).toHaveBeenCalledOnce();
  const menu = vi.mocked(showMenu).mock.calls[0][2];
  await menu.find(item => item.label === "Open with Default App")!.run();
  expect(invoke).toHaveBeenCalledWith("path_open", { target: path });
  menu.find(item => item.label === "Preview in Shifu")!.run();
  expect(openFile).toHaveBeenCalledWith(path, 12, group);
});

it("uses the current Mac name for folder links after a rename", async () => {
  setChinese(false);
  const panel = Object.create(TerminalPanel.prototype) as TerminalPanel;
  const path = "/tmp/项目 甲";
  let host = "first.local";
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "file_link_hostname") return host;
    if (command === "paths_resolve") {
      expect(args).toMatchObject({ paths: [path] });
      return [{ path, is_dir: true }];
    }
    if (command === "path_open") return;
    throw new Error(String(command));
  });
  const click = (name: string) => panel["openHyperlink"]({} as MouseEvent, `file://${name}${encodeURI(path)}`);
  await click(host);
  expect(showMenu).toHaveBeenCalledOnce();
  host = "second.local";
  await click("first.local");
  expect(showMenu).toHaveBeenCalledOnce();
  await click(host);
  expect(showMenu).toHaveBeenCalledTimes(2);
  await vi.mocked(showMenu).mock.calls[1][2].find(item => item.label === "Open in Finder")!.run();
  expect(invoke).toHaveBeenCalledWith("path_open", { target: path });
});

it("does not look up another host's file, even when the host looks local", async () => {
  const panel = Object.create(TerminalPanel.prototype) as TerminalPanel;
  vi.mocked(invoke).mockImplementation(async command => {
    if (command === "file_link_hostname") return "Work-Mac.local";
    throw new Error(String(command));
  });
  for (const host of ["other.local", "work-mac", "work-mac.local.example", "127.0.0.1"]) {
    await panel["openHyperlink"]({} as MouseEvent, `file://${host}/tmp/notes.md`);
  }
  expect(showMenu).not.toHaveBeenCalled();
  expect(openFile).not.toHaveBeenCalled();
});

it("keeps an unavailable Codex Word link clickable and opens the file in the conversation's group once it exists", async () => {
  setChinese(false);
  vi.stubGlobal("document", {
    createElement: () => ({
      append() {},
      addEventListener() {},
      setAttribute() {},
      classList: { toggle() {} },
      style: {},
    }),
  });
  const name = "fixture";
  const title = "打开汇报";
  const path = "/tmp/旧目录/汇报.docx";
  setAgents([{
    name, kind: "codex", cwd: "/tmp", dir_name: "tmp", session_id: "demo",
    branch: null, title: null, status: "idle", status_since: 1, last_message: null, exited: false,
  }]);
  let exists = false;
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "codex_file_link_labels") return [{ label: title, target: encodeURI(path) }];
    if (command === "path_open_with") return;
    if (command === "paths_resolve") {
      const paths = (args as { paths: string[] }).paths;
      return paths.map(candidate => exists && candidate === path ? { path, is_dir: false } : null);
    }
    throw new Error(`Unexpected command: ${command}`);
  });
  const report = vi.fn();
  onError(report);
  const panel = new TerminalPanel();
  const group = {};
  panel["name"] = name;
  panel["group"] = group;
  const term = panel["term"];
  try {
    await new Promise<void>(resolve => term.write(`\x1b[4m${title}\x1b[0m\r\n\x1b[4mHeading\x1b[0m`, resolve));
    const links = await panel["provideLinks"](1);
    expect(links).toHaveLength(1);
    const [link] = links!;
    const click = { clientX: 50, clientY: 20 } as MouseEvent;
    link.activate(click, link.text);
    await vi.waitFor(() => expect(report).toHaveBeenCalledWith(expect.stringContaining("File not found: ")));
    expect(showMenu).not.toHaveBeenCalled();
    expect(openFile).not.toHaveBeenCalled();
    expect(await panel["provideLinks"](2)).toBeUndefined();

    exists = true;
    link.activate(click, link.text);
    await vi.waitFor(() => expect(showMenu).toHaveBeenCalledOnce());
    const [, , menu] = vi.mocked(showMenu).mock.calls[0];
    expect(menu.map(item => item.label)).toEqual(["Open with Default App", "Open With…", "Preview in Shifu", "Show in Finder"]);
    await menu[1].run();
    expect(invoke).toHaveBeenCalledWith("path_open_with", { path });
    expect(openFile).not.toHaveBeenCalled();
    const preview = menu.find(item => item.label === "Preview in Shifu");
    expect(preview).toBeDefined();
    preview!.run();
    expect(openFile).toHaveBeenCalledWith(path, undefined, group);
  } finally {
    term.dispose();
  }
});

it("offers the same file actions after choosing between repeated titles", async () => {
  setChinese(false);
  const paths = ["/tmp/甲/同名.mp4", "/tmp/乙/同名.mp4"];
  vi.mocked(invoke).mockImplementation(async (cmd) => {
    if (cmd === "paths_resolve") return paths.map(path => ({ path, is_dir: false }));
    if (cmd === "path_open_with") return;
    throw new Error(String(cmd));
  });
  const panel = Object.create(TerminalPanel.prototype) as TerminalPanel;
  const click = { clientX: 5, clientY: 10 } as MouseEvent;
  await panel["filesMenu"](click, paths.map(path => ({ paths: [path] })), "/tmp");
  const choices = vi.mocked(showMenu).mock.calls[0][2];
  expect(choices.map(item => item.hint)).toEqual(paths);
  choices[1].run();
  const menu = vi.mocked(showMenu).mock.calls[1][2];
  expect(menu.map(item => item.label)).toEqual(["View in Shifu", "Open with Default App", "Open With…", "Show in Finder"]);
  await menu[2].run();
  expect(invoke).toHaveBeenCalledWith("path_open_with", { path: paths[1] });
  expect(openFile).not.toHaveBeenCalled();
});

it("shows the requested lines and opens the chosen line after disambiguation", async () => {
  setChinese(false);
  const path = "/tmp/page.html";
  vi.mocked(invoke).mockImplementation(async (cmd) => {
    if (cmd === "paths_resolve") return [null, { path, is_dir: false }, { path, is_dir: false }];
    throw new Error(String(cmd));
  });
  const panel = Object.create(TerminalPanel.prototype) as TerminalPanel;
  const click = { clientX: 5, clientY: 10 } as MouseEvent;
  await panel["filesMenu"](click, [{ paths: ["/tmp/%70age.html", path], line: 45 }, { paths: [path], line: 145 }], "/tmp");
  const choices = vi.mocked(showMenu).mock.calls[0][2];
  expect(choices.map(item => item.hint)).toEqual([path + "#L45", path + "#L145"]);
  choices[1].run();
  vi.mocked(showMenu).mock.calls[1][2][0].run();
  expect(openFile).toHaveBeenCalledWith(path, 145, undefined);
});
