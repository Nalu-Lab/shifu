import { afterEach, describe, expect, it } from "vitest";
import { attachErrorText, MAX_NOTICES, withNotice, workbenchOnlyText } from "./attacherror";
import { setChinese } from "./i18n";

afterEach(() => setChinese(true));

describe("attachErrorText", () => {
  it("says which conversation lost its session, in either language, instead of tmux's text", () => {
    const raw = "\"/opt/homebrew/bin/tmux\" 失败: can't find session: antigravity-2026-11";
    expect(attachErrorText("antigravity-2026-11", raw)).toBe("「antigravity-2026-11」的终端会话不在了。它若已结束，在侧栏里恢复它。");
    setChinese(false);
    const english = attachErrorText("antigravity-2026-11", raw);
    expect(english).toBe("antigravity-2026-11: its terminal session is gone. If it has ended, resume it from the sidebar.");
    expect(english).not.toMatch(/[一-鿿]/);
    expect(attachErrorText("a", "会话还未接回")).toContain("session is gone");
    expect(attachErrorText("a", "会话窗格已经改变，请重新连接")).toBe("a: its terminal moved to another pane; reconnecting.");
    expect(attachErrorText("a", "boom")).toBe("Couldn't open a's terminal: boom");
    const unmapped = attachErrorText("a", "\"/opt/homebrew/bin/tmux\" 失败: server exited unexpectedly");
    expect(unmapped).toBe("Couldn't open a's terminal: \"/opt/homebrew/bin/tmux\" failed: server exited unexpectedly");
    expect(unmapped).not.toMatch(/[一-鿿]/);
  });
});

describe("workbenchOnlyText", () => {
  it("gives the commands to run inside the right workbench session, in either language", () => {
    expect(workbenchOnlyText("boom")).toBeNull();
    const zh = workbenchOnlyText("workbench-only:shifu-app:sh-proj")!;
    expect(zh).toContain("tmux -L shifu-app attach -t =shifu");
    expect(zh).toContain("shifu act own sh-proj");
    setChinese(false);
    expect(attachErrorText("sh-proj", "workbench-only:review-desk:sh-proj")).toBe(
      "sh-proj is still in the terminal workbench, where Shifu can't confirm that pane is this conversation. In a terminal, run tmux -L review-desk attach -t =shifu to open the workbench, run shifu act own sh-proj on its home page, then open or close it here again.",
    );
  });
});

describe("withNotice", () => {
  it("keeps different notices apart, shows a repeat once, and drops the oldest past the limit", () => {
    let list = withNotice([], "a", 1);
    list = withNotice(list, "b", 2);
    expect(list.map((n) => n.text)).toEqual(["a", "b"]);
    list = withNotice(list, "a", 3);
    expect(list).toEqual([{ id: 2, text: "b" }, { id: 3, text: "a" }]);
    for (let i = 0; i < MAX_NOTICES + 2; i++) list = withNotice(list, `n${i}`, 10 + i);
    expect(list.map((n) => n.text)).toEqual(["n2", "n3", "n4", "n5"].slice(-MAX_NOTICES));
  });
});
