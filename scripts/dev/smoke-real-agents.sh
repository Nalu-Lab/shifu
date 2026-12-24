#!/bin/sh
# Real-agent smoke test, run before each release (docs/RELEASING.md): a freshly built shifu starts a real Claude Code
# and a real Codex, with the person's own logins, and checks the flows unit tests cannot reach.
#
#   1  Codex in Bypass mode starts with no "Hooks need review" question.
#   2  Claude Code in a project starts and answers a trivial prompt.
#   3  `shifu ask --you` from Claude: it asks with options and ends its turn; `shifu reply` (run as the person, from
#      outside any conversation) reaches it as "Answer to <id>: ..." and it carries on.
#   4  The same for Codex.
#   5  A remembered read folder (#433): a new Claude conversation in that project reads a file there without asking.
#
# Each scenario prints PASS or FAIL with a short reason; the panes and the Shifu state are saved in a log folder.
# It costs real API use (Eddie approved it for this test on 2026-12-16, #454): one Claude conversation for 2 and 3,
# one for 5 and one Codex conversation for 1 and 4, on the cheapest models (SMOKE_CLAUDE_MODEL, SMOKE_CODEX_MODEL),
# with prompts of one line.
#
# What it never touches: the Shifu that is running (its own SHIFU_HOME and every other Shifu folder are temporary, its
# tmux servers have a private socket folder, SHIFU_SOCKET, SHIFU_ID, TMUX and TMUX_PANE of the caller are dropped), the
# relay, any window. It reads no credential: the agents find their own logins (Claude's in the login keychain, which
# only the real HOME reaches; Codex's in ~/.codex/auth.json, which Codex rewrites by renaming on a token refresh, so a
# copy or a link elsewhere could leave the person's login stale). That is why HOME and CODEX_HOME stay the person's.
# What the agents then write there, measured on 2026-12-16 (Claude Code 2.1.348, Codex 0.178):
# - removed again at the end, being this run's alone: Claude's transcripts of the run's project folders
#   (~/.claude/projects/<folder>/), its ~/.claude/file-history/<session>/ and ~/.claude/session-env/<session>/; Codex's
#   transcripts (~/.codex/sessions/.../rollout-*.jsonl), shell snapshots and per-thread lock files;
# - left, and listed in the summary: a project entry per run folder in ~/.claude.json (and in the backups Claude makes
#   of it in ~/.claude/backups/), the prompts in ~/.claude/history.jsonl, one line per Codex conversation in
#   ~/.codex/session_index.jsonl. Others write these files at the same moment, so the script does not rewrite them.
# Codex is told to keep its databases and logs in the run's own folder (sqlite_home, log_dir) and no prompt history
# (history.persistence). See scripts/dev/smoke_agent_files.py for how the run's files are told from everyone else's.
#
# Usage: scripts/dev/smoke-real-agents.sh [--logs <folder>] [--only <n,n,...>]
#   --logs   where the run's log folder is made (default: the temporary folder); the folder is kept and printed.
#   --only   run only these scenarios (1 and 4 share a Codex conversation, 2 and 3 a Claude one).
# Exit status: 0 when every scenario that ran passed, 1 when one failed, 2 when it could not start.
set -u

repo=$(cd "$(dirname "$0")/../.." && pwd -P)
logs_parent=${TMPDIR:-/tmp}
only=1,2,3,4,5
while [ $# -gt 0 ]; do
  case $1 in
    --logs|--only)
      [ $# -ge 2 ] && [ -n "$2" ] || { echo "smoke-real-agents: $1 needs a value (--only takes scenario numbers 1 to 5)" >&2; exit 2; }
      if [ "$1" = --logs ]; then logs_parent=$2; else only=$2; fi
      shift 2 ;;
    -h|--help) sed -n '2,/^set -u/p' "$0" | sed '$d; s/^# \{0,1\}//'; exit 0 ;;
    *) echo "smoke-real-agents: unknown argument $1" >&2; exit 2 ;;
  esac
done
case ",$only," in
  *,,*|*[!0-9,]*|*[06-9]*|*[0-9][0-9]*) echo "smoke-real-agents: --only takes scenario numbers 1 to 5, like 1,4" >&2; exit 2 ;;
esac
wants() { case ",$only," in *",$1,"*) return 0 ;; *) return 1 ;; esac; }
# The person's home is where the agents' files are looked for and cleaned up afterwards.
case ${HOME-} in /*) ;; *) echo "smoke-real-agents: HOME is not set to a folder" >&2; exit 2 ;; esac
# The agents' own folders must be the default ones: the cleanup looks there, and so does Shifu for their transcripts.
for v in CODEX_HOME CLAUDE_CONFIG_DIR; do
  eval "val=\${$v-}"
  [ -n "$val" ] && { echo "smoke-real-agents: $v is set; run it with the agents' default folders" >&2; exit 2; }
done

claude_model=${SMOKE_CLAUDE_MODEL:-haiku}
codex_model=${SMOKE_CODEX_MODEL:-gpt-6-luna}
start_timeout=${SMOKE_START_TIMEOUT:-120}
turn_timeout=${SMOKE_TURN_TIMEOUT:-180}

for tool in claude codex python3 cargo; do
  command -v "$tool" >/dev/null 2>&1 || { echo "smoke-real-agents: $tool is not on PATH" >&2; exit 2; }
done

# --- The build under test --------------------------------------------------------------------------------------------
# The commit under test, as it is when the build starts; the summary refuses to name it if the checkout changes.
tested=$(cd "$repo" && git rev-parse --short HEAD 2>/dev/null)
tree_state() { (cd "$repo" && git rev-parse HEAD && git status --porcelain --untracked-files=no) 2>/dev/null | shasum; }
tested_state=$(tree_state)
echo "Building shifu and the smoke helper in $repo ..."
# The executables are the ones this build reports (wherever the target folder or a --target puts them), never an
# older build lying around.
built=$(cd "$repo" && cargo build --quiet --message-format=json-render-diagnostics --bin shifu --example smoke_helper \
  | python3 -c '
import json, sys
exe = {}
for line in sys.stdin:
    try:
        m = json.loads(line)
    except ValueError:
        continue
    if m.get("reason") == "compiler-artifact" and m.get("executable"):
        exe[m["target"]["name"]] = m["executable"]
print(exe.get("shifu", ""))
print(exe.get("smoke_helper", ""))
') || { echo "smoke-real-agents: build failed" >&2; exit 2; }
bin=$(printf '%s\n' "$built" | sed -n 1p)
helper=$(printf '%s\n' "$built" | sed -n 2p)
[ -n "$bin" ] && [ -x "$bin" ] && [ -n "$helper" ] && [ -x "$helper" ] \
  || { echo "smoke-real-agents: the build did not report its executables" >&2; exit 2; }

# --- Isolation -------------------------------------------------------------------------------------------------------
# Everything this run makes lives in three folders mktemp creates now; only those (and, in clean_agent_files, what the
# agents made for this run's own folders and sessions) are ever removed.
t=$(mktemp -d "${TMPDIR:-/tmp}/smoke-real-XXXXXX") || exit 2
t=$(cd "$t" && pwd -P)
# tmux keeps its socket under TMUX_TMPDIR; a socket path has about 100 characters, so this one is short.
s=$(mktemp -d /tmp/smoke-tmux-XXXXXX) || { rmdir "$t"; exit 2; }
mkdir -p "$logs_parent" && log=$(mktemp -d "$logs_parent/smoke-real-agents-XXXXXX") || { rmdir "$t" "$s"; exit 2; }
log=$(cd "$log" && pwd -P)
token=$(basename "$t")
stamp=$t/.started
: > "$stamp"
pump_pid=

names=$(LC_ALL=C awk 'BEGIN { for (k in ENVIRON) if (k ~ /^(SHIFU_[A-Za-z0-9_]+|CLAUDECODE|CLAUDE_CODE_[A-Za-z0-9_]+|CLAUDE_PID|CLAUDE_EFFORT|CODEX_(THREAD_ID|SANDBOX[A-Za-z0-9_]*|INTERNAL_[A-Za-z0-9_]+|MANAGED_[A-Za-z0-9_]+)|ORCA_[A-Za-z0-9_]+)$/) print k }') || {
  echo 'smoke-real-agents: could not list the environment' >&2; exit 2
}
# The caller may be a Shifu conversation, a Claude Code or a Codex session: none of their own variables reach this
# Shifu or the agents it starts (they would point at the running Shifu, or make the agent think it is a sub-agent).
for v in $names; do unset "$v"; done
unset TMUX TMUX_PANE
export SHIFU_HOME="$t/home" SHIFU_APP_HOME="$t/app" SHIFU_COMPUTER_HOME="$t/computer" \
  SHIFU_COMPUTER_TEST_FIXED_HOME="$t/home/computer-fixed" SHIFU_BROWSER_HOME="$t/browser" \
  SHIFU_REMOTE_HOME="$t/remote" SHIFU_REMOTE_LAUNCH_DIR="$t/launch" TMUX_TMPDIR="$s"
# An app server by name (`app_session::app_socket`): `shifu new` starts conversations the way the desktop app does,
# which is the layout `shifu ask --you`, `shifu reply` and the remembered read folders work in.
export SHIFU_SOCKET=shifu-app-smoke SHIFU_APP_SHIFU="$bin"
export PATH="$(dirname "$bin"):$PATH"
mkdir -p "$SHIFU_HOME"

# --- Agent files in the real home ------------------------------------------------------------------------------------
# What the agents wrote for this run under ~/.claude, ~/.claude.json and ~/.codex is listed, and only what the run alone
# created there (its conversations' transcripts, shell snapshots and per-session files) is removed: see
# scripts/dev/smoke_agent_files.py. Shared files (Claude's prompt history and config, Codex's session index) keep the
# run's lines: other conversations write them at the same moment, and rewriting them could lose theirs.
clean_agent_files() {
  [ -f "$stamp" ] || return 0
  python3 "$repo/scripts/dev/smoke_agent_files.py" "$HOME" "$stamp" "$t" "$log" || cleanup_failed=yes
}

tmux_bin() { cat "$SHIFU_HOME/tmux-bin" 2>/dev/null || command -v tmux; }

# Stops the pump and the private tmux server (the agents end with their panes), then deals with the agents' files.
# Runs once: at the end of the run, or on any earlier exit.
finished=no
checkout_moved=no
cleanup_failed=no
server_left=no
# process_tree <pid>...: those processes and all their descendants, now.
process_tree() {
  [ $# -eq 0 ] && return 0
  table=$(ps -axo pid=,ppid=) && [ -n "$table" ] || return 1
  printf '%s\n' "$table" | python3 -c '
import sys
children = {}
for line in sys.stdin:
    pid, ppid = line.split()
    children.setdefault(ppid, []).append(pid)
seen, todo = set(), list(sys.argv[1:])
while todo:
    p = todo.pop()
    if p not in seen:
        seen.add(p)
        todo.extend(children.get(p, []))
print(" ".join(sorted(seen, key=int)))
' "$@"
}
# still_running <pid>...: those of them that are still running, on one line.
still_running() {
  for p in "$@"; do kill -0 "$p" 2>/dev/null && printf ' %s' "$p"; done
}
# server_gone <socket>: nothing listens on it any more (connecting is refused, or the socket is gone).
server_gone() {
  python3 -c '
import errno, socket, sys
s = socket.socket(socket.AF_UNIX)
try:
    s.connect(sys.argv[1])
except OSError as e:
    sys.exit(0 if e.errno in (errno.ECONNREFUSED, errno.ENOENT) else 1)
sys.exit(1)
' "$1"
}
finish() {
  [ $finished = yes ] && return 0
  finished=yes
  [ -n "$pump_pid" ] && kill "$pump_pid" 2>/dev/null
  for server in smoke-person "$SHIFU_SOCKET"; do
    [ -S "$s/tmux-$(id -u)/$server" ] || continue
    # The processes in its panes and everything they started (the agents and their tools), to wait for after the server
    # is gone. If the server cannot be asked, nothing is known about them: cleanup is not confirmed.
    if ! panes=$("$(tmux_bin)" -L "$server" list-panes -a -F '#{pane_pid}' 2>/dev/null); then
      server_gone "$s/tmux-$(id -u)/$server" || server_left=yes
    fi
    pane_pids=$(process_tree $panes) || server_left=yes
    "$(tmux_bin)" -L "$server" kill-server 2>/dev/null
    # The agents get SIGHUP with their panes; give them a moment to write their last lines before their files go.
    sleep 3
    # Gone only when its socket refuses a connection (tmux leaves the socket file behind; a tmux client that failed
    # to reach the server says nothing about it).
    # Up to 20 seconds more for its agents to finish after SIGHUP.
    waited=0
    while [ $waited -lt 20 ] && [ -n "$(still_running $pane_pids)" ]; do
      sleep 1; waited=$((waited + 1))
    done
    alive=$(still_running $pane_pids)
    if [ $server_left = yes ] || ! server_gone "$s/tmux-$(id -u)/$server" || [ -n "$alive" ]; then
      # Still running: its agents would keep running and writing. Nothing is deleted, so it can still be reached.
      server_left=yes
      echo "smoke-real-agents: the private tmux server $server or its agents (${alive# }) did not stop. Stop them with:" >&2
      echo "  TMUX_TMPDIR=$s $(tmux_bin) -L $server kill-server; kill${alive:- <none>}" >&2
      echo "then delete $t and $s; nothing was deleted." >&2
    fi
  done
  [ $server_left = yes ] && return 0
  # Shifu's own records of the run (conversations, questions, queued messages), for reading a failure afterwards.
  mkdir -p "$log/shifu-home"
  for d in agents asks inbox; do [ -d "$SHIFU_HOME/$d" ] && cp -R "$SHIFU_HOME/$d" "$log/shifu-home/"; done
  clean_agent_files
}
cleanup() {
  status=$?
  # Shutting down is not interrupted half-way: a second Ctrl-C must not leave agents running with their sockets gone.
  trap - EXIT
  trap '' INT TERM HUP
  finish
  if [ $server_left = yes ]; then
    echo "Logs: $log"
    exit 1
  fi
  rm -rf "$t" "$s"
  echo "Logs: $log"
  exit "$status"
}
trap cleanup EXIT
trap 'exit 130' INT TERM HUP

# --- Shifu and agent helpers -----------------------------------------------------------------------------------------
shifu() { "$bin" "$@"; }

die() { echo "smoke-real-agents: $1; stopping" >&2; exit 2; }
set_permissions() { # bypass | own
  python3 - "$SHIFU_HOME/settings.json" "$1" <<'EOF'
import json, os, sys
path, mode = sys.argv[1], sys.argv[2]
try:
    data = json.load(open(path))
except FileNotFoundError:
    data = {}
data["agent_permissions"] = mode
data.pop("permissions_ask", None)
data["guide_done"] = True
open(path + ".new", "w").write(json.dumps(data))
os.replace(path + ".new", path)
EOF
}

# row <name> <python expression on r>: a field of the conversation's `shifu status --json` row ('' when absent).
row() {
  shifu status --json 2>/dev/null | python3 -c '
import json, sys
name, expr = sys.argv[1], sys.argv[2]
for r in json.load(sys.stdin):
    if r["name"] == name:
        v = eval(expr, {}, {"r": r})
        print("" if v is None else v)
' "$1" "$2"
}

# last_has <name> <text>: the conversation's last message (as Shifu's hooks recorded it) contains the text.
# last_is <name> <text>: it is that text, or a sum with it as the result ("17 + 25 = 42"), give or take case, spaces
# and a final full stop.
last_has() {
  shifu status --json 2>/dev/null | python3 -c '
import json, sys
sys.exit(0 if any(r["name"] == sys.argv[1] and sys.argv[2] in (r.get("last_message") or "") for r in json.load(sys.stdin)) else 1)
' "$1" "$2"
}
last_is() {
  shifu status --json 2>/dev/null | python3 -c '
import json, sys
norm = lambda t: " ".join((t or "").split()).rstrip(".").strip("`*").lower()
want = norm(sys.argv[2])
said = [norm(r.get("last_message")) for r in json.load(sys.stdin) if r["name"] == sys.argv[1]]
sys.exit(0 if any(text == want or text.endswith("= " + want) for text in said) else 1)
' "$1" "$2"
}

# start <agent> <project> <extra words...>: starts a conversation, prints its name.
start() {
  agent=$1 dir=$2; shift 2
  before=$(shifu status --json 2>/dev/null | python3 -c 'import json,sys; print(" ".join(r["name"] for r in json.load(sys.stdin)))' 2>/dev/null)
  shifu new "$agent" "$dir" -- "$@" >> "$log/shifu-new.log" 2>&1 || return 1
  shifu status --json | python3 -c '
import json, sys
before = sys.argv[1].split()
for r in json.load(sys.stdin):
    if r["name"] not in before and r["cwd"] == sys.argv[2]:
        print(r["name"])
' "$before" "$dir"
}

screen() { shifu read "$1" 400 2>/dev/null; }
save_screen() { screen "$1" > "$log/$2.pane.txt"; shifu status --json > "$log/$2.status.json" 2>/dev/null; }

# wait_for <seconds> <command...>: runs the command every second until it succeeds or time runs out.
wait_for() {
  limit=$1; shift
  end=$(( $(date +%s) + limit ))
  while [ "$(date +%s)" -lt "$end" ]; do
    "$@"
    case $? in 0) return 0 ;; 2) return 1 ;; esac
    sleep 1
  done
  return 1
}

pane_has() { screen "$1" | grep -Fq -- "$2"; }
status_is() { [ "$(row "$1" 'r["status"]')" = "$2" ]; }
turn_over() { s_=$(row "$1" 'r["status"]'); [ "$s_" = idle ] || [ "$s_" = needs_reply ]; }

# The question Claude itself asks before a folder's first conversation ("Is this a project you created or one you
# trust?", default "No, exit") belongs to Claude, not Shifu: it is answered here once, in this private tmux, with
# "Yes, I trust this folder", and named in the summary.
# Claude drops keys in the first fifth of a second after it draws the question, so Enter waits until the pointer is
# seen on Yes: on "No, exit" it would end the conversation.
claude_ready() {
  name=$1
  if [ ! -e "$t/trusted-$name" ] && screen "$name" | grep -Fq "Yes, I trust this folder"; then
    if screen "$name" | grep -Eq "❯ *Yes, I trust this folder"; then
      : > "$t/trusted-$name"
      echo "Answered Claude's own folder-trust question (Yes) for $(row "$name" 'r["cwd"]')" >> "$log/notes.txt"
      "$(tmux_bin)" -L "$SHIFU_SOCKET" send-keys -t "$(pane_of "$name")" Enter
    else
      "$(tmux_bin)" -L "$SHIFU_SOCKET" send-keys -t "$(pane_of "$name")" Down
    fi
    return 1
  fi
  [ "$(row "$name" 'r["status"]')" = exited ] && return 2
  turn_over "$name"
}
# Codex is ready when its composer shows with no dialog over it, as `bridge::codex_startup_prompt` judges it, or once
# Shifu's hooks say its turn is over.
codex_dialog() { screen "$1" | grep -Eq "Hooks need review|need review|Do you trust|Would you like|Enter to confirm|› 1\."; }
# Ready is Shifu's word for it (idle once Codex's composer takes input, see bridge::codex_startup_prompt), with
# Codex's empty composer on screen and no question of its own. A dead pane stays on screen; its last picture is no sign of a running Codex.
codex_ready() {
  [ "$(row "$1" 'r["status"]')" = exited ] && return 2
  turn_over "$1" && ! codex_dialog "$1" && pane_has "$1" "Ask Codex to do anything"
}
# used_read <name> <file>: the conversation's Claude transcript has a Read of exactly that file, and no other tool use.
used_read() {
  sid=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1])).get("session_id") or "")' \
    "$SHIFU_HOME/agents/$1.json" 2>/dev/null)
  cwd=$(row "$1" 'r["cwd"]')
  [ -n "$sid" ] || return 1
  python3 -c '
import json, os, re, sys
home, cwd, sid, want = sys.argv[1:]
path = os.path.join(home, ".claude/projects", re.sub(r"[^A-Za-z0-9]", "-", cwd), sid + ".jsonl")
tools = []
for line in open(path, encoding="utf-8", errors="replace"):
    try:
        entry = json.loads(line)
    except ValueError:
        continue
    content = (entry.get("message") or {}).get("content") if isinstance(entry, dict) else None
    for part in content if isinstance(content, list) else []:
        if isinstance(part, dict) and part.get("type") == "tool_use":
            tools.append((part.get("name"), (part.get("input") or {}).get("file_path")))
sys.exit(0 if tools and all(t == ("Read", want) for t in tools) else 1)
' "$HOME" "$cwd" "$sid" "$2" 2>/dev/null
}
pane_of() { python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["pane_id"])' "$SHIFU_HOME/agents/$1.json"; }

results=
total_fail=0
report() { # <n> <PASS|FAIL|SKIP> <reason>
  line=$(printf '%-2s %-4s %s' "$1" "$2" "$3")
  echo "$line"
  results="$results$line
"
  [ "$2" = FAIL ] && total_fail=$((total_fail + 1))
  return 0
}
prompts=0
tell() { prompts=$((prompts + 1)); shifu tell "$1" "$2" >> "$log/tell.log" 2>&1; }

# The ask/answer round trip (scenarios 3 and 4) for conversation <name> of kind <label>.
ask_round_trip() {
  n=$1 name=$2 label=$3
  tell "$name" "Smoke test of Shifu. Run this shell command exactly once: shifu ask --you --option red --option blue 'Smoke test: which color?' Then end your turn. When a message 'Answer to <id>: <color>' arrives, reply with only the word ACK and the color in capital letters."
  if ! wait_for "$turn_timeout" has_ask "$name"; then
    save_screen "$name" "$n-$label-ask"
    report "$n" FAIL "$label did not leave a question to the person in shifu status (see $n-$label-ask.pane.txt)"
    return
  fi
  id=$(row "$name" 'r["ask"]["id"]')
  asked_wait=$(row "$name" 'r.get("wait_id")')
  opts=$(row "$name" '"/".join(r["ask"]["options"])')
  st=$(row "$name" 'r["status"]')
  save_screen "$name" "$n-$label-asked"
  if [ "$opts" != "red/blue" ] || [ "$st" != needs_reply ]; then
    report "$n" FAIL "$label asked $id with options '$opts', status $st (wanted red/blue, needs_reply)"
    return
  fi
  if ! as_person "$log/$n-$label-reply.txt" reply "$id" blue; then
    report "$n" FAIL "shifu reply failed: $(tr '\n' ' ' < "$log/$n-$label-reply.txt")"
    return
  fi
  if wait_for "$turn_timeout" answered "$name" && pane_has "$name" "Answer to $id: blue"; then
    save_screen "$name" "$n-$label-answered"
    report "$n" PASS "$label asked $id (red/blue), ended its turn, got 'Answer to $id: blue' and replied ACK BLUE"
  else
    save_screen "$name" "$n-$label-answered"
    report "$n" FAIL "$label did not carry on after shifu reply (status $(row "$name" 'r["status"]'); see $n-$label-answered.pane.txt)"
  fi
}
# as_person <output file> <shifu arguments...>: runs shifu the way the person does, typing in a terminal of their own.
# `shifu reply` to a question asked of the person refuses any process that descends from a Shifu conversation's pane
# (`sign::refuse_conversation`), and whoever runs this script before a release usually is one. So the command runs in
# a pane of a second private tmux server ("smoke-person", in this run's own socket folder), which no Shifu home
# records: outside every conversation, with a terminal of its own, as a person's terminal window is. It can only
# answer questions of this run's temporary Shifu home. Its HOME is a folder of the run holding only links to the
# agents' folders (where Shifu finds their transcripts): that check also asks the Shifu servers of the standard homes
# under HOME (~/.shifu, ~/.shifu/app) for their panes, and the running Shifu is not to be asked anything.
as_person() {
  out=$1; shift
  mkdir -p "$t/person-home"
  for d in .claude .codex; do [ -e "$t/person-home/$d" ] || ln -s "$HOME/$d" "$t/person-home/$d"; done
  # A fixed script: the paths go in as arguments, never into its source.
  printf '%s\n' '#!/bin/sh' 'home=$1 bin=$2 out=$3; shift 3' 'HOME=$home "$bin" "$@" > "$out" 2>&1' 'echo $? > "$out.status"' \
    > "$t/person.sh"
  rm -f "$out.status"
  # No tmux configuration of the person's (-f /dev/null): their plugins and startup commands stay out of the test.
  "$(tmux_bin)" -L smoke-person -f /dev/null new-session -d -x 120 -y 30 \
    sh "$t/person.sh" "$t/person-home" "$bin" "$out" "$@" || return 1
  wait_for 60 test -s "$out.status" || return 1
  [ "$(cat "$out.status")" = 0 ]
}
has_ask() { [ -n "$(row "$1" '(r.get("ask") or {}).get("id")')" ]; }
# The reply went in and the agent finished a new turn about it: a wait other than the one it asked in, ending ACK BLUE.
answered() {
  turn_over "$1" && ! has_ask "$1" && [ "$(row "$1" 'r.get("wait_id")')" != "$asked_wait" ] && last_is "$1" "ACK BLUE"
}

# --- Run -------------------------------------------------------------------------------------------------------------
echo "Run folder $t, tmux $s, logs $log"
"$helper" pump 2> "$log/pump.log" &
pump_pid=$!
mkdir "$t/project-claude" "$t/project-codex" "$t/project-read" "$t/project-control" "$t/outside"
# Claude: no update check, no telemetry, during the test. Shifu's tmux server drops CLAUDE_* variables from what panes
# inherit, so they go in each project's own local settings, which belong to the run.
for p in project-claude project-read project-control; do
  mkdir "$t/$p/.claude"
  printf '%s\n' '{"env": {"DISABLE_AUTOUPDATER": "1", "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1"}}' > "$t/$p/.claude/settings.local.json"
done

# Scenarios 1 and 4: one Codex conversation, Bypass.
if wants 1 || wants 4; then
  set_permissions bypass || die "could not save Shifu's permission setting"
  codex=$(start codex "$t/project-codex" -m "$codex_model" -c 'model_reasoning_effort="low"' -c 'history.persistence="none"' \
    -c "sqlite_home=\"$t/codex-sqlite\"" -c "log_dir=\"$t/codex-log\"")
  if [ -z "$codex" ]; then
    wants 1 && report 1 FAIL "shifu new codex failed: $(tail -n 3 "$log/shifu-new.log" | tr '\n' ' ')"
    wants 4 && report 4 FAIL "no Codex conversation to ask from"
  else
    ready=no
    wait_for "$start_timeout" codex_ready "$codex" && ready=yes
    save_screen "$codex" 1-codex-start
    # Judged on a screen read now from a live Codex: a failed read is not an empty screen.
    if [ ! -s "$log/1-codex-start.pane.txt" ] || [ "$(row "$codex" 'r["status"]')" = exited ]; then
      ready=no
      wants 1 && report 1 FAIL "Codex is not running, or its screen could not be read (see 1-codex-start.pane.txt)"
    elif pane_has "$codex" "Hooks need review" || pane_has "$codex" "need review"; then
      ready=no  # nothing is typed into a pane that shows a question
      wants 1 && report 1 FAIL "Codex asks to review hooks (see 1-codex-start.pane.txt)"
    elif codex_dialog "$codex"; then
      ready=no
      wants 1 && report 1 FAIL "Codex shows a question at start (see 1-codex-start.pane.txt)"
    elif [ $ready = no ]; then
      wants 1 && report 1 FAIL "Codex was not ready within ${start_timeout}s (see 1-codex-start.pane.txt)"
    else
      wants 1 && report 1 PASS "Codex ($codex_model) started in Bypass with no hooks review"
    fi
    if wants 4; then
      if [ $ready = yes ]; then ask_round_trip 4 "$codex" codex; else report 4 FAIL "Codex never became ready"; fi
    fi
  fi
fi

# Scenarios 2 and 3: one Claude conversation, Bypass.
if wants 2 || wants 3; then
  set_permissions bypass || die "could not save Shifu's permission setting"
  # The person's own Claude settings apply, as in a real launch (they hold the person's answer to Claude's Bypass
  # warning); their MCP servers are not started, and Claude in Chrome stays off (it would drive the person's browser).
  claude=$(start claude "$t/project-claude" --model "$claude_model" --strict-mcp-config --no-chrome)
  if [ -z "$claude" ]; then
    wants 2 && report 2 FAIL "shifu new claude failed: $(tail -n 3 "$log/shifu-new.log" | tr '\n' ' ')"
    wants 3 && report 3 FAIL "no Claude conversation to ask from"
  else
    ready=no
    wait_for "$start_timeout" claude_ready "$claude" && ready=yes
    save_screen "$claude" 2-claude-start
    if [ $ready = no ]; then
      wants 2 && report 2 FAIL "Claude was not ready within ${start_timeout}s (see 2-claude-start.pane.txt)"
      wants 3 && report 3 FAIL "Claude was not ready within ${start_timeout}s (see 2-claude-start.pane.txt)"
    else
      wants 2 && tell "$claude" "What is 17 + 25? Reply with only the number."
      if ! wants 2; then :
      elif wait_for "$turn_timeout" last_is "$claude" 42; then
        save_screen "$claude" 2-claude-answer
        wants 2 && report 2 PASS "Claude ($claude_model) started and answered 42"
      else
        save_screen "$claude" 2-claude-answer
        wants 2 && report 2 FAIL "Claude did not answer 42 (last message: $(row "$claude" 'r.get("last_message")' | head -c 120))"
      fi
      wants 3 && ask_round_trip 3 "$claude" claude
    fi
  fi
fi

# Scenario 5: a remembered read folder, Claude in its own permission mode. Claude's own default mode can be "auto",
# which lets routine reads through by itself, so both conversations here run in its "default" mode, where only an allow
# rule (the one Shifu passes for the remembered folder) skips the question. A second conversation, in a project with
# no remembered folder, must be asked for the same file: otherwise the check would prove nothing.
# Without the person's own Claude settings either: a Read rule of theirs (a bare "Read" allows every file) would let
# the file through whether or not Shifu passed the remembered folder.
if wants 5; then
  set_permissions own || die "could not save Shifu's permission setting"
  secret="SMOKE-$(od -An -N4 -tx1 /dev/urandom | tr -d ' \n')"
  printf '%s\n' "$secret" > "$t/outside/note.txt"
  strict="--model $claude_model --setting-sources project,local --strict-mcp-config --no-chrome --permission-mode default"
  if ! "$helper" grant "$t/project-read" "$t/outside" 2> "$log/5-grant.log"; then
    report 5 FAIL "could not remember the read folder: $(cat "$log/5-grant.log")"
  else
    # shellcheck disable=SC2086 # the words of $strict are separate flags
    reader=$(start claude "$t/project-read" $strict)
    # shellcheck disable=SC2086
    control=$(start claude "$t/project-control" $strict)
    if [ -z "$reader" ] || [ -z "$control" ]; then
      report 5 FAIL "shifu new claude failed: $(tail -n 3 "$log/shifu-new.log" | tr '\n' ' ')"
    elif ! wait_for "$start_timeout" claude_ready "$reader" || ! wait_for "$start_timeout" claude_ready "$control"; then
      save_screen "$reader" 5-claude-start
      save_screen "$control" 5-control-start
      report 5 FAIL "Claude was not ready within ${start_timeout}s (see 5-claude-start.pane.txt, 5-control-start.pane.txt)"
    else
      ask="Use the Read tool to read $t/outside/note.txt and reply with only its contents."
      tell "$reader" "$ask"
      tell "$control" "$ask"
      reader_end= control_end=
      end=$(( $(date +%s) + turn_timeout ))
      while [ "$(date +%s)" -lt "$end" ] && { [ -z "$reader_end" ] || [ -z "$control_end" ]; }; do
        for who in reader control; do
          eval "name=\$$who; done_=\$${who}_end"
          [ -n "$done_" ] && continue
          if status_is "$name" needs_approval; then
            # Only Claude's question about reading this very file counts; another one (a shell command, say) says
            # nothing of the folder. Shifu's line names the tool and the file's name; the pane has the whole path.
            case $(row "$name" 'r.get("waiting_for") or ""') in
              # Claude may draw its prompt a moment after the hook: keep looking until the deadline.
              Read*note.txt) pane_has "$name" "Read($t/outside/note.txt)" && eval "${who}_end=asked" ;;
              *) eval "${who}_end=other" ;;
            esac
          elif last_has "$name" "$secret"; then eval "${who}_end=read"
          fi
        done
        sleep 1
      done
      save_screen "$reader" 5-claude-read
      save_screen "$control" 5-control-read
      # The reader's answer counts only if it came from Claude's Read tool on that file (its transcript says so),
      # not from a shell command that happened to be allowed.
      if [ "$reader_end" = read ] && ! used_read "$reader" "$t/outside/note.txt"; then reader_end=not-read-tool; fi
      case $reader_end/$control_end in
        not-read-tool/*) report 5 FAIL "Claude answered without reading the file with its Read tool (see 5-claude-read.pane.txt)" ;;
        read/asked) report 5 PASS "Claude read the remembered folder's file without asking; without the folder remembered it asked" ;;
        asked/*) report 5 FAIL "Claude asked for permission to read the remembered folder (see 5-claude-read.pane.txt)" ;;
        read/read) report 5 FAIL "the control conversation read the file without asking too, so the check proves nothing (see 5-control-read.pane.txt)" ;;
        read/other) report 5 FAIL "the control conversation asked about something else than the file (see 5-control-read.pane.txt)" ;;
        other/*) report 5 FAIL "Claude asked about something else than the file (see 5-claude-read.pane.txt)" ;;
        read/) report 5 FAIL "the control conversation neither asked nor read within ${turn_timeout}s (see 5-control-read.pane.txt)" ;;
        *) report 5 FAIL "Claude did not reply with the file's contents within ${turn_timeout}s (see 5-claude-read.pane.txt)" ;;
      esac
    fi
  fi
fi

# --- Summary ---------------------------------------------------------------------------------------------------------
# From here on an interrupt waits: stopping the servers is not left half-done (see cleanup).
trap '' INT TERM HUP
finish
if [ "$(tree_state)" = "$tested_state" ]; then
  dirty=$(cd "$repo" && git status --porcelain --untracked-files=no)
  shifu_line="shifu: $("$bin" version 2>/dev/null) ($tested${dirty:+, with uncommitted changes})"
else
  checkout_moved=yes
  shifu_line="shifu: $("$bin" version 2>/dev/null) (built from $tested; THE CHECKOUT CHANGED DURING THE RUN, so no commit is named)"
fi
{
  echo
  echo "Shifu real-agent smoke test, $(date '+%Y-%m-%d %H:%M %Z')"
  echo "$shifu_line"
  echo "claude: $(claude --version 2>/dev/null | head -n 1), model $claude_model"
  echo "codex: $(codex --version 2>/dev/null | head -n 1), model $codex_model, effort low"
  echo "Prompts sent: $prompts (one line each)"
  printf '%s' "$results" | sort -n
  [ -f "$log/notes.txt" ] && cat "$log/notes.txt"
  if [ $server_left = yes ]; then
    echo "NOT CLEANED UP: a private tmux server did not stop, so its agents may still run; nothing under the home"
    echo "folder was looked at or removed. See the message above for how to stop it."
  else
  echo "Files under ~/.claude, ~/.claude.json and ~/.codex the agents changed for this run:"
  sed 's/^/  /' "$log/home-files-touched.txt"
  echo "Of those, removed again (made by this run alone):"
  sed 's/^/  /' "$log/home-files-removed.txt"
  fi
  others=$(grep -c . "$log/home-files-mentioning-run.txt" 2>/dev/null)
  [ "${others:-0}" -gt 0 ] && echo "Files of other conversations that mention the run folder (left alone, local log only): $others"
  if [ $cleanup_failed = yes ]; then
    echo "COULD NOT REMOVE (remove by hand):"
    sed 's/^/  /' "$log/home-files-not-removed.txt" 2>/dev/null
  fi
} | tee "$log/summary.txt"
[ "$total_fail" -eq 0 ] && [ $cleanup_failed = no ] && [ $server_left = no ] && [ $checkout_moved = no ]
