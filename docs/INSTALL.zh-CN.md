# 安装与使用

[回到 Shifu](../README.zh-CN.md)　[English](INSTALL.md)

Shifu 提供 [Apple Silicon 预发布包](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.45-preview.1)，内含 App、匹配的 Shifu CLI 和安装说明；普通会话不需要 Rust 或 tmux（App 自带 tmux），多数 Agent 能在第一次打开的那一屏安装，Claude 和 Codex 能在第一屏登录；其他 Agent 按各自的设置来（StepFun 和 Qwen 要先有 API 密钥，见 [StepFun](STEPFUN.md) 和 [Qwen](QWEN.md) 的说明）。[远程安装与配对](REMOTE-RELAY.zh-CN.md)只在连接另一台 Mac 时需要，首次安装用不到。

普通会话优先使用下载包；源码构建方式收在下方开发者说明。

<!-- permission-mode: the one place that describes the permission mode; the site's install notes are generated from it. -->
**权限模式：**第一次开对话前，Shifu 会问一次 Agent 的权限，默认选「按 Agent 自己的设置」；以后在新建任务的「权限」里随时能改。第一次打开的引导里就是一个「免确认」开关，默认关着（即「按 Agent 自己的设置」），点「开始」时保存；跳过引导的，第一个 Agent 启动前再问一次。选「按 Agent 自己的设置」时 Shifu 不加免确认参数，什么时候请求批准由 Agent 自己的配置决定。从旧版升级的不会被问，保持原来的设置（0.4.3 及更早的版本没改过的是免确认）。
<!-- /permission-mode -->

选「免确认（全权）」时，Claude、Codex、CodeBuddy、Kimi、Qwen Code 和 opencode 用免确认参数启动（opencode 加 `--auto`，你明确 deny 的规则仍然有效；如 `--dangerously-skip-permissions`、`--dangerously-bypass-approvals-and-sandbox`、`--yolo`）。改了设置后，新开或恢复的对话按新的设置启动；正在运行的仍用旧设置，重新启动以后才变（先把输入框里没发出的字发出去或复制下来，这些字不会保留）。选「免确认（全权）」时，Antigravity 的工具调用也自动批准。Pi 和 StepFun 没有批准提示：不管怎么选，它们都会不经询问就改文件、执行命令。opencode 默认执行命令也不问，要在[它的配置文件](AGENTS.zh-CN.md)里写明才会问。Codex 还会在这次对话里把 Shifu 自己的状态 hooks 当作已信任，不再让你检查它们；你自己的和项目里的 hooks 仍会让你检查。

在自己的终端里开的 Agent（`shifu` 工作台、不带 `--task` 的 `shifu new`、`shifu qwen`）有自己的设置：`~/.shifu/settings.json` 里的 `agent_permissions`，写 `"own"` 或 `"bypass"`。那里没存过时，由各 Agent 自己的设置决定；只有旧版已经在终端里开过 Agent、而 App 里又没有选「按 Agent 自己的设置」时，才保持免确认。0.4.40 以前的版本可能自己在那里写上 `"bypass"`，哪怕你在 App 里选的是「按 Agent 自己的设置」：用过这些命令的，请看一次，不是你自己选的就改成 `"own"`。

应用用 Apple 开发者证书（Developer ID）签名并经 Apple 公证，首次打开时 macOS 只问一次是否打开。从旧版升级要注意的见[升级](#升级)。

## 快速开始

已经装着 Shifu 的，先看[「升级」](#升级)。下载、拷进 `~/Applications`、打开、勾选项目点「开始」，四步就能开出第一条对话。不需要 Rust 或 tmux（App 自带 tmux），也不用事先装好、登录 Agent：多数 Agent 能在第一次打开的那一屏安装；Claude 和 Codex 能在第一屏登录；其他 Agent 按各自的设置来（StepFun 和 Qwen 要先有 API 密钥，见 [StepFun](STEPFUN.md) 和 [Qwen](QWEN.md) 的说明）。窗口默认跟随系统语言，也可以在菜单「Shifu → 语言」里选 English 或中文，命令行跟着一起变。

<!-- cli-step: optional (the app in the linked release carries its CLI; scripts/release/check-docs.py checks this against the release tag) -->

### 方式 A：让你的 AI 帮你装

把下面这段贴进 Claude Code 或 Codex：

```text
帮我安装 Shifu（https://github.com/Nalu-Lab/shifu）。先读 README.zh-CN.md 和 docs/INSTALL.zh-CN.md。
1. 确认当前 Mac 使用 Apple Silicon，看看我要用的 Agent 装了没有。不用装 tmux（App 自带）；Agent 没装或没登录也不用先处理：多数 Agent 能在 Shifu 第一屏安装；Claude 和 Codex 能在第一屏登录；其他 Agent 按各自的设置来（StepFun 和 Qwen 要先有 API 密钥，见它们的说明）。
2. 从 Release remote-v0.4.45-preview.1（https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.45-preview.1）下载 ZIP 和 SHA256SUMS，不要用别的 Release；核对下载文件及解压后的文件校验。默认使用现成 App 和 CLI，无需安装 Rust 或从源码编译。
3. 已经装着 Shifu 的，先让我做完下面这些，等我说好了再往下做：把写了还没发送的回复发出去或复制下来，Shifu 里和手机网页上的都算（不要为了找字在网页上点开对话），保存正在编辑的任务目标，如果我用的是 0.4.34 或更早的版本，再把想留的电脑操作截图从 ~/.shifu/computer/screenshots/ 复制到 ~/.shifu 以外、我自己的文件夹。然后按包内说明，将 Shifu.app 拷贝（不是移动）到 ~/Applications（没有这个文件夹就先建），保留解压后的文件夹。App 自带同版命令行，对话状态、提醒和项目经理用它，不必另装；问我要不要在终端里用 shifu，要的话再将同包 bin/shifu 装到 ~/.cargo/bin/shifu，将 ~/.cargo/bin 加入当前终端 PATH，验证 shifu --help，并说明新终端可用完整路径运行。已有 Shifu 时先说明升级需要短暂退出，保留旧 App、CLI 和会话；不要覆盖运行中的 App。
4. 告诉我：下载包经 Apple 公证，首次打开时 macOS 只问一次是否打开；第一次开对话前，Shifu 会问一次 Agent 的权限，默认选「按 Agent 自己的设置」；以后在新建任务的「权限」里随时能改。系统安全提示由我处理。StepFun、电脑操作、远程中继和后台托管仅在我要求时另行配置。
5. 打开后第一屏会找出 Agent 和项目：让我自己勾选项目、决定「免确认」开关（默认关，即「按 Agent 自己的设置」），再点「开始」；首次启动 Codex 时如果提示检查 hooks（选「按 Agent 自己的设置」会提示；选「免确认」时 Codex 不会为 Shifu 自己的 hooks 提示），让我读过后再决定是否信任。
```

### 方式 B：自己装

1. 从 [Release remote-v0.4.45-preview.1](https://github.com/Nalu-Lab/shifu/releases/tag/remote-v0.4.45-preview.1) 下载 ZIP 和 `SHA256SUMS`，在下载目录运行 `shasum -a 256 -c SHA256SUMS`，看到 `OK` 再解压。
2. 已经装着 Shifu 的，先做好[「升级」](INSTALL.zh-CN.md#升级)里列的事，再退出它，在 Finder 里把旧的 `Shifu.app` 压缩一份作备份，然后移到废纸篓（用 `ditto` 盖上去会在里面留下旧文件）。把 `Shifu.app` **拷贝**（不是移动）到 `~/Applications`：在 Finder 里选中它按 ⌘C，到 `~/Applications` 按 ⌘V；或在解压后的文件夹里运行 `ditto Shifu.app ~/Applications/Shifu.app`。没有这个文件夹就先建一个：`mkdir -p ~/Applications`，或在 Finder 里按 ⇧⌘H 打开个人文件夹，新建名为 `Applications` 的文件夹。解压后的文件夹先留着：另装终端 `shifu` 时要用它完整校验。
3. 打开 Shifu。下载包经 Apple 公证，macOS 只问一次是否打开。
4. 第一屏会找出这台 Mac 上的 Agent 和项目：勾选项目，点「开始」，每个项目建一个任务并打开第一条对话。缺 Agent 时点这一屏的「安装」，在 Shifu 的终端标签里运行（用 npm 装的 Agent 在没有 Node.js 的 Mac 上，Shifu 先从 nodejs.org 下载一份自己用的，放在 `~/.shifu/runtime`，不用管理员密码；少数 Agent 只给安装说明链接）；Claude 和 Codex 没登录时可以点「登录」；其他 Agent 按各自的设置来（StepFun 和 Qwen 要先有 API 密钥，见 [StepFun](STEPFUN.md) 和 [Qwen](QWEN.md) 的说明）。也可以「跳过」，之后在空白页点「添加项目」。

- 为什么是个人的 `~/Applications` 而不是 `/Applications`：App 在原地自我更新，放在 `/Applications` 时更新可能要输管理员密码；另装的终端 `shifu` 也到 `~/Applications/Shifu.app` 里找远程网关。
- 选「按 Agent 自己的设置」时，第一次启动 Codex 会提示检查 hooks，请阅读后决定是否信任；选「免确认」时，Codex 不再为 Shifu 自己的 hooks 提示。
- 缺什么以后可在 Shifu 菜单「准备情况…」里再看。连接另一台 Mac 时才需要[远程安装与配对](REMOTE-RELAY.zh-CN.md)。

<details>
<summary><strong>在终端里用 shifu（可选）</strong></summary>

App 自带同版命令行（`Shifu.app/Contents/Resources/bin/shifu`），对话状态、提醒和项目经理用它，不用另装。只有想在终端里敲 `shifu` 时，才在解压后的包目录里装一份；这个目录要完整（`Shifu.app` 是拷走的，不是移走的），下面的校验才能通过。

**这台 Mac 上已有旧版 Shifu 的，** 更新、重启它或安装更新的 `shifu` 命令之前，先做好[「升级」](INSTALL.zh-CN.md#升级)里列的事。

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
- 只想用命令行：`shifu` 打开工作台，`shifu new claude ~/proj` 开一个 Agent，`shifu ls` 列出会话，`shifu agents` 看这台 Mac 上找到哪些 Agent CLI（自己的 CLI 可写进 `~/.shifu/app/agents.json`，见 [docs/AGENTS.zh-CN.md](AGENTS.zh-CN.md)），`shifu jump` 跳到等待处理的会话。这样开的 Agent 有[自己的权限设置](INSTALL.zh-CN.md)。

</details>

<details>
<summary>从源码构建（开发者）</summary>

需要 Rust，以及 Node 20.19 或 22.12 以上版本。

**这台 Mac 上已有旧版 Shifu 的，** 更新、重启它或安装更新的 `shifu` 命令之前，先做好[「升级」](INSTALL.zh-CN.md#升级)里列的事。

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

## 升级

**更新、退出或重启旧版 Shifu，或安装更新的 `shifu` 命令之前：**

- 回复和目标：0.4.36 及更早的版本关闭时不会问，写好的字就没有了。先把写了还没发送的回复都发出去，或复制到别的 App 里，正在编辑的任务目标先保存。
- 手机网页：重新载入会清掉上面写的字，0.4.37 及更早的版本退出登录也会。先把那些回复发出去或复制下来，停止远程入口之前也一样。字已经看不见的，不要点开对话去找：0.4.40 的说明里写了[怎么取回](UPDATES.md#0440-预发布--2026-12-27)。
- 电脑操作截图：从 0.4.35 起，App 和 `shifu` 命令会永久删除超过 7 天的。从 0.4.34 或更早的版本来的，先把想留的从 `~/.shifu/computer/screenshots/` 复制到 `~/.shifu` 以外、你自己的文件夹。

从 0.4.4 起 Shifu 能在 App 里更新自己。0.4.3 及更早的版本还没有这个功能，要最后手动下载一次：先做好上面几件事，再退出 Shifu，备份旧的 `Shifu.app` 和另装的 CLI，再按上面的方式 B 替换 `Shifu.app`（另装的 CLI 按「在终端里用 shifu」重装），之后就在 App 里更新。

0.4.4 及更早的版本要自己装 tmux；0.4.5 起 App 自带 tmux。原来装的 tmux 可以留着：Shifu 先用你自己装的，没有时才用自带的。

- 打开 Shifu 后不久，以及一直开着的时候大约每天一次，它会悄悄查有没有新版。有新版时左下角、工具栏旁边出现一张小卡片，写着版本号和更新说明：点「更新并重启」就下载、核对签名、替换 `Shifu.app` 并重新打开（从 0.4.37 起，还有写了没发送的回复或没保存的目标时，先说出是哪些，不装；更早的版本不会问）；点「收起」先收到左侧工具栏的更新图标里。也可以随时点菜单 Shifu →「检查更新…」，或在还没有更新卡时点左侧工具栏的更新图标：卡片马上出现，写着「正在检查更新…」，结果出来后就在这张卡里显示（新版本、已是最新，或出错信息和「再试一次」）。等待时可以收起；再点一次不会重新检查。30 秒内没有回应就算检查失败，卡上有「再试一次」。如果之前已经查到新版本，检查失败时卡上仍显示那个版本，不显示出错信息。
- 重启不打断工作：Agent 对话跑在 tmux 里，Shifu 退出时它们继续运行，重新打开后照常接上。
- 更新包只取 GitHub Releases 上已发布的预览版，下载后先用 Shifu 的更新密钥核对签名，不符就不安装，原来的 App 不动。各版都用同一个 Apple 开发者账号签名，所以 macOS 里给过的权限保留；只有从 0.4.6 及更早的版本（Shifu 自己的证书）第一次更新上来时，电脑操作组件要重新授权一次。`Shifu.app` 要放在你有写权限的地方（如 `~/Applications`）；在 `/Applications` 时，写不进去 macOS 就会要管理员密码；直接从「下载」或解压目录里打开时，macOS 可能在只读的临时位置运行它，先把它移到 `~/Applications` 再更新。
- 一起更新的：App 自带的命令行（`Shifu.app/Contents/Resources/bin/shifu`，状态、通知和项目经理用它）；装过电脑操作组件（`~/Applications/Shifu Computer Use.app`）的，新版 Shifu 第一次打开时用 App 里同版本的组件替换它，上一份备份在 `~/.shifu/computer/backups/`，辅助功能和屏幕录制权限保留。从 0.4.6 及更早的版本第一次更新上来时，组件换成 Apple 公证的签名，Shifu 会提示一次：在「系统设置 → 隐私与安全性」里给它重新打开辅助功能和屏幕录制。签名不同的组件（自己从源码编的）不会被替换。
- 不会自动更新的：另装在 `~/.cargo/bin/shifu` 的命令行。在终端里用它的话，从同版本下载包里重新装一次（见「在终端里用 shifu」）。
- 不想让它自己查：在 `~/.shifu/app/settings.json` 里加上 `"update_check": false`；菜单里的「检查更新…」照常可用。

## 快捷键

| 键 | 作用 |
|---|---|
| Cmd+N | 新建任务 |
| Cmd+T | 在当前任务里加一个 agent |
| Cmd+W | 关闭当前面板（agent 不停） |
| Cmd+J | 跳到「在等你」里当前这个之后的下一个：先是没打开过的（先批准，再提问，再做完的；同类里等得最久的在前），再是打开过的；到底再从头 |
| Cmd+, | 外观 |
| 双击标签 | 给这个 agent 改名，留空就用回话题名 |
| 点对话标签上的 × | 打开「结束」或「收起」菜单。收起后 Agent 继续运行，可点「撤销」放回标签；有工作进行时，结束前会再确认，之后有 5 秒可以撤销 |

## 隐私

- Shifu 不提供公共托管账号，不收集遥测。状态、任务、布局保存在本机 `~/.shifu/app`（命令行版在 `~/.shifu`）。本机手机入口监听 `127.0.0.1`；新远程模块可连接本人配置的 HTTPS 中继，端到端通道传输终端数据与操作请求，中继网页也应来自自己信任的服务器。[连接说明](REMOTE-RELAY.zh-CN.md)。
- Claude Code、Codex、CodeBuddy 的 hooks 通过启动参数挂在 Shifu 开的那个进程上，**不改**你的 `~/.claude/settings.json`、`~/.codex/config.toml`。
- **Kimi 例外**：Kimi 只认自己的配置文件，Shifu 会把 hooks 写进 `~/.kimi-code/config.toml`，文件其余部分（包括你自己的 hook 和注释）原样保留，第一次写之前备份成 `config.toml.before-shifu`。在 Shifu 外面开的 Kimi 也会调用这些 hook，但它们发现不是 Shifu 开的就什么都不做。
- 额度显示：Claude 的额度从它交给 statusLine 的数据里取（你自己的 statusLine 照常显示）；Codex 和 CodeBuddy 的额度读本机会话记录；Kimi 的额度复用 Kimi Code 本机有效登录令牌查询，不另存该令牌；Antigravity 通过当前登录的 `agy` 读取用量。
- **Antigravity** 只从 `~/.gemini/config/hooks.json` 读 hooks，Shifu 在里面加一个 `shifu-status` 分组，其他分组原样保留；文件已存在时，第一次改动前备份成 `hooks.json.before-shifu`。
- Shifu 用自己的 tmux socket（`shifu-app`，命令行版是 `shifu`），不碰你原来的 tmux。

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

欢迎提 issue 或 pull request。

## 开发

打开 macOS 应用前可先核对配套命令行。分别运行 `"/path/to/Shifu.app/Contents/MacOS/shifu-app" --source-version` 和 `/path/to/shifu version`。两者的共享 Rust 源码一致时，输出的指纹相同。

```bash
cargo test && scripts/dev/clippy.sh
cargo build --release && bash scripts/smoke.sh
cd app && npm test && npm run build
cd app/src-tauri && cargo test
cd app && SHIFU_APP_HOME="$HOME/.shifu-dev" SHIFU_APP_SOCKET=shifu-app-dev npm run tauri dev
```

每行依次是：命令行和 hooks；冒烟：专用 socket、临时目录、假 agent；前端单测和类型检查；桌面版后端；开发模式，用单独的目录和 tmux socket。


开发时设 `SHIFU_APP_HOME`、`SHIFU_APP_SOCKET`，测试数据就不会和正在用的混在一起。


StepFun 需额外配置 Node/Pi 和订阅密钥，见[StepFun设置](STEPFUN.md)。App与配套CLI应成对更新（[更新前先看](#升级)）。后台托管脚本见[AUTOPILOT.md](AUTOPILOT.md)，不会因安装自动启动。

0.4.45 下载包另提供 opencode 与 Pi 两种 Agent（装了 `opencode` / `pi` 就出现在新建列表；用你自己的配置和账号，Shifu 不改它们的配置文件，详见[Agent 描述表](AGENTS.zh-CN.md)），装了就列出的 Aider、Goose、Amp、Cursor CLI、Factory Droid、GitHub Copilot CLI、Crush 和 `~/.shifu/app/agents.json` 里你自己的 CLI，以及[Qwen Code / Token Plan](QWEN.md)、[每日分析定时补跑](DAILY-ANALYSIS.md)和[工作区接续 / 会话恢复](WORKSPACES.md)。这些都已包含在上方下载包中。
