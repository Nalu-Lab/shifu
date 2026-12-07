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
  setAgents([]);
  setChinese(true);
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
    const preview = menu.find(item => item.label === "Preview in Shifu");
    expect(preview).toBeDefined();
    preview!.run();
    expect(openFile).toHaveBeenCalledWith(path, undefined, group);
  } finally {
    term.dispose();
  }
});
