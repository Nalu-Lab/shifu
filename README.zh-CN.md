<p align="center"><img src="app/src-tauri/icons/128x128@2x.png" width="112" alt="Shifu"></p>

<h1 align="center">Shifu</h1>
<p align="center"><strong>在 Mac 上同时带一组编程 Agent，Shifu 告诉你哪个在等你。</strong></p>
<p align="center">Claude Code、Codex、Kimi、Antigravity、opencode、Pi 等，各用自己的真终端，放在同一个窗口里。</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-blue" alt="License: MIT"></a>
  <img src="https://img.shields.io/badge/tested%20on-macOS-black" alt="tested on macOS">
  <img src="https://img.shields.io/badge/Rust%20%2B%20Tauri%202-orange" alt="Rust and Tauri 2">
  <img src="https://img.shields.io/badge/status-Alpha-orange" alt="status: Alpha">
</p>

<p align="center">
  <a href="https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.44-preview.1"><strong>下载预发布版</strong></a> ·
  <a href="#快速开始">快速开始</a> ·
  <a href="#文档">文档</a> ·
  <a href="README.md">English</a>
</p>

<p align="center"><img src="docs/images/shifu-workspace-zh.png" width="960" alt="Shifu 演示会话：侧栏在每个项目下列出对话和各自的状态，琥珀色的铃铛显示有几个在等你；Claude Code、Kimi 和 Codex 在同一个任务里分屏工作。"></p>
<p align="center"><sub>Shifu 自己的界面，演示会话：项目、终端内容和状态都是布置出来的。</sub></p>

## 为什么用 Shifu

- **等你的排在最前。** Agent 停下来等批准或回复时，会进「在等你」：左边图标栏的铃铛显示有几个，其中有等批准的就是琥珀色；点铃铛，侧栏从项目换成这份列表。等批准的，在你回答以前一直留在列表里；在问你的，看过就离开：打开它的对话时，或者（它来的时候你正在那个对话里）去打开别的对话时。想让提问一直留到你回答，在「外观」取消勾选“看过的对话不再留在「在等你」里”。按 ⌘J 跳到当前对话之后的下一个：先是没打开过的（批准、提问、做完的依次排），再是打开过的，到底再从头。
- **各家终端原样保留。** 每个 Agent 跑的是它自己的 CLI 和交互方式；Shifu 只加状态 hooks，不在上面再套一层。
- **关掉窗口不会停。** 会话由独立的 tmux 服务管理；重新打开 Shifu，任务和分屏布局都会恢复。0.4.36 及更早的版本，[先保存写好的字](docs/INSTALL.zh-CN.md#升级)。
- **数据留在本机。** 没有账号，不收集遥测，见[隐私](#隐私)。

支持 **Claude Code · Codex · Kimi · CodeBuddy · Antigravity · opencode · Pi**，以及可选的 **StepFun** 和 **Qwen Code**；自己的 CLI 可以写进 [`agents.json`](docs/AGENTS.zh-CN.md)。

> **早期版本。** 目前主要在 Apple Silicon Mac 上使用，可下载 Apple Silicon 预发布包或从源码编译；下载包用 Apple 开发者证书签名并经 Apple 公证。第一次开对话前 Shifu 会问一次 Agent 的权限，默认选「按 Agent 自己的设置」；只有你选「免确认（全权）」时，Claude、Codex、CodeBuddy、Kimi、Qwen Code 和 opencode 修改文件、执行命令才不再逐项询问（从旧版升级的保持原来的设置，见[权限模式](docs/INSTALL.zh-CN.md)），Antigravity 的工具调用这时也自动批准。Pi 和 StepFun 根本没有批准提示，opencode 默认执行命令也不问；在终端里用 `shifu` 开的 Agent 有自己的权限设置。安装前请读[启动说明](#快速开始)和[已知问题](#已知问题)。

## 快速开始

已经装着 Shifu 的，先看[「升级」](docs/INSTALL.zh-CN.md#升级)。下载、拷进 `~/Applications`、打开、勾选项目点「开始」，四步就能开出第一条对话。不需要 Rust 或 tmux（App 自带 tmux），也不用事先装好、登录 Agent：多数 Agent 能在第一次打开的那一屏安装；Claude 和 Codex 能在第一屏登录；其他 Agent 按各自的设置来（StepFun 和 Qwen 要先有 API 密钥，见 [StepFun](docs/STEPFUN.md) 和 [Qwen](docs/QWEN.md) 的说明）。窗口默认跟随系统语言，也可以在菜单「Shifu → 语言」里选 English 或中文，命令行跟着一起变。

### 方式 A：让你的 AI 帮你装

把下面这段贴进 Claude Code 或 Codex：

```text
帮我安装 Shifu（https://github.com/Nalu-Lab/shifu）。先读 README.zh-CN.md 和 docs/INSTALL.zh-CN.md。
1. 确认当前 Mac 使用 Apple Silicon，看看我要用的 Agent 装了没有。不用装 tmux（App 自带）；Agent 没装或没登录也不用先处理：多数 Agent 能在 Shifu 第一屏安装；Claude 和 Codex 能在第一屏登录；其他 Agent 按各自的设置来（StepFun 和 Qwen 要先有 API 密钥，见它们的说明）。
2. 从 Release remote-v0.4.44-preview.1（https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.44-preview.1）下载 ZIP 和 SHA256SUMS，不要用别的 Release；核对下载文件及解压后的文件校验。默认使用现成 App 和 CLI，无需安装 Rust 或从源码编译。
3. 已经装着 Shifu 的，先让我做完下面这些，等我说好了再往下做：把写了还没发送的回复发出去或复制下来，Shifu 里和手机网页上的都算（不要为了找字在网页上点开对话），保存正在编辑的任务目标，如果我用的是 0.4.34 或更早的版本，再把想留的电脑操作截图从 ~/.shifu/computer/screenshots/ 复制到 ~/.shifu 以外、我自己的文件夹。然后按包内说明，将 Shifu.app 拷贝（不是移动）到 ~/Applications（没有这个文件夹就先建），保留解压后的文件夹。App 自带同版命令行，对话状态、提醒和项目经理用它，不必另装；问我要不要在终端里用 shifu，要的话再将同包 bin/shifu 装到 ~/.cargo/bin/shifu，将 ~/.cargo/bin 加入当前终端 PATH，验证 shifu --help，并说明新终端可用完整路径运行。已有 Shifu 时先说明升级需要短暂退出，保留旧 App、CLI 和会话；不要覆盖运行中的 App。
4. 告诉我：下载包经 Apple 公证，首次打开时 macOS 只问一次是否打开；第一次开对话前，Shifu 会问一次 Agent 的权限，默认选「按 Agent 自己的设置」；以后在新建任务的「权限」里随时能改。系统安全提示由我处理。StepFun、电脑操作、远程中继和后台托管仅在我要求时另行配置。
5. 打开后第一屏会找出 Agent 和项目：让我自己勾选项目、决定「免确认」开关（默认关，即「按 Agent 自己的设置」），再点「开始」；首次启动 Codex 时如果提示检查 hooks（选「按 Agent 自己的设置」会提示；选「免确认」时 Codex 不会为 Shifu 自己的 hooks 提示），让我读过后再决定是否信任。
```

### 方式 B：自己装

1. 从 [Release remote-v0.4.44-preview.1](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.44-preview.1) 下载 ZIP 和 `SHA256SUMS`，在下载目录运行 `shasum -a 256 -c SHA256SUMS`，看到 `OK` 再解压。
2. 已经装着 Shifu 的，先做好[「升级」](docs/INSTALL.zh-CN.md#升级)里列的事，再退出它，在 Finder 里把旧的 `Shifu.app` 压缩一份作备份，然后移到废纸篓（用 `ditto` 盖上去会在里面留下旧文件）。把 `Shifu.app` **拷贝**（不是移动）到 `~/Applications`：在 Finder 里选中它按 ⌘C，到 `~/Applications` 按 ⌘V；或在解压后的文件夹里运行 `ditto Shifu.app ~/Applications/Shifu.app`。没有这个文件夹就先建一个：`mkdir -p ~/Applications`，或在 Finder 里按 ⇧⌘H 打开个人文件夹，新建名为 `Applications` 的文件夹。解压后的文件夹先留着：另装终端 `shifu` 时要用它完整校验。
3. 打开 Shifu。下载包经 Apple 公证，macOS 只问一次是否打开。
4. 第一屏会找出这台 Mac 上的 Agent 和项目：勾选项目，点「开始」，每个项目建一个任务并打开第一条对话。缺 Agent 时点这一屏的「安装」，在 Shifu 的终端标签里运行（用 npm 装的 Agent 在没有 Node.js 的 Mac 上，Shifu 先从 nodejs.org 下载一份自己用的，放在 `~/.shifu/runtime`，不用管理员密码；少数 Agent 只给安装说明链接）；Claude 和 Codex 没登录时可以点「登录」；其他 Agent 按各自的设置来（StepFun 和 Qwen 要先有 API 密钥，见 [StepFun](docs/STEPFUN.md) 和 [Qwen](docs/QWEN.md) 的说明）。也可以「跳过」，之后在空白页点「添加项目」。

- 为什么是个人的 `~/Applications` 而不是 `/Applications`：App 在原地自我更新，放在 `/Applications` 时更新可能要输管理员密码；另装的终端 `shifu` 也到 `~/Applications/Shifu.app` 里找远程网关。
- 选「按 Agent 自己的设置」时，第一次启动 Codex 会提示检查 hooks，请阅读后决定是否信任；选「免确认」时，Codex 不再为 Shifu 自己的 hooks 提示。
- 缺什么以后可在 Shifu 菜单「准备情况…」里再看。连接另一台 Mac 时才需要[远程安装与配对](docs/REMOTE-RELAY.zh-CN.md)。

<details>
<summary><strong>在终端里用 shifu（可选）</strong></summary>

App 自带同版命令行（`Shifu.app/Contents/Resources/bin/shifu`），对话状态、提醒和项目经理用它，不用另装。只有想在终端里敲 `shifu` 时，才在解压后的包目录里装一份；这个目录要完整（`Shifu.app` 是拷走的，不是移走的），下面的校验才能通过。

**这台 Mac 上已有旧版 Shifu 的，** 更新、重启它或安装更新的 `shifu` 命令之前，先做好[「升级」](docs/INSTALL.zh-CN.md#升级)里列的事。

先单独校验，看到每一行都是 `OK` 再继续：

```bash
shasum -a 256 -c SHA256SUMS
```

再安装命令行。这一段会先重新校验，校验不过就什么都不改；已有的 `shifu` 先复制一份，已有的 `web` 目录（`shifu web` 的运行文件）先改名，两样都留作备份：

```bash
shasum -a 256 -c SHA256SUMS && (
  set -e
  mkdir -p "$HOME/.cargo/bin"
  if [ -e "$HOME/.cargo/bin/shifu" ]; then cp -p "$HOME/.cargo/bin/shifu" "$HOME/.cargo/bin/shifu.before-$(date +%Y%m%d%H%M%S)"; fi
  install -m 755 bin/shifu "$HOME/.cargo/bin/shifu"
  if [ -e "$HOME/.cargo/bin/web" ]; then mv "$HOME/.cargo/bin/web" "$HOME/.cargo/bin/web.before-$(date +%Y%m%d%H%M%S)"; fi
  ditto bin/web "$HOME/.cargo/bin/web"
)
export PATH="$HOME/.cargo/bin:$PATH"
```

- 终端版用你自己装的 tmux，没有时用 `Shifu.app` 自带的，不用另装。
- PATH 设置只对当前终端生效。新终端尚未配置该路径时，可运行 `"$HOME/.cargo/bin/shifu"`，或自行将该目录加入 shell 配置。
- 只想用命令行：`shifu` 打开工作台，`shifu new claude ~/proj` 开一个 Agent，`shifu ls` 列出会话，`shifu agents` 看这台 Mac 上找到哪些 Agent CLI（自己的 CLI 可写进 `~/.shifu/app/agents.json`，见 [docs/AGENTS.zh-CN.md](docs/AGENTS.zh-CN.md)），`shifu jump` 跳到等待处理的会话。这样开的 Agent 有[自己的权限设置](docs/INSTALL.zh-CN.md)。

</details>

<details>
<summary><strong>升级</strong></summary>

**更新、退出或重启旧版 Shifu，或安装更新的 `shifu` 命令之前：**

- 回复和目标：0.4.36 及更早的版本关闭时不会问，写好的字就没有了。先把写了还没发送的回复都发出去，或复制到别的 App 里，正在编辑的任务目标先保存。
- 手机网页：重新载入会清掉上面写的字，0.4.37 及更早的版本退出登录也会。先把那些回复发出去或复制下来，停止远程入口之前也一样。字已经看不见的，不要点开对话去找：0.4.40 的说明里写了[怎么取回](docs/UPDATES.md#0440-预发布--2026-12-27)。
- 电脑操作截图：从 0.4.35 起，App 和 `shifu` 命令会永久删除超过 7 天的。从 0.4.34 或更早的版本来的，先把想留的从 `~/.shifu/computer/screenshots/` 复制到 `~/.shifu` 以外、你自己的文件夹。

从 0.4.4 起 Shifu 能在 App 里更新自己：菜单 Shifu →「检查更新…」，开着的时候每天也会悄悄查一次；点「更新并重启」即可，Agent 对话在 tmux 里继续运行。App 自带的 CLI 和已装的电脑操作组件一起更新。0.4.3 及更早的版本要最后手动下载一次（按上面的方式 B），之后就在 App 里更新；0.4.4 及更早的版本还要自己装 tmux，0.4.5 起 App 自带。从 0.4.6 及更早的版本升级上来，电脑操作组件要重新授权一次辅助功能和屏幕录制。详见[安装说明的「升级」](docs/INSTALL.zh-CN.md#升级)。

</details>

## 它怎么工作

| 你…… | Shifu 会…… |
|---|---|
| 新建任务，选 Agent、目录和模型 | 在专用 tmux 服务里启动会话，接收对应 Agent 的状态 |
| 让 Agent 干活，直到它停下来等批准或回复 | 在侧栏标记状态，放进「在等你」，左边的铃铛显示有几个 |
| 按 ⌘J，或点击一条等待中的会话 | 跳到对应任务，激活原来的终端 |
| 把标签拖到另一个面板的侧边或底部 | 将终端左右或上下并排，保留各自的交互方式 |
| 点开终端里的文件路径 | 在 Shifu、默认程序或 Finder 中打开。支持中文编码、Markdown 链接、带空格或括号的文件名、折行长路径，以及带本机主机名的终端文件链接。 |
| 关掉 Shifu 再打开 | Agent 继续运行，任务与分屏布局恢复。0.4.36 及更早的版本，[先保存写好的字](docs/INSTALL.zh-CN.md#升级) |

**用命令管理桌面侧栏。** 箭头代表项目目录，下面是它的任务。用 `shifu tree` 查看目录、任务 ID 和对话名。在对话里运行 `shifu where --json` 可以核对所属任务和工作目录。假设下面两个目录都已存在，可以把任务放在 Workspace 下，让对话在子目录里工作。

```sh
shifu task create 游戏 --project ~/Workspace
shifu new codex ~/Workspace/game --task 游戏 --project ~/Workspace
```

同一目录下重复创建同名任务会返回已有 ID。遇到重名时，给 `--task` 传任务 ID。用 `shifu move <对话名> --task <ID>` 移动已有对话，进程和工作目录保持不变，再用 `shifu where <对话名>` 核对。`shifu task rename <ID> <新名称>` 给任务改名，并打印旧名和新名；侧栏稍后自动更新，不会弹出窗口。桌面会话启动时未指定 `--task`，仍按工作目录自动分组。这些命令需要先打开过一次 Shifu 桌面版；旧版桌面版改写过任务列表后会拒绝执行（先做好[「升级」](docs/INSTALL.zh-CN.md#升级)里列的事，再退出旧版、打开新版即可）。

在 Shifu 里的 Codex 等对话中，先用 `shifu tree` 查目标任务，再用 `shifu move --task <ID>` 把当前对话移到普通任务，用 `shifu where` 核对。「我的 Bot」里的对话也可以这样移出。Bot 入口和其他对话保留，移走最后一条后再点 Bot 会开启新对话。移出的对话继续在原目录运行。在 Shifu 外使用时需指定对话名。

`shifu end <对话名>` 结束应用里的一个对话并把它移出任务，和在应用里点叉再选「结束」一样，标签会关上，不抢键盘。终端工作台里的对话（`shifu status` 单独列在一个标题下）不归它管。对话只能结束同一个任务里的其他对话，所以主理可以自己收掉做完的帮手；你在自己的终端里可以结束应用里的任何对话。对方在干活、正在启动、在等你、有电脑操作授权、有没送到的消息、输入框里有没发出的草稿，或者有后台任务、定时唤醒时会拒绝，并说明原因。后台任务和定时唤醒只有它的 Agent 报告过的 Shifu 才知道；它启动的进程不管报告过没有，都会跟着结束，和应用里的「结束」一样。Shifu 只能读 Claude 和 Codex 的输入框，所以别的 Agent 还在运行时也会拒绝：先把它输入框里没发出的字发出去或复制下来，再在应用里点「结束」，「结束」不看输入框。它的 tmux 会话里还有别的窗格或窗口时同样拒绝；应用里的「结束」会把它们一起关掉。会话记录、文件夹和工作区都保留，你在应用里给它打了还没发出的回复也会留着。Agent 存下了会话时，命令会打印怎样接回来。

对 Claude 和 Codex，`shifu end` 和自动休眠都要先确认输入框为空。命令行和休眠日志会区分疑似草稿、认不出输入框和读取终端失败三种情况，不会显示草稿内容。重试前请先检查输入框。如果两条横线之间只有灰色的“Ask Codex to do anything”，请确认这次用的命令行工具来自 Shifu 0.4.40 或更高版本。单独安装的命令行工具不会随应用更新。

命令行也能单独使用：`shifu` 打开工作台，`shifu new claude ~/proj` 开一个 Agent，`shifu ls` 列出会话，`shifu jump` 跳到等待处理的会话。这样开的 Agent 有[自己的权限设置](docs/INSTALL.zh-CN.md)。设计见[架构说明](docs/ARCHITECTURE.md)。

<details>
<summary><strong>快捷键</strong></summary>

| 键 | 作用 |
|---|---|
| Cmd+N | 新建任务 |
| Cmd+T | 在当前任务里加一个 agent |
| Cmd+W | 关闭当前面板（agent 不停） |
| Cmd+J | 跳到等待处理的会话，优先处理批准请求 |
| Cmd+, | 外观 |
| 双击标签 | 给这个 agent 改名，留空就用回话题名 |
| 点对话标签上的 × | 打开「结束」或「收起」菜单。收起后 Agent 继续运行，可点「撤销」放回标签；有工作进行时，结束前会再确认，之后有 5 秒可以撤销 |

</details>

## 可以试试这些

| 试试 | 会看到 |
|---|---|
| 同一任务开两个 Agent，把其中一个标签拖到右边 | 两个 Agent 各自的终端界面左右并排 |
| 点铃铛，再点「在等你」里的另一条会话 | 切到它所在的任务，并激活对应终端。列表一直在，再点一次铃铛或它上面的按钮才回到项目 |
| 看项目下面的行 | 粗体表示有对话在「在等你」里。多会话任务的标题只占一行，收起后悬停可看谁在等你、各会话进展如何。最近 12 小时有过变化的对话会在第二行显示问题或回复开头。回复结尾问了你，下一轮却不是你开的（后台任务做完了，或者别的对话发来消息），这个问题就留在那里，写成「之前问过：…」，过了 12 小时也在，直到你在那个对话里说了话、点它旁边的 ×，或者 Agent 又在结尾问了你新的问题。对话眼下在等的先说：等批准、它自己的菜单开着，或者用 `shifu ask --you` 问的问题还没答时，第二行说的是那个，之前的问题悬停可看。悬停可看全文、目录、分支和状态。收起项目后，右边的数字表示有几个对话在等你 |
| 用指针从上往下看「在等你」 | 「需要你」里先是等批准的，再是提问；「做完了」里是只告诉你结果的。提问在行里能整句读完（太长的显示最后 160 个字符），别的最多两行。指针在列表上时，处理完的一行让出的地方先空着，别的对话新来的等指针离开再显示，所以别的行不会滑到指针下面。只有一行换成更长的提问，或按下去打开了输入框、多了一条说明时会变高，把下面的行往下推，那一刻在它们上面按下去什么都不发。铃铛的数字马上变 |
| 在 Claude 或 Codex 的提问下面点「好，就这么做」，或把指针放到做完的一轮上点「继续」 | 一点即发，只发给这一轮：如果已经换到新的一轮，或者按下前列表刚刚变了，什么都不发，这一行会说明。「继续」在指针下露出来的头 0.6 秒里点下去，仍是打开对话。「不…」会打开回复框并填好开头，补上原因再发送。Antigravity、权限请求、选项题和被打断的一轮没有一点即发的按钮。 |
| 点「做完了」右边的「全部标为已读」 | 列出来的所有做完的一轮都算打开过，一下全部离开，在项目下面也不再标为新的。提问和等批准的不动，按下那一瞬间新做完的也不动。 |
| 在打开的对话里（终端下面）、「在等你」那一行或「去回答」打开的抽屉上方，回答 Agent 用 `shifu ask --you` 问你的问题 | 显示问题、每个选项一个按钮（最多四个；那一行里太长的截断，悬停看全文）和「其他答复…」输入框，那一行和抽屉里还有「打开」。也可以照旧在终端里打字回答：按钮不会拿走键盘。标签下面「其他答复…」里写了一半的字，切换标签再回来还在。问题一直开着，直到你回答、你自己在那个对话里说了话，或者 Agent 撤回它、又问了新的；看过以后，它那一行按下一条说的离开。Agent 在忙别的时，悬停这一行会说明。你看过问题以后 Agent 又做完一轮，那一轮说的话显示在问题和它的按钮下面。等批准或 Agent 自己的菜单开着时，只显示那个，处理完，问题和你写了一半的答复再回来。一点只回答这个问题，和 `shifu reply` 一样：如果已经答过、问题已经不开着了，或者按下时列表刚好在指针下变了，什么都不发，这一行会说明，并且仍留在列表里。Claude、Codex 以外的 Agent 或睡着的对话问的，除了「打开」没有按钮，请在它的终端里回答。问题已经另行解决时，提问的 Agent 可以撤回它（`shifu ask --you --withdraw <编号> [原因]`）：问题从这一行消失，之后再回答会被告知已撤回。 |
| 想把看过但还没回答的提问留在「在等你」里 | 在「外观」取消勾选“看过的对话不再留在「在等你」里”（默认开，马上生效）。开着时，提问在你打开它的对话以后离开（点它的行或标签，按 ⌘J，或点它的通知）。正在那个对话里时到的提问，在你去别的对话（包括用 ⌘T 新加的）时离开；没来得及看的留着：到了不到 1.5 秒你就走了，到的时候窗口在后台，或者被「进度」「准备情况」这样的页面盖着。在这样的页面下面打开的，等页面走了才算。Dock 角标、⌘J 和每天的通知马上不算看过的提问；指针或键盘还在「在等你」里时，它那一行先留在原处。对话有新内容时再出现：新的提问，或者后来又结束的一轮；等批准的始终留着。侧栏里对话自己那一行仍显示它在问你：打开就能回答。它的标签显示在屏幕上时（分屏时哪一格都行），用 `shifu ask --you` 问的问题看没看过都在它的终端下面，带着按钮。想把看过的回复放回列表，右键选「标为未读」。 |
| 把指针放到「在等你」的一行上，点「稍后」，再选「1 小时后」「今晚」（18:00，17:00 前才有）或「明早」（第二天 09:00；凌晨 5 点前就是当天 09:00） | 这一行在那之前离开列表、Dock 角标和 ⌘J，到时间回来，算没看过。同一个对话有了新的等待会马上显示。推迟记在 Shifu 的目录里，所以 `shifu status` 把它列在「稍后再说」下，`shifu jump` 跳过它。和回答按钮一样，按下时绑定指针下的那一行。 |
| 在做完了、没有问你什么的一行点「稍后」，再选「做完了，让它歇着」 | 这个等待就此结束：这一行离开「在等你」、Dock 角标和 ⌘J，`shifu status` 把这个对话列在「空闲」下，`shifu jump` 跳过它。不给 Agent 发任何东西，也不算签收；对话照常按做完的对话去睡。它下一轮结束时照常显示。等批准的、问你问题的和 `shifu ask --you` 的行没有这一项；按下时等待已经变了，就什么都不结束，并在这一行说明。 |
| 在「在等你」里看到等你签字的任务 | 默认隐藏。在「外观」勾选「在侧栏显示待签收任务」后，每个任务占一行（侧栏很窄时两行），最新的在前：任务、谁签的和检查了什么（悬停看全文）、「打开」切到任务。超过 3 个时只列最新 3 个，点「显示全部 N 个」看其余。签字请在自己的终端里用 `shifu sign --master --task 任务编号 你检查了什么`，这条命令在这组上面显示一次。关闭显示会保留记录，Dock 角标不受影响。 |
| 有等待超过一天没回 | 每天 09:00（那时 Shifu 没开，就是当天 09:00 后它第一次运行时）发一条通知：「N 件等了超过一天」。推迟的等待、等你签字的任务和打开过而隐藏的提问不算，一件都没有就不发。点它打开最老的那件，和 ⌘J 一样；通知本身不会把窗口拉到前面。发过的日子记在 Shifu 的目录里，重启或开第二个窗口不会再发。 |
| 把指针放到「在等你」里 Claude 或 Codex 做完的一轮上，点「回复…」（提问点「不…」，开头可以改写） | 输入一行最多 200 个字符的回复。对话换到下一轮时，Shifu 会停止发送旧回复。遇到权限请求、选项题或无法确认是否送达时，请打开原对话查看。 |
| 点左上角「+」，再切换 Agent | 在同一张表单选择项目、Agent、模型与思考档位；选项以本机实际可用内容为准 |

<p align="center"><img src="docs/images/shifu-workflow.gif" width="960" alt="操作演示：将 Claude Code 与 Codex 分屏，切换到等待中的会话，再选择新任务的 Agent。"></p>
<p align="center"><sub>用较早的版本录制，使用示例会话、终端内容与额度。</sub></p>

## 还能做什么

会话搜索、额度和进程占用也在同一个窗口里。下面这些都是可选的，用到时再设置：

<details>
<summary><strong>远程 Mac、手机、浏览器与电脑操作、后台托管等</strong></summary>

| 想做的事 | 入口 |
|---|---|
| 从本地 Shifu 进入另一台 Mac 的 Agent 终端 | [远程安装与配对](docs/REMOTE-RELAY.zh-CN.md)，使用自己的 HTTPS 中继；远程会话同样可按 Task 分组和搜索（需更新远端网关，旧网关仍显示未分组列表） |
| 不打开窗口也能指挥远端 | `shifu remote` 可列出会话、发消息、按键回答确认框、等它做完再取回结果；`shifu remote mcp` 把这些交给 Claude Code、Codex 等 Agent 调用。[命令行与 MCP](docs/REMOTE-RELAY.zh-CN.md#命令行与-mcp) |
| 从手机接回正在运行的会话 | [手机连接](docs/REMOTE.md)，单独安装本机服务并配置私有网络 |
| 让 Agent 查看和操作本机窗口 | [`shifu computer`](docs/COMPUTER-USE.md)，使用独立的 macOS 辅助程序 |
| 让 Agent 读取网页、操作元素和标签页 | [`shifu browser`](docs/BROWSER-USE.md)，使用固定版本的官方 Playwright CLI，支持专用浏览器和显式连接已有 Chrome |
| 一次开启后后台接入现有 Chrome 任务页 | [Chrome 连接组件](docs/CHROME-BRIDGE.md)，最多三个准确绑定，免逐页点击，可全局暂停 |
| 让几个 Agent 同时查网页资料 | [`shifu web`](docs/WEB-POOL.md)，按本机空闲内存决定同时开几个，满了排队，查完自己释放 |
| 让长任务继续运行 | [杯子菜单](docs/STEAMCUP.md)，屏幕模式、定时与合盖运行 |
| 查看全局或在会话中传话 | 左侧「项目经理」；传话仍需本人明确授权 |
| 查看每日分析 | 左侧「每日分析」，数据来源按自己的环境配置；[定时触发与漏跑补偿](docs/DAILY-ANALYSIS.md) |
| 离开后按已批准目标跟进现有 Codex 会话 | [轻量后台托管](docs/AUTOPILOT.md)，脚本配置目标、授权与截止时间；新预发布包也包含该入口 |
| 添加每日分析，或让一个任务有组长、其他对话向它汇报（团队模式） | 先在「外观」勾选「显示团队模式和每日分析」（已经在用其中一个的，本来就勾着）。之后「每日分析」在「我的 Bot」的「添加 Bot」里，「打开团队模式」在任务的右键菜单里 |
| 给正在工作的原会话追加输入、查看本轮实际成果 | 持久输入队列和按回执统计的任务进度；停滞时提醒原总控调整。[配置与限制](docs/AUTOPILOT.md#追加输入与成果进度037-预发布)；需配套更新 App/CLI（[更新前先看](docs/INSTALL.zh-CN.md#升级)） |
| 记录 Git 工作区接续、恢复已退出的会话 | [`workspace` / `resume`](docs/WORKSPACES.md) |
| 使用百炼 Token Plan 运行 Qwen Code | [Qwen 设置](docs/QWEN.md)，需另备 Qwen CLI 和自己的密钥 |
| 使用 Step Plan 订阅运行 StepFun | [StepFun 设置](docs/STEPFUN.md)，需另备 Node/Pi 和自己的密钥 |
| 添加动物伙伴 | 点侧栏顶上的动物头像（「我的 Bot」），再点「添加 Bot」，直接选一只，或点「随机动物」再决定是否加入。加入后它的图标在左边图标栏里，右键可重命名或移除 |

</details>

## 文档

标（英文）的说明只有英文版。

| 主题 | 说明 |
|---|---|
| 安装与更新 | [安装说明](docs/INSTALL.zh-CN.md) · [更新记录](docs/UPDATES.md#中文) · [macOS 权限与更新](docs/MACOS-PERMISSIONS.md)（英文） |
| 另一台 Mac 与手机 | [远程安装与配对](docs/REMOTE-RELAY.zh-CN.md) · [手机连接](docs/REMOTE.md) |
| Agent | [Agent 描述表与自己的 CLI](docs/AGENTS.zh-CN.md) · [Qwen Code](docs/QWEN.md) · [StepFun](docs/STEPFUN.md) |
| 浏览器与电脑操作 | [`shifu computer`](docs/COMPUTER-USE.md) · [`shifu browser`](docs/BROWSER-USE.md) · [Chrome 连接组件](docs/CHROME-BRIDGE.md) · [`shifu web`](docs/WEB-POOL.md) |
| 长任务 | [杯子菜单](docs/STEAMCUP.md) · [后台托管](docs/AUTOPILOT.md) · [工作区与会话接续](docs/WORKSPACES.md)（英文） · [每日分析](docs/DAILY-ANALYSIS.md) · [进度页](docs/PROGRESS.md) |
| 开发 | [参与方式](CONTRIBUTING.md)（英文） · [架构说明](docs/ARCHITECTURE.md) · [首次使用的设计记录](docs/ONBOARDING.md) · [发布流程](docs/RELEASING.md)（英文） · [构建缓存](docs/BUILD-CACHE.md)（英文） · [改动记录](CHANGELOG.md) |

## 隐私

Shifu 不提供公共托管账号，不收集遥测。状态、任务、布局保存在本机 `~/.shifu/app`（命令行版在 `~/.shifu`）。Shifu 用自己的 tmux socket（`shifu-app`，命令行版是 `shifu`），不碰你原来的 tmux。

<details>
<summary><strong>各家 Agent 会被改动什么、额度从哪来、远程与后台托管</strong></summary>

- Claude Code、Codex、CodeBuddy 的 hooks 通过启动参数挂在 Shifu 开的那个进程上，**不改**你的 `~/.claude/settings.json`、`~/.codex/config.toml`。
- **Kimi**：Kimi 只认自己的配置文件，Shifu 会把 hooks 写进 `~/.kimi-code/config.toml`，文件其余部分（包括你自己的 hook 和注释）原样保留，第一次写之前备份成 `config.toml.before-shifu`。在 Shifu 外面开的 Kimi 也会调用这些 hook，但它们发现不是 Shifu 开的就什么都不做。
- **Qwen Code**：使用独立的 `SHIFU_HOME/qwen` 配置与会话；密钥从环境、本人准备的本地文件或兼容密钥库取得，Shifu 不把密钥值写入生成设置。[配置说明](docs/QWEN.md)。
- **opencode**：状态插件写在 `SHIFU_HOME/opencode`，通过环境变量 `OPENCODE_CONFIG_CONTENT` 加载，与你的配置合并，不改 `~/.config/opencode` 和项目的 `.opencode/`。**Pi**：用你自己的 `pi`、扩展和模型，只多加一个 `--extension`（Shifu 的状态扩展，在 `SHIFU_HOME/pi`）。
- **Antigravity**：会在 `~/.gemini/config/hooks.json` 写入 `shifu-status` 分组，保留其他分组；首次改写已有文件前备份为 `hooks.json.before-shifu`。其中的工具 hook 只对 Shifu 以「免确认」启动的 Antigravity 放行；其他情况，包括在 Shifu 之外运行的 Antigravity，都保持中立，照常由 Antigravity 自己询问。
- 额度显示：Claude 的额度从它交给 statusLine 的数据里取（你自己的 statusLine 照常显示）；Codex 和 CodeBuddy 的额度读本机会话记录；Kimi 的额度复用 Kimi Code 本机有效登录令牌查询，不另存该令牌；Antigravity 通过当前登录的 `agy` 读取用量。
- 本机手机入口监听 `127.0.0.1`；新远程模块可连接本人配置的 HTTPS 中继，端到端通道传输终端数据与操作请求，中继网页也应来自自己信任的服务器。[连接说明](docs/REMOTE-RELAY.zh-CN.md)。
- 可选后台托管将必要的会话和文件内容交给当前 Codex 模型判断；状态、派发全文和回执保存在本轮私有目录。[使用与停止边界](docs/AUTOPILOT.md)。

</details>

## 已知问题

- 只在 macOS（Apple Silicon）上用过。Linux 和 Windows 没试过，通知、拖放这些用的是 macOS 的接口。
- Kimi Code 登录过期时不能刷新额度；会保留上次结果，运行 Kimi 更新登录后再刷新。
- 手机外网连接需要另行配置私有网络。
- 另外接了两个可选的本机数据源：进度页读各项目的 `GOALS.md` 和 WorkBuddy 的本地任务；新回复通知前会读一个叫 Jev 的本机判断日志。没有这些文件时自动跳过。

## 一起做

**多个 agent 同时干活时，人怎么才能只在真正需要自己的时候被叫到？**

| 你喜欢…… | 可以贡献 |
|---|---|
| 终端、xterm.js | 终端里的搜索 |
| 接新的 agent | Gemini CLI、Cursor CLI 等：写 hooks 适配，把状态接进侧栏 |
| 跨平台 | Linux 上的通知、拖放和打包 |
| 交互设计 | 「在等你」怎么排、什么时候该发通知、什么时候不该打扰 |

欢迎提 issue 或 pull request；从 issue 到合入 `main` 的流程见 [CONTRIBUTING.md](CONTRIBUTING.md)（英文）。

<details>
<summary><strong>从源码构建</strong></summary>

需要 Rust，以及 Node 20.19 或 22.12 以上版本。

**这台 Mac 上已有旧版 Shifu 的，** 更新、重启它或安装更新的 `shifu` 命令之前，先做好[「升级」](docs/INSTALL.zh-CN.md#升级)里列的事。

```bash
brew install tmux
git clone https://github.com/Nalu-Lab/shifu && cd shifu
[ ! -e "$HOME/.cargo/bin/shifu" ] || cp -p "$HOME/.cargo/bin/shifu" "$HOME/.cargo/bin/shifu.before-$(date +%Y%m%d%H%M%S)" &&
cargo install --path . --root "$HOME/.cargo"
cd app && npm install
npm run build:desktop -- --debug
# 按构建日志中的受管 .noindex App 路径打开
```

</details>

<details>
<summary><strong>开发</strong></summary>

```bash
cargo test && scripts/dev/clippy.sh
cargo build --release && bash scripts/smoke.sh
python3 tests/test_autopilot.py
cd app && npm test && npm run build
cd app/src-tauri && cargo test
cd app && SHIFU_APP_HOME="$HOME/.shifu-dev" SHIFU_APP_SOCKET=shifu-app-dev npm run tauri dev
```

每行依次是：命令行和 hooks；冒烟：专用 socket、临时目录、假 agent；后台托管：临时数据与隔离 CLI，不派发真实任务；前端单测和类型检查；桌面版后端；开发模式，用单独的目录和 tmux socket。


开发构建缓存默认按 8 GiB / 3 天回收，详见[构建缓存说明](docs/BUILD-CACHE.md)。

开发时设 `SHIFU_APP_HOME`、`SHIFU_APP_SOCKET`，测试数据就不会和正在用的混在一起。这里和网站上的侧栏图片由 `node scripts/dev/pictures.mjs` 生成：画的是 App 自己的页面，里面是布置出来的演示会话，不开窗口。

</details>

## 许可证

[MIT](LICENSE) © Yutai Lin。第三方代码与素材的来源见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

早期 SHIFU 流程插件保留在 [`process-plugin-final`](https://github.com/Nalu-Lab/shifu/tree/process-plugin-final)。

## 同一作者

[OntoPoc](https://github.com/Longado/ontopoc) 是给 MCP / Claude 用的 ontology tool：从业务表起草并核对本体定义。[文档站](https://longado.github.io/ontopoc/)。
