# 手机连接 Shifu

手机连接电脑上已经运行的 Shifu 对话。电脑运行 Agent，手机显示同一个终端并发送输入；手机关闭页面或短暂断网后，Agent 继续运行。

## 本机启动

**手机网页上写了还没发送的回复，** 重新载入网页、退出登录、停止或更新远程入口之前，先发出去或复制下来；看不见的怎么取回、已有旧版 Shifu 的还要先做什么，见[「升级」](INSTALL.zh-CN.md#升级)。

在项目目录安装一次：

```sh
bash scripts/install-remote.sh
shifu remote start
```

电脑浏览器打开 `http://127.0.0.1:3842`。在电脑终端执行下列命令查看访问码，再填入网页：

```sh
shifu remote code
```

访问码只在本机显示，不放进网址。网页登录有效 12 小时，重启远程服务后需重新登录。服务只监听本机地址。

## 手机从外网连接

1. 在电脑和手机安装 [Tailscale](https://tailscale.com/download)，登录同一个账号并连接。macOS 的网络扩展授权及账号登录由本人完成。
2. 在电脑终端运行：

   ```sh
   tailscale serve status
   ```

   先看已有配置。没有用 Serve 分享别的服务，再运行：

   ```sh
   tailscale serve --bg 3842
   ```

   已经用 Serve 分享其他服务的，不要运行上面这条：保留原入口，为 Shifu 选另一个 HTTPS 端口，例如 `tailscale serve --bg --https=8443 3842`。
3. 将命令显示的 `https://…ts.net` 地址在手机浏览器打开，填写电脑上的 Shifu 访问码。可用浏览器“添加到主屏幕”保留入口。

这里使用 Tailscale Serve 的私网 HTTPS 入口，电脑和手机都需要连接 Tailscale。参考：[Serve 官方说明](https://tailscale.com/docs/features/tailscale-serve)、[命令说明](https://tailscale.com/docs/reference/tailscale-cli/serve)。

## 在手机上操作

- 对话按任务分组，显示运行、等你回复、等你批准等状态；点开后显示原终端。
- Agent 用 `shifu ask --you` 问你的问题：列表里那个对话标着「有问题等你答」，点开它，终端上方显示完整的问题和每个选项，长的可以在里面滑动，直到你答了，或者 Agent 撤回、换成新问题。回答照旧在终端或底部的回复框里打字，这里没有按钮；问题来去不会拿走键盘，也不会动你正在写的字。终端里有批准或菜单时先处理它，那时「发送」按的回车可能直接选中里面的选项。睡着的对话（显示「已退出」）在手机上点不开，它的问题请在 Mac 上看。需要 Mac 上的 Shifu 也支持；经中继打开的网页由中继服务器提供，那里的网页文件也要更新。
- 在底部回复框输入中文或多行文字，点“发送”。收到终端写入回执后清空原稿，等待期间继续编辑的新文字会保留。
- 回复框不能用来答复批准请求：“发送”会按回车，现在的 Claude Code 会把文字留作一条消息，换成别的 Agent 可能直接批准。对话自己的输入框里没发出的字会一起发出去。
- 批准请求按原 Agent 的界面操作，使用终端键盘或下面的方向键、Enter、Esc 等按键。
- 原终端保持桌面的宽度，手机可以横向滑动查看。远程客户端不会把另一个已连接的桌面客户端挤窄。
- 页面自动尝试重连。断线期间不能发送，未确认的回复保留在当前页面；查看终端后再决定是否重发。页面不会自动重发输入。
- “退出”撤销这次登录并关闭连接，原 Agent 继续运行。0.4.37 及更早的版本会清掉写好的字，[先发出去或复制下来](INSTALL.zh-CN.md#升级)。

## 停止与更新

**手机网页上写了还没发送的回复，** 重新载入网页、退出登录、停止或更新远程入口之前，先发出去或复制下来；看不见的怎么取回、已有旧版 Shifu 的还要先做什么，见[「升级」](INSTALL.zh-CN.md#升级)。

```sh
shifu remote status
shifu remote stop
```

停止服务会关闭所有远程连接，保留 Shifu 原会话。网页及独立服务安装在 `~/.shifu/remote`，日志为 `~/.shifu/remote/server.log`。访问码保存在仅当前用户可读的文件中，不要分享访问码或整个目录。

更新前先停止远程入口，再重新运行安装命令。安装保留旧的 CLI、远程服务和网页组件，不替换 Shifu.app。

电脑需要开机、联网并保持运行；休眠时暂时无法连接，可用 Shifu 现有杯子按钮选择保持运行。重启电脑以前，先把 Agent 输入框里没发出的字发出去或复制下来，这些字不会保留；重启后需重新运行 `shifu remote start`。首版不包括推送、文件传输、远程桌面和自有扫码配对/中继。

## 开发入口

```sh
cargo build --bin shifu
cargo build --manifest-path remote/Cargo.toml
npm --prefix app run build:remote
node remote/tests/acceptance.cjs
```

接受检查使用独立 tmux socket、自己的测试程序、状态目录和浏览器上下文，不向真实 Agent 输入文字。截图和结果默认在 `target/remote-acceptance/`。
