# Qwen Code / Bailian Token Plan

[中文](#中文) / [English](#english)

## 中文

**这台 Mac 上已有旧版 Shifu 的，** 更新、重启它或安装更新的 `shifu` 命令之前，先做好[「升级」](INSTALL.zh-CN.md#升级)里列的事。

新建任务和添加会话时可选 Qwen Code，支持模型选择、运行状态和继续原会话。下载包已包含此入口；App 和 CLI 应配套更新。

先安装并准备自己的 Qwen Code CLI；本次集成使用 0.27.4。Shifu 不分发 Qwen 程序或订阅密钥。入口固定使用百炼 Token Plan 地址 `https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1`，不回退到按量接口，也不允许用额外启动参数替换鉴权或地址。

密钥按以下顺序读取：

1. 当前进程的 `DASHSCOPE_API_KEY` 环境变量。
2. 本人准备的 `~/.config/secrets/dashscope.env` 中的 `DASHSCOPE_API_KEY=...`。可带 `export ` 和成对的单/双引号；这是纯文本配置，只读取该赋值，不执行 shell 内容。文件由本人管理，用文本编辑器创建（不要用 `echo`，那会把密钥留在终端历史里），建议权限为 `600`。
3. 环境和文件均无密钥时，调用兼容本地密钥库 `$HOME/.local/bin/hk run 'Qwen · Shifu' -- ...`。hk 不随 Shifu 分发；没有该工具时使用前两种方式。

文件入口用于桌面/tmux 启动没有继承交互式 shell 环境的情况。Shifu 不创建该密钥文件，也不会把密钥值写进生成的模型设置、启动参数或仓库。

完成设置后可运行：

```sh
shifu qwen
shifu qwen --model qwen3.8-flash
```

也可在「＋」选择 Qwen Code。默认选 `auto`；内置目录另外列出 Qwen4 Max、Qwen4 Max Preview、Qwen3.8 Max、Qwen3.8 Flash，实际可用性由账号和套餐决定，不表示每项都已做在线调用验证。恢复时沿用准确会话 ID 和已选模型。

在 App 里开的 Qwen Code 按你在 App 里选的权限启动：选「免确认（全权）」时用 `--approval-mode yolo`，文件与命令不逐项请求批准；选「按 Agent 自己的设置」时，由 Qwen 自己请求批准。在终端里直接运行 `shifu qwen` 时，看的是 `~/.shifu/settings.json` 里的 `agent_permissions`（见[权限模式](INSTALL.zh-CN.md)）；想确定它会询问，就运行 `shifu qwen --approval-mode default`。Qwen 配置、会话和状态 hooks 使用当前 `SHIFU_HOME/qwen` 的独立目录；默认关闭自动更新、遥测和使用统计。项目 AGENTS.md、CLAUDE.md、QWEN.md 照常读取。装了百炼 CLI（`bl`）并运行过一次 `bl auth login --console` 时，侧栏显示订阅额度和当天用量；历史全文搜索和专用自动驾驶尚未适配。

## English

**With an older Shifu on this Mac,** do what [Upgrading](INSTALL.md#upgrading) lists before you update or restart it or install a newer `shifu` command.

The new-task and add-session pickers offer Qwen Code, including model selection, lifecycle status and exact-session resume. The release package includes it; update the app and CLI together.

Provide your own Qwen Code CLI and subscription. This integration uses Qwen Code 0.27.4 and pins the Bailian Token Plan endpoint `https://token-plan.cn-beijing.maas.aliyuncs.com/compatible-mode/v1`. It does not fall back to a pay-as-you-go endpoint or accept credential/base-URL overrides in extra launch arguments.

Credentials are read in order from the process's `DASHSCOPE_API_KEY`, then an optional user-managed `~/.config/secrets/dashscope.env`, then a compatible `$HOME/.local/bin/hk run 'Qwen · Shifu' -- ...` launcher. The env file accepts `DASHSCOPE_API_KEY=...`, optionally prefixed by `export ` and enclosed in matching quotes. Its contents are parsed, never executed. The file is plaintext, should be mode `600`, and is not created by Shifu. hk is not bundled; use environment or file configuration if you do not have it.

The file option covers desktop/tmux launches that do not inherit interactive shell configuration. The key value is not written into generated model settings, command arguments or the repository. After setup, use the commands above or select Qwen Code in the “+” picker.

The default model is `auto`. The embedded catalog also lists Qwen4 Max, Qwen4 Max Preview, Qwen3.8 Max and Qwen3.8 Flash; access depends on the account and plan, and the list is not a claim that every model has been exercised online. Resume keeps the exact conversation and chosen model.

Qwen Code started from the app uses the permission setting you chose there: in no-confirmation mode with `--approval-mode yolo`, which allows file and command tools without individual approval; with Agent's own settings, Qwen asks for approval itself. `shifu qwen` typed in a terminal goes by `agent_permissions` in `~/.shifu/settings.json` instead (see [permission mode](INSTALL.md)); to be sure that it asks, run `shifu qwen --approval-mode default`. Configuration, sessions and hooks use an isolated `SHIFU_HOME/qwen` directory. Automatic updates, telemetry and usage statistics default to off; project AGENTS.md, CLAUDE.md and QWEN.md remain available. With the Bailian CLI (`bl`) installed and signed in once with `bl auth login --console`, the sidebar shows the subscription quota and the day's usage; transcript search and dedicated autopilot are not integrated.
