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
//! `shifu status` shares (#285). Called every few seconds off the main thread (`resources_get`). A refresh reads the
//! processes in this process and asks tmux once, so it starts one process, not five (#524).

use serde::Serialize;
use shifu::agent::{self, Res};
use shifu::app_session;
use shifu::memory::{Host, Procs, WarnGate, footprint};
use shifu::status::Status;
use shifu::tmux::Tmux;
use std::sync::Mutex;

#[derive(Serialize, Debug, PartialEq)]
pub struct AgentMem {
    pub name: String,
    pub bytes: u64,
    /// Processes in its tree (the agent itself, MCP servers, shells it runs).
    pub processes: usize,
    /// `ps` %CPU summed over the tree: 100 is one core busy.
    pub cpu: f32,
    /// Can be closed now, no draft lost, and resumed into the same conversation later (`app_session::offered_to_close`).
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

/// What a refresh asks tmux, in one `list-panes` (#524): what `Tmux::panes` reads for each pane (its id, whether it
/// is dead, its window and index), the pane's process, the server's own pid (which `display-message -p '#{pid}'`
/// printed) and the session, last, since a session's name may hold spaces.
const PANES: &str = "#{pane_id} #{pane_dead} #{window_id} #{pane_index} #{pane_pid} #{pid} #{session_name}";

/// `(pane_id, pane_pid, session)` for each line of `PANES`, and the server's pid.
pub fn parse_panes(out: &str) -> (Vec<(String, i32, String)>, Option<i32>) {
    let mut server = None;
    let panes = out
        .lines()
        .filter_map(|l| {
            let [id, _, _, _, pid, tmux, session] = l.splitn(7, ' ').collect::<Vec<_>>()[..] else { return None };
            server = server.or(tmux.parse().ok());
            Some((id.to_string(), pid.parse().ok()?, session.to_string()))
        })
        .collect();
    (panes, server)
}

unsafe extern "C" {
    /// libsystem's answer to "which app is this process working for" (what Activity Monitor uses to file
    /// WebKit's helpers under the app). Not in a public header, exported since macOS 10.14.
    fn responsibility_get_pid_responsible_for_pid(pid: libc::pid_t) -> libc::pid_t;
}

/// WebKit's helper processes working for `owner`, the ones `pgrep -f com.apple.WebKit` found, read here instead
/// (#524): the listed processes `owner` is responsible for whose arguments name `com.apple.WebKit`.
#[cfg(target_os = "macos")]
fn web_helpers(owner: i32, procs: &Procs) -> Vec<i32> {
    let mut room = Vec::new();
    procs
        .pids()
        .into_iter()
        // SAFETY: takes a pid and returns one; no memory is shared.
        .filter(|&p| unsafe { responsibility_get_pid_responsible_for_pid(p) } == owner)
        .filter(|&p| command_line(p, &mut room).is_some_and(|line| names_webkit(&line)))
        .collect()
}

/// Nothing elsewhere: only macOS files WebKit's processes under the app that uses them.
#[cfg(not(target_os = "macos"))]
fn web_helpers(_owner: i32, _procs: &Procs) -> Vec<i32> {
    Vec::new()
}

/// `pid`'s arguments joined with spaces, the line `pgrep -f` matched; `None` when they cannot be read (another
/// user's process, or one gone). `room` holds them, kept from one call to the next.
#[cfg(target_os = "macos")]
fn command_line(pid: i32, room: &mut Vec<u8>) -> Option<Vec<u8>> {
    if room.is_empty() {
        // The most a process's arguments and environment can take.
        room.resize(shifu::memory::sysctl_u64("kern.argmax").map_or(1 << 20, |max| max as usize), 0);
    }
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut len = room.len();
    // SAFETY: `room` holds `len` bytes; the kernel writes at most `len` and sets it to what it wrote.
    let rc = unsafe { libc::sysctl(mib.as_mut_ptr(), 3, room.as_mut_ptr().cast(), &mut len, std::ptr::null_mut(), 0) };
    if rc != 0 {
        return None;
    }
    joined_args(&room[..len.min(room.len())])
}

/// The arguments in `kern.procargs2`'s layout, joined with spaces: their count (an int), the executable's path,
/// NULs up to the first argument, the arguments each ending in a NUL, and the environment after them.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn joined_args(raw: &[u8]) -> Option<Vec<u8>> {
    let argc = usize::try_from(i32::from_ne_bytes(raw.get(..4)?.try_into().ok()?)).ok()?;
    let rest = &raw[4..];
    let path_end = rest.iter().position(|&b| b == 0)?;
    let first = path_end + rest[path_end..].iter().position(|&b| b != 0)?;
    Some(rest[first..].split(|&b| b == 0).take(argc).collect::<Vec<_>>().join(&b' '))
}

/// Whether `line` matches `com.apple.WebKit` as the regular expression `pgrep` was given: each `.` there is any one
/// character (`pgrep` ran with `LC_ALL=C`, so any byte).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn names_webkit(line: &[u8]) -> bool {
    const PATTERN: &[u8] = b"com.apple.WebKit";
    line.windows(PATTERN.len()).any(|w| w.iter().zip(PATTERN).all(|(c, p)| *p == b'.' || c == p))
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

#[cfg(test)]
thread_local! {
    /// Whether the last refresh on this thread started `ps`, in tests.
    static RAN_PS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

pub fn collect() -> Resources {
    let tmux = Tmux::from_env();
    let (records, _) = agent::list();
    scan(&|args: &[&str]| tmux.run(args), &records)
}

/// One refresh for the conversations `records`, `tmux` running a tmux command: one `list-panes`, and a
/// `display-message` only when that lists no pane.
fn scan(tmux: &dyn Fn(&[&str]) -> Res<String>, records: &[agent::Agent]) -> Resources {
    let procs = Procs::read();
    let listed = tmux(&["list-panes", "-a", "-F", PANES]).unwrap_or_default();
    let (tmux_panes, server) = parse_panes(&listed);
    let pane_pid = |id: &str| tmux_panes.iter().find(|(p, _, _)| p == id).map(|(_, pid, _)| *pid);
    // Which panes are alive, as `Tmux::panes` reads them, from the same listing.
    let panes = shifu::tmux::parse_panes(&listed);
    let live: Vec<(String, i32, bool)> = records
        .iter()
        .filter(|a| a.effective_status(&panes) != Status::Exited)
        .filter_map(|a| Some((a.name.clone(), pane_pid(a.pane_id.as_deref()?)?, app_session::offered_to_close(a))))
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
    let server = server.or_else(|| tmux(&["display-message", "-p", "#{pid}"]).ok().and_then(|p| p.trim().parse::<i32>().ok()));
    let app = procs.sum(&[me], footprint);
    let web = procs.sum(&web_helpers(me, &procs), footprint);
    let tmux_use = procs.sum(server.as_slice(), footprint);
    let shifu = ShifuMem { app: app.bytes, web: web.bytes, tmux: tmux_use.bytes, cpu: app.cpu + web.cpu + tmux_use.cpu };
    let host = Host::read();
    let warn = WARN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(WarnGate::default).observe(host.pressure, agent::now_secs());
    #[cfg(test)]
    RAN_PS.with(|ran| ran.set(procs.ran_ps()));
    Resources {
        agents,
        shifu,
        strays,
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
    use std::cell::RefCell;
    use std::process::{Command, Stdio};

    /// A test's child processes, each in a process group of its own, ended with everything it started and
    /// collected when the test ends, passed or not.
    struct Children(Vec<std::process::Child>);

    impl Children {
        /// Starts `program` with nothing on its standard streams; its pid.
        fn start(&mut self, program: &str, args: &[&str]) -> i32 {
            use std::os::unix::process::CommandExt;
            let mut command = Command::new(program);
            command.args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
            let child = command.spawn().unwrap();
            self.0.push(child);
            self.0.last().unwrap().id() as i32
        }
    }

    impl Drop for Children {
        fn drop(&mut self) {
            for child in &mut self.0 {
                // SAFETY: a plain syscall. The group is the child's own, and its id cannot go to another process
                // before the child is collected, just below.
                unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
                let _ = child.wait();
            }
        }
    }

    #[test]
    fn a_pane_missing_from_the_sample_is_unmeasured_not_zero() {
        let procs = Procs::parse("10 1 2048 0.0\n11 10 1024 0.0\n20 1 4096 0.0\n");
        let live = [("small".to_string(), 10, true), ("new".to_string(), 30, true), ("big".to_string(), 20, false)];
        let mems = agent_mems(&live, &procs);
        assert_eq!(mems.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(), ["big", "small"], "{mems:?}");
        assert_eq!(mems[1].processes, 2);
    }

    #[test]
    fn panes_keep_session_names_with_spaces_and_bring_the_servers_pid() {
        let (panes, server) = parse_panes("%1 0 @1 1 501 77 claude-Workspace\n%7 1 @2 0 900 77 my odd session\nbroken\n%8 0 @3 0 x 77 s\n");
        assert_eq!(panes, [("%1".into(), 501, "claude-Workspace".into()), ("%7".into(), 900, "my odd session".into())]);
        assert_eq!(server, Some(77));
        assert_eq!(parse_panes(""), (Vec::new(), None));
        // The same lines give the liveness `Tmux::panes` reads.
        let alive = shifu::tmux::parse_panes("%1 0 @1 1 501 77 claude-Workspace\n%7 1 @2 0 900 77 my odd session\n");
        assert!(!alive["%1"].dead && alive["%7"].dead);
        assert_eq!((alive["%1"].window_id.as_str(), alive["%1"].index), ("@1", 1));
    }

    /// One refresh starts one process (#524): a `list-panes` that brings everything the refresh reads from tmux,
    /// the server's pid included, and no `ps` (the processes are read here) or `pgrep`.
    #[test]
    fn a_refresh_asks_tmux_once_and_starts_no_ps() {
        let mut children = Children(Vec::new());
        let (pane, server) = (children.start("/bin/sleep", &["30"]), children.start("/bin/sleep", &["30"]));
        let asked = RefCell::new(Vec::new());
        let r = scan(&|args: &[&str]| {
            asked.borrow_mut().push(args.join(" "));
            Ok(format!("%424242 0 @1 0 {pane} {server} my odd session"))
        }, &[]);
        assert_eq!(*asked.borrow(), [format!("list-panes -a -F {PANES}")]);
        assert_eq!(RAN_PS.with(|ran| ran.get()), !cfg!(target_os = "macos"));
        // With no conversation records, the pane is one no agent owns, listed under its session's name.
        assert!(r.agents.is_empty());
        assert_eq!(r.strays.iter().map(|s| s.session.as_str()).collect::<Vec<_>>(), ["my odd session"]);
        assert!(r.strays[0].bytes > 0, "{:?}", r.strays);
        assert!(r.shifu.tmux > 0, "the server's share, from its pid on the pane's line");
        assert!(r.shifu.app > 0);
    }

    /// With no pane listed (a server whose last session has gone, or none), the server's pid is asked for apart,
    /// as before.
    #[test]
    fn the_servers_pid_is_asked_for_apart_only_when_no_pane_is_listed() {
        let mut children = Children(Vec::new());
        let server = children.start("/bin/sleep", &["30"]);
        let asked = RefCell::new(Vec::new());
        let r = scan(&|args: &[&str]| {
            asked.borrow_mut().push(args[0].to_string());
            if args[0] == "list-panes" { Err("no current target".into()) } else { Ok(format!("{server}\n")) }
        }, &[]);
        assert_eq!(*asked.borrow(), ["list-panes", "display-message"]);
        assert!(r.shifu.tmux > 0);
        assert!(r.strays.is_empty() && r.agents.is_empty());
    }

    #[test]
    fn this_app_owns_no_webkit_helpers_but_the_lookup_answers() {
        // SAFETY: as in web_helpers.
        assert_eq!(unsafe { responsibility_get_pid_responsible_for_pid(std::process::id() as i32) }, std::process::id() as i32);
        assert!(web_helpers(std::process::id() as i32, &Procs::default()).is_empty());
    }

    /// The pattern `pgrep` was given is a regular expression: each `.` is any one character.
    #[test]
    fn webkit_is_named_as_pgrep_matched_it() {
        let path = b"/System/Library/Frameworks/WebKit.framework/Versions/A/XPCServices/com.apple.WebKit.WebContent.xpc/Contents/MacOS/com.apple.WebKit.WebContent";
        assert!(names_webkit(path));
        assert!(names_webkit(b"/x/y --name com.apple.WebKit"));
        assert!(names_webkit(b"com apple.WebKit"), "a space where a dot is");
        assert!(names_webkit(b"comXappleXWebKit"));
        assert!(!names_webkit(b"com.apple.webkit"), "case counts");
        assert!(!names_webkit(b"com.apple.WebKi"));
        assert!(!names_webkit(b""));
    }

    #[test]
    fn arguments_are_read_from_the_kernels_layout() {
        let mut raw = 3i32.to_ne_bytes().to_vec();
        raw.extend_from_slice(b"/bin/sh\0\0\0\0/bin/sh\0-c\0sleep 30\0HOME=/x\0PATH=/y\0\0");
        assert_eq!(joined_args(&raw).unwrap(), b"/bin/sh -c sleep 30");
        let mut none = 0i32.to_ne_bytes().to_vec();
        none.extend_from_slice(b"/bin/sh\0\0HOME=/x\0");
        assert_eq!(joined_args(&none).unwrap(), b"");
        assert_eq!(joined_args(b"\x01\0"), None);
        assert_eq!(joined_args(b""), None);
    }

    /// A process started with `com.apple.WebKit` in its arguments is found among those its owner is responsible
    /// for, and not among another's; one without them is not found among its own owner's.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_helper_is_found_by_its_arguments_and_whom_it_works_for() {
        let mut children = Children(Vec::new());
        // Two commands, so that the shell waits for `sleep` rather than becoming it.
        let named = children.start("/bin/sh", &["-c", "sleep 30; exit 0", "com.apple.WebKit.Test"]);
        let plain = children.start("/bin/sh", &["-c", "sleep 30; exit 0", "plain"]);
        let mut room = Vec::new();
        let read = |pid: i32, room: &mut Vec<u8>| command_line(pid, room).map(|line| String::from_utf8_lossy(&line).into_owned());
        let line = "/bin/sh -c sleep 30; exit 0 com.apple.WebKit.Test";
        assert!((0..100).any(|_| read(named, &mut room).as_deref() == Some(line) || { std::thread::sleep(std::time::Duration::from_millis(10)); false }));
        // SAFETY: as in web_helpers.
        let owner = |pid: i32| unsafe { responsibility_get_pid_responsible_for_pid(pid) };
        let procs = Procs::read();
        let (named_owners, plain_owners) = (web_helpers(owner(named), &procs), web_helpers(owner(plain), &procs));
        assert!(named_owners.contains(&named), "{named_owners:?}");
        assert!(!plain_owners.contains(&plain), "{plain_owners:?}");
        if owner(named) != owner(plain) {
            assert!(!plain_owners.contains(&named), "{plain_owners:?}");
        }
        assert!(command_line(1, &mut room).is_none(), "launchd is root's: its arguments are not ours to read");
    }
}
