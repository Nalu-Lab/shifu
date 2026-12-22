# Shifu 架构

一句话：**tmux 管进程，hooks 报状态，文件当接口，界面只是挂上去看。**

```
 Claude Code / Codex / Kimi / CodeBuddy        （每个 agent 一个 tmux 会话，专用 socket）
        │  hooks：SessionStart、UserPromptSubmit、PermissionRequest、
        │         PreToolUse、PostToolUse、Stop、SessionEnd …
        ▼
 shifu hook <kind> <事件>                      （Rust 命令行，永远 exit 0、不输出）
        │  按转换规则改状态，原子写入
        ▼
 ~/.shifu/app/agents/<name>.json               （一条 agent 记录：kind、目录、状态、起始时间、最后一句…）
        │  每 500 毫秒读一次，再对照 tmux 里真实存在的窗格
        ▼
 Shifu 桌面版后端（Tauri / Rust）── 列表变了才推给前端
        │
        ▼
 前端（TypeScript）：侧栏、dockview 分屏标签、xterm.js 终端
        │  每个终端标签 = 一个 PTY 里跑的 `tmux attach -t <name>`
        ▼
 你看到并操作的，就是 agent 自己原本的终端界面
```

## 为什么这样分

- **进程归 tmux。** 桌面版崩了、重启了、被关了，agent 都不受影响；再打开时重新 attach。命令行版 `shifu` 和桌面版各用各的 socket（`shifu` / `shifu-app`）和目录（`~/.shifu` / `~/.shifu/app`），互不干扰，也不碰你自己的 tmux。
- **状态来自 hooks，不来自屏幕。** 各家 agent 的界面经常变，靠识别屏幕文字判断状态很脆。hooks 是它们正式提供的事件，含义稳定。
- **文件当接口。** hook 进程是 agent 每次事件时临时拉起的，写完一个 JSON 就退出，不需要常驻服务、不需要端口。界面读文件，所以命令行版、桌面版、调试脚本看到的是同一份事实。
- **hooks 只挂在这次启动上。** Claude Code 和 CodeBuddy 通过 `--settings <文件>`、Codex 通过一组 `-c hooks.…=…` 参数接上，不改用户的全局设置。Kimi 只认自己的配置文件，是唯一需要写入用户配置的（会先备份）。

## 状态怎么变

转换规则在 `src/status.rs` 的 `next_status`，有单元测试覆盖。要点：

| 事件 | 变成 |
|---|---|
| SessionStart | 空闲 |
| UserPromptSubmit | 运行中 |
| PermissionRequest | 等你批准 |
| PreToolUse 且工具是 AskUserQuestion | 在问你 |
| 批准后的 PostToolUse | 运行中 |
| 在等你/空闲时又出现 PreToolUse、PostToolUse | 运行中（被后台任务或消息叫醒，自己接着干活） |
| Stop、StopFailure、Interrupt | 在问你（这一轮结束，等你回复） |
| SessionEnd | 已退出 |

PermissionRequest 的工具是 AskUserQuestion 时（Claude 的提问也要走一次权限框）仍算「在问你」，不算批准。

批准记着是谁、为哪一次调用要的（记录里的 `approval`：子 agent 的 id、工具、命令或文件）。只有这次调用的 PostToolUse、Kimi/opencode 的 PermissionResult，或要批准的那一方开始了别的调用（批准过的命令失败时 Claude 只发 PostToolUseFailure，Shifu 不挂它），才算批完；并行的另一个调用、另一个子 agent 的事件不会把它清掉。没有 `approval` 的旧记录按上表。

每次等你都有自己的种类和编号（记录里的 `wait`，决策队列第 1 步，见 docs/design/decision-queue.md）。种类由设下它的 hook 定：`approval`（权限框）、`question_tool`（AskUserQuestion 这类提问工具）、`turn_question`（这一轮结束，收尾那句以问号结尾）、`turn_done`（这一轮结束或被打断，没问什么）；不在等人时是 `none`。编号 `w-<纪元>-<序号>`：一进入等待、或一个提示原地换成另一个（另一个批准、做完后又用提问工具、又一段回复）就换新号；同一个提示的重复事件（Claude 提问工具先发 PreToolUse 再发 PermissionRequest）保持原号；离开等待（包括你在终端里直接回答）、或同一个窗格里换成了新会话（Kimi、Pi 的 /new）就清掉。提示按完整内容区分（工具的全部输入、回复全文），子 agent 的普通工具调用不算新提示，它的批准框算。序号在这条记录里只增不减，同一秒里的两次等待也不同号；纪元是这条记录第一次等待时随机取的，名字被新对话重用时新记录另取一个，旧对话的编号永远对不上新对话。升级前就开始的等待没有编号，到它的下一个提示才有。`shifu status --json` 每行带 `wait_kind`、`wait_id`，以及所在任务最新的签字（`task_signoff`：`state` 为 `awaiting_master_signoff`、`signed_off` 或 `changes_requested`，读不了时是 `error`）；文字版在「在等」下面加一行等待编号。App 的 agent 列表也带 `wait_kind`、`wait_id`；从 Codex 记录里读到的提问（`pending_questions`）在 hook 没记等待时算 `question_tool`，编号用它自己的 `pending_question_ids`。

子 agent 的事件只在两种时候算数：它要批准（会挡住整个对话），和它自己的批准有了结果；其余在写入前就被丢掉，免得主 agent 的状态被它们来回改，也不会改记录里的会话 id。tmux 里窗格没了但记录还在的 agent，界面按「已退出」显示，可以一键恢复原来的会话（`--resume`）。

## 代码在哪

| 目录 | 内容 |
|---|---|
| `src/` | 命令行 `shifu`：tmux 封装（`tmux.rs`）、agent 记录（`agent.rs`）、hook 入口（`hook.rs`）、状态规则（`status.rs`）、各家启动参数与 hooks 拼装（`launch.rs`）、tmux 里的侧栏（`sidebar.rs`） |
| `app/src-tauri/src/` | 桌面版后端：读 agent 列表并推送（`agents.rs`）、开/结束/恢复会话（`session.rs`）、PTY（`pty.rs`）、任务与归属（`tasks.rs`）、每个任务的布局（`layout.rs`）、额度（`limits.rs`、`statusline.rs`、`antigravity.rs`）、系统通知（`notify.rs`）、文件读写和拖入（`files.rs`）、保持唤醒与合盖恢复（`power.rs`、`lid.rs`） |
| `app/src/` | 前端：侧栏（`sidebar.ts`）、分屏与标签（`workspace.ts`、`taskdock.ts`、`tab.ts`）、终端（`terminal.ts`、`imeinput.ts`、`links.ts`）、额度栏（`limits.ts`、`limitsbar.ts`）、新建任务（`newpopover.ts`） |
| `tests/`、`scripts/smoke.sh` | hook 的集成测试；用专用 socket、临时目录和假 agent 的冒烟测试 |
| `remote/`、`remote/crypto/`、`app/remote/` | 本机手机入口，以及可选 HTTPS 密文中继、配对与设备撤销、远端项目和会话创建；桌面控制端位于 `app/src/remotecontrol.ts`，安装见 [REMOTE-RELAY.zh-CN.md](REMOTE-RELAY.zh-CN.md) |
| `src/inbox.rs`、`app/src-tauri/src/taskgoals.rs`、`app/src/progress.ts` | 排队消息；每个任务的终点、重点和清单，以及进度页 |
| `src/app_session.rs`、`src/app_statusline.rs` | 桌面与远程服务共用的会话创建、hooks 和状态栏逻辑 |
| `native/computer-use-macos/`、`src/computer/` | 独立 macOS 电脑操作辅助程序、CLI、观察与使用指南；见 [COMPUTER-USE.md](COMPUTER-USE.md) |
| `src/browser.rs`、`src/browser/`、`browser/` | 官方 Playwright CLI 的会话隔离、JSON 边界、文件路径和超时处理；固定依赖、安装脚本与 [Browser Use 指南](BROWSER-USE.md) |

## 任务、归属和布局

- **任务**是一组 agent，存在 `tasks.json`。一个 agent 只属于一个任务。
- **布局**是每个任务自己的 dockview 分屏，存在 `layouts/<任务 id>.json`，切任务时保存旧的、恢复新的。
- 两者分开存：布局决定「屏幕上怎么摆」，归属决定「左边栏挂在哪个任务下」。把 agent 拖到另一个任务上会改归属，它的标签也跟着离开当前任务、出现在目标任务里。
- 布局附带 `shifuAgentOwners`，记录保存时每个会话的任务 ID。恢复时清理归属已变化的跨任务标签，并立即保存；归属未变的跨任务视图继续保留。旧布局没有这份记录时，按当前归属清理外部会话标签，之后仍可主动重新打开。文件标签、分屏和已收起的标签不按任务成员列表重建。

## 排队消息（inbox）

程序要往一个已有会话里说话时（任务终点通知、命令行 `shifu tell`），不直接往终端里敲字，而是先写一条记录，再由桌面版送进去。逻辑在 `src/inbox.rs`。

- 一条消息一个文件，在 `inbox/<会话名>/` 下，带着入队时的会话 ID 和窗格。目前只支持 Claude 和 Codex，会话要处在运行中、空闲或在问你。
- 桌面版每次读 agent 列表时顺带送一条：同一会话按入队顺序，前一条没送出去后面的不抢。送之前先看输入框是不是空的，你正在打的字不会被盖掉；会话正在干活时，由 Agent 自己的排队接住，不打断这一轮。
- 多个会话都能收信时轮流送。一个会话的收件箱读出错时，其他会话仍可收信。只有已结案消息的目录在新增或替换消息文件时重新扫描，最迟每分钟再检查一次原地编辑的文件。
- 超过 200 字或带换行的消息存成同目录下的 `<编号>.md`，输入框里只送一行「开头…（全文在 路径，先读完再处理）」。长粘贴会被 Agent 折叠成「[Pasted text #N]」，核对不上就不会按回车，消息曾因此停在输入框里。
- 排在最前的一条没送出去时，原因记在这条记录的 `queue_wait` 里（输入框有草稿、在等批准等）。等了超过一分钟，`shifu status` 和桌面侧栏里收件对话那一行都会说有几条在等、为什么；`shifu tell` 等了 20 秒还没送进去时，也把原因告诉发送方（原因只记在最前的一条上，排在后面的消息报告的是那一条的原因）。侧栏里收起的多对话任务、置顶的角色和 Bot 那一行汇总它名下对话的排队消息。
- 状态依次是 排队 → 正在送 → 已写入 → 已收到。「已收到」以 Agent 自己的会话记录或 UserPromptSubmit 事件里出现这句话为准，不以「按键发出去了」为准。
- 会话换了（ID 或窗格对不上）、过了期限或出现停止文件，就取消，不会送进别的会话。送到一半被打断的记成「不确定」，不自动重发，免得同一句话进去两次。

## 对话之间问答（ask / reply / read）

「在等你」里的待签收任务默认隐藏。下文的签字列表和刷新只在「外观」勾选「在侧栏显示待签收任务」时启用。这个偏好保存在本机（`shifu.showSignoffs`）。勾选后读取 `signoffs_awaiting`，取消勾选立即清空这些行，跳过后续读取并忽略之前发出的读取结果。签字记录、审批和提问不受影响。

`shifu ask <对话> <问题>` 在 `asks/<编号>.json` 记下谁问的、等待的进程号，再把问题送过去：Claude、Codex 对话经排队消息；其他 Agent（Antigravity、Kimi 等）排队消息不支持，等它停下后直接贴进它的窗格，和 `shifu tell` 一样。问题里带着 `shifu reply <编号> <答复>` 的用法。`shifu reply` 写 `asks/<编号>.reply`（只能写一次）：提问进程还在等，就由它把答复作为命令结果交回；已经不等了，就把答复连同原问题排队送进提问的对话。提问的对话不是 Claude、Codex 时不能排队：它已经停下就直接贴进它的窗格，还在干活就把答复留在 `.reply` 文件里，并告诉回答的一方文件在哪（`shifu ask` 超时时也已把这个路径告诉提问的一方）。`shifu read <对话>` 读对方窗格最近的若干行。每个 Claude、Codex 对话开工时的提示里都有这几条命令（`src/hook.rs` 的 `talk_note`），免得 Agent 用截图点击去找别的对话。逻辑在 `src/bridge.rs`。

「稍后」（决策队列第 5 步，`src/snooze.rs`、`app/src/snooze.ts`）把一个等待推迟到某个时刻：每个推迟一个文件 `snoozes/<等待编号>.json`（对话名、等待编号、到期的 Unix 秒、设下的时刻），记在 Shifu 目录里而不是窗口的本地存储，所以 App、`shifu status`、`shifu jump` 和手机看到的是同一个。推迟只认它的等待编号：只要对话现在还在这个等待里、时间没到，「在等你」、Dock 角标和 ⌘J 都不算它，`shifu jump` 跳过它，`shifu status` 把它列在「稍后再说」组（JSON 里 `status` 不变，多一个 `snoozed_until`）；同一个对话有了新的等待就换了编号，马上显示，也就是新的等待结束推迟。等待结束或被换掉，或者时间过了两天以上（`snooze::KEEP_SECS`），这个文件就过时了，App 的监视循环每次读列表时删掉过时的（`snooze::prune`，只删 `snoozes/` 里以等待编号命名的文件；有对话记录读不了的那一轮只删时间早已过的）。时间过后文件还留着，App 的列表照样带着 `snoozed_until`：页面按自己的时钟判断是否还在推迟中，并在那一刻自己刷新；回来的等待按回来的时刻算空闲多久才睡（`memory.ts` `toSleep`），推迟着的等待既不睡也不出现在手动释放内存的提议里。在 Codex 记录里读到的提问有自己的编号，推迟一个等待不会把它们藏起来；显示这类提问的行没有「稍后」。可选的时刻只在 `app/src/snooze.ts` 定义，用 Mac 的本地时间：「1 小时后」；「今晚」是当天 18:00，离现在超过一小时才给；「明早」是第二天 09:00，凌晨 5 点前则是当天 09:00。App 的 `snooze_wait` 只接受对话现在的等待编号、到期在 48 小时之内，否则返回 `stale_wait` 或 `invalid_snooze`；「稍后」在行的操作行末尾（答复按钮和「回复…」之后；Agent 的标记和多久以前紧挨在它前面、跟它一起换行，标题独占第一行；没有「稍后」，或者放进去会让操作行多出一行、或者宽得放不下时，标记和时间留在标题旁边，所以哪一行都不因此变高；在操作行上，时间总占着它最宽写法的宽度，从「刚刚」数到「1 分钟」时，同一行的「发送」「打开」不会挪到指针下。行或操作行的大小一变就重新看一次放在哪里，`app/src/sidebar.ts` `placeMeta`），按钮和它弹出的时刻都按 `app/src/onetap.ts` 绑定按下时指针下那一行的等待；列表滚动也算列表动了，对答复按钮一律如此；唯一的例外是「稍后」：指针原本停在「稍后」上、滚动后它仍在指针下、这一行显示的还是同一个等待时，这次滚动对「稍后」和它弹出的时刻不算，对别的按钮照样算（比如点「稍后」时浏览器为显示焦点滚了几像素，紧接着选时刻不会被拒）。弹出的时刻盖在下面几行上，关上时也算列表动了；下一行写了一半的回复，它的「发送」和「取消」在盖着它们的菜单刚没了之后的一下也不接受（菜单关上，或者连同它那一行离开列表；别的变化不算，输入时这一行本身会变高变矮），所以对准时刻、却因为等待换了或整行离开而菜单先没了的一下，不会把草稿发出去或扔掉。滚动在它的事件到来时判断，指针事件先到就先判断。选时刻被拒、按「稍后」被拒或后端拒绝时，菜单收起，说明移到看得见的地方；菜单按实际画出的大小判断朝上还是朝下展开，两边都放不下就朝下展开并滚到看得见；菜单不比这一行宽，侧栏很窄、字很大时选项换行；用键盘把焦点从菜单移到别处（Tab 越过最后一个时刻）时菜单关上，焦点不会停在被它盖住的下一行按钮上。推迟着的等待被打开或摆在前面都不算看过，到时间回来时算没看过（推迟前「看过」的标记也清掉；回来时正摆在前面的，也要再过片刻才算看过）。写了一半没发的回复或「其他答复」还在时，「稍后」不执行，先发送或取消。等师傅签字的任务（最新一条签字是对话签的，`sign::awaiting_master`）在「在等你」末尾只读地列出，每个任务一行：任务名、谁签的和检查了什么（截短，悬停看全文和这个任务自己的签字命令）、多久以前、「打开」切到任务（侧栏太窄或字太大放不下时分两行：任务名和「打开」，下面是谁签的和多久以前）；最新的在前，超过 3 个只列最新 3 个，下面一个「显示全部 N 个」（在「外观」关掉这组时，标题、签字命令和「显示全部」随这些行一起不显示，再打开时又只列最新 3 个）。「在你自己的终端里签字：shifu sign --master --task 任务ID 你检查了什么」在这组上面只说一次；没有签字按钮，师傅签字仍只能本人在自己的终端里做（`sign::master_refusal`）。这些行不计入 Dock 角标，⌘J 也不跳过去；签字记录一变（`signoffs/` 里的文件），监视循环发 `signoffs-changed`，页面重读。

`shifu ask --you [--option 答案]... <问题>` 是 Agent 问本人的封闭问题（决策队列第 3 步，`src/ask_you.rs`）：在 `asks/ask-you-<编号>.json` 记下问题、选项、提问对话的会话和当时已结束的轮数，打印编号，不等答复，Agent 随即结束这一轮。提问那一轮结束时 Agent 常常不再写收尾的话（Codex 这时 Stop 送来的 `last_assistant_message` 是 null，#459）：这时 Stop hook 读这一轮问过、还没人答的问题（`ask_you::asked_this_turn`），把它当作这一轮等的内容（`waiting_for`），这个等待才过得了答复的检查（`inbox::active_reply`）；问题记下提问时已开始和已结束的轮数（`inbox::turns_started`、`turns_ended`，记在收件箱的 `.stopped` 里，开始数由对话自己的 UserPromptSubmit 加一），两者都没变才算这一轮的；之后的轮次（哪怕提问那一轮没报结束）、别的会话、晚到的旧会话 Stop、已答的问题都不算。任何种类的 Agent 都可以这样问；每个对话开工时的提示（`talk_note`）告诉它们这样问。只要提问那一轮之后没有别的轮次结束、会话没换，`shifu status` 就在它那一行显示这个问题（JSON 里是 `ask: {id, question, options}`），睡着的对话也显示；App 的对话列表也带上同一个 `ask`（`ask_you::OpenAsks`），「在等你」不给这样的一行显示「好，就这么做」「继续」这类一点即发的按钮，因为当作新提示发进去并不算回答这个问题；这样的一行算「在问你」，打开看过后仍留在列表里，显示问题本身，下面是每个选项一个按钮（最多四个）、「其他答复…」和「打开」，「去回答」打开的抽屉在终端上方也有同样一排（决策队列第 4 步，`app/src/askreply.ts`）。按钮走 App 的 `answer_ask`，即 `ask_you::answer_shown`：先核对按下时那一行显示的问题编号、会话、窗格和等待编号仍是现在的，问题还没人答，再走和 `shifu reply` 同一个 `answer`，不另存任何东西；不符就返回 `stale_wait` 或 `already_answered`，什么都不发。只有 Claude、Codex 的、没睡着的对话有按钮。本人用 `shifu reply <编号> <答复>` 回答：在 Shifu 对话里运行会被拒绝（判断方法和 `shifu sign --master` 一样）；先到先得（`<编号>.reply` 只建一次，旁边的 `<编号>.delivery` 记下送答复的那条排队消息）。答复以 `Answer to <编号>: <答复>` 经排队消息送进去，绑定问题留在屏幕上的那个等待（`inbox::enqueue_reply`，和「在等你」里直接回复用的是同一道检查）；送之前等待变了，就被取消，这时答复不算数，问题可以再答。只有 Claude、Codex 能这样安全送达，其他种类请到它自己的终端里回答。对话已被 Shifu 放去睡（#361）时，回答会先叫醒它再送。`shifu record` 里这个问题算一条「问你」，答复算一条「你回答」，送答复的那条消息不再算「告知」。提问的对话可以把还没有算数答复的问题撤回（#518）：`shifu ask --you --withdraw <编号> [原因]`，只认 `SHIFU_ID` 指着的、记录里的那个提问对话（和 `shifu ask --you` 认提问者的方法一样；还要是提问时就已经在的那个，名字在旧对话没了以后会给新对话，换了会话的同一个对话也算），别的对话、没有的编号、已经撤回或已有算数答复的都拒绝；在回答用的同一把 `<编号>.lock` 下判断，写下 `<编号>.withdrawn`（时间和原因，原因是一行、不超过 500 字、不许有终端控制字符），所以撤回和回答不会都成。撤回的问题不再算开着的（`ask_you::open_asks`），`shifu status`、「在等你」和 Stop hook 都不再把它当作在等的问题；之后 `shifu reply` 和按钮都不送答复，`shifu reply` 会说它已撤回、原因是什么；`shifu record` 和任务记录里多一条「撤回」（`withdrawn`，内容是原因，没写原因就是问题本身）。问题里不许有终端控制字符（转义序列、响铃、双向控制符），旧记录里有的在 `shifu status`、`shifu record` 里显示成 �；`shifu tell` 不送以「Answer to ask-」开头的话，免得别的对话冒充你的答复。

## 任务的终点、重点和清单

每个任务一份 Markdown：`goals/<任务 id>.md`，四个标题「终点」「重点」「清单」「记录」。「记录」是这个任务里几个对话共用的地方：别的对话需要知道的发现、决定和踩过的坑，一行一条，只追加。人在进度页看和改，Agent 直接读写同一个文件，做完一步把那一行的 `- [ ]` 改成 `- [x]`。逻辑在 `app/src-tauri/src/taskgoals.rs`，页面在 `app/src/progress.ts`。

- Agent 怎么知道这个文件：每次开工（新开、`/clear`、压缩后、恢复）SessionStart hook 都按 `tasks.json` 找到它所属的任务，把文件路径和该怎么用一起注入（`src/hook.rs` 的 `task_note`；项目经理和每日分析两个固定角色的任务不注入）；文件还只有标题时，改成请它弄清方向后起草、写完请人确认。Kimi 只在新会话的第一条提示带上。此外还有上面的排队消息：「让会话起草」只发给一个会话（先挑空闲的），「告诉这个任务的会话」发给任务里所有能收的。
- 分工：清单里一行末尾的 ` @<对话名>` 表示这一条归那个对话做。进度页展开任务卡片，点一条没做完的，选任务里的一个 Claude 或 Codex 对话，这一行就标上它的名字，那个对话收到一条排队消息；别的对话从文件里看到这条已经有人做。页面按「第几条」加「当时显示的文字」指定这一行，文件在这期间被改过就拒绝，不会标错行。对话被告知任务文件时会知道自己的名字：手头的事正好是某一条时可以自己在行末加名字认领，但不会因为一条空着就自己接。
- `goals/known.json` 记着每个任务里已经被告知的会话。第一次写下内容时，任务里现有的会话记为已知、不主动打扰；之后新加进任务的会话，在它能收消息时自动被告知一次。
- 人和 Agent 改的是同一个文件。进度页保存时带上打开编辑那一刻的内容，文件已经不是那份就不写，把现在的内容显示在编辑框下面，由人并进去后再存；Agent 打的勾和写的记录不会被整份盖掉。
- 进度页上任务排在最前：写了任务文件的每个一行（加一行重点），没写的合成一行「N 个任务还没写终点」，点开才列名字（起草靠开工时的提示和卡片上的「让会话起草」）。项目经理和每日分析两个固定角色的任务不在进度页上，只在侧栏顶上。项目目录里的 `GOALS.md` 清单、Workspace 待办表和 WorkBuddy 仍然读取，收在最下面「其他清单」一行里，点开才显示。

## 额度从哪来

| 来源 | 怎么取 |
|---|---|
| Claude | Claude 只在交给 statusLine 命令的 JSON 里给出 5 小时和 7 天用量。Shifu 把 statusLine 指向一个小脚本：先存下这份 JSON，再原样交给用户自己的 statusLine，所以 Claude 状态栏的显示不变 |
| Codex | 读本机会话记录里最新的 `rate_limits` |
| CodeBuddy | 读本机会话记录里每轮的积分和免费额度 |
| Kimi | 读取 Kimi Code 本机仍有效的登录令牌查询 `/usages`，不另存令牌；登录过期时保留上次用量，等 Kimi 更新登录后再刷新 |
| Antigravity | 通过当前登录的 `agy` CLI 读取 `/usage` JSON，按模型组显示周额度、5小时额度和重置时间 |

多久问一次（`limits.rs`，每次都要起一个 CLI 或请求）：用量栏在屏幕上时每 5 分钟；页面主动要（点「刷新」、窗口回到前台、在前台时每分钟）时最多每分钟一次；窗口被完全挡住、最小化、在别的桌面或 App 被隐藏时每 30 分钟，Kimi 除外（它的登录在 Kimi Code 停下后不久就过期，仍按 5 分钟查，一次只是一个 `curl`）（用量栏在窗口底栏里，窗口只是在别的窗口后面时仍算看得见）。用量栏重新出现时，上次查询已超过 5 分钟就马上再查；窗口在前台露出来时页面也会要一次，但同一轮已经回答了它，不会接连查两轮。窗口是否被隐藏用的是页面报给 `hidden.rs` 的同一个标志（`hidden::report`），和其他只给窗口看的轮询一致。Claude 的查询照常进行，不因状态栏文件刚写过就跳过：状态栏重画可能只是把旧额度再写一遍。
