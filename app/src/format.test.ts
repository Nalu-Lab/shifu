import { describe, expect, it } from "vitest";
import { setChinese } from "./i18n";
import { ageText, agentLabel, askedEarlier, displayKey, heldSummary, heldText, lastReply, nearlySame, needsYou, rowSubline, shortPath, sortAgents, statusHint, statusLabel, statusLine, viewKey, waitingFor, type AgentView, type Mark, type Status } from "./format";

function agent(name: string, status: Status, since: number, mark?: Mark, title: string | null = null, last: string | null = null): AgentView {
  return {
    name,
    kind: "claude",
    cwd: "/w/" + name,
    dir_name: name,
    branch: null,
    title,
    status,
    status_since: since,
    last_message: last,
    exited: status === "exited",
    mark,
  };
}

describe("ageText", () => {
  it("rounds down to the largest whole unit", () => {
    expect(ageText(0)).toBe("刚刚");
    expect(ageText(59)).toBe("刚刚");
    expect(ageText(60)).toBe("1 分钟");
    expect(ageText(179)).toBe("2 分钟");
    expect(ageText(3599)).toBe("59 分钟");
    expect(ageText(3600)).toBe("1 小时");
    expect(ageText(86399)).toBe("23 小时");
    expect(ageText(86400 * 3 + 5)).toBe("3 天");
  });

  it("treats a clock that is slightly behind as just now", () => {
    expect(ageText(-5)).toBe("刚刚");
  });
});

describe("askedEarlier", () => {
  const row = { ...agent("a", "running", 0), asked_earlier: { id: "w-1", text: "要合并吗？", at: 1000 } };

  it("says the question, and its age where asked for, in the window's language", () => {
    expect([askedEarlier(row), askedEarlier(row, 1000 + 7200)]).toEqual(["之前问过：要合并吗？", "之前问过（2 小时）：要合并吗？"]);
    setChinese(false);
    try {
      expect([askedEarlier(row), askedEarlier(row, 1000 + 7200)]).toEqual(["Asked earlier: 要合并吗？", "Asked earlier (2h): 要合并吗？"]);
    } finally {
      setChinese(true);
    }
  });

  it("is empty without one, and changes nothing else that is said of the conversation", () => {
    expect([askedEarlier(agent("a", "idle", 0)), askedEarlier({ asked_earlier: null }, 5000)]).toEqual(["", ""]);
    const done = { ...agent("a", "needs_reply", 0, "new", null, "Done."), wait_kind: "turn_done" as const };
    const says = (a: AgentView) => [viewKey(a), displayKey(a, 5000), needsYou(a), statusLine(a, 5000)];
    expect(says({ ...done, asked_earlier: row.asked_earlier })).toEqual(says(done));
  });
});

describe("heldText", () => {
  const reason = "输入框里有草稿，或 Shifu 无法识别输入框";

  it("says how many messages wait, for how long and why", () => {
    const row = { ...agent("a", "idle", 0), held: { count: 1, since: 1000, reason } };
    expect(heldText(row, 1000 + 185)).toBe(`1 条消息已等 3 分钟：${reason}`);
    expect(heldText({ held: { count: 3, since: 1000, reason } }, 1000 + 7200)).toBe(`3 条消息已等 2 小时：${reason}`);
  });

  it("is in English when the window is", () => {
    setChinese(false);
    try {
      const why = "the input box has a draft or could not be recognized";
      expect(heldText({ held: { count: 1, since: 1000, reason: why } }, 1180)).toBe(`1 message waiting 3m: ${why}`);
      expect(heldText({ held: { count: 2, since: 1000, reason: why } }, 1180)).toBe(`2 messages waiting 3m: ${why}`);
    } finally {
      setChinese(true);
    }
  });

  it("is empty when nothing is held", () => {
    expect(heldText(agent("a", "idle", 0), 5000)).toBe("");
    expect(heldText({ held: null }, 5000)).toBe("");
    expect(heldText({ held: { count: 0, since: 1000, reason } }, 5000)).toBe("");
  });

  it("never reads as just now when this clock is behind the one that queued it", () => {
    expect(heldText({ held: { count: 1, since: 1000, reason } }, 990)).toBe(`1 条消息已等 1 分钟：${reason}`);
  });
});

describe("heldSummary", () => {
  const reason = "对话正在等待批准";

  it("adds up a folded task's conversations and names the ones that hold messages", () => {
    const members = [
      { ...agent("claude-a", "idle", 0, undefined, "修登录"), held: { count: 2, since: 1000, reason } },
      agent("codex-b", "running", 0),
      { ...agent("claude-c", "idle", 0), label: "审稿", held: { count: 1, since: 1100, reason: "输入框里有草稿，或 Shifu 无法识别输入框" } },
    ];
    expect(heldSummary(members, 1300)).toEqual({
      count: 3,
      text: `修登录：2 条消息已等 5 分钟：${reason}\n审稿：1 条消息已等 3 分钟：输入框里有草稿，或 Shifu 无法识别输入框`,
    });
  });

  it("is empty when no conversation holds any, or there are none", () => {
    expect(heldSummary([agent("a", "idle", 0), agent("b", "idle", 0)], 1300)).toEqual({ count: 0, text: "" });
    expect(heldSummary([], 1300)).toEqual({ count: 0, text: "" });
  });
});

describe("statusLabel / statusLine", () => {
  it("names every status in Chinese", () => {
    expect(statusLabel("needs_approval")).toBe("等你批准");
    expect(statusLabel("new")).toBe("做完了");
    expect(statusLabel("asked")).toBe("待回复");
    expect(statusLabel("parked")).toBe("停着");
    expect(statusLabel("running")).toBe("运行中");
    expect(statusLabel("idle")).toBe("空闲");
    expect(statusLabel("starting")).toBe("启动中");
    expect(statusLabel("unready")).toBe("启动待检查");
    expect(statusLabel("exited")).toBe("已退出");
  });

  it("puts the wait time after the label", () => {
    expect(statusLine(agent("a", "needs_approval", 1000), 1000 + 180)).toBe("等你批准 3 分钟");
    expect(statusLine(agent("a", "running", 1000), 1010)).toBe("运行中 刚刚");
  });

  it("offers a startup check after one minute without changing the reported status or attention", () => {
    const starting = agent("a", "starting", 1000);
    expect(displayKey(starting, 995)).toBe("starting");
    expect(displayKey(starting, 1059)).toBe("starting");
    expect(statusLine(starting, 1059)).toBe("启动中 刚刚");
    expect(displayKey(starting, 1060)).toBe("unready");
    expect(statusLine(starting, 1060)).toBe("启动待检查 1 分钟");
    expect(statusHint(displayKey(starting, 1060))).toContain("打开终端");
    expect(starting.status).toBe("starting");
    expect(viewKey(starting)).toBe("starting");
    expect(needsYou(starting)).toBe(false);
  });

  it("keeps real running, approval, completion and exit states regardless of age", () => {
    for (const status of ["running", "idle", "needs_approval", "needs_reply", "exited"] as const) {
      const a = agent("a", status, 1000);
      expect(displayKey(a, 100_000)).toBe(viewKey(a));
      expect(statusHint(displayKey(a, 100_000))).toBe(status === "exited" ? "点开会自动恢复；没接回的话，点它终端上方横条里的「恢复会话」或「重试」。" : "");
    }
    expect(displayKey(agent("a", "needs_reply", 1000, "parked"), 100_000)).toBe("parked");
    expect(displayKey(agent("a", "needs_reply", 1000, "new", null, "继续吗？"), 100_000)).toBe("asked");
  });

  it("splits a reply into new and parked; a reply nobody marked counts as new", () => {
    expect(statusLine(agent("a", "needs_reply", 1000, "new"), 1000 + 180)).toBe("做完了 3 分钟");
    expect(statusLine(agent("a", "needs_reply", 1000, "parked"), 1000 + 86400 * 2)).toBe("停着 2 天");
    expect(viewKey(agent("a", "needs_reply", 1))).toBe("new");
  });

  it("a new reply whose last line asks something is a question; looked-at ones stay parked", () => {
    const reply = (last: string, mark: Mark = "new") => viewKey(agent("a", "needs_reply", 1, mark, null, last));
    expect(reply("要我接着把正式版也装上吗？")).toBe("asked");
    expect(reply("Which one should I keep?\n\n")).toBe("asked");
    expect(reply("先做 A 还是 B？**")).toBe("asked");
    expect(reply("要不要推？\n\n改动都在 HANDOFF 里。")).toBe("new");
    expect(reply("已经装好了。")).toBe("new");
    expect(reply("要我接着装吗？", "parked")).toBe("parked");
    expect(needsYou(agent("a", "needs_reply", 1, "new", null, "装吗？"))).toBe(true);
  });

  it("parks quoted samples while keeping their new-reply notification", () => {
    for (const text of [
      '资料里没有设备编号。\n可以这样问管理员：\n“设备 A 的使用编号是多少？”',
      '资料里没有设备编号。可以这样问管理员：“设备 A 的使用编号是多少？”',
      '> “设备 A 的使用编号是多少？”',
      '**“设备 A 的使用编号是多少？”**',
      '报告称“A”。可以这样问：“编号是多少？”',
      '“设备 A 的使用编号是多少？”',
    ]) {
      for (const waiting of [undefined, text.split("\n").at(-1)]) {
        const reply = { ...agent("a", "needs_reply", 1, "new", null, text), waiting_for: waiting };
        expect(displayKey(reply)).toBe("new");
        expect(needsYou(reply)).toBe(true);
        expect(displayKey({ ...reply, mark: "parked" })).toBe("parked");
        expect(needsYou({ ...reply, mark: "parked" })).toBe(false);
      }
    }
    const long = { ...agent("a", "needs_reply", 1, "parked", null, "字".repeat(300)), waiting_for: '“设备 A 的使用编号是多少？”' };
    expect(displayKey(long)).toBe("parked");
  });

  it("keeps direct requests, outer questions and follow-ups after samples", () => {
    for (const text of [
      "请回答‘设备 A 的编号是多少？’",
      '请回答：“编号是多少？”',
      '请回答共 2 问：“编号是多少？”',
      '请回答：\n“编号是多少？”',
      '我应该填「A」还是「B」？',
      '“设备 A 的编号是多少？”\n你要我继续查吗？',
      '请回答“设备 A 的编号是多少？”',
    ]) {
      expect(displayKey(agent("a", "needs_reply", 1, "parked", null, text))).toBe("asked");
    }
  });

  it("keeps a follow-up icon after reading, with only its age beside it", () => {
    for (const mark of ["new", "parked"] as const) {
      const followup = agent("a", "needs_reply", 1000, mark, null, "接下来选哪一项？");
      expect(displayKey(followup, 1180)).toBe("asked");
      expect(statusLine(followup, 1180)).toBe("3 分钟");
      expect(statusHint(displayKey(followup, 1180))).toBe("打开会话回复追问。");
      expect(needsYou(followup)).toBe(mark === "new");
      expect(displayKey({ ...followup, status: "running" }, 1180)).toBe("running");
      expect(displayKey({ ...followup, status: "idle" }, 1180)).toBe("idle");
      expect(displayKey({ ...followup, last_message: "已经完成。" }, 1180)).toBe(mark === "new" ? "new" : "parked");
    }
  });
});

describe("sortAgents", () => {
  it("orders by status group, then the longest wait first, then name", () => {
    const list = [
      agent("exited", "exited", 1),
      agent("idle", "idle", 5),
      agent("run-new", "running", 50),
      agent("reply-old", "needs_reply", 10, "new"),
      agent("parked-old", "needs_reply", 2, "parked"),
      agent("approve-new", "needs_approval", 90),
      agent("approve-old", "needs_approval", 20),
      agent("run-old", "running", 7),
      agent("b-starting", "starting", 5),
    ];
    expect(sortAgents(list).map((a) => a.name)).toEqual([
      "approve-old",
      "approve-new",
      "reply-old",
      "run-old",
      "run-new",
      "parked-old",
      "b-starting",
      "idle",
      "exited",
    ]);
  });

  it("returns a new array and leaves the input alone", () => {
    const list = [agent("b", "idle", 1), agent("a", "idle", 1)];
    const sorted = sortAgents(list);
    expect(sorted).not.toBe(list);
    expect(list.map((a) => a.name)).toEqual(["b", "a"]);
    expect(sorted.map((a) => a.name)).toEqual(["a", "b"]);
  });
});

describe("waitingFor", () => {
  it("says what a waiting agent wants; records without it fall back to the reply's last line", () => {
    expect(waitingFor({ ...agent("a", "needs_approval", 1), waiting_for: "Bash：npm publish" })).toBe("Bash：npm publish");
    expect(waitingFor({ ...agent("a", "needs_reply", 1, "new", null, "上一轮的回复"), waiting_for: "用哪个数据库？" })).toBe("用哪个数据库？");
    expect(waitingFor(agent("a", "needs_reply", 1, "new", null, "改好了。\n\n  要合并吗？ \n"))).toBe("要合并吗？");
    expect(waitingFor(agent("a", "needs_reply", 1, "new", null, "清单：\n- 当前 **4/5 位**，`main` 未动"))).toBe("当前 4/5 位，main 未动");
    // Cut off at the saved length: its last line is wherever the cut fell, not what the agent closed on.
    expect(waitingFor(agent("a", "needs_reply", 1, "new", null, `${"字".repeat(290)}\n- 棱织收纳包 $2`))).toBe("");
    expect(waitingFor(agent("a", "needs_approval", 1))).toBe("");
    // A record whose line is a citation, a lone link or a path: the sentence before it, when the saved reply has one.
    const cited = ':codex-file-citation{path="/Users/example/out/进度.xlsx" artifact_kind="workbook"}';
    expect(waitingFor({ ...agent("a", "needs_reply", 1, "new", null, `表格已更新。\n\n:${cited}`), waiting_for: cited })).toBe("表格已更新。");
    expect(waitingFor({ ...agent("a", "needs_reply", 1, "new", null, "字".repeat(300)), waiting_for: "[月活（某站）](https://example.com/a)" })).toBe("");
    expect(waitingFor(agent("a", "needs_reply", 1, "new", null, "对照写好了。\n\n文件在这里：\n/Users/example/项目/对照.md"))).toBe("对照写好了。");
    expect(waitingFor(agent("a", "needs_reply", 1))).toBe("");
    expect(waitingFor({ ...agent("a", "running", 1), waiting_for: "过时的" })).toBe("");
  });

  it("a reply is a question when its closing line asks, however long the reply or however it was asked", () => {
    const long = { ...agent("a", "needs_reply", 1, "new", null, "字".repeat(300)), waiting_for: "要我现在合并吗？" };
    expect(viewKey(long)).toBe("asked");
    expect(displayKey({ ...long, mark: "parked" as const }, 5)).toBe("asked");
    const tool = { ...agent("a", "needs_reply", 1, "new", null, "上一轮做完了。"), waiting_for: "共 2 问：用哪个数据库？" };
    expect(viewKey(tool)).toBe("asked");
    expect(viewKey({ ...agent("a", "needs_reply", 1, "new", null, "要不要推？"), waiting_for: "改动都在 HANDOFF 里。" })).toBe("new");
  });

  it("a question tool's question is one however it is worded, and is what the conversation waits for", () => {
    for (const waiting_for of ["Choose a branch", "Pick one:", "请选择分支："]) {
      const tool = { ...agent("a", "needs_reply", 1, "new", null, "Deployed."), wait_kind: "question_tool" as const, waiting_for };
      expect([viewKey(tool), displayKey({ ...tool, mark: "parked" }, 5), waitingFor(tool)]).toEqual(["asked", "asked", waiting_for]);
    }
  });

  it("a turn that was cut short says nothing: the reply on record is from the turn before", () => {
    const cut = { ...agent("a", "needs_reply", 1, "new", null, "Deployed. Merge it?"), waiting_for: null, silent: true };
    expect([viewKey(cut), waitingFor(cut), lastReply(cut)]).toEqual(["new", "", ""]);
    // Recorded as a question: it goes by that.
    expect(viewKey({ ...cut, wait_kind: "turn_question" })).toBe("asked");
  });

  it("a record from before the hooks said whose words those are keeps its question, whether its turn is called finished or not", () => {
    // `Agent::turn_done` is false in a record that lacks it too, so it says nothing about the words.
    for (const turn_done of [true, false]) {
      const older: AgentView = { ...agent("a", "needs_reply", 1, "new", null, "Deployed. Merge it?"), waiting_for: null, turn_done };
      expect([viewKey(older), waitingFor(older), lastReply(older)]).toEqual(["asked", "Deployed. Merge it?", "Deployed. Merge it?"]);
    }
  });
});

describe("agentLabel / needsYou", () => {
  it("shows the topic, else the session name", () => {
    expect(agentLabel(agent("claude-W-3", "idle", 1, undefined, "修仙模拟器"))).toBe("修仙模拟器");
    expect(agentLabel(agent("claude-W-3", "idle", 1))).toBe("claude-W-3");
  });
  it("a name the user gave the tab wins over the topic", () => {
    expect(agentLabel({ ...agent("claude-W-3", "idle", 1, undefined, "修仙模拟器"), label: "前端" })).toBe("前端");
  });

  it("needs the user: approval or a new reply, not a parked one", () => {
    expect(needsYou(agent("a", "needs_approval", 1))).toBe(true);
    expect(needsYou(agent("a", "needs_reply", 1, "new"))).toBe(true);
    expect(needsYou(agent("a", "needs_reply", 1, "parked"))).toBe(false);
    expect(needsYou(agent("a", "running", 1))).toBe(false);
  });
});

describe("shortPath", () => {
  it("keeps the last three folders and marks what was cut", () => {
    expect(shortPath("/Users/example/Desktop/Workspace/01_项目/shifu")).toBe("…/Workspace/01_项目/shifu");
  });

  it("leaves a short path alone", () => {
    expect(shortPath("/tmp/proj")).toBe("/tmp/proj");
    expect(shortPath("/a/b/c")).toBe("/a/b/c");
  });

  it("ignores a trailing slash", () => {
    expect(shortPath("/a/b/c/d/")).toBe("…/b/c/d");
  });
});

describe("nearlySame / rowSubline (#423)", () => {
  it("counts a title as a repeat when equal or one holds the other, ignoring case and white space", () => {
    expect(nearlySame("Login bug", "Login bug")).toBe(true);
    expect(nearlySame("Fix the login bug", "Login Bug")).toBe(true);
    expect(nearlySame("login  bug", "Fix the LoginBug now")).toBe(true);
    expect(nearlySame("修登录 bug", "修登录bug")).toBe(true);
    expect(nearlySame("", "Anything")).toBe(true);
    expect(nearlySame("Upgrade React", "Login bug")).toBe(false);
    expect(nearlySame("Release plan", "Ship the release")).toBe(false);
  });

  it("starts with the state word and keeps the title only when it adds something", () => {
    setChinese(true);
    const a = { ...agent("a", "running", 1000), title: "Login bug" };
    expect(rowSubline(a, 1010, "Upgrade React Native")).toBe("运行中 · Login bug");
    expect(rowSubline(a, 1010, "Fix the login bug")).toBe("运行中");
    expect(rowSubline({ ...a, label: "My name" }, 1010, "Fix the login bug")).toBe("运行中 · My name");
    setChinese(false);
    expect(rowSubline({ ...a, status: "exited" }, 1010, "Upgrade React Native")).toBe("Exited · Login bug");
    setChinese(true);
  });
});
