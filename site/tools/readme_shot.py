#!/usr/bin/env python3
"""Screenshot for the README (docs/images/shifu-workspace-{zh,en}.png). Usage: readme_shot.py zh|en [workdir]

Stages an isolated demo, as tools/video/stage4.py does for the site video: a copy of the installed Shifu.app with an
unregistered bundle id (own WebKit data, notifications fail quietly), its own SHIFU_APP_HOME and tmux socket, and
panes that print crafted terminal output. No agent CLI or model runs, and the real ~/.shifu/app is never read.
The window is launched without keeping focus and captured with `screencapture -l`, which never raises it.
"""
import json, os, shutil, subprocess, sys, time

LANG = sys.argv[1]
zh = LANG == "zh"
D = sys.argv[2] if len(sys.argv) > 2 else "/tmp/shifu-readme-demo"
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
SRC_APP = os.path.expanduser("~/Applications/Shifu.app")
APP = f"{D}/ShifuDemo.app"
EXE = f"{APP}/Contents/MacOS/shifu-readme-demo"
CLI = f"{APP}/Contents/Resources/bin/shifu"
H = f"{D}/home"; SOCK = "shifu-app-readme"
OUT = f"{ROOT}/docs/images/shifu-workspace-{LANG}.png"
# HOME points at an empty folder too, so the status bar cannot show the real accounts' usage.
ENV = dict(os.environ, SHIFU_APP_HOME=H, SHIFU_APP_SOCKET=SOCK, HOME=f"{D}/user")


def sh(*a, **k):
    return subprocess.run(a, capture_output=True, text=True, **k)


def teardown():
    sh("pkill", "-f", EXE); time.sleep(1)
    sh("tmux", "-L", SOCK, "kill-server")
    shutil.rmtree(D, ignore_errors=True)
    for p in ("~/Library/WebKit/shifu-readme-demo", "~/Library/Caches/shifu-readme-demo"):
        shutil.rmtree(os.path.expanduser(p), ignore_errors=True)


teardown()
BS = f"{D}/code/billing-service"; WEB = f"{D}/code/web-app"; NT = f"{D}/notes"
for p in (f"{H}/agents", f"{H}/layouts", f"{D}/scripts", BS, WEB, NT):
    os.makedirs(p, exist_ok=True)

# The installed app without its Info.plist and with a renamed executable: macOS then treats it as an unbundled
# program (own WebKit data under the executable's name, notifications fail quietly), and Shifu calls itself plain
# "Shifu" (a copy with another bundle id would say "Shifu 测试"). Re-signed ad hoc after the change.
sh("ditto", SRC_APP, APP)
version = sh("plutil", "-extract", "CFBundleShortVersionString", "raw", f"{APP}/Contents/Info.plist").stdout.strip()
os.remove(f"{APP}/Contents/Info.plist")
shutil.rmtree(f"{APP}/Contents/_CodeSignature", ignore_errors=True)
os.rename(f"{APP}/Contents/MacOS/shifu-app", EXE)
sh("codesign", "--force", "-s", "-", EXE)
os.makedirs(f"{D}/user", exist_ok=True)

open(f"{H}/tmux.conf", "w").write(
    'set -g status off\nset -s escape-time 10\nset -g default-terminal "tmux-256color"\n'
    'set -g window-size latest\nsetw -g aggressive-resize on\nsetw -g remain-on-exit on\n'
    'set -as terminal-features ",*:RGB"\n')

E = "\x1b"
R, BD = f"{E}[0m", f"{E}[1m"
OR, GR, RD, BL, YL, GY, PU, CY = (f"{E}[38;5;{n}m" for n in (173, 114, 174, 111, 221, 245, 141, 80))
GD = f"{E}[38;2;190;235;195;48;2;22;58;32m"; RDD = f"{E}[38;2;240;190;190;48;2;72;26;30m"
t = lambda a, b: a if zh else b

claude = [
    f"{OR}✻{R} {BD}Claude Code{R}  {GY}~/code/billing-service{R}", "",
    f"{GY}>{R} " + t("给 /api/* 加限流，每个 key 每分钟 120 次", "Rate-limit /api/*: 120 req/min per key"), "",
    f"{GR}⏺{R} " + t("先看中间件是怎么挂的。", "First, how the middleware is wired."),
    f"{GR}⏺{R} {BD}Read{R}(src/middleware/index.ts)", f"  {GY}⎿  Read 48 lines{R}",
    f"{GR}⏺{R} {BD}Update{R}(src/middleware/rateLimit.ts)",
    f"  {RDD}- const max = 600;                      {R}",
    f"  {GD}+ const limiter = new SlidingWindow({{   {R}",
    f"  {GD}+   windowMs: 60_000, max: 120,         {R}",
    f"  {GD}+   key: (req) => req.get(\"x-api-key\"),  {R}",
    f"  {GD}+ }});                                   {R}",
    f"{GR}⏺{R} {BD}Bash{R}(npm test -- rateLimit)", f"  {GY}⎿{R}  {GR}✓ 18 passed{R} {GY}(1.9s){R}",
    f"{GR}⏺{R} " + t("已完成：超出限额返回 429，并带 Retry-After。", "Done: past the limit /api/* returns 429"),
    "  " + t("改动在 src/middleware/。", "with Retry-After. Changes in src/middleware/."),
]
codex = [
    f"{BD}>_ OpenAI Codex{R}  {GY}~/code/billing-service{R}", "",
    f"{GY}›{R} " + t("升级依赖，测试通过后推送。", "Upgrade deps; push once tests pass."), "",
    f"{GY}•{R} {BD}Ran{R} npm outdated", f"  {GY}└ 14 packages have newer versions{R}",
    f"{GY}•{R} {BD}Edited{R} package.json {GR}(+14{R} {RD}-14){R}",
    f"{GY}•{R} {BD}Ran{R} npm test", f"  {GY}└{R} {GR}✓ 186 passed{R} {GY}(12.4s){R}",
    f"{GY}•{R} {BD}Ran{R} git commit -m \"chore: upgrade deps\"", f"  {GY}└ [chore/upgrade-deps 3f9c2a1] 2 files{R}", "",
    f"{BD}Would you like to run the following command?{R}", "",
    f"  {GY}${R} {CY}git push origin chore/upgrade-deps{R}", "",
    f"{CY}› 1. Yes, proceed{R}", "  2. Yes, and don't ask again for this command",
    "  3. No, and tell Codex what to do differently", "",
    f"{GY}Press enter to confirm or esc to cancel{R}",
]
kimi = [
    f"{BL}●{R} {BD}Kimi Code{R}  {GY}~/code/billing-service{R}", "",
    f"{BL}>{R} " + t("给限流写个压测脚本。", "Load-test the limiter at 150 req/min."), "",
    f"{GR}✓{R} {BD}ReadFile{R} package.json",
    f"{GR}✓{R} {BD}WriteFile{R} bench/rate-limit.k6.js",
    f"    {GR}+ scenarios: {{ burst: {{ rate: 150,{R}", f"    {GR}+   timeUnit: \"1m\", duration: \"3m\" }} }}{R}",
    f"{YL}⠹{R} {BD}Shell{R} k6 run bench/rate-limit.k6.js", "",
    f"{PU}⠼{R} {GY}" + t("压测进行中：每分钟 150 次请求 (38s)", "Running burst scenario: 150 req/min (38s)") + R,
]


def pane(name, lines):
    body = "".join(f"printf '%s\\n' '{l.replace(chr(39), chr(39) + chr(92) + chr(39) + chr(39))}'\n" for l in lines)
    path = f"{D}/scripts/{name}.sh"
    # print only once the app has attached and sized the pane (it starts at 160 columns)
    open(path, "w").write("#!/bin/bash\nprintf '\\033[?25l'\nwhile [ \"$(tput cols)\" -ge 160 ]; do sleep 0.1; done\n"
                          "sleep 0.5; clear\n" + body + "exec sleep 864000\n")
    os.chmod(path, 0o755)
    return path


scripts = {"claude-ratelimit": pane("claude-ratelimit", claude), "codex-deps": pane("codex-deps", codex),
           "kimi-bench": pane("kimi-bench", kimi)}
now = int(time.time())
L = dict(rl=t("滑动窗口限流", "Sliding-window limiter"), cx=t("升级依赖", "Dependency upgrade"),
         km=t("限流压测", "Load test"), login=t("登录重定向", "Login redirect"),
         dark=t("深色模式", "Dark mode"), vec=t("向量数据库调研", "Vector DB research"),
         weekly=t("第 48 周周报", "Week 48 report"))
agents = [  # name, kind, cwd, status, label, seconds ago, waiting_for
    ("claude-ratelimit", "claude", BS, "needs_reply", L["rl"], 40,
     t("限流已接好，18 个测试通过。", "Rate limit is in; 18 tests pass.")),
    ("codex-deps", "codex", BS, "needs_approval", L["cx"], 70, "git push origin chore/upgrade-deps"),
    ("kimi-bench", "kimi", BS, "running", L["km"], 140, None),
    ("claude-login", "claude", WEB, "needs_reply", L["login"], 240,
     t("session cookie 要设 SameSite=Lax 还是 Strict？", "Should the session cookie use SameSite=Lax or Strict?")),
    ("agy-dark", "antigravity", WEB, "running", L["dark"], 300, None),
    ("codex-vec", "codex", NT, "idle", L["vec"], 780, None),
    ("claude-weekly", "claude", NT, "running", L["weekly"], 180, None),
]
tmux = ["tmux", "-L", SOCK, "-f", f"{H}/tmux.conf"]
for name, kind, cwd, status, label, ago, waiting in agents:
    shell = scripts.get(name) or "printf '\\033[?25l'; clear; exec sleep 864000"
    out = sh(*tmux, "new-session", "-d", "-P", "-F", "#{pane_id} #{window_id}", "-s", name, "-c", cwd,
             "-x", "200", "-y", "50", shell, check=True).stdout.split()
    rec = dict(name=name, kind=kind, command=kind, cwd=cwd, created_at=now - 5400, status=status,
               status_since=now - ago, window_id=out[1], pane_id=out[0], session_id=None, last_message=None, label=label)
    if waiting:
        rec["waiting_for"] = waiting
    json.dump(rec, open(f"{H}/agents/{name}.json", "w"), ensure_ascii=False)

tn = [t("给 API 加限流", "Add API rate limiting"), t("修复登录重定向", "Fix login redirect"),
      t("设置页深色模式", "Dark mode for settings"), t("调研三个开源向量数据库", "Compare 3 vector databases"),
      t("整理会议纪要成周报", "Turn meeting notes into a weekly report")]
tasks = [("t1", BS, tn[0], ["claude-ratelimit", "codex-deps", "kimi-bench"]), ("t2", WEB, tn[1], ["claude-login"]),
         ("t3", WEB, tn[2], ["agy-dark"]), ("t4", NT, tn[3], ["codex-vec"]), ("t5", NT, tn[4], ["claude-weekly"])]
json.dump({"current": "t1", "project_order": [BS, WEB, NT],
           "tasks": [dict(id=i, project=pr, name=n, auto_name=False, created_at=now - 9000 + k * 1000, agents=a)
                     for k, (i, pr, n, a) in enumerate(tasks)]},
          open(f"{H}/tasks.json", "w"), ensure_ascii=False)
json.dump({"agent_permissions": "agent"}, open(f"{H}/settings.json", "w"))


def panel(name):
    return {"id": name, "contentComponent": "terminal", "tabComponent": "agent", "params": {"agent": name}, "title": name}


json.dump({
    "grid": {"root": {"type": "branch", "size": 800, "data": [
        {"type": "branch", "size": 560, "data": [
            {"type": "leaf", "size": 470, "data": {"views": ["claude-ratelimit"], "activeView": "claude-ratelimit", "id": "1"}},
            {"type": "leaf", "size": 330, "data": {"views": ["kimi-bench"], "activeView": "kimi-bench", "id": "2"}}]},
        {"type": "leaf", "size": 560, "data": {"views": ["codex-deps"], "activeView": "codex-deps", "id": "3"}}]},
        "width": 1120, "height": 800, "orientation": "HORIZONTAL"},
    "panels": {n: panel(n) for n in ("claude-ratelimit", "kimi-bench", "codex-deps")},
    "activeGroup": "3",
}, open(f"{H}/layouts/t1.json", "w"))


WIN_SWIFT = """
import CoreGraphics
let pid = Int32(CommandLine.arguments[1])!
let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly], kCGNullWindowID) as! [[String: Any]]
for w in list where (w["kCGWindowOwnerPID"] as? Int32) == pid && (w["kCGWindowLayer"] as? Int) == 0 {
    let b = w["kCGWindowBounds"] as! [String: Any]
    print(w["kCGWindowNumber"]!, b["Width"]!, b["Height"]!); break
}
"""


def win():
    """The demo's main window (id, width, height), found by its process id: an unbundled program has no bundle id."""
    out = sh("swift", "-e", WIN_SWIFT, str(proc.pid)).stdout.split()
    return dict(id=int(out[0]), width=out[1], height=out[2]) if out else None


prev = sh("lsappinfo", "front").stdout.strip()
prev_bid = sh("lsappinfo", "info", "-only", "bundleid", prev).stdout.split('"')[-2] if prev else ""
lang_args = ["-AppleLanguages", "(zh-Hans)" if zh else "(en-US)"]
proc = subprocess.Popen([EXE, *lang_args], cwd=D, env=ENV, stdout=open(f"{D}/app.log", "a"), stderr=subprocess.STDOUT,
                 start_new_session=True)
w = None
for _ in range(30):
    time.sleep(0.5)
    w = win()
    if w:
        break
if prev_bid:
    sh("open", "-b", prev_bid)
if not w:
    print(open(f"{D}/app.log").read()[-1500:]); teardown(); sys.exit("demo window did not appear")
print("window", json.dumps(w, ensure_ascii=False))
time.sleep(9)  # layout restore, pane sizing, status bar
sh("screencapture", "-x", "-o", "-l", str(w["id"]), OUT)
print("app", version, "->", OUT)
if "--keep" not in sys.argv:
    teardown()
