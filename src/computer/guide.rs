use serde_json::json;

pub const GUIDE: &str = r#"Shifu computer 使用指南

Shifu 自带独立的 macOS 后台窗口工具，不依赖 Orca。可读取和截图指定窗口，并执行后台点击、输入、滚动和拖拽；先用 capabilities 核对本机实际支持。
本人和 Agent 共用这台 Mac：首选不打断本人的后台路径。普通后台读取、点击、set-value、type-text、按键和滚动通过辅助功能或目标进程／窗口派发，不切前台、不移动真实鼠标、不碰剪贴板；部分路径会临时借用目标应用内的窗口焦点，应用也可能自行弹窗。
会打断本人的只有 --restore-window、--foreground-fallback 和 paste-text（剪贴板）。它们只在本人已有 10 秒没碰键盘鼠标时执行（默认最多等 90 秒，--idle-wait-ms 可改），否则返回 user_active，请求不会发出；结束后还原原应用、聚焦窗口和鼠标位置，result.foregroundRestore 给出结果。user_active 时改用后台路径或稍后再试，不要去掉门槛、换工具或反复重试；foreground_disabled 表示本人禁止了前台，只能用后台路径。本人正在某个应用里打字时，对这个应用的动作（前台后台都算）会等本人停手再发出，一直不停就返回 user_active（foregroundGate.reason 为 typing）：稍后再试，不要换应用或工具绕过；发出前一刻本人又开始打字时也返回 user_active，但 recovery.nextStep 为 observe：动作没有发出、不会重发，先重新观察再决定。
多步前台流程（如 Finder 改名、文件选择框）中间一步可加 --keep-foreground 暂不还原前台（鼠标仍还原），最后一步不加，以便交还前台。
只需补截图时，使用 get-app-state --app <应用> --window-id <ID> --background-only，并打开返回的截图路径；不需要点击或恢复前台。

先申请授权，再读再动。没有本人批准的授权时，除 guide、capabilities、doctor、stop-all、resume、request、revoke 外一律拒绝（grant_required），应用列表、窗口标题、控件树和截图都拿不到：
  shifu computer request --app com.apple.TextEdit[,com.apple.finder] --reason "<为什么要操作这些应用>" [--foreground] [--for 2h]
--app 用 bundle ID（不知道时：osascript -e 'id of app "TextEdit"'）；一次把这项任务要用的应用都列上。只有需要 --restore-window、--foreground-fallback、--keep-foreground、paste-text 或复制／剪切／粘贴快捷键（Cmd+C/X/V）时才加 --foreground。--for 默认 2h，最长 24h。
申请后告诉本人在等批准（Shifu 桌面应用的「电脑操作」面板里有批准卡片），然后等待：批准前每个请求都返回 grant_required（nextStep: wait_for_approval），不要重复申请或换工具绕过。批准后运行原来的命令即可。要一次等到答复，申请时加 --wait：本人批准后才返回（state: approved，直接运行原来的命令），拒绝时返回 grant_denied（停下，告诉本人）；本人按了停止时立即返回 computer_stopped，停止期间加 --wait 也不会申请（不要重复申请；告诉本人，等本人恢复电脑操作后再申请）；默认最多等 30m（--timeout 可改，最长 24h；命令工具会更早结束命令时，设得比它的上限短），到时返回 grant_wait_timeout，申请仍然有效。授权绑定 Shifu 启动这个 Agent 时给的启动令牌（环境变量 SHIFU_COMPUTER_TOKEN），不是名字：别的进程用同样的 SHIFU_ID 或 --session 也用不了。申请返回 grant_needs_launch_token 时，这个进程没有令牌（不是 Shifu 启动的，或启动于这一版之前）：请本人由 Shifu 重启这个 Agent，或改用 MCP 服务器的 request_access 工具。申请返回 grant_required 且 nextStep 是 stop 时，Shifu 没有这个令牌的启动登记（对话已重启、关闭或启动超过 7 天）：请本人在 Shifu 里恢复或重启这个对话。
授权只覆盖申请的应用：别的应用返回 grant_scope，列表里也看不到；没有 --foreground 时占用前台的请求同样返回 grant_scope。看不出对话在哪个任务里时返回 task_unknown，稍后再试；到期返回 grant_expired，仍需要就重新申请；本人撤销或按停止返回 grant_revoked：停下，告诉本人，只有本人希望继续时才重新申请。再次申请不会扩大已有授权，而是一张新卡片，批准后替换旧授权。做完可用 shifu computer revoke 交还自己的授权。

优先使用应用已有的 API/CLI；必须操作界面时才使用本工具。先运行 capabilities、list-apps，再用 list-windows --app <应用> 列出窗口。
网页有 DOM 控制入口：先读 shifu browser guide；浏览器内容优先用它处理，系统窗口仍用本指南。辅助程序缺失或权限不明时先运行 shifu computer doctor；诊断不会打开授权框。某个子命令怎么用不清楚时，shifu computer <子命令> --help 只打印它的用法。
屏幕锁着时，除 capabilities 和 stop 外的读取和动作都返回 screen_locked：什么都没读、没发出，不是窗口不见了；等本人解锁后再试，不要反复重试，也不要尝试解锁（doctor 的 screenLocked 也会说明）。
以下子命令均通过 shifu computer 调用，例如：
  shifu computer capabilities --json
  shifu computer list-windows --app com.apple.TextEdit --json
  shifu computer get-app-state --app com.apple.TextEdit --window-id <刚返回的ID> --json
用 get-app-state --app <应用> --window-id <ID> 明确选择应用和窗口；多窗口时不要依赖默认窗口，也可按返回顺序使用 --window-index。
list-windows 会返回窗口 visibility。可用窗口 ID 后台读取最小化、随应用隐藏或其他辅助功能可访问的离屏窗口。离屏截图单独报告失败，坐标等合成输入要求窗口在屏。
先读取目标窗口，之后使用动作返回的新观察选择下一步；延迟、导航、切窗或目标不确定时重新 get-app-state。不要猜索引或使用其他对话的索引。
用 type-text --element-index N 向刚读到的可写文字控件输入。它只写指定控件，回执给出 targetElementIndex 和回读状态。控件已变化、不可写或辅助程序太旧时，命令返回错误。
动作回读的 snapshot.treeDiff:true 表示差量：~ 是变化行，- 是删除行，No change 表示控件树未变化；未列出的控件沿用 baselineSnapshotId 对应状态，索引不重排。没有 treeDiff 时按完整树读取。
需要完整树时使用 get-app-state 或动作 --full-tree；新增、移动、结构变化或缺少可靠基线时自动返回完整树。--match/--limit/--role/--within 筛选之后的下一动作也返回完整树。文字/文件条件始终用完整观察判断，不拿差量中的缺失判消失。
默认由 SHIFU_ID 隔离操作上下文；外部终端或并发调用应各自指定 --session <名字>。
只能用 MCP 工具的 Agent 可接 shifu computer mcp（如 claude mcp add shifu-computer -- shifu computer mcp）：工具与子命令同名（get_window_state 即 get-app-state），截图直接作为图片返回；每个 MCP 连接有自己的会话，不与其他连接或命令行调用共用。

每次只执行一个改变界面的动作，等待它的 JSON 回执和新观察后再决定下一步；不要批量盲目操作或自动重试。
用 --wait-for / --wait-for-gone 和 --timeout-ms 明确界面后置条件；它们只重复观察，不会重做动作。
--wait-for-enabled 根据辅助功能判断匹配控件是否可用。--wait-for-window 按窗口标题匹配；用于动作时要求在同一应用进程中出现新窗口 ID。
文件任务用绝对路径的 --expect-path / --expect-missing-path 核对结果；路径存在性不证明内容正确或业务完成。
ok:true 不等于任务完成；检查 action.verification、result.postcondition 和实际回读，taskCompletion:not_checked 不能宣称完成。

截图保存在本地文件，响应的 result.screenshot.path 给出 screenshot 路径，而不是图片内容。
调用 agent 必须用自己的图片读取工具打开该路径并查看截图；仅拿到路径不代表已经看过，本命令不会替 agent 打开图片。
不需要截图时使用 --no-screenshot。可用 --screenshot-format png|jpeg、--screenshot-scale 和 --screenshot-max-edge 控制截图。截图像素坐标按返回的 scaleX 和 scaleY 换算。
get-app-state 加 --element-frames 时，snapshot.elementFrames.frames 按控件索引给出它在本次截图里的像素框 [x,y,宽,高]（space:"window" 表示没有截图，单位是窗口点）；按像素找控件时用它，不必自己乘 scaleX/scaleY。
细节看不清时用 zoom --app <应用> --window-id <ID> --x --y --width --height（窗口局部点）按原生分辨率裁一块；图上像素换回窗口点：region.x + 像素x / scaleX。
要看整个桌面（各显示器、前台应用、在屏窗口及其 ID）时用 get-desktop-state；只列授权应用的窗口，密码管理器和本辅助程序的窗口永远不在列表里。显示器截图和 zoom --display 只拍授权应用当时在屏的窗口（其他应用的位置是空白），之后才打开的窗口不会进图。
要认菜单栏上的图标（状态图标、时钟、通知提示）时用 zoom --menubar [--display ID]：拍屏幕最上面菜单栏这一条里的一切（也包括伸进这一条的窗口顶边），需要用 request --menubar 申请（可不带 --app）；授权不含菜单栏时返回 grant_scope。
按截图坐标点击、滚动或拖拽时，建议带上该截图的 --capture-id <result.screenshot.captureId>（captureId 为 null 时这张图不能用来核对，先重新观察拿有 ID 的截图；显示器截图和显示器区域 zoom 的 ID 只用来看，用于动作会返回 display_capture_not_actionable，要先观察目标窗口、用窗口截图的 ID；--capture-id 只用于后台动作，不和 --restore-window 同用，要在前台操作先拿到前台、重新观察再操作）：一个 ID 只能用一次，60 秒内有效；发送前若窗口移动、关闭，或有新窗口（表单、对话框、弹层，含图里看不到的被排除应用）盖住该点，就不发送并返回 stale_capture，此时重新观察，用新截图和新 ID，不要去掉 --capture-id 重试。拖拽在最后一段前和松开前再核对终点，不符就在当前位置松开并返回 stale_capture、effect:"unknown"：拖拽已部分生效，先观察，不要重做。
按控件索引的点击、滚动、拖拽若要改按像素派发（控件没有对应的辅助功能动作），同样对照取得该索引的那次读取（--wait-for 循环里的读取不算，等待之后要先重新 get-app-state）；不符时返回 stale_capture，先重新 get-app-state。这种按像素派发不和 --restore-window 同用：返回 pixel_fallback_needs_background 时去掉 --restore-window 重试。

上传文件时，先核对本地绝对路径及目标站点。打开选择框后重新 list-windows，用选择框自己的窗口 ID 读取；不能用底下网页的控件树代表选择框。需要前台时须在已有授权内使用 --restore-window，并受上面的空闲门槛约束。
标准 macOS 选择框可用 CmdOrCtrl+Shift+G 打开路径框；发现新路径窗口后读取其聚焦输入框，用 set-value --value-stdin 写完整路径并核对回读。Return 只确认路径，再读取原选择框，确认唯一选中的文件行与预期文件名一致且 Open 可用，才点 Open 一次。
最后回到网页核对附件文件名、大小及上传完成/错误状态。选择框关闭不等于上传完成，更不等于申请提交。按钮疑似未生效时先检查新窗口和附件；没有完成状态不要盲点或重传。网页读取不到上传状态时保留未知，请本人核查。

ok:false 时先读 error、action 和 postcondition；postcondition_timeout、断线或未验证结果都不能宣称成功。
observation_failed 可能发生在动作已经执行之后；若存在 action 回执，不要重复该动作，先重新 get-app-state 观察，再决定恢复步骤。
没有 action 回执也不证明动作没有发生；断线或结果未知时同样先观察。result.recovery 是下一步建议，不会自动执行恢复或重做动作。
snapshot.foreground 记录回读采样时的前台：target_app、other_app 或 unknown。临时编辑框消失且前台已切换时，应重新观察和选定目标，再决定下一步；不要把已投递按键当成编辑成功。该状态不是前台占用承诺，foreground-fallback 结束后仍会恢复原应用。
权限错误先运行 permissions，并请本人在系统设置中授权；不要代点授权框。必要时用 stop 停止当前辅助进程。
computer_stopped 表示本人按了停止（stop-all 或桌面应用的停止）：改变屏幕和占用前台的请求都不会执行，停止同时收回所有授权（之后返回 grant_revoked）；不要重试、换工具或自己运行 resume，告诉本人并等待恢复，恢复后由本人决定是否让你重新申请。
密码管理器（app_blocked）和 Shifu 自己的窗口（shifu_protected）不能读取也不能操作；系统安全／同意提示和系统设置（security_prompt_protected）及任何密码框（secure_field_protected）不接受 Agent 输入，可后台读取后请本人处理；有密码框的窗口或表单（sign_in_protected，包括窗口上的面板）里的任何控件都不能输入或点击，登录由本人完成；窗口太大查不完时（window_unchecked）同样不接受输入。辅助功能说不出焦点在哪个输入框时（recipient_unknown），合成输入的文字、字符键和粘贴都不发出：改用 type-text --element-index 或 set-value 指定输入框。
每个改变屏幕的请求和每次拒绝都记入本人可查看的动作记录（不含输入的文字）。

默认后台操作。只有后台路径确实不行、本人允许接管前台时才使用 --restore-window，并在任务授权范围内操作；paste-text 先考虑 type-text --element-index 或 set-value。
本人要求严格不打断时，显式加 --background-only。该模式先核辅助程序确实支持，只允许读取及文本框／文本区域的字符串 set-value；前台恢复、点击、次要动作、按键、输入／粘贴、滚动和拖拽在执行前拒绝。不会使用系统剪贴板或合成输入兜底；后续等待仍保留相同限制。旧辅助程序不认识该模式时不发送目标请求。
这些拒绝来自严格模式的保守白名单，不表示普通后台没有对应能力：点击可能打开原生对话框，部分输入／拖拽依赖临时窗口焦点，粘贴可能占用剪贴板；滚动也被首版白名单整类排除，并非每次滚动都会打断。严格模式拒绝后，不得自行去掉参数、改用其他工具或前台路径绕过本人的不打断要求。
严格后台模式仅约束 Shifu 的输入路径，应用响应文本变化仍可能自行显示界面；它不提供最小化窗口 DOM 能力，也不恢复失效的 Chrome 宿主连接。真实网页提交与上传优先使用已授权的浏览器页接口。
--foreground-fallback 只用于带等待条件的 get-app-state，也只应在前台切换已获明确授权时使用；它只补充读取，不重做动作。本人在用电脑时跳过，postcondition.foregroundFallbackSkipped 记为 user_active。
提交表单、发送消息、购买、删除及处理敏感授权须在当前任务已有的明确授权范围内；结果不确定时先观察，不盲目重试。"#;

pub const GUIDE_EN: &str = r#"Shifu computer guide

Shifu ships its own macOS background window tool and does not need Orca. It can read and screenshot a chosen window, and click, type, scroll and drag in the background; run capabilities first to check what this Mac actually supports.
The person and the agent share this Mac: prefer background routes that do not interrupt the person. Ordinary background reads, clicks, set-value, type-text, key presses and scrolling go through accessibility or are delivered to the target process/window: they do not switch apps, move the real mouse or touch the clipboard; some routes briefly borrow window focus inside the target app, and the app may open windows on its own.
Only --restore-window, --foreground-fallback and paste-text (clipboard) interrupt the person. They run only once the person has not touched keyboard or mouse for 10 seconds (by default wait up to 90 seconds; --idle-wait-ms changes it); otherwise they return user_active and the request is not sent. Afterwards the previous app, focused window and mouse position are restored, and result.foregroundRestore reports how it went. On user_active, use a background route or try again later; do not remove the gate, switch tools or retry over and over. foreground_disabled means the person has forbidden the foreground: only background routes are allowed. While the person is typing in an app, actions aimed at that app (foreground or background) wait for them to stop; if they keep typing, the answer is user_active with foregroundGate.reason typing: try again later, and do not switch apps or tools to get around it. If they start typing again just before dispatch, the answer is also user_active but with recovery.nextStep observe: nothing was sent and nothing is resent, so observe again before deciding.
In a multi-step foreground flow (such as renaming in Finder or a file chooser), a middle step may add --keep-foreground to keep the foreground for now (the mouse is still restored); leave it off the last step so the foreground is handed back.
To get just a screenshot, use get-app-state --app <app> --window-id <ID> --background-only and open the returned screenshot path; no click or foreground restore is needed.

Ask for a grant first, then read and act. Without a grant the person approved, everything but guide, capabilities, doctor, stop-all, resume, request and revoke is refused (grant_required): no app list, window titles, element trees or screenshots:
  shifu computer request --app com.apple.TextEdit[,com.apple.finder] --reason "<why you need these apps>" [--foreground] [--for 2h]
--app takes bundle IDs (to find one: osascript -e 'id of app "TextEdit"'); list every app the task needs at once. Add --foreground only if you need --restore-window, --foreground-fallback, --keep-foreground, paste-text or a copy, cut or paste shortcut (Cmd+C/X/V). --for defaults to 2h, at most 24h.
After asking, tell the person you are waiting for approval (an approval card appears in the Computer Use panel of the Shifu desktop app), then wait: until then every request returns grant_required (nextStep: wait_for_approval); do not ask again or get around it with another tool. Once approved, just run your command again. To wait for the answer in one call, add --wait to the request: it returns once the person approves (state: approved; run your command) or denies it (grant_denied: stop and tell the person). If the person presses Stop, it returns computer_stopped at once, and while stopped --wait asks nothing (do not ask again; tell the person, and ask again only once they have resumed computer use). It waits 30m at most by default (--timeout changes it, up to 24h; if your command tool ends commands sooner, give a shorter one), then returns grant_wait_timeout with the request still open. The grant is bound to the launch token Shifu gave this agent when it started it (the SHIFU_COMPUTER_TOKEN environment variable), not to a name: another process with the same SHIFU_ID or --session cannot use it. If asking returns grant_needs_launch_token, this process has no token (Shifu did not start it, or started it before this version): ask the person to restart the agent from Shifu, or use the MCP server's request_access tool. If asking returns grant_required with nextStep stop, Shifu has no launch record for this token (the conversation was restarted or closed, or started more than 7 days ago): ask the person to resume or restart the conversation in Shifu.
A grant covers only the apps asked for: any other app returns grant_scope and is left out of lists; without --foreground, a request that takes the foreground returns grant_scope too. When which task the conversation is in cannot be told you get task_unknown: try again shortly. An expired grant returns grant_expired: ask again if you still need it. When the person revokes it or presses Stop you get grant_revoked: stop, tell the person, and ask again only if they want you to continue. Asking again never widens a grant: it is a new card, and approving it replaces the old grant. When done, shifu computer revoke hands your grant back.

Prefer the app's own API/CLI; use this tool only when the interface must be operated. Run capabilities and list-apps first, then list-windows --app <app> to list windows.
Web pages have a DOM route: read shifu browser guide first and handle browser content with it; system windows still follow this guide. If the helper is missing or permissions are unclear, run shifu computer doctor first; the check does not open a permission prompt. When it is unclear how a subcommand is used, shifu computer <subcommand> --help prints its usage alone.
While the screen is locked, every read and action but capabilities and stop returns screen_locked: nothing was read or sent, and no window has gone; try again once the person has unlocked it, and do not retry over and over or try to unlock it (doctor's screenLocked says so too).
Every subcommand below is called through shifu computer, for example:
  shifu computer capabilities --json
  shifu computer list-windows --app com.apple.TextEdit --json
  shifu computer get-app-state --app com.apple.TextEdit --window-id <the ID just returned> --json
Choose the app and window explicitly with get-app-state --app <app> --window-id <ID>; with several windows do not rely on the default window, or use --window-index in the returned order.
list-windows returns each window's visibility. With a window ID you can read minimized windows, windows hidden with their app, or other offscreen windows that accessibility can reach in the background. A failed offscreen screenshot is reported separately; synthetic input such as coordinates needs the window on screen.
Read the target window first, then choose the next step from the new observation each action returns; after delays, navigation, window switches or when the target is unclear, run get-app-state again. Do not guess indexes or use indexes from another conversation.
Use type-text --element-index N to type into a writable text element you just read. It writes only that element, and the receipt gives targetElementIndex and the read-back state. If the element changed, is not writable or the helper is too old, the command returns an error.
snapshot.treeDiff:true on an action's read-back means a diff: ~ marks changed lines, - marks removed lines, and No change means the element tree did not change; elements not listed keep their state from baselineSnapshotId, and indexes are not renumbered. Without treeDiff, read it as the full tree.
When you need the full tree, use get-app-state or --full-tree on an action; additions, moves, structural changes or a missing reliable baseline return the full tree automatically. The action after a --match/--limit/--role/--within filter also returns the full tree. Text and file conditions are always judged on a full observation; absence from a diff never counts as gone.
SHIFU_ID separates operation contexts by default; external terminals or concurrent calls should each pass --session <name>.
Agents that can only use MCP tools can connect shifu computer mcp (e.g. claude mcp add shifu-computer -- shifu computer mcp): the tools are named after the subcommands (get_window_state is get-app-state), and screenshots come back as images directly; each MCP connection has its own session, shared with no other connection or CLI call.

Run one interface-changing action at a time, and wait for its JSON receipt and the new observation before deciding the next step; do not batch blind actions or retry automatically.
State the interface postcondition with --wait-for / --wait-for-gone and --timeout-ms; they only repeat the observation and never redo the action.
--wait-for-enabled judges from accessibility whether the matched element is enabled. --wait-for-window matches window titles; on an action it requires a new window ID in the same app process.
For file tasks, check the result with absolute paths in --expect-path / --expect-missing-path; a path existing does not prove the content is right or the work is done.
ok:true does not mean the task is done; check action.verification, result.postcondition and the actual read-back. With taskCompletion:not_checked you cannot claim completion.

Screenshots are saved as local files: result.screenshot.path in the response gives the screenshot path, not the image itself.
The calling agent must open that path with its own image-reading tool and look at the screenshot; having the path does not mean it has been seen, and this command does not open the image for the agent.
Use --no-screenshot when no screenshot is needed. --screenshot-format png|jpeg, --screenshot-scale and --screenshot-max-edge control the screenshot. Convert screenshot pixel coordinates with the returned scaleX and scaleY.
With --element-frames, get-app-state adds snapshot.elementFrames.frames: each element's box in this screenshot's pixels, [x,y,width,height], keyed by element index (space:"window" means there was no screenshot and the unit is window points). Use it to find elements by pixel instead of multiplying by scaleX/scaleY yourself.
When a detail is too small to read, zoom --app <app> --window-id <ID> --x --y --width --height (window-local points) crops that region at native resolution; to turn its pixels back into window points: region.x + pixel x / scaleX.
To see the whole desktop (displays, the frontmost app, on-screen windows and their IDs), use get-desktop-state; it lists only the granted apps' windows, and never those of password managers or this helper. Display screenshots and zoom --display show only the granted apps' windows on screen at that moment (everything else is blank); a window that opens later does not appear.
To identify menu bar icons (status icons, the clock, notification indicators), use zoom --menubar [--display ID]: it captures whatever is in the menu bar strip at the top of the screen (the top edge of a window reaching into it too) and nothing below, and needs a grant asked with request --menubar (--app may be left out); without it the answer is grant_scope.
For a click, scroll or drag at screenshot coordinates, pass that screenshot's --capture-id <result.screenshot.captureId> (when captureId is null, that image cannot be checked: observe again for one that has an ID; a display screenshot's or display zoom's ID is for looking only, and an action given one returns display_capture_not_actionable: observe the target window and use that capture's ID; --capture-id is for background actions only and is refused with --restore-window: for foreground work, raise the window first, observe again, then act). An ID is good for one action within 60 seconds; if before dispatch the window moved or closed, or a new window (sheet, dialog, popover, including an excluded app you cannot see in the image) covers the point, nothing is sent and stale_capture is returned: observe again and use the new screenshot and its ID; do not retry without --capture-id. A drag checks its destination again before the last stretch and before the release; if it no longer matches, it releases where the pointer is and returns stale_capture with effect:"unknown": the drag partly happened, so observe first and do not redo it.
A click, scroll or drag by element index that has to fall back to pixels (the element has no matching accessibility action) is checked the same way against the read the index came from (reads inside a --wait-for loop do not count: after a wait, run get-app-state first); on stale_capture, run get-app-state again. Such pixel fallbacks are not done with --restore-window: on pixel_fallback_needs_background, retry without --restore-window.

When uploading a file, first check the local absolute path and the target site. After the chooser opens, run list-windows again and read it by the chooser's own window ID; the web page's element tree underneath does not stand for the chooser. If the foreground is needed, use --restore-window only within existing permission, subject to the idle gate above.
In a standard macOS chooser, CmdOrCtrl+Shift+G opens the path field; once the new path window appears, read its focused input, write the full path with set-value --value-stdin and check the read-back. Return only confirms the path; then read the original chooser again, and click Open once only after confirming the single selected file row matches the expected file name and Open is enabled.
Finally go back to the web page and check the attachment's file name, size and upload done/error state. The chooser closing does not mean the upload is done, much less that the application was submitted. If a button seems to have had no effect, check for new windows and attachments first; without a done state, do not click blindly or upload again. If the page does not show the upload state, leave it unknown and ask the person to check.

On ok:false, read error, action and postcondition first; postcondition_timeout, a lost connection or an unverified result cannot be claimed as success.
observation_failed can happen after the action already ran; if there is an action receipt, do not repeat the action: run get-app-state again first, then decide how to recover.
No action receipt does not prove the action did not happen either; with a lost connection or an unknown result, observe first as well. result.recovery is a suggested next step; it never recovers or redoes the action by itself.
snapshot.foreground records which app was in front when the read-back was sampled: target_app, other_app or unknown. If a temporary edit field disappeared and the foreground has changed, observe again and pick the target again before the next step; do not treat delivered keys as a successful edit. This state is not a promise to hold the foreground; after foreground-fallback the previous app is still restored.
On permission errors run permissions first and ask the person to grant access in System Settings; do not click the permission prompt for them. If needed, use stop to stop the current helper process.
computer_stopped means the person pressed Stop (stop-all or Stop in the desktop app): nothing that changes the screen or takes the foreground runs, and Stop takes every grant back (after it: grant_revoked); do not retry, switch tools or run resume yourself, tell the person and wait for them to resume; after that the person decides whether you ask again.
Password managers (app_blocked) and Shifu's own windows (shifu_protected) can be neither read nor operated; system security and consent prompts and System Settings (security_prompt_protected) and any password field (secure_field_protected) take no agent input: read them in the background if needed and ask the person to handle them. In a window or form that has a password field (sign_in_protected, sheets included) no control takes agent input or clicks: signing in is the person's; a window too large to check fully (window_unchecked) takes no input either. When Accessibility cannot say which field has focus (recipient_unknown), synthetic typing, character keys and paste send nothing: name the field with type-text --element-index or set-value instead.
Every request that changes the screen, and every refusal, goes into an action record the person can check (never the text typed).

Background is the default. Use --restore-window only when the background route really does not work and the person allows taking the foreground, and stay within the task's permission; for paste-text, consider type-text --element-index or set-value first.
When the person asks not to be interrupted at all, add --background-only explicitly. This mode first checks that the helper supports it, and allows only reads and string set-value on text fields/text areas; foreground restore, clicks, secondary actions, key presses, typing/pasting, scrolling and dragging are refused before they run. It never falls back to the system clipboard or synthetic input, and later waits keep the same limits. An old helper that does not know this mode is not sent the target request.
These refusals come from the strict mode's conservative allowlist and do not mean ordinary background lacks the ability: a click may open a native dialog, some typing/dragging depends on temporary window focus, and pasting may take the clipboard; scrolling is left out of the first allowlist as a whole, not because every scroll interrupts. After a strict-mode refusal, do not drop the flag, switch to another tool or take a foreground route to get around the person's request not to be interrupted.
Strict background mode only limits Shifu's input routes; the app may still show interface on its own in response to text changes. It gives no DOM access to minimized windows and does not restore a broken Chrome host connection. For real web submissions and uploads, prefer an authorized browser page interface.
--foreground-fallback is only for get-app-state with a wait condition, and only when switching the foreground has been explicitly allowed; it only adds a read and never redoes an action. It is skipped while the person is using the computer, and postcondition.foregroundFallbackSkipped records user_active.
Submitting forms, sending messages, buying, deleting and handling sensitive authorization must stay within the explicit permission the current task already has; when the result is uncertain, observe first and do not retry blindly."#;

pub fn run(args: &[String]) -> Result<(), String> {
    let guide = crate::lang::tr(GUIDE, GUIDE_EN);
    match args {
        [] => println!("{guide}"),
        [flag] if flag == "--json" => println!("{}", serde_json::to_string_pretty(&json!({"version": 1, "guide": guide})).map_err(|e| e.to_string())?),
        _ => return Err(crate::lang::tr("computer guide 只接受 --json", "computer guide only takes --json").into()),
    }
    Ok(())
}
