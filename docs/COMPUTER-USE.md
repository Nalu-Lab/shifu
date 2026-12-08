# Shifu Computer Use

让 Shifu 里的 Claude Code、Codex、Kimi 等通过 `shifu computer` 查看和操作本机窗口。支持 macOS 14+，运行不依赖 Orca。首次使用需要为 **Shifu Computer Use** 授权辅助功能和屏幕录制。

## 统一使用指引

Claude Code、Codex、Kimi 等调用者可先读取同一份指南：

```bash
shifu computer guide
shifu computer guide --json
```

指南不启动辅助程序，也不需要系统权限；JSON 返回 `version` 和与纯文本相同的 `guide`。内容说明如何选窗口、使用新控件索引、执行单次动作、核对结果以及处理失败。新版本的项目经理指引包含这个入口。

Shifu 新建的 Claude、Codex 会话在首次启动时自动收到简短指南入口；Kimi 在该会话首次提交提示时收到一次。使用各家已有 hook 追加上下文，不替换系统提示、不修改项目指令或全局设置，也不向现有/恢复会话补发消息。只有已登记且类型匹配的主会话会收到入口。拿到入口并不代表模型已经执行指南或打开截图。

命令行的截图仍返回本地路径。调用 Agent 需要使用自己的看图工具打开 `result.screenshot.path`；文件存在或拿到路径均不代表模型已经看到图片。经 [MCP 服务器](#mcp-服务器)调用时，截图同时作为图片直接返回。

## MCP 服务器

`shifu computer mcp` 是同一套操作的 MCP 服务器（标准输入输出，JSON-RPC 2.0，每行一条消息），给只能用 MCP 工具、不方便跑命令行的 Agent 用。它不加新权限，也不另起辅助程序：每次工具调用都换成对应的命令行参数，走与 `shifu computer` 相同的检查、空闲门槛和本地转接进程，所以不打断本人的规则、`computer_foreground: never` 和 `background_only` 的效果与命令行一样。

注册方法（只改你自己的 Agent 配置；Shifu 不替你写全局设置）：

```bash
# Claude Code
claude mcp add shifu-computer -- shifu computer mcp
```

```toml
# Codex：~/.codex/config.toml
[mcp_servers.shifu-computer]
command = "shifu"
args = ["computer", "mcp"]
# Codex 默认不把这些环境变量传给 MCP 服务器；列出来，前台规则和设置才与命令行一致。授权只需要 SHIFU_COMPUTER_TOKEN：是谁、在哪个任务由它的启动登记决定
env_vars = ["SHIFU_HOME", "SHIFU_ID", "SHIFU_COMPUTER_TOKEN", "SHIFU_COMPUTER_HOME", "SHIFU_COMPUTER_HELPER", "SHIFU_COMPUTER_FOREGROUND", "SHIFU_COMPUTER_IDLE_SECONDS"]
tool_timeout_sec = 120   # 前台或剪贴板步骤最多等本人空闲 90 秒
```

Claude Code 把自己的环境原样传给 MCP 服务器，不用另配。

工具：`guide`、`doctor`（只读诊断）、`request_access`（为这个连接申请授权，见[先申请授权](#先申请授权)）、`capabilities`、`list_apps`、`list_windows`、`get_window_state`（即 `get-app-state`，含筛选和等待）、`get_desktop_state`、`zoom`、`click`、`set_value`、`type_text`、`paste_text`、`press_key`、`hotkey`、`scroll`、`drag`、`perform_secondary_action`。参数名是命令行选项去掉 `--`、横线换成下划线（`--window-id` 即 `window_id`），每个工具的输入结构都带英文说明。用控件索引的动作（`element_index`、`from_element_index`、`to_element_index`）必须带 `snapshot_id`，即读出这个索引的那次回复里的 `result.snapshot.id`；请求选中的窗口（按应用、`window_id` 或 `window_index`）在本会话里的最新快照已不是它时（比如同时发出的另一次读取刚刷新过），拒绝执行并返回 `observe_first`，要重新读窗口。命令行也可用 `--snapshot-id` 做同样的绑定。`restore_window` 的点击会在拉到前台前后各读一次窗口：第一次核对调用者的 `snapshot_id`，第二次核对第一次读到的快照，所以目标没变就恰好点一次，变了就拒绝。动作工具要求辅助程序在回执里如实报告接收输入的窗口、并支持快照绑定；旧辅助程序上动作一律返回 `feature_unsupported`，什么都不发送，提示更新 Shifu 后运行 `shifu computer install`，读取仍可用。这项核对放在动作自己的请求流程里，所以这种拒绝和停止开关的拒绝一样，按请求的动作种类和应用记录恰好一行。`get_desktop_state` 和 `zoom` 与同名命令相同，也要授权：桌面状态只列授权应用的窗口，默认带一张显示器截图（作为图片返回），图里只有授权应用的窗口；只要显示器和窗口清单时加 `no_screenshot: true`，`display` 选显示器（`displays[].id`，默认主显示器）。`zoom` 给 `app` 和 `window_id` 放大一个窗口，或者只给 `display`（不能同时给）放大显示器上的一块，同样只拍授权应用的窗口；区域的 `x`、`y` 可以为负（超出窗口或显示器的部分会被裁掉），图片按原生分辨率返回、不套用默认的 1568 像素上限。转接进程或辅助程序太旧、不能按授权拍整屏时，桌面状态不带截图（`screenshotStatus.code` 为 `needs_grants`），显示器 `zoom` 也返回 `needs_grants`。`zoom` 回复里的窗口不是请求的 `window_id` 时，和动作一样扣下截图只留窗口 ID。窗口读取和各动作工具都可加 `element_frames`（即 `--element-frames`）。这两个工具不改变屏幕，可以放进批量请求。安装、授权、`stop` 这类有副作用的管理命令不作为工具提供，仍由本人在命令行运行。

- 结果：文本内容是与命令行相同的 JSON。有截图时再附一张 MCP 图片（PNG 或 JPEG，base64），`result.screenshot.path` 仍是保存的文件，`result.screenshot.inline` 说明是否附上。调用者没指定截图大小（`screenshot_max_edge` 或 `screenshot_scale`）时，长边默认限制在 1568 像素；文件超过 3 MB 不附图片（`inline.reason: too_large`），只留路径。动作的目标窗口关闭、回读落到同一应用的另一个窗口时（调用者给了 `window_id` 时以它为准，否则以辅助程序报告的接收输入窗口为准；回执没写接收窗口也算），回复只按白名单保留动作回执、快照 ID、两个窗口 ID（`result.withheld`）、错误代码和结果核对状态，不带那个窗口的控件树、标题、截图或窗口清单记录。这时连接换用新的辅助程序会话（名字后加 `.r<序号>`），辅助程序在新会话下没有任何控件快照，客户端手里的控件索引都会被辅助程序拒绝（带着旧 `snapshot_id` 的动作返回 `observe_first`，要求重新读窗口），直到再读一次窗口。凡是发给了辅助程序的窗口读取或动作（`get_window_state` 和各动作工具），只要客户端没收到完整的控件树——失败、被拒绝、被取消、回复被丢弃——都同样换会话，因为辅助程序可能已经在失败前重读了窗口。`list_apps`、`list_windows` 不碰控件快照，不换会话。辅助程序太旧、不支持截图设置时，去掉这个默认值重新请求一次（原请求未发出）。
- 失败：参数不对、辅助程序报错或连不上时，返回 `isError: true` 和 JSON 错误，不会让连接断开；格式错误或超长的消息由读取线程直接回 JSON-RPC 错误，不进队列，服务器继续处理下一条。辅助程序没能启动或连不上（`relay_unavailable`）时请求一个字节都没发出，等待期间本人的输入不会被记成 agent 的操作。要占前台或剪贴板的请求在连上辅助程序之后、写出请求之前再查一次本人是否空闲（不再等待）：启动辅助程序的几秒里本人回来用电脑了，就返回 `user_active`，请求不发出。`foreground_fallback` 的那次前台读取也一样：这时改为后台读取，之后的轮询再试。
- 停止开关与操作记录：服务器收下一次工具调用时就读停止开关，这次调用发出的每个请求都带着当时的停止代数和对话（为准备请求而做的读取——能力握手、`wait_for_window` 动作之前的窗口列表——也带着，所以停止先于其他任何错误生效，即使目标应用已经退出；转接进程拒绝它们时不记录，由命令行把原请求按它的种类和应用记录一次；本人打字时的询问（`typingState`）也算这类读取，但不带停止代数，命令行在每次询问前自己读开关。转接进程在这种读取的回复里带回 `preparing: true`，表示拒绝留给命令行记录；更早的转接进程不带，说明它已经自己记录了，命令行就不再记。转接进程的协议号仍是 1：更早的 Shifu 会停掉协议号不是 1 的转接进程，连带结束辅助程序和所有会话的快照。检查授权的转接进程在 `relayInfo` 里另带 `grants: true`；没有它的转接进程不查授权，命令行会把它换掉。这些准备读取也按原请求查授权：同一个调用者，参数里是原动作的应用，辅助程序在授权范围里解析它；被授权拒绝时同样不由转接进程记录，由命令行按原请求记一次。命令行也不为此另行探测：没有转接进程在运行时，`stop` 之类的请求照旧不会启动它）；排队等待期间本人按了 Stop，即使随后又 Resume，这次调用也作废。停止期间会动窗口的请求直接返回 `computer_stopped` 并记录，不发给辅助程序。截图只有在带着它的回复真正写出并刷新给客户端之后（保存成功、未被扣下、未被取消、没超输出上限）才确认给中继，记录里才保留。坐标点击、滚动、拖拽可带 `capture_id`（`get_window_state`、动作回读或 `zoom` 的截图里的 `result.screenshot.captureId`），与命令行的 `--capture-id` 相同。
- 会话：每个 MCP 连接用自己的操作上下文，即使在同一个对话里：设置了 `SHIFU_ID`（Shifu 启动的对话）时是 `<SHIFU_ID>.mcp-<进程号>-<随机数>`，开头仍看得出是哪个对话；否则是 `mcp-<进程号>-<随机数>`，从不落到命令行的 `default`。两个连接读同一个窗口也不会混用对方的控件索引，MCP 连接和同一对话的命令行调用也各用各的。工具不接受 `session` 参数。
- 一个连接按顺序处理工具调用；某次调用在等本人空闲时，后面的调用排队，`ping` 照常立即回复。回复由单独的线程写出，客户端暂时不读输出也不妨碍取消和断开生效；积压未写出的回复超过 64 MB 时，服务器不再回复任何消息（ping 也不回），并结束连接（进程退出），客户端读到的是已写出的回复和输出结束。客户端取消（`notifications/cancelled`）的请求不再给辅助程序发任何东西，也不回复；在等本人空闲的会立刻停下。客户端断开（标准输入关闭）后，正在等的和排队的调用都不再发给辅助程序，排队的 `doctor` 也不再启动权限探测。已经发出的动作不会撤回。
- 一个批量请求收集的回复超过输出上限时，超出的那条回复被丢弃（并换会话），其余成员不再执行，各自返回 -32000。
- 只在协商为 2025-03-26 版协议时接受批量消息（一个数组），回复按顺序放在一个数组里；之后的版本取消了批量，整组拒绝。批量里只能调用不改变屏幕的工具（`guide`、`doctor`、`capabilities`、`list_apps`、`list_windows`、`get_window_state`），且 `get_window_state` 不能带 `restore_window`、`keep_foreground` 或 `foreground_fallback`；不符合的批量在执行前整组返回 -32600，这些调用要一条一条发。排队等待的消息超过 64 条时，多出的请求直接返回 -32000（服务器忙），不再积压。
- `guide` 工具返回的指南把截图说明改成了 MCP 的情形：图片随结果返回，没附上时才需要自己打开路径。

## 安装与权限

下载版：发布版 Shifu.app 带着辅助程序（`Contents/Resources/helpers/`）。在「准备情况…」里点电脑操作的「设置」，或第一次运行任何 `shifu computer` 命令（`shifu computer install` 只做这一步），都会把它校验签名后放到 `~/Applications/Shifu Computer Use.app`；已装的不动。之后运行 `shifu computer permissions`（或「准备情况」里的「授权」），由本人在系统设置里授权。

从源码装，在仓库根目录运行：

```bash
bash scripts/local-signing.sh create   # 只需一次：建一个本机固定签名身份
cargo install --path . --locked --force
bash scripts/install-computer.sh
shifu computer doctor
shifu computer permissions
```

构建脚本按顺序选签名身份：`SHIFU_SIGNING_IDENTITY`；钥匙串里的「Shifu Local Signing」（`scripts/local-signing.sh create` 建，只在这台 Mac 上用）；最后才是项目配置里的临时签名 `-`。公开下载包由发布流程用 Apple 开发者证书（Developer ID）签名并经 Apple 公证（证书和公证密钥存在 GitHub 的加密变量里，见 docs/RELEASING.md），各版签名相同，升级不用重新授权；0.4.1 到 0.4.6 用的是 Shifu 自己的「Shifu Release Signing」证书，从那里第一次升级上来要重新授权一次。临时签名每次构建都不一样，macOS 会把重建后的程序当成新程序，之前给的辅助功能和屏幕录制随之失效；用固定身份后，系统按证书认人，重建不再丢权限。桌面应用的 `npm run build:desktop` 也按同样的方式选 `APPLE_SIGNING_IDENTITY`。保持 bundle ID `dev.longado.shifu.computer-use` 和签名身份稳定。发布版的 Shifu.app 里带一份同版本组件（`Contents/Resources/helpers/`）；App 在应用内更新后第一次打开时，若 `~/Applications/Shifu Computer Use.app` 和它不同且签名要求相同，会先 `shifu computer stop` 再替换，上一份留在 `~/.shifu/computer/backups/app-update-*`；签名不同的（自己编的）不动；唯一的例外是从旧的「Shifu Release Signing」组件换成本版 App 同一 Apple 开发者团队签名的组件，换完 App 会提示一次重新授权。

辅助程序通过 LaunchServices（`open -n`）启动，自己就是负责权限的应用，所以系统检查的是你在设置里打开的 **Shifu Computer Use**，不是启动它的终端或 Shifu 主程序。它的上级进程因此是 launchd，转接进程用 `--owner-pid` 告诉它谁能连进来，再加上一次性的私有令牌。系统授权由本人操作，不代点；不要重置或借用 Orca 的授权。已安装的 Shifu 桌面界面不需要重启。

安装脚本校验签名、停止旧的 Computer Use 转接进程并备份已有辅助程序后替换，不结束 Agent 会话。`doctor` 检查辅助程序是否安装、签名是否有效，以及辅助功能/屏幕录制的实际状态；不会打开授权框或请求权限。缺失时返回安装命令，缺权限时给出下一步。

授权对象是诊断 JSON 中 `application` 指定的 **Shifu Computer Use.app**，不是 Shifu 主程序。若已经勾选但读取仍被拒绝，请由本人核对是否为旧副本，必要时在辅助功能列表用“＋”重新添加当前路径；不要由 Agent 修改权限数据库或代点授权。

网页 DOM、元素引用和标签页已有独立的 [`shifu browser`](BROWSER-USE.md) 入口；先读 `shifu browser guide`。浏览器内容优先用 DOM 通道，系统控件和原生弹窗仍用本工具。

## 先申请授权

**这一版起，没有授权的 Agent 什么也看不到、什么也做不了**（以前任何调用者都能直接操作）。电脑操作按任务授权：Agent 先申请，本人在 Shifu 桌面应用里批准，之后 Agent 只能读取和操作批准的应用，到期或被收回就停。

授权绑定的是**启动令牌**，不是对话名：Shifu 每次启动（或重启、恢复）一个对话的 Agent 进程，都在它的环境里放一个新的随机 `SHIFU_COMPUTER_TOKEN`。令牌不经过 tmux：Shifu 把它写进 `<SHIFU_HOME>/launch-tokens/` 里一个只有本人可读的一次性文件，窗格里先运行的 `shifu _with-token <编号>`（命令里只有文件的随机编号，不是路径；文件必须在这个私有目录里、属于本人、权限 0600、不是链接，否则拒绝启动，什么也不删）读出后立即删掉文件，再把令牌放进环境启动 Agent。所以只有这个 Agent 和它启动的进程有令牌：tmux 的全局和会话环境、同一会话里的其他窗格和窗口、命令行参数、日志、tmux 标题、`shifu status` 里都没有；申请和授权里只有它的 SHA-256。CLI 每次调用都带上环境里的令牌，转接进程算出哈希去找授权。所以另一个进程即使设了同样的 `SHIFU_ID` 或 `--session`，没有这个令牌也只得到 `grant_required`。这一版之前启动的对话还没有令牌，下次启动或恢复时拿到。对话自己运行的命令（它的子进程）带着它的令牌；对话里起的 Shifu tmux 服务不带（也不带 `SHIFU_ID`），所以工作台的 `home` 终端和之后开的窗口都没有，每个新 Agent 拿到自己的新令牌（每条启动路径都有私有 tmux 服务上的测试）。转接进程也不保留任何对话的令牌。是谁在申请也由令牌决定：Shifu 启动 Agent 时，把令牌的 SHA-256 连同它启动的 Shifu 目录、对话名、启动时的标题登记在 `~/.shifu/computer/launches/<哈希>.json`（0600，在锁里写；对话重启或关闭时删除，7 天后作废）。申请卡片上的对话和标题、授权所属的任务，以及之后每次检查用的任务，都按这条登记从那个 Shifu 目录里查，不看 `SHIFU_ID`、`--session` 或命令当时选用的目录。所以装了桌面应用后，工作台（`~/.shifu`）的 Agent 运行 `shifu computer` 时设置读的是 `~/.shifu/app`，授权和任务却仍是工作台里的；两个目录里同名的对话各是各的卡片，桌面应用里不是它自己目录的卡片会标出 Shifu 目录。没有登记的令牌（对话启动超过 7 天、已重启或关闭）申请和检查都返回 `grant_required`（`nextStep: stop`），由本人恢复或重启对话后再申请。任务在发出前（等你空闲或停止打字之后）由转接进程再查一次：这期间对话移到了别的任务，动作不发出（`grant_scope`），任务列表读不出来则是 `task_unknown`。

Agent 要做的：

```bash
# 1. 申请：要操作哪些应用（bundle ID）、为什么、要不要占用前台、多久（默认 2h，最长 24h）。
shifu computer request --app com.apple.TextEdit,com.apple.finder --reason "把报告另存为 PDF" --for 1h
# 不知道 bundle ID 时：osascript -e 'id of app "TextEdit"'
# 2. 告诉本人在等批准，然后等待。批准前每个请求都返回 grant_required（nextStep: wait_for_approval）。
# 3. 批准后照常运行命令。做完可以交还：
shifu computer revoke
```

本人看到的：桌面应用菜单「电脑操作…」上出现待批准的标记，面板里每个申请是一张卡片，写着哪个对话（和任务）、要哪些应用、要不要前台、多久、理由；点「批准」或「拒绝」。批准只能在桌面应用里做：没有命令能批准，Agent 也点不到 Shifu 自己的窗口。停止（Stop）期间不能批准，先恢复。

规则：

- 没有有效授权时，只有 `guide`、`capabilities`、`doctor`、`stop-all`、`resume`、`request`、`revoke`（以及结束转接进程的 `stop`）可用；`list-apps`、`list-windows`、`get-app-state`、`get-desktop-state`、`zoom` 和所有动作都返回 `grant_required`，请求在本进程里就被拒绝，不启动转接进程或辅助程序。
- 没有启动令牌的进程（不是 Shifu 启动的，或这一版之前启动、还没重启的对话）申请时返回 `grant_needs_launch_token`，什么也不申请：由 Shifu 启动或重启这个 Agent，或者改用 MCP 服务器（见下）。
- 授权只覆盖申请的应用（按辅助程序解析出的 bundle ID 判断，`--app` 写应用名或 `pid:` 也一样）：别的应用返回 `grant_scope`，`list-apps` 和 `get-desktop-state` 里也看不到。占用前台的请求（`--restore-window`、`--foreground-fallback`、`--keep-foreground`、`paste-text`）需要申请时加了 `--foreground`，否则也是 `grant_scope`，且不会先等本人空闲。
- 到期返回 `grant_expired`；本人撤销或按停止返回 `grant_revoked`（`nextStep: stop`）：停下告诉本人，只有本人希望继续时才重新申请。转接进程在每一步交给辅助程序之前都重新检查授权，所以等本人空闲期间授权到期或被收回，请求也不会执行。
- 再次申请不会扩大已有授权：它是一张新卡片，批准后替换同一个令牌原来的授权；等待期间原来的授权照常可用。同一个令牌还没批的上一张申请会被新的替换（撤回）；别的进程的申请和授权不受影响，即使名字相同。
- 剪贴板也算前台：`paste-text` 和发给应用的复制、剪切、粘贴快捷键（Cmd+C、Cmd+X、Cmd+V，修饰键写法和先后顺序不限）都要申请时带 `--foreground`，否则返回 `grant_scope`。空闲门槛用同一个判断：这些快捷键和 `paste-text` 一样要等本人空闲，`computer_foreground: never` 时直接拒绝（`foreground_disabled`），都不会发给辅助程序。
- 看不出对话在哪个任务里（任务列表读不了，或同时在两个任务里）时不会发出申请，稍后再试；已有授权的请求这时返回 `task_unknown`，在交给辅助程序之前就被拒绝，不会当作「不在任何任务里」。另一个 Shifu 目录里的对话，卡片上会标出「另一个 Shifu 目录」和它的标记，名字相同也分得开。
- 授权按任务：批准时对话在哪个任务里，授权就只在那个任务里有效；对话被移到别的任务（或批准时不在任务里、后来加入了任务）后返回 `grant_scope`，要为新任务重新申请。
- 经 MCP（`shifu computer mcp`）调用时一样（`get_desktop_state`、`zoom` 也是，显示器画面只含授权应用的窗口）：每次工具调用带上这个连接的令牌，没有授权的连接不会启动转接进程和辅助程序。由 Shifu 启动的客户端用对话的启动令牌（和同一个对话的命令行共用授权）；没有启动令牌时，MCP 服务器在连接开始时自己在内存里生成一个，只在这个连接存活期间使用；它没有启动登记，卡片上写「不是 Shifu 启动的 MCP 客户端」，批准后的授权不限任务。用 `request_access` 工具（`app`、`reason`，可选 `foreground`、`for`）为这个令牌申请；本人批准后，同一个连接就能读取和操作。连接断开后令牌随之消失，下次连接要重新申请。
- 授权范围外的应用：用 pid 或名字指向它，和它根本没在运行，得到的都是同一个 `grant_scope`，不会透露它在不在运行。
- `shifu computer revoke --conversation <名字>` 或 `--all` 收回别人的授权，任何人都可以（只会收紧）；不加选项收回自己这个令牌的。

文件都在固定位置 `~/.shifu/computer/`（同 `control.json`）：

- 没有令牌文件：令牌只在 Agent 进程的环境里。卡片上的对话名来自 `SHIFU_ID`，没有时用 `--session`（MCP 连接用它的会话名）；`SHIFU_HOME` 不是默认的 `~/.shifu` 时名字后加 `@<目录标记>`，卡片上分得开。名字只用来显示和按名字撤销，不能用来拿授权。
- `grant-requests/<id>.json`：`{"v":1,"id","caller","conversation","task","tokenSha256","apps","foreground","durationSeconds","reason","createdAt"}`。一天没人处理的申请会被删掉。
- `grants/<令牌哈希前 32 位>.json`：`{"v":1,"caller","conversation","task","tokenSha256","apps","foreground","expiresAt","approvedAt","revokedAt","generation"}`，只由桌面应用的批准写入。`generation` 是批准时（持有 `control.lock`）的 `stopGeneration`；只有它等于当前值、没有 `revokedAt`、没有到期时授权才有效，所以每次停止都会让之前的所有授权作废，即使标记 `revokedAt` 中途被打断。

这只防 Agent 出错，不防同一用户下有意作恶的程序：它能读别的进程的环境（`ps -E`），也能直接写授权文件。启动令牌在 Agent 启动前的一瞬间存在一次性文件里（0600，目录 0700）；启动失败时由 Shifu 删掉。

## 看窗口、操作、回读

优先用应用已有的 API/CLI。必须操作界面时，先列应用和窗口，选定目标，再使用刚返回的控件索引：

```bash
shifu computer capabilities --json
shifu computer list-apps --json
shifu computer list-windows --app com.apple.TextEdit --json
shifu computer get-app-state --app com.apple.TextEdit --window-id 123 --json
# N 来自刚读到的 treeText，不是控件总数。
shifu computer click --app com.apple.TextEdit --window-id 123 --element-index N --json
shifu computer set-value --app com.apple.TextEdit --element-index N --value '文字' --json
shifu computer type-text --app com.apple.TextEdit --window-id 123 --element-index N --text '文字' --json
```

其余操作见 `shifu computer help`，包括输入/粘贴、单键/快捷键、滚动（`--pages`）、拖动，以及控件提供的次级动作。坐标是所选窗口的局部坐标。截图上的横纵像素分别除以返回的 `scaleX` 和 `scaleY` 后再用于操作，旧字段 `scale` 仍报告横向比例。文字可用 `--text-stdin` / `--value-stdin` 从标准输入传入，避免进入命令历史。

`type-text --element-index N` 直接写入刚观察到的文字控件，替换该控件的选区，无选区信息时在末尾追加。动作回执包含 `targetElementIndex` 和该控件的回读状态。`unverified` 时先重新读取，避免重复写入。控件变更、文字不可写或辅助程序版本不匹配时直接报错。带 `--snapshot-id` 时，“刚观察到的控件”取自那个快照，不论当时是按窗口 ID 还是窗口序号读的。`type-text` 省略索引时沿用焦点输入。

`list-windows` 和 `get-app-state` 都返回 `visibility`。`on_screen` 是在屏窗口，`minimized` 是最小化窗口，`app_hidden` 是随应用隐藏的窗口，`offscreen` 是其余可读的离屏窗口。离屏窗口必须能按真实窗口 ID 在辅助功能接口中匹配，某些其他桌面上的窗口因此可能缺席。列表保留在屏窗口的排序，并在末尾补离屏窗口。用 ID 可直接后台读取离屏窗口的控件。离屏截图会单独报告失败，后台合成键鼠输入要求目标窗口在屏。

截图默认 PNG。`--screenshot-format jpeg` 可减少照片类窗口的文件体积，`--screenshot-scale 0.5` 限制每个窗口点对应的像素数，`--screenshot-max-edge 800` 限制长边为 800 像素。两个上限可以并用，最小尺寸为一个像素，辅助程序不会放大原图。结果包含实际尺寸、比例和匹配格式的本地文件路径。带等待条件的命令只保存最终响应的截图。

动作回读可返回增量控件树：`snapshot.treeDiff:true` 表示 `treeText` 只列 `~` 变化行、`-` 删除行或 `No change`，并保留窗口头和焦点摘要；`baselineSnapshotId` 指向可重建的前次状态。未列出的控件及索引沿用基线。没有 `treeDiff` 时按完整树读取；`get-app-state` 始终完整，动作加 `--full-tree` 也可强制完整。出现新增、移动、结构/几何变化、截断或无可靠基线时自动回退完整树。

内部缓存始终完整。文字/文件条件和筛选前强制完整观察；不会因增量树省略文字而误判文字消失。`--match`/`--limit` 筛选结果不能作为完整基线，之后的下一动作返回完整树。等待多轮时仍只执行一次动作。

- 结果是 JSON，包含控件树、窗口、动作和验证信息。截图保存到 `~/.shifu/computer/screenshots/`，响应只返回路径，不把整张图片的 base64 塞进上下文；无需截图时加 `--no-screenshot`。
- 每次 UI 改变后读取返回的新状态再操作。索引会过期，不能猜测或沿用其他对话的索引。默认使用 `SHIFU_ID` 隔离操作上下文；在外部终端并发操作时各自指定 `--session <名字>`。
- 默认后台输入；只有后台路径不行、本人允许接管前台时才加 `--restore-window`，并受[空闲门槛](#不打断本人)约束。原生弹出选项优先 `set-value`，不把后台点击失败当作成功。
- `ok: true` 表示请求执行成功，动作是否达成要看 `action.verification` 和实际回读。`unverified`、超时、断线均不能宣称完成；先观察再决定下一步，不能盲目重试可能发送/删除的操作。
- 动作已返回、后续读取失败时，返回 `ok: false / observation_failed`，保留 `result.action` 和实际目标窗口；`result.observationError`（原生读取）或 `result.postcondition.state`（等待核对）说明失败发生在观察阶段。此时不要重复动作，先重新读取目标。
- 返回 JSON 的失败响应还包含 `result.recovery`：`nextStep` 为 `observe`、`check_permissions`、`stop`，授权问题还有 `request_grant`、`wait_for_approval`，`automaticRetry` 始终为 false。`actionReported` 仅说明是否有动作回执，为 false 时不能推断动作未发生。原始错误、快照和动作保留；恢复建议不会自行执行输入、切前台或重做动作。首次传输错误仍直接报告结果未知。
- 不自动接管授权框、提交表单、发送消息、购买或删除。调用者仍受当前任务授权约束。辅助程序保留上游对敏感系统应用（密码管理器）的拦截：不读、不操作，也不出现在显示器截图和桌面窗口列表里。

## 整个桌面、放大和截图核对

```bash
# 各显示器、前台应用、每个显示器上授权应用的在屏窗口和只含它们的显示器截图。
shifu computer get-desktop-state --json
# 读窗口时给每个控件附上它在截图里的像素框。
shifu computer get-app-state --app com.apple.TextEdit --window-id 123 --element-frames
# 把窗口里 (40,80) 起 200×60 点的一块按原生分辨率裁出来。
shifu computer zoom --app com.apple.TextEdit --window-id 123 --x 40 --y 80 --width 200 --height 60
# 按截图坐标点击，并带上那张截图的 captureId。
shifu computer click --app com.apple.TextEdit --window-id 123 --x 120 --y 96 --capture-id cap_0123456789abcdef
```

**`get-desktop-state`** 只读。返回 `displays`（`id`、`frame`、`scale`、`isMain`，以及该显示器上的普通在屏窗口 `windows`：`app`、`bundleId`、`pid`、`windowId`、`title`、`frame`，从前到后）、`frontmostApp` 和 `excludedWindowCount`。不列出选择不共享的窗口（和 `list-windows` 一样）。坐标是全局点（左上角为原点，与 `list-windows` 一致）；窗口按面积最大的那块归到一个显示器。

**显示器截图只拍授权的应用。** 整个显示器的画面会露出上面所有应用，所以只拍调用者授权里的应用：`windows`、`frontmostApp` 也只列授权应用（其余算进 `excludedWindowCount`）。`--display` 用 `displays[].id` 选显示器（默认主显示器），截图选项同窗口截图。请求没带授权范围时（旧转接进程），`screenshot` 为 null，`screenshotStatus` 为 `{"state":"skipped","code":"needs_grants","recovery":"window_capture"}`。

显示器截图只用 ScreenCaptureKit，过滤器是“只包含”式的：在截图那一刻列出在屏窗口，只留授权应用正在运行的实例的窗口，再去掉被拦截的应用（上面那份密码管理器名单，授权了也不拍）、Shifu Computer Use 自己和认不出所属应用的窗口，只拍剩下这些窗口，其余位置是空白。之后才打开的窗口不在名单里，拍不进去。被拦截的窗口也不出现在窗口列表和 `frontmostApp` 里（`excludedWindowCount` 只给个数）。ScreenCaptureKit 不可用或出错时截图被拒绝（`screenshotStatus.state: failed`，`code` 如 `capture_unavailable`），列表照常返回；不会退回 CGWindowList 等别的截图方式。没有屏幕录制权限时 `code` 为 `permission_denied`，不会弹授权框。哪些窗口可以拍由一个函数决定（`DisclosurePolicy.shownWindows`，它用 `excludes`，授权范围由 `GrantScope.captureScope` 传入）。

显示器截图上的像素换成窗口局部点：`像素x / scaleX + 显示器 frame.x - 窗口 frame.x`（纵向同理）；`screenshot.origin` 是该显示器的左上角。

**`--element-frames`**（`get-app-state` 和窗口动作的回读）在 `snapshot.elementFrames` 里给出 `{"space":"screenshot","frames":{"控件索引":[x,y,宽,高]}}`：控件在本次截图里的像素框，向外取整、裁到图内，完全在图外的控件不列。没有截图时 `space` 为 `window`，单位是窗口点。控件树文字不变；只按需返回，`--match` 等筛选后只保留显示出来的行的框。窗口点 = 像素 / `scaleX`（`scaleY`）。

**`zoom`** 用窗口局部点指定区域（`--x`、`--y` 可以为负，超出窗口的部分裁掉），用 ScreenCaptureKit 只拍这一个窗口（盖在上面的其他窗口不会进图，失败时不换别的方式），返回该区域在原生分辨率下的裁图，保存路径同普通截图；`screenshot.region` 是实际裁取的区域（窗口点），图上像素换回窗口点为 `region.x + 像素x / scaleX`。只能放大在屏窗口；`--screenshot-format` 可选，不接受缩放参数。裁图不会被缩小：按原生分辨率超过 8 MB 时拒绝（`invalid_argument`），请缩小区域。`zoom --display <displays[].id> --x --y --width --height`（显示器局部点，不带 `--app`）放大显示器上的一块，和显示器截图一样只拍授权应用的窗口；没有授权范围时返回 `needs_grants`（`error.recovery` 与 `result.recovery.nextStep` 都是 `window_capture`）。

**截图核对（captureId）：** 每张截图（窗口截图、zoom，以及显示器截图）都有 `screenshot.captureId`。显示器截图和显示器区域的 zoom 只用来看：画面上某一点是哪个窗口的像素，不能说明动作点到的是哪个窗口（前面窗口的像素可能盖在动作指定的后面窗口上），所以用它们的 ID 做任何输入动作都返回 `display_capture_not_actionable`，什么也不发送；先观察目标窗口（`get-app-state`，或带窗口 ID 的 `zoom`），用那张截图的 ID。60 秒从截图前读取窗口叠放顺序的那一刻算起。读不到叠放顺序，或叠放顺序里窗口的位置和截图时的不一致时，画面照常返回，但 `captureId` 为 `null`：这张图不能用来做带核对的坐标动作，要先重新观察（`get-app-state` 或 `zoom`），拿到有 ID 的截图再操作。坐标 `click`、`scroll`、`drag` 可以加 `--capture-id`，建议都加：

- 该 ID 必须是本操作上下文（`--session`/`SHIFU_ID`）拍的、60 秒内、还没用过；一个 ID 只能用一次，检查时即作废。
- 动作只能指向那张截图拍到的东西：窗口截图和 zoom 只认拍到的那个窗口，目标点必须落在拍到的范围里（整个窗口或 zoom 区域，显示器截图则是该显示器）。
- 发送前，辅助程序按窗口服务器的真实叠放顺序（`CGWindowListCopyWindowInfo` 在屏列表，从前到后）比对：目标窗口仍是同一个窗口、位置大小不变（容差 2 点），目标点仍落在它现在的范围里，并且目标点上没有截图时不在那里的窗口（表单、对话框、弹层等）。这里比的是真实窗口，不是截图：被排除、截图里看不到的应用窗口挡住目标点同样算变化。读不到叠放顺序时一律拒绝。
- `--capture-id` 不和 `--restore-window` 同用（`invalid_argument`，ID 不会被用掉）：带核对的坐标动作只在后台执行。要在前台操作，先把窗口拿到前台，再重新观察，然后操作。
- 点击在每次按下前、滚动在滚轮事件前的一刻再核对一次（后台 WebKit 点击在窗口成为关键窗口之后；前台在指针移过去之后）：切换焦点或移动指针本身弹出表单、窗口挪了位置时不按下。双击、三击中途不符时，剩下的不发送，返回 `stale_capture` 和 `error.effect: "unknown"`（已经按下的那几下效果未知）。
- 截图里的应用已退出、窗口已关闭（核对前后都算，包括核对通过之后、后台点击找按下目标的那一刻）时同样返回 `stale_capture`（ID 已用掉）。60 秒的期限一直核对到发送前的最后一刻：读控件树慢到超过期限时也返回 `stale_capture`。
- 不符时什么也不发送，返回 `stale_capture`，`result.recovery.nextStep` 为 `observe`：重新观察，拿新截图和新 ID；不要去掉 `--capture-id` 重试。
- 拖拽在按下前核对起点和终点（后台拖拽在窗口成为关键窗口之后、按下前的一刻再核一次，不符就不按下，返回 `stale_capture`），在最后一段移动前和松开前再核对终点。最后一段前终点不符时停止移动、在当前位置松开；最后一段移动本身让终点变了（弹出放置目标或表单）时，仍在终点原地松开（按键不能一直按着）。这些核对都在后台投递时进行（带 `--capture-id` 的拖拽和按控件索引的拖拽都只在后台执行）。按控件索引的拖拽一律按像素派发，所以加了 `--restore-window` 时在拿到前台之前就拒绝，返回 `pixel_fallback_needs_background`（`result.recovery.nextStep` 为 `use_background`），什么也不发送：去掉 `--restore-window` 重试，就按上面的核对在后台执行。最后一段前停下和最后一段之后终点变了这两种都返回 `stale_capture` 和 `error.effect: "unknown"`：拖拽已部分或全部生效（滑块会随移动生效，松开也可能放下东西），不会拖回原处；先观察，不要重做。
- 按控件索引点击、滚动或拖拽时，若控件没有对应的辅助功能动作、要改在它的中心按像素派发，也做同样的核对，对照的是调用方最近一次实际收到的该窗口读取（动作前辅助程序自己的刷新不算，被拒绝的动作也不会把新画面当成已看过）：窗口变了、中心点落在那次读取的窗口范围外，或中心点上多了新窗口，就返回 `stale_capture`，不发送。这项核对在辅助程序 1.1.0 起才有；CLI 不为它单独查版本（否则旧辅助程序上所有按索引的点击都会被拒绝），旧辅助程序仍照旧按像素派发。
- 不带 `--capture-id` 的坐标动作和以前一样。旧辅助程序不认识这些请求或参数时，CLI 先查能力，返回 `feature_unsupported`，目标请求不发送。

## 筛选、等待和结果核对

```bash
# 只显示包含“保存”的前五个控件，原控件索引不变。
shifu computer get-app-state --app com.apple.TextEdit --match 保存 --limit 5 --no-screenshot
# 只要某几类控件；类型看控件行开头的词，标签里碰巧出现同一个词不算。
shifu computer get-app-state --app com.apple.TextEdit --role 'button,text field' --no-screenshot
# 只读 12 号控件和它下面的内容；再加 --ancestors 给每个命中项带上所在的上级。
shifu computer get-app-state --app com.apple.TextEdit --within 12 --role button --ancestors --no-screenshot
# 等待真实正文；只在允许暂时切换前台时加 foreground-fallback。
shifu computer get-app-state --app com.apple.Safari --wait-for 'text We provide a web service' --timeout-ms 5000 --foreground-fallback --match 'We provide'
# 等待当前窗口中的“正在保存”消失；也可与 --wait-for 一起要求结果出现。
shifu computer get-app-state --app com.apple.TextEdit --wait-for-gone 正在保存 --timeout-ms 5000 --no-screenshot
# 等原窗口里的保存按钮可用；从控件行选能唯一识别它的文字。
shifu computer get-app-state --app com.apple.TextEdit --window-id 123 --wait-for-enabled 'button Save' --no-screenshot
# 单次操作后核对同一进程里新出现的窗口。
shifu computer click --app com.apple.TextEdit --window-id 123 --element-index N --wait-for-window 'Save' --no-screenshot
# 操作后核对新路径出现、旧路径消失。路径必须是绝对路径。
shifu computer press-key --app com.apple.finder --window-id 123 --key Return --expect-path /tmp/after.txt --expect-missing-path /tmp/before.txt --timeout-ms 3000
```

`--match` 不区分大小写；`--wait-for`、`--wait-for-gone` 是控件行中区分大小写的文字片段，不匹配窗口标题或末尾的焦点摘要。可用 `heading ...`、`text ...` 等更具体的片段等待正文。消失条件要求控件树非空且未截断；它只证明当前可读控件里没有该文字，后台缺正文时应同时等待明确的结果文字，不能据此推断保存或业务完成。筛选在等待判断之后进行，返回 `snapshot.view` 的匹配/显示/省略数量；`elementCount` 仍是完整窗口数量，原生树自身的截断信息另行保留。

等待默认 5 秒，可用 `--timeout-ms` 设为 0–30000 毫秒。只重复观察，不重做点击、输入等动作；窗口出现后固定其 ID，按序号操作后的回读也固定到实际接收动作的窗口，防止窗口重排后读错。原生读取本身也需要时间，因此总耗时可能超过等待预算。权限和传输错误立即返回。`--foreground-fallback` 仅用于带条件的 `get-app-state`，在等待预算过半后、本人已空闲时尝试一次前台读取，并恢复原前台应用和鼠标位置；本人在用时跳过并在 `postcondition.foregroundFallbackSkipped` 记 `user_active`；未达到条件时继续后台观察到预算结束，不再切前台。原焦点窗口可读取时也恢复该窗口，不会恢复页面内部的选择或滚动位置，不用于自动重试动作。

动作的 `verification.scope: element` 仅表示控件层面的核对；`taskCompletion: not_checked` 不宣称业务任务完成。显式提供的条件另记在 `result.postcondition`，超时令 `ok: false`，但保留原动作回执。文件条件只核对路径存在性，不证明内容、保存成功或变化由本次动作造成。

显式指定 `--window-id` 或 `--window-index` 时，文字条件只核对实际接收动作的窗口。该窗口关闭后若只能读取其他窗口，则报 `observation_failed`。未显式指定窗口的文字条件沿用按应用观察的范围。`--wait-for-enabled` 根据匹配控件的辅助功能可用状态判断，返回匹配的窗口 ID 与控件索引。

`--wait-for-window` 用区分大小写的标题片段匹配同一应用的窗口。用于读取时等待任一匹配窗口。用于动作时先记录该进程已列出的窗口 ID，再要求出现一个匹配的新 ID，返回命中的窗口和可见状态。文件与窗口条件可在原窗口关闭后独立核对。组合条件要全部满足。动作前窗口顺序发生变化时，使用旧序号的动作会要求重新读取和选择目标。

## 弹出的输入窗口与多窗口操作

Finder 等应用可能把临时编辑框作为独立的小窗口暴露，而不把它放在原窗口的控件树里。现在这些焦点输入窗口会被列出；`snapshot.focusedInputWindowId` 给出其 ID。未指定窗口时，`get-app-state` 优先读取这个输入窗口；指定了 ID 或索引时仍只读指定目标。

需要验证界面改名时：先选中测试文件并按 Return 进入编辑，读取当前输入窗口及控件索引，向该控件 `set-value`，最后向**输入窗口**发送 Return，并用 `--expect-path` / `--expect-missing-path` 核对文件结果。不要把列表中的文件名控件赋值当作提交。仅需处理文件时，仍优先用现有文件接口。

`--restore-window` 会激活指定的窗口，结束后交还原前台、窗口和鼠标位置（见[不打断本人](#不打断本人)）；窗口索引在激活前解析，避免窗口顺序变化后选错。已有焦点的输入框不会被重复打开应用的动作打断。输入框提交后即使关闭，动作回执的 `action.targetWindowId` 仍记录实际接收操作的窗口；返回的 `snapshot.window.id` 可以是操作后的主窗口。

**目前限制：** Safari 后台有时只返回工具栏；需要正文时显式等待正文，必要时使用前台读取回退。原生通道不保证所有应用的自定义控件可操作；DOM 控制由独立的 `shifu browser` 提供，使用 Chrome/Playwright。

回读的 `snapshot.foreground` 包含 `state`（`target_app`、`other_app`、`unknown`）、`targetAppPid` 和可空的 `frontmostAppPid`，只描述该次回读采样时的前台状态；前台回退读取结束后仍会恢复原应用。前台按键派发前同时检查目标窗口焦点和目标应用是否在前台，读取不到或不匹配时拒绝派发。它不能阻止按键之后用户或其他应用切换前台。Finder 临时改名框可能随这种切换消失，此时应先观察、重新选择目标，不自动重发 Return 或继续向旧输入框赋值。

## 文件选择和上传

默认后台操作仍可能触发应用自己的弹窗；可用 `SHIFU_COMPUTER_FOREGROUND=never` 禁止前台，但没有浏览器上传接口。

原生选择框及其“前往文件夹”路径框可作为独立 sheet 暴露。按 `list-windows` 返回的真实窗口 ID 读取、操作；即使小面板位于大网页范围内，也不会用网页树冒充它。Firefox 只在焦点接口暴露、未列入普通窗口数组的面板也会参与匹配。明确身份不符、无法唯一匹配时拒绝，不按包含面积猜窗口。

`--restore-window` 复用同一组面板候选；显式目标找不到时不改选父窗口。共享桌面仍可能被其他应用切走，焦点检查失败时先观察文件框及路径框，不能去掉保护或把后台快捷键回执当成成功。实际 Firefox 流程中后台快捷键曾未生效，前台发键后也须重新列窗口确认路径框出现。

标准 macOS 流程：

1. 核对要上传的本地文件及站点；打开选择框后重新列窗口。若按钮只返回 `suspected_noop`，先观察窗口及附件状态；必要时从新截图确认位置，在允许前台操作的范围内切换输入方式，不重复盲点。
2. 对选择框发送 `hotkey --key CmdOrCtrl+Shift+G --restore-window --keep-foreground`，发现新路径 sheet 后读取聚焦文本框，用 `set-value --value-stdin` 输入完整绝对路径，并核对值。
3. 向路径 sheet 发送一次 Return。等待它关闭，重读原选择框；确认目标文件名在唯一选中的文件行里，Open 可用，再对该按钮执行一次点击。
4. 回到网页核对实际附件名称、大小及上传完成/错误状态；自动解析后仍核姓名、邮箱、任职、学历及日期。原生选文件、网页上传、最终提交是不同结果，不能只凭窗口关闭或拿到回执宣称上传成功。

可复跑的本地流程：编译 `FilePickerFixture.swift`，设置较短的隔离 `SHIFU_COMPUTER_HOME`（例如独立的 `/tmp/shifu-picker-test`，避免 Unix socket 路径长度限制）后运行 `verify-file-picker.py NEW_OUTPUT COMPILED_FIXTURE`。它只选择自己创建的中文/空格路径文件，校验文件名及单次选择，再停止自己的 fixture/broker。`FilePickerFixture.html` 可在现有 Firefox 中检查浏览器附件读回，无表单或网络上传。

## 不打断本人

本人和 Agent 共用这台 Mac。打断指：换掉前台应用或键盘焦点、移动鼠标、把窗口顶到本人窗口前面或切换桌面、在前面弹出新窗口、改动剪贴板、因操作发出提示音。应用自己因后台动作弹出的对话框不算 Shifu 的输入路径，但仍可能出现。

**哪些路径会打断：**

| 路径 | 会发生什么 | 现在的处理 |
|---|---|---|
| 读取、截图、`set-value`、后台 `click`（控件动作或按窗口派发的点击）、`type-text`、`press-key`、`hotkey`、`scroll` | 不切前台、不移动鼠标、不碰剪贴板；部分路径临时借用目标应用内的窗口焦点（WebKit 网页点击、按键、拖动），目标应用可能因此执行“变为活跃”的逻辑 | 不设门槛 |
| `--restore-window` | 激活目标应用、取消最小化并提升窗口，必要时 `open -b` 重新打开应用；坐标点击、滚动、拖动在系统输入层派发，会移动真实鼠标；按键也走系统输入层 | 空闲门槛；结束后还原 |
| `--foreground-fallback` | 等待中途短暂激活目标应用读取一次 | 本人在用时跳过，结果记 `foregroundFallbackSkipped` |
| `paste-text` | 控件不能直接写入时，把文字写进系统剪贴板、发 Cmd+V、约 0.2 秒后放回原内容（剪贴板计数加 2） | 空闲门槛；标记为临时内容（`org.nspasteboard.TransientType`），剪贴板管理工具按约定不记录 |
| `permissions` | 打开 Shifu Computer Use 的授权窗口 | 只由本人运行：先由 macOS 确认本人（触控 ID 或密码；「准备情况」里的「授权」按钮也一样），在 Shifu 对话里运行会在弹出对话框之前被拒绝 |

辅助程序本身用 `open -n -g` 在后台启动，不会抢前台。

**空闲门槛：** 需要前台或剪贴板的请求（剪贴板包括 `paste-text` 和用 `press-key`、`hotkey` 发的 Cmd+C、Cmd+X、Cmd+V），只在本人已有 10 秒没用键盘鼠标时发出。读的是 macOS 记录的硬件键鼠事件（按键、修饰键、移动、按下、拖动、滚轮）；辅助程序自己的后台点击不算本人，前台点击和按键由 Shifu 记在 `<computer home>/foreground-input.json`，同样不算本人。没到 10 秒时等本人停手：默认最多等 90 秒，可用 `--idle-wait-ms` 设为 0–600000 毫秒（只给 `--timeout-ms` 时按它）；这样本人正在打字时，请求通常等到下一次停顿就执行，而不是被拒绝。等满仍不空闲才返回 `ok:false`、`error.code: user_active`，请求没有发出，`result.foregroundGate` 给出空闲秒数，`result.recovery.nextStep` 为 `use_background_or_wait`。成功的请求同样带 `result.foregroundGate`。

**本人打字时暂停：** 改变屏幕的动作（`click`、`set-value`、`type-text`、`paste-text`、`press-key`、`hotkey`、`scroll`、`drag`、`perform-secondary-action`）发出之前，CLI 先问辅助程序本人是不是正在目标应用里打字（`typingState`，只读，只解析应用：目标应用在最前面、本人最近 3 秒内有按键；同一个硬件键盘时钟，按键和修饰键；辅助程序自己在前台实际发出的按键不算本人）。是就像空闲门槛一样等：等待上限与空闲门槛相同（默认 90 秒，`--idle-wait-ms` 可改，后台动作也可用；只给 `--timeout-ms` 时按它）。本人停手 3 秒，动作才发出，只发一次，带 `result.typingPause.waitedMs`；等满仍在打字就返回 `user_active`，`result.foregroundGate.reason` 为 `typing`，`result.recovery.nextStep` 为 `wait`，动作没有发出，动作记录里记一行。需要前台或剪贴板的请求已经要等本人 10 秒完全空闲，不再另问。动作发出以后不再等待、也不会自动重发：辅助程序在请求一到时、读完目标窗口后（`--restore-window` 已经把窗口提到前面时也一样）、查完整个窗口有没有密码框之后各看一次打字时钟，本人这期间又开始打字，就直接拒绝，返回 `user_active`（`reason: typing`），`result.recovery.nextStep` 为 `observe`：动作没有发出，目标可能已经因为打字变了，请重新观察再决定；这次读到的窗口不会替换调用方手里的快照。动作记录里记一行。目标是别的应用，或者本人没在打字，动作照常立即执行；读取从不等待。`shifu computer mcp` 的动作同样如此。等待期间每问一次之前都看停止开关：调用被接受后本人按过停止（即使又恢复了），等待就此结束，返回 `computer_stopped`，动作没有发出，动作记录里按这个动作记一行；目标是受保护的应用（`app_blocked` 等）时，第一次问就结束，同样只按动作记一行。MCP 客户端取消调用时等待立即结束，动作不会发出；按 MCP 的约定，被取消的调用不会收到回复。旧辅助程序不回答这个问题，动作照常发出，也不做发出前的检查。

**还原：** 前台请求结束后（失败也一样），辅助程序把原前台应用重新激活、把它原来的聚焦窗口提回前面，并把鼠标移回原位；原状态（前台应用、聚焦窗口、鼠标位置）在最后一次核对接收窗口之前记下；只有辅助程序真正动了前台之后才还原：第一次发送事件、激活或提起窗口，或者执行辅助功能动作或写值（`--restore-window` 下即使目标本来就在前台，例如按下一个会打开浏览器的链接）。`--restore-window` 每个请求只在开头把目标拿到前台一次：之后选窗口只读不提（辅助功能暂时给不出聚焦窗口时也不再激活），读完控件树后也不再提一次。按控件索引的点击、滚动在拿到前台之前先查这个调用者最近一次读取：没有这个索引（从没读过、已清理或已过期）就返回 `element_not_found`，什么都不激活、不提起。按控件索引的点击、滚动、拖拽若要按像素派发（控件没有对应的辅助功能动作、拖拽、带修饰键或多次点击），`--restore-window` 下一律拒绝，返回 `pixel_fallback_needs_background`（`result.recovery.nextStep` 为 `use_background`）：拿到前台的那一下可能盖住读取期间本人拿到前面的窗口，所以请去掉 `--restore-window` 重试，走带叠放核对的后台路径。能用辅助功能动作（AXPress 等）完成的不受影响。按像素派发时对照的“取得该索引的那次读取”只算真正交给调用者的读取：`--wait-for` 循环里的每次读取调用者都可能看不到（失败时只收到错误），CLI 给这些请求带 `mayDiscard`，辅助程序因此清掉这个窗口的对照基准而不是换成它；等待之后要按像素派发控件索引，先重新 `get-app-state`，否则返回 `stale_capture`。前台滚动和拖拽在第一次移动指针之前就核对，不符时什么也不发送。请求在那之前就被拒绝或停止（例如截图核对或接收窗口核对不符，或本人按了停止）时什么也不还原，`app` 为 `untouched`，即使本人这期间切了应用（比如去按停止）。`result.foregroundRestore` 记录 `app`（`restored`、`unchanged`、`kept`、`failed`、`unknown`、`untouched`）和 `pointer`（`restored`、`unchanged`、`failed`）。多步前台流程（Finder 改名、文件选择框的“前往文件夹”）中间一步加 `--keep-foreground`，暂不还原前台，鼠标仍还原；最后一步不加，交还前台。旧辅助程序不会还原，CLI 发现它不支持时拒绝前台请求（`feature_unsupported`），需要重新运行 `bash scripts/install-computer.sh`。

**完全禁止前台：** 环境变量 `SHIFU_COMPUTER_FOREGROUND=never`，或 `<SHIFU_HOME>/settings.json`（桌面应用是 `~/.shifu/app/settings.json`，终端版 `~/.shifu/settings.json`）里写 `"computer_foreground": "never"`。此后上面三类请求都返回 `foreground_disabled`，前台回退读取被跳过。空闲秒数用 `SHIFU_COMPUTER_IDLE_SECONDS` 或 `"computer_idle_seconds"` 调整（0 到 86400）。环境变量优先于 settings.json；写错的值直接报错，不按默认值执行。

**还不能保证的：** 空闲判断和发出请求之间有极短的间隔，本人恰好在这时开始操作仍会被打断一次；前台请求期间（每步约 0.5 秒）目标窗口会出现在前面，还原时又切回来，本人看得到这一闪；应用自己的弹窗、提示音不受控制。

### 测量

```bash
swiftc -swift-version 6 native/computer-use-macos/Fixture.swift -o /tmp/shifu-fixture
SHIFU_COMPUTER_HELPER=/absolute/candidate/helper \
  python3 scripts/verify-quiet.py /tmp/shifu-quiet-new --cli /absolute/path/to/shifu --fixture /tmp/shifu-fixture \
  --scenarios browser-default,browser-headless,browser-show,computer-background,computer-paste,computer-foreground,computer-gate
```

`scripts/interruption-monitor.swift` 只观察、不发输入、不需要系统权限：记录应用激活通知、最前面窗口的所属进程、桌面切换、鼠标位置（每 20 毫秒）和剪贴板计数，最后报告次数、事件和是否回到初始状态。`scripts/measure_interruptions.py 新目录 -- 命令` 可单独测一条命令。`verify-quiet.py` 只操作自己启动的 Fixture 进程（按 PID）、自己提供的 localhost 页面和隔离的 `SHIFU_BROWSER_HOME`、`SHIFU_COMPUTER_HOME`；需要前台的场景只在本人已空闲 15 秒时运行，否则记为 `not_run`。

2026-11-27 在本机测得（同一 Fixture 和本地页面；“改前”为已安装的 0.4.3 CLI 和辅助程序，“改后”为本分支构建的 CLI 和候选辅助程序；每个场景跑一次，次数是监测到的事件数，不是本人主观感受）：

| 场景 | 改前 | 改后 |
|---|---|---|
| 浏览器默认 `open`、快照、点击、开标签、关闭 | 4 次（Chrome 激活并占住前台约 1.5 秒，直到关闭） | 0 |
| 同上加旧参数 `--headless` | 0 | 0 |
| 同上加 `--show`（改前无此参数） | — | 8 次：启动和开新标签时 Chrome 各抢一次前台，分别在约 0.1 秒内还回；结束时前台是原应用 |
| 后台读取、两种点击、`set-value`、`type-text`、`press-key`、`scroll` | 0 | 0（鼠标未移动） |
| `paste-text` 到不可直接写入的控件 | 剪贴板 2 次，不检查本人是否在用 | 剪贴板 2 次（本人已空闲时），并加临时标记 |
| 三步前台（控件点击、坐标点击、按键，均 `--restore-window`）加一次前台回退读取 | 3 次，结束时前台仍是 Fixture，鼠标停在点击处 | 18 次：每步切过去再切回来；结束时前台和鼠标都回到原处 |
| 本人“在用”（空闲秒数设为一天）或禁止前台 | — | 0：`user_active`、`foreground_disabled`，回退读取被跳过 |

改后的前台场景事件更多，是因为每一步都把前台交还；改前少，是因为前台被拿走后一直没有还。

## 停止、记录和不让 Agent 碰的窗口

**一键停止：** `shifu computer stop-all` 让所有 Agent 立刻停手：此后改变屏幕的请求（`click`、`set-value`、`type-text`、`paste-text`、`press-key`、`hotkey`、`scroll`、`drag`、`perform-secondary-action`）和占用前台的读取（`--restore-window`、`--foreground-fallback`、`--keep-foreground`）都返回 `ok:false`、`error.code: computer_stopped`，`result.recovery.nextStep` 为 `stop`。停止同时收回所有授权，之后读取也返回 `grant_revoked`，恢复后每个任务要重新申请。任何人都能停（不需要令牌或安装辅助程序），桌面应用写同一个文件也能停。停止期间 `shifu computer permissions` 也被拒绝。恢复只由本人：桌面应用里的恢复按钮，或本人在自己的终端运行 `shifu computer resume`，由 macOS 用触控 ID 或密码确认本人；在 Shifu 对话（或它留下的子进程）里运行会在弹出任何对话框之前被拒绝。原来的 `shifu computer stop` 不变，只是结束转接进程。

开关是 `control.json`：`{"v":1,"stopped":false,"stoppedAt":null,"stopGeneration":0,"overlay":false}`。它和动作记录固定放在系统给出的用户目录下的 `~/.shifu/computer/`（不跟 `$HOME`，也不跟 `SHIFU_COMPUTER_HOME`），所以每个转接进程看到同一个开关、写同一份记录；只有测试构建会换位置（单元测试用临时目录；调试构建另认 `SHIFU_COMPUTER_TEST_FIXED_HOME`，供集成测试和验证脚本使用，发布版忽略它）。写入都是先写临时文件再改名，读改写期间持有同目录 `control.lock` 的独占锁。每次停止 `stopGeneration` 加一。CLI 在请求开始时（等本人空闲之前）记下这个数，之后每一步都带着它；转接进程在把每一步交给辅助程序之前重新读开关，停着或数变了就拒绝，所以等空闲期间被停的请求即使随后又恢复也不会再执行。停着的时候发出的改变屏幕的请求不等本人空闲，直接被拒绝（只记录，不会再交给辅助程序，即使随后恢复）。分多步的动作（按页滚动、拖动的每一段移动、逐字合成输入的每个字、双击和三击的每一下）由辅助程序在两步之间再读一次开关（只有确认文件不存在才算没停过，读不了一律按已停止），停了就松开按住的鼠标键并返回 `computer_stopped`，前面几步可能已经生效，先重新观察。开关文件读不出来时按已停止处理。CLI 发给转接进程的改变屏幕或占用前台的请求必须带 `stopGeneration`，不带的（来自旧版 shifu 命令）返回 `client_outdated`，只记录不执行。点击读窗口时一律不拉到前台；读完之后、拉到前台之前（前台点击只拉一次）和执行点击（含辅助功能的按下动作）之前各再读一次开关。前台点击拉窗口之前和点击之前都确认屏幕上没有密码或同意提示，拉到前台之后按同一窗口号重新读一遍（含登录检查和新位置），窗口变了或激活时弹出了密码框就拒绝；双击和三击每按一下之前、前台拖动移动鼠标和按下之前也再查一次提示；按控件序号的辅助功能点击在目标应用答完支持哪些动作之后、执行动作之前才做最后一次开关和提示检查。CLI 因辅助程序缺少某项能力而在本地拒绝的请求（如按控件序号的 `type-text`）按请求的动作种类记录一次。后台拖动在按下鼠标之前就把所有事件（含中途松开）准备好，任何退出都恰好松开一次。`permissions` 开始时已停止就直接拒绝（之后恢复也不算），否则在安装辅助程序之前和打开权限窗口之前各查一次开关和代数，安装期间被停（即使随后恢复）就不打开窗口。开关文件里 `stopped` 写坏了但 `stopGeneration` 还能读时，本人 `resume` 可以修好它，代数保持不变。`resume` 只解除本人确认时看到的那次停止：确认对话框打开期间又有人停止，就不恢复，需要再确认一次。旧版 Shifu 留下的转接进程不认开关也不写记录：CLI 每次先问转接进程的版本，旧的就先停掉再起新的；新辅助程序也只接受当前转接进程检查过的输入，旧转接进程转来的一律拒绝；前台拖动按住鼠标期间，每一段移动和最后松开之前都在下一个落点（含终点）确认目标窗口仍是接收者、没有弹出密码或同意提示，否则就地松开并报告拖动可能已经生效；逐字输入时每个字之前都确认目标窗口（不只是目标应用）仍是接收按键的窗口（后台输入时：应用原本在前台或途中被本人切到前台，就要求它的焦点窗口仍是目标）、没有弹出密码或同意提示、焦点不在密码框；辅助程序太旧（握手里没有 `supports.safety`）时，它也不会拒绝读取 Shifu 和密码库，所以转接进程除握手外一律拒绝（`feature_unsupported`），重新安装辅助程序即可。停止时先改开关（代数加一，旧授权立刻作废），再给每份授权写上 `revokedAt`。授权在同一处、每一步之前检查（见[先申请授权](#先申请授权)）；辅助程序还要求每个请求带转接进程写入的授权范围（`grantScope`），按它解析应用、过滤列表和截图，没有的（旧转接进程）一律拒绝（`grant_required`）。握手里没有 `supports.safety.grantScope` 的旧辅助程序同样除握手外一律拒绝。

**动作记录：** 转接进程把每个改变屏幕的请求和每次拒绝追加到 `~/.shifu/computer/actions/<UTC 日期>.jsonl`，一行一条：`{"v":1,"id","at","conversation","task","app","bundleId","windowId","kind","summary","ok","verification","point":{"x","y","display"}|null,"before","after","error"}`。读取不记录。`conversation` 是 `SHIFU_ID`（没有时用 `--session`），`task` 是这个对话所在的唯一任务 ID，否则为 null；`at` 为 UTC 毫秒时间；`point` 是动作对准的屏幕坐标（点）和显示器序号，按投递时重新读到的窗口位置计算；`verification` 只记状态（如 `verified`、`unverified`），`error` 只记 `{"code"}`。`summary` 是给人看的短句（`click "Save"`、`type 12 characters into text field #3`），从不包含输入、粘贴或设置的文字，只记长度；按字符键（含 Shift/Option 组合和 Space）和粘贴快捷键（Cmd+V，以及把剪下的文字插回来的 Control+Y）也算输入文字，只写 `press a character key`、`paste with a shortcut`。`before`、`after` 是 `actions/shots/` 里的截图文件名或 null：只存调用方本来就收到的截图（同一对话、同一任务、同一 `--session` 对这个窗口最近两分钟内的读取，和动作回执里的截图；共用 `--session` 的另一个对话看到的不算），不额外截屏；截图（包括动作记录里取自先前读取的 before 图）要等 CLI 确认已把截图存进自己的截图目录、并把结果完整写到标准输出才保留（CLI 写完后回一行确认，5 秒内没有确认按没送到处理；带等待条件、没有立刻满足的动作因此不留 before 图）；回执没送到调用方（CLI 中途断开或存图失败）时，动作照样记一行，但 `before` 和 `after` 都不存，这次截图也不当作下一个动作的 `before`；`--wait-for` 等待期间的中间轮询和带等待的动作回执里的截图，调用方不一定收到，既不存成 `after`，也不当作下一个动作的 `before`；拒绝和输入文字的动作一律不存图，控件树差量也不存。每行用一次 O_APPEND 写入并持有 `actions/actions.lock` 的独占锁，多个转接进程同时写也不会混行。转接进程启动时删除 14 天前的记录和截图。目录 0700、文件 0600。

**不接受 Agent 输入的窗口：**

| 对象 | 读取 | 输入或拉到前台 | 错误码 |
|---|---|---|---|
| 密码管理器（1Password、Bitwarden、钥匙串访问、“密码”App 等） | 拒绝 | 拒绝 | `app_blocked` |
| 系统密码、授权和同意提示（`com.apple.SecurityAgent`、`com.apple.LocalAuthentication.UIAgent`、`com.apple.tcc.AuthorizationPromptService`、`com.apple.UserNotificationCenter`、`com.apple.accessibility.universalAccessAuthWarn`、`com.apple.coreservices.uiagent`、`com.apple.NetAuthAgent`） | 后台可读 | 拒绝 | `security_prompt_protected` |
| 系统设置（`com.apple.systempreferences`），整个应用 | 后台可读 | 拒绝 | `security_prompt_protected` |
| Shifu 自己（`dev.longado.shifu` 及所有 `dev.longado.shifu.*`，含辅助程序） | 拒绝（也不截图） | 拒绝 | `shifu_protected` |
| 任何应用里的密码框（`AXSecureTextField`，网页密码框的同名子角色，或标题、描述、占位文字写着密码、passcode、验证码的文本框，和快照里遮住内容的判断相同） | — | `set-value`、`type-text`（指定控件或当前焦点）、`paste-text`、字符键和 Cmd+V 拒绝 | `secure_field_protected` |
| 有密码框的窗口或表单（登录、认证面板，含只挂在 `AXSheets` 下的面板；输入前把整个窗口和面板读到底，只算输入框，写着“密码”的说明文字不算） | 后台可读 | 窗口里任何控件的点击、输入、按键、滚动、拖动都拒绝（包括用户名框和确认按钮）：登录由本人完成 | `sign_in_protected` |
| 查不完的窗口（超过 4000 个元素或 64 层，或任何一次读取出错，包括输入框的子角色、标题、描述、占位文字，可能藏着密码框） | 后台可读 | 同上，全部拒绝 | `window_unchecked` |
| 辅助功能说不出键盘焦点在哪个元素 | — | 合成输入的 `type-text`（不指定控件）、字符键、Cmd+V 和 `paste-text` 拒绝，输入途中查不到时剩下的字不发；改用 `type-text --element-index` 或 `set-value` 指定输入框。有的应用因此不能再用合成输入打字，这是有意的取舍 | `recipient_unknown` |

读取被拒绝的应用（密码管理器、Shifu 自己）在 `get-desktop-state` 里也不出现：窗口列表、`frontmostApp` 和整屏截图都把它们去掉。系统设置整个保护，是因为隐私与安全性、登录密码、共享等面板在同一个窗口里，只能靠本地化的标题区分，靠不住；Agent 仍可后台读取它，告诉本人该去哪里点。系统提示允许后台读取，是为了 Agent 能说明卡在什么提示上。被拒绝的读取（密码管理器、Shifu 自己、停止期间的前台读取、辅助程序太旧、缺少辅助功能或屏幕录制权限）和空闲门槛拒绝的前台请求（`user_active`、`foreground_disabled`）也记一行。按键说明里修饰键和按键用 `+` 连接、只能有一个按键（如 `CmdOrCtrl+S`），含糊的组合（如 `cmd+x+a`）在做任何事之前直接拒绝，记录和密码框判断按同一种解析。Shifu 自己的窗口连读取和截图也拒绝：桌面应用的观察面板显示所有对话的截图，Agent 不该借 Shifu 的窗口看到别的对话。读取被拒绝的应用（密码管理器和 Shifu）也不出现在 `list-apps` 里。屏幕上正有上表中的密码或同意提示时，所有前台输入（`--restore-window` 的动作和 `paste-text`）也返回 `security_prompt_protected`，因为系统输入层的按键和点击可能落进提示框；系统给不出屏幕上的窗口列表、无法排除提示框时也一样。

## 在桌面 App 里看和停

agent 操作这台 Mac 时，Shifu 桌面 App 能看到是谁、在哪个应用里、做了什么，并能一键停止电脑操作（agent 本身照常运行，只是不能再操作电脑）。

- **活动标记**：当前任务里有对话在最近几秒操作过电脑，任务上方的对话条右侧出现一个发光的小球，写着对话名和应用（如「发布说明 · TextEdit」），小球会慢慢飘出几粒光点。安静几秒后自动消失。系统设置了「减少动态效果」时没有光点；窗口不可见时动画停下。
- **面板**：点小球，或菜单 **Shifu → 电脑操作…**，或任务右键菜单 **电脑操作…**，打开右侧面板。面板里有：
  - **停止电脑操作**按钮，和全局快捷键 **Control-Option-Command-句号（⌃⌥⌘.）**，在任何 App 里都能按，Shifu 在后台也行。快捷键被别的程序占用时面板会写明，按钮照常可用。
  - 停止没能写下开关文件时（例如没有写权限）：任务条上的标记变红，写「没能停止」，面板写明原因；用快捷键按的还会发一条系统通知（不抢焦点，点它打开面板）。这时再按一次，或在终端运行 `shifu computer stop-all`。
  - 停下以后：任务条上的小球变灰，写「电脑操作已停止」，不管看哪个任务都在；菜单项写「电脑操作（已停止）…」。所有改变屏幕的请求会被拒绝（`computer_stopped`），之前批准过的权限全部收回，**恢复**以后每个任务要重新申请。恢复只能由本人在面板里点，或用 `shifu computer resume`（需要本人确认）；面板的恢复会带上它看到的是第几次停止，期间又停过一次就不恢复。
  - **屏幕上显示 agent 光标**开关（写入 `control.json` 的 `overlay`），**默认关**：只有 `"overlay": true` 才打开，没有这个字段、文件不在或读不了都算关。打开后，agent 每次操作落在某一点（点击、滚动、拖动松开的位置、按控件序号的输入等）时，辅助程序在那一点画一个柔和的蓝色光圈：从上一次的位置滑过去（几秒内、同一块屏幕上才滑，否则原地出现），点击时再迸出 8 到 14 粒小火花，一秒内淡出。它画在一块透明、不接收鼠标、不会成为前台或键盘焦点的浮层上，只盖住落点所在的那块显示器；不移动真实鼠标，不激活任何应用。辅助程序自己的截图（单窗口和整屏）都不含它；它也要求系统把它排除在其他程序的截图和屏幕共享之外（`sharingType = none`），但较新的 macOS 不一定照办。下一次操作发出输入之前它先收起，所以不会挡在要点的位置上。目标窗口不在屏幕上（最小化、应用隐藏、在别的桌面）时不显示。系统设置了「减少动态效果」时只有光圈，不滑动也没有火花。关着的时候辅助程序根本不创建这个窗口。辅助程序每次操作时从转接进程传来的 `control.json` 路径读取这个开关，改了下一次操作就生效；旧的转接进程只给少数动作传这个路径，CLI 发现后会把它换掉（`relayInfo` 里没有 `actionControl`）。几个转接进程各自的辅助程序画的光标互不当作遮挡（按代码签名确认是同一个辅助程序），其他窗口照常算。
  - **待批准**：agent 用 `shifu computer request` 申请的授权，每个一张卡片（对话、应用、前台与否、时长、理由），点「批准」或「拒绝」；停止期间只能拒绝。有请求在等时，任务条上出现琥珀色的「N 个请求待批准」，菜单项写「电脑操作（N 个待批准）…」。
  - **记录**：按对话分组，最近的在上面；每一步有时间、动作说明（如 `click "Save"`，输入只记长度）、应用、结果标记（已核对 / 未核对 / 失败 / 已拒绝），被拒绝的一步用琥珀色斜纹框标出，并用一句话说明原因（如「你按了停止」「登录窗口，由你来登录」「不知道键盘焦点在哪」），鼠标停在上面可看到错误码。有截图的步骤显示操作前后的缩略图（只有一张就只显示那张，没有就不显示），点开看大图。每个对话先显示最近 30 步，点「显示更早的 … 步」每次再多 30 步；只读最近两天文件末尾的最多 400 步；读不了的行会跳过并在末尾注明。
- 这些都只读写固定位置 `~/.shifu/computer/`（和转接进程用同一个函数算出：系统登记的用户目录，不看 `$HOME` 或 `SHIFU_COMPUTER_HOME`；只有调试构建认 `SHIFU_COMPUTER_TEST_FIXED_HOME`）：`actions/<日期>.jsonl`、`actions/shots/`、`control.json`（改之前锁住同目录的 `control.lock`，每次停止都把 `stopGeneration` 加一）和 `grants/`。截图只按 `actions/shots/` 里的文件名读取，不跟随链接。
- `control.json` 读不了，或不符合 relay 的要求（`stopped` 不是 true/false，`stopGeneration` 不是整数，超过 64 KB，例如空的 `{}`）时，和 relay 一样按**已停止**处理（面板直接用转接进程的读取函数判断）。这时面板只给「停止电脑操作」按钮，按下会把文件重写成有效的（保留其他字段），之后才能恢复；切换光标或恢复都不会用默认值覆盖它。

## 进程与数据

首次命令按需启动一个 `shifu computer _serve` 本地转接进程和一个签名的原生辅助程序。前者维持同一条原生连接，保留跨命令的控件快照；闲置 5 分钟退出，或运行 `shifu computer stop`。不注册开机启动，不修改休眠设置。

本地 socket、运行日志、截图在 `~/.shifu/computer`（或 `SHIFU_COMPUTER_HOME`），目录仅本人可访问；停止开关和动作记录总在系统用户目录下的 `~/.shifu/computer`。原生连接使用临时随机凭据并校验连接者是启动它的父进程，临时凭据不会出现在返回值中；不读取 Claude、Codex、Kimi 等账号凭据。

开发验证可通过 `SHIFU_COMPUTER_HOME` 和 `SHIFU_COMPUTER_HELPER` 指向隔离目录和候选辅助程序。不要用测试清理脚本终止正式版或其他应用。

## 来源与适配范围

原生实现来自 [stablyai/orca](https://github.com/stablyai/orca/tree/d1466f6017c4bb6006b77eb46f2fc0f461ef021e/native/computer-use-macos)，固定提交 `d1466f6017c4bb6006b77eb46f2fc0f461ef021e`（2026-11-10）。保留 `native/computer-use-macos/LICENSE` 中的 MIT 许可与 Lovecast 版权；辅助程序包也包含该许可。Swift 包及模块名保留上游名字以便比较，但运行不连接 Orca。

离屏发现与截图设置参考 Orca 后续的窗口枚举与编码实现。Shifu 用 WindowServer 和目标应用公开给辅助功能的窗口验证 ID。 [Orca 窗口枚举](https://github.com/stablyai/orca/blob/9394077842b1093bc578d8ef6a2a59b0b8752184/native/computer-use-macos/Sources/OrcaComputerUseMacOS/main.swift#L455-L492) · [Orca 截图编码](https://github.com/stablyai/orca/blob/9394077842b1093bc578d8ef6a2a59b0b8752184/native/computer-use-macos/Sources/OrcaComputerUseMacOSCore/ScreenshotEncoding.swift)

保留上游 AX、截图、后台输入、窗口/控件身份验证、输入取消和快照缓存机制。Shifu 的适配是：独立 CLI/本地转接进程、自己的签名应用与权限入口、通过 LaunchServices 启动并校验 `--owner-pid` 指定的转接进程、截图落文件、中文使用说明。没有移植 Orca 的 Electron 桌面、账号管理、远程运行或浏览器。


## 验证入口

```bash
cargo test
cargo clippy -- -D warnings
swift test --package-path native/computer-use-macos
```

`native/computer-use-macos/Fixture.swift` 是无外部副作用的 AppKit 测试窗口：计数按钮和文字框，用于真实窗口的点击、输入、截图及回读。用 `swiftc -swift-version 6` 编译；只操作该测试窗口，不接管其他工作窗口。

使用 `verify-window-controls.py NEW_RESULT_DIR COMPILED_FIXTURE` 验证离屏发现、截图设置和结果条件。将 `SHIFU_CLI`、`SHIFU_COMPUTER_HELPER` 和 `SHIFU_COMPUTER_HOME` 指向候选 CLI、已签名且已获系统许可的候选辅助程序和隔离的本地目录。

需要复查真实窗口行为时，可手动运行：

```bash
python3 native/computer-use-macos/verify-real-tasks.py /tmp/shifu-computer-check-unique
```

该检查只创建自己的 Finder 测试文件和两个本机 Safari 页面，会短暂切换前台，结束后关闭自己的 Finder 窗口、按唯一完整 URL 关闭测试标签并恢复原应用；不修改既有文件。Safari 不按整个窗口关闭，避免影响后来加进同一窗口的其他标签。目录必须尚不存在，结果与测试文件保留在该目录。可通过 `SHIFU_CLI`、`SHIFU_COMPUTER_HOME`、`SHIFU_COMPUTER_HELPER` 指向候选版本。

`verify-observation-tasks.py <新结果目录> <编译后的Fixture>` 专门检查窗口重排后回读、文字消失条件、关闭最后窗口后仍保留动作回执。需设置上述三个变量，使用独立的 computer home；只针对测试进程 PID，结束后停止自己的转接进程和测试窗口。

完整任务可重复运行并汇总：

```bash
python3 native/computer-use-macos/evaluate-tasks.py /tmp/shifu-tasks-new --runs 3 --cli /absolute/path/to/shifu
```

输出目录必须尚不存在。评估器使用独立的短路径 computer home，逐轮执行 Finder 改名和 Safari 多窗口任务；一项失败后仍执行另一项。`report.json` 分别记录 `passed/failed/not_run`、失败阶段、原始错误、耗时、证据和清理结果。每轮最多90秒；清理未完成或无法确认时保留未知状态。`owned-windows.json` 记录 Finder 窗口；Safari 在创建前写入 `owned-pages.json`，即使标题未出现或子进程超时，外层仍按登记 URL 清理。`pageCleanup.remaining` 为空只证明这些 URL 已不存在；用户把测试标签导航到别处时，不再追着关闭新页面。

报告标为 `scripted_ui_tasks`：这里测量脚本驱动的界面任务可靠性，未包含模型决策，不能称为 Agent 自主任务成功率。评估器本身不监测人工介入和前台打断，这两项在其报告中仍为 unknown；打断次数由 `scripts/verify-quiet.py` 单独测得，见[不打断本人](#不打断本人)；单按钮、文字等待等机制用例不计作额外完整任务。

比较两个执行器的共同能力，可运行 `compare-providers.py OUTPUT --fixture ABS --shifu ABS --orca ABS --runs 3`。两边使用同一编译的单窗 Fixture、交替执行顺序，完成相同的读取、计数点击、中文赋值和完整回读；只操作自建 PID，无截图或前台接管。记录完整观察和全部响应的控件树字节数、耗时及原始失败，不把字节数当模型 token，也不把小任务对照推广为复杂应用成功率。


## 严格后台操作

`shifu computer ... --background-only` 要求匹配版本的原生辅助程序。只允许只读操作及通过辅助功能直接修改文本框；点击、按键、剪贴板、恢复窗口和前台回退会在动作前拒绝，旧辅助程序不自动降级。普通后台派发仍可能触发应用自己的弹窗。此模式不提供浏览器 DOM 或最小化浏览器上传能力。
