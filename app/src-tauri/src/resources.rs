//! How much memory each agent takes, and how full the machine is (用户 11-10: "像 Orca 一样" count windows and
//! memory). An agent's memory is the footprint Activity Monitor shows ("内存"), summed over its pane's process tree
//! (Claude starts MCP servers and shells under it). The machine's figures are the kernel's free-memory percentage,
//! the number Orca's `diagnostics memory` reports as host used.
//!
//! After Orca's resource manager (11-10): CPU next to memory, Shifu itself split into the app, its web page
//! (WebKit runs the page in separate processes launchd starts, so they are not our children) and tmux, and
//! terminals in our tmux that no agent owns, which would otherwise take memory nobody sees.
//!
//! The measuring itself (process trees, footprints, the Mac's pressure and swap) is `shifu::memory`, which
//! `shifu status` shares (#285). Called every few seconds off the main thread (`resources_get`) while Process
//! Monitor is unfolded, once a minute while it is folded; the Mac's figures alone (`host_now`, no process started)
//! fill the seconds between (#524).

use serde::Serialize;
use shifu::agent;
use shifu::app_session;
use shifu::memory::{Host, Procs, WarnGate, footprint};
use shifu::status::Status;
use shifu::tmux::Tmux;
use std::process::{Command, Stdio};
use std::sync::Mutex;

#[derive(Serialize, Debug, PartialEq)]
pub struct AgentMem {
    pub name: String,
    pub bytes: u64,
    /// Processes in its tree (the agent itself, MCP servers, shells it runs).
    pub processes: usize,
    /// `ps` %CPU summed over the tree: 100 is one core busy.
    pub cpu: f32,
    /// Can be closed now and resumed into the same conversation later (`app_session::resumable_later`).
    pub resumable: bool,
}

#[derive(Serialize, Debug, Default)]
pub struct ShifuMem {
    pub app: u64,
    /// WebKit's page, GPU and network processes working for this app.
    pub web: u64,
    pub tmux: u64,
    pub cpu: f32,
}

/// A tmux pane no agent record points at.
#[derive(Serialize, Debug, PartialEq)]
pub struct Stray {
    pub session: String,
    pub bytes: u64,
    pub cpu: f32,
}

#[derive(Serialize, Debug)]
pub struct Resources {
    /// Live agents, biggest first.
    pub agents: Vec<AgentMem>,
    pub shifu: ShifuMem,
    pub strays: Vec<Stray>,
    #[serde(flatten)]
    pub host: HostNow,
}

/// The Mac's memory and the low-memory warning: what the page shows and sends between full scans.
#[derive(Serialize, Debug)]
pub struct HostNow {
    pub host_total: u64,
    /// Percent of memory in use (100 minus the kernel's free percentage).
    pub host_used_percent: u32,
    /// 1 normal, 2 warning, 4 critical (`kern.memorystatus_vm_pressure_level`).
    pub pressure: u32,
    pub swap_used: u64,
    pub swap_total: u64,
    /// Pressure just reached warning: the page sends its one notification (`WarnGate`).
    pub warn: bool,
}

/// `(pane_id, pane_pid, session)` from `list-panes -a -F '#{pane_id} #{pane_pid} #{session_name}'`.
pub fn parse_panes(out: &str) -> Vec<(String, i32, String)> {
    out.lines()
        .filter_map(|l| {
            let mut it = l.splitn(3, ' ');
            Some((it.next()?.to_string(), it.next()?.parse().ok()?, it.next()?.to_string()))
        })
        .collect()
}

unsafe extern "C" {
    /// libsystem's answer to "which app is this process working for" (what Activity Monitor uses to file
    /// WebKit's helpers under the app). Not in a public header, exported since macOS 10.14.
    fn responsibility_get_pid_responsible_for_pid(pid: libc::pid_t) -> libc::pid_t;
}

/// The pids `pgrep` printed, one a line. Nothing when it could not run or did not answer within `timeout` (it is
/// killed then): the page's share reads as unknown for that refresh rather than holding the monitor up.
fn pids(pgrep: &mut Command, timeout: std::time::Duration) -> Vec<i32> {
    let limits = shifu::subprocess::Limits { timeout, max_bytes: 64 * 1024, own_group: true };
    match shifu::subprocess::run(pgrep.stdin(Stdio::null()), &limits) {
        Ok(out) if !out.timed_out() => String::from_utf8_lossy(&out.stdout).lines().filter_map(|l| l.trim().parse().ok()).collect(),
        _ => Vec::new(),
    }
}

/// The system's own `pgrep` (not whichever `PATH` finds first) for WebKit's processes.
fn webkit_pgrep() -> Command {
    let mut pgrep = Command::new(shifu::subprocess::system_tool("pgrep"));
    pgrep.args(["-f", "com.apple.WebKit"]).env("LC_ALL", "C");
    pgrep
}

/// WebKit's helper processes working for `owner`.
fn web_helpers(owner: i32, procs: &Procs) -> Vec<i32> {
    pids(&mut webkit_pgrep(), std::time::Duration::from_secs(5))
        .into_iter()
        // SAFETY: takes a pid and returns one; no memory is shared.
        .filter(|&p| procs.contains(p) && unsafe { responsibility_get_pid_responsible_for_pid(p) } == owner)
        .collect()
}

/// Each live conversation's tree, biggest first, from its pane's process. One whose process the sample does not list
/// (a pane started after it was taken) is left out, not shown as 0 MB: no figure, and none in totals or the warning.
fn agent_mems(live: &[(String, i32, bool)], procs: &Procs) -> Vec<AgentMem> {
    let mut agents: Vec<AgentMem> = live
        .iter()
        .filter_map(|(name, pid, resumable)| {
            let u = procs.measure(*pid)?;
            Some(AgentMem { name: name.clone(), bytes: u.bytes, processes: u.processes, cpu: u.cpu, resumable: *resumable })
        })
        .collect();
    agents.sort_by_key(|a| std::cmp::Reverse(a.bytes));
    agents
}

/// Whether to warn now; one gate for the app, so a reloaded page does not warn again.
static WARN: Mutex<Option<WarnGate>> = Mutex::new(None);

pub fn collect() -> Resources {
    let procs = Procs::snapshot();
    let tmux = Tmux::from_env();
    let tmux_panes = parse_panes(&tmux.run(["list-panes", "-a", "-F", "#{pane_id} #{pane_pid} #{session_name}"]).unwrap_or_default());
    let pane_pid = |id: &str| tmux_panes.iter().find(|(p, _, _)| p == id).map(|(_, pid, _)| *pid);
    let panes = tmux.panes();
    let (records, _) = agent::list();
    let live: Vec<(String, i32, bool)> = records
        .iter()
        .filter(|a| a.effective_status(&panes) != Status::Exited)
        .filter_map(|a| Some((a.name.clone(), pane_pid(a.pane_id.as_deref()?)?, app_session::resumable_later(a))))
        .collect();
    let agents = agent_mems(&live, &procs);
    let owned: Vec<&str> = records.iter().filter_map(|a| a.pane_id.as_deref()).collect();
    let mut strays: Vec<Stray> = tmux_panes
        .iter()
        .filter(|(id, _, _)| !owned.contains(&id.as_str()))
        .filter_map(|(_, pid, session)| {
            let u = procs.measure(*pid)?;
            Some(Stray { session: session.clone(), bytes: u.bytes, cpu: u.cpu })
        })
        .collect();
    strays.sort_by_key(|s| std::cmp::Reverse(s.bytes));
    let me = std::process::id() as i32;
    let server = tmux.run(["display-message", "-p", "#{pid}"]).ok().and_then(|p| p.trim().parse::<i32>().ok());
    let app = procs.sum(&[me], footprint);
    let web = procs.sum(&web_helpers(me, &procs), footprint);
    let tmux_use = procs.sum(server.as_slice(), footprint);
    let shifu = ShifuMem { app: app.bytes, web: web.bytes, tmux: tmux_use.bytes, cpu: app.cpu + web.cpu + tmux_use.cpu };
    Resources { agents, shifu, strays, host: host_now() }
}

/// The Mac's figures, from sysctls alone (`Host::read`: no subprocess), and whether to warn now. One gate for the full
/// scan and these reads alike, so the warning still goes out once.
pub fn host_now() -> HostNow {
    let host = Host::read();
    let warn = WARN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(WarnGate::default).observe(host.pressure, agent::now_secs());
    HostNow {
        host_total: host.total,
        host_used_percent: host.used_percent,
        pressure: host.pressure_level,
        swap_used: host.swap_used,
        swap_total: host.swap_total,
        warn,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pane_missing_from_the_sample_is_unmeasured_not_zero() {
        let procs = Procs::parse("10 1 2048 0.0\n11 10 1024 0.0\n20 1 4096 0.0\n");
        let live = [("small".to_string(), 10, true), ("new".to_string(), 30, true), ("big".to_string(), 20, false)];
        let mems = agent_mems(&live, &procs);
        assert_eq!(mems.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["big", "small"], "{mems:?}");
        assert_eq!(mems[1].processes, 2);
    }

    /// The page reads both answers by the same names (`Resources` and `HostFigures` in app/src/memory.ts).
    #[test]
    fn the_full_figures_carry_the_macs_under_the_same_names_as_the_reads_between() {
        let full = serde_json::to_value(Resources { agents: vec![], shifu: ShifuMem::default(), strays: vec![], host: host_now() }).unwrap();
        let alone = serde_json::to_value(host_now()).unwrap();
        let names = |v: &serde_json::Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>();
        assert_eq!(names(&alone), ["host_total", "host_used_percent", "pressure", "swap_total", "swap_used", "warn"]);
        for name in names(&alone) {
            assert!(full.get(&name).is_some(), "{name} missing from {full}");
        }
        assert_eq!(full["host_total"], alone["host_total"]);
    }

    #[test]
    fn panes_keep_session_names_with_spaces() {
        assert_eq!(
            parse_panes("%1 501 claude-Workspace\n%7 900 my odd session\nbroken\n"),
            [("%1".into(), 501, "claude-Workspace".into()), ("%7".into(), 900, "my odd session".into())]
        );
    }

    #[test]
    fn this_app_owns_no_webkit_helpers_but_the_lookup_answers() {
        // SAFETY: as in web_helpers.
        assert_eq!(unsafe { responsibility_get_pid_responsible_for_pid(std::process::id() as i32) }, std::process::id() as i32);
        assert!(web_helpers(std::process::id() as i32, &Procs::default()).is_empty());
    }

    #[test]
    fn pgrep_is_run_by_absolute_path() {
        let pgrep = webkit_pgrep();
        let program = std::path::Path::new(pgrep.get_program());
        assert!(program.is_absolute() && program.is_file(), "{}", program.display());
    }

    #[test]
    fn a_pgrep_that_hangs_is_given_up_on() {
        let mut hang = Command::new("/bin/sh");
        hang.args(["-c", "echo 4242; exec sleep 30"]);
        let started = std::time::Instant::now();
        assert!(pids(&mut hang, std::time::Duration::from_millis(300)).is_empty());
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "waited {:?}", started.elapsed());
        let mut answers = Command::new("/bin/sh");
        answers.args(["-c", "echo 4242; echo junk; echo ' 7 '"]);
        assert_eq!(pids(&mut answers, std::time::Duration::from_secs(5)), [4242, 7]);
    }
}
