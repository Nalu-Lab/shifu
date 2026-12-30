//! Memory (#285): what each conversation's process tree takes, and how tight the Mac is. Shared by `shifu status`
//! and the desktop app's process monitor, so both show the same numbers.
//!
//! A conversation's memory is summed over its pane's whole process tree (the agent plus the node, MCP servers,
//! shells and browsers it started), from one `ps` listing per refresh, or the same listing read in this process
//! (`Procs::read`, the desktop app's monitor). On macOS each process counts its physical footprint, the "Memory"
//! column of Activity Monitor, which keeps counting what was compressed or swapped out; a process whose footprint
//! cannot be read (or another system) counts its `ps` RSS instead.
//!
//! The Mac's side is three sysctls, no subprocess: the kernel's pressure level (`kern.memorystatus_vm_pressure_level`:
//! 1 normal, 2 warning, 4 critical; macOS's "out of application memory" dialog comes at critical), swap
//! (`vm.swapusage`) and RAM (`hw.memsize`).

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::Duration;

/// One `ps -axo pid=,ppid=,rss=,pcpu=` listing, or the same read in this process (`Procs::read`).
#[derive(Default, Debug)]
pub struct Procs {
    kids: HashMap<i32, Vec<i32>>,
    /// RSS in bytes (`ps` reports KiB).
    rss: HashMap<i32, u64>,
    cpu: HashMap<i32, f32>,
    /// Listed by `read`, but with figures only `ps`, which runs as root, can read: another user's processes.
    others: HashSet<i32>,
    /// The `ps` listing their figures come from, taken the first time a sum counts one of them.
    ps: OnceLock<Box<Procs>>,
    /// This listing is `ps`'s own.
    by_ps: bool,
}

/// What one process tree takes.
#[derive(Serialize, Deserialize, Debug, Default, Clone, Copy, PartialEq)]
pub struct Usage {
    pub bytes: u64,
    /// Processes in the tree (the root included).
    pub processes: usize,
    /// `ps` %CPU summed over the tree: 100 is one core busy.
    pub cpu: f32,
}

impl Procs {
    /// Parses `ps -axo pid=,ppid=,rss=,pcpu=`; lines that do not parse are skipped. RSS and CPU may be missing.
    /// %CPU is read with either decimal mark: under a comma-decimal locale (de_DE, fr_FR) `ps` prints `12,5`.
    pub fn parse(ps: &str) -> Procs {
        let mut procs = Procs::default();
        for line in ps.lines() {
            let mut it = line.split_whitespace();
            let (Some(pid), Some(ppid)) = (it.next().and_then(|w| w.parse().ok()), it.next().and_then(|w| w.parse::<i32>().ok())) else {
                continue;
            };
            procs.kids.entry(ppid).or_default().push(pid);
            if let Some(kib) = it.next().and_then(|w| w.parse::<u64>().ok()) {
                procs.rss.insert(pid, kib.saturating_mul(1024));
            }
            if let Some(c) = it.next().and_then(|w| w.replace(',', ".").parse::<f32>().ok()) {
                procs.cpu.insert(pid, c);
            }
        }
        procs
    }

    /// The listing's command: the system's own `ps` (not whichever `PATH` finds first), with `LC_ALL=C` whatever the
    /// caller's environment says, so the numbers come with a point.
    fn ps_command() -> Command {
        let mut ps = Command::new(crate::subprocess::system_tool("ps"));
        ps.args(["-axo", "pid=,ppid=,rss=,pcpu="]).env("LC_ALL", "C").stdin(Stdio::null());
        ps
    }

    /// Lists every process once. Empty when `ps` could not run or did not answer in time.
    pub fn snapshot() -> Procs {
        // A listing is some 30 bytes a process: 4 MiB is far more than any Mac runs.
        Procs { by_ps: true, ..Procs::list(&mut Procs::ps_command(), Duration::from_secs(5), 4 << 20) }
    }

    /// The listing `snapshot` takes, read in this process instead of from a `ps` it starts (#524): the process list
    /// `ps -ax` reads, and each process's resident size and its threads' CPU, the kernel's figures that `ps` prints
    /// as `rss` and `pcpu` (`live`). A process of another user, which only `ps` can read, gets its figures from one
    /// `ps` listing, taken when a sum first counts one (`sum`). `snapshot` itself when the list cannot be read, and
    /// on other systems.
    pub fn read() -> Procs {
        #[cfg(target_os = "macos")]
        if let Some(procs) = live::read() {
            return procs;
        }
        Procs::snapshot()
    }

    /// Whether this listing started `ps`: it is a `ps` listing, or a sum took one for another user's process.
    pub fn ran_ps(&self) -> bool {
        self.by_ps || self.ps.get().is_some()
    }

    /// Every process listed, in pid order.
    pub fn pids(&self) -> Vec<i32> {
        let mut all: Vec<i32> = self.rss.keys().chain(self.cpu.keys()).chain(self.others.iter()).copied().collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// Runs `ps` for at most `timeout`, keeping at most `max_bytes` of its listing. One that hangs is killed and
    /// reads as empty (no figures rather than a monitor that never refreshes); one cut at the limit loses its last,
    /// possibly half-written line, so a pid cut short is not taken for another process.
    fn list(ps: &mut Command, timeout: Duration, max_bytes: usize) -> Procs {
        let limits = crate::subprocess::Limits { timeout, max_bytes, own_group: true };
        let Ok(out) = crate::subprocess::run(ps, &limits) else { return Procs::default() };
        if out.timed_out() {
            return Procs::default();
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let whole = if out.stdout_truncated { text.rfind('\n').map_or("", |end| &text[..end]) } else { &text };
        Procs::parse(whole)
    }

    pub fn contains(&self, pid: i32) -> bool {
        self.rss.contains_key(&pid) || self.cpu.contains_key(&pid) || self.others.contains(&pid)
    }

    /// `root` and everything under it, each once. `ps` is not one consistent snapshot (a pid can be reused while it
    /// runs) and lists `kernel_task` as its own parent, so the parent links can loop.
    pub fn tree(&self, root: i32) -> Vec<i32> {
        let mut all = vec![root];
        let mut seen = HashSet::from([root]);
        let mut i = 0;
        while i < all.len() {
            if let Some(k) = self.kids.get(&all[i]) {
                all.extend(k.iter().copied().filter(|pid| seen.insert(*pid)));
            }
            i += 1;
        }
        all
    }

    /// Adds up `pids`, each counted by `footprint` when it answers and by its RSS otherwise. A pid `ps` did not
    /// list (gone since) counts nothing. Another user's process (`others`) has its RSS and CPU from a `ps` listing.
    pub fn sum(&self, pids: &[i32], footprint: impl Fn(i32) -> Option<u64>) -> Usage {
        let listed: Vec<i32> = pids.iter().copied().filter(|p| self.contains(*p)).collect();
        let figures = |p: i32| if self.others.contains(&p) { self.ps.get_or_init(|| Box::new(Procs::snapshot())).as_ref() } else { self };
        Usage {
            bytes: listed
                .iter()
                .map(|&p| footprint(p).unwrap_or_else(|| figures(p).rss.get(&p).copied().unwrap_or(0)))
                .fold(0, u64::saturating_add),
            processes: listed.len(),
            cpu: listed.iter().filter_map(|&p| figures(p).cpu.get(&p)).sum(),
        }
    }

    /// The tree under `root`, measured as Activity Monitor would.
    pub fn usage(&self, root: i32) -> Usage {
        self.sum(&self.tree(root), footprint)
    }

    /// `usage`, or `None` when the listing does not have `root` (a pane started after it was taken, or gone): no
    /// figure rather than 0 MB.
    pub fn measure(&self, root: i32) -> Option<Usage> {
        self.contains(root).then(|| self.usage(root))
    }
}

/// `root` and every program under it, as `Procs::tree` gives them, from the process list alone: no figure is read and no
/// `ps` started. Only `root` where this process cannot read that list.
pub(crate) fn tree_now(root: i32) -> Vec<i32> {
    #[cfg(target_os = "macos")]
    if let Some(list) = live::list() {
        let mut procs = Procs::default();
        for (pid, ppid, _) in list {
            procs.kids.entry(ppid).or_default().push(pid);
        }
        return procs.tree(root);
    }
    vec![root]
}

/// `Procs::read`'s reads (#524). `ps` (Apple's adv_cmds) lists `sysctl kern.proc.all`, leaves out pid 0, and asks
/// each process's task for its `resident_size` and each of its threads for its `cpu_usage`; libproc gives this user
/// the same two figures for its own processes, with no task port and no `ps` to start.
#[cfg(target_os = "macos")]
mod live {
    use super::Procs;

    /// `struct kinfo_proc` (`<sys/sysctl.h>`), which the libc crate does not define: its size and the offsets of the
    /// fields read (`kp_proc.p_stat`, `kp_proc.p_pid`, `kp_eproc.e_ppid`, `kp_eproc.e_tdev`), the same on every
    /// 64-bit macOS. The tests check them against this process's own entry and against `ps`.
    const KINFO_PROC: usize = 648;
    const P_STAT: usize = 36;
    const P_PID: usize = 40;
    const E_PPID: usize = 560;
    const E_TDEV: usize = 572;
    /// `p_stat` of a process that has ended and waits for its parent to collect it (`<sys/proc.h>`).
    const SZOMB: u8 = 5;
    /// `<sys/proc_info.h>`: a process's threads, as the handles `PROC_PIDTHREADINFO` takes.
    const PROC_PIDLISTTHREADS: libc::c_int = 6;

    /// `(pid, ppid, ended)` for every process `ps -ax` lists, in the order it prints them (by terminal, then pid,
    /// so that sums add up in the same order); `None` when the kernel does not give the list.
    pub(super) fn list() -> Option<Vec<(i32, i32, bool)>> {
        let mut mib = [libc::CTL_KERN, libc::KERN_PROC, libc::KERN_PROC_ALL, 0];
        // The list can grow between asking its size and reading it: room for more, and again if that was short.
        for _ in 0..8 {
            let mut len = 0usize;
            // SAFETY: asks only the size; nothing is written but `len`.
            if unsafe { libc::sysctl(mib.as_mut_ptr(), 4, std::ptr::null_mut(), &mut len, std::ptr::null_mut(), 0) } != 0 {
                return None;
            }
            len += len / 8 + 16 * KINFO_PROC;
            let mut buf = vec![0u8; len];
            // SAFETY: `buf` holds `len` bytes; the kernel writes at most `len` and sets it to what it wrote.
            let rc = unsafe { libc::sysctl(mib.as_mut_ptr(), 4, buf.as_mut_ptr().cast(), &mut len, std::ptr::null_mut(), 0) };
            if rc != 0 {
                if std::io::Error::last_os_error().raw_os_error() == Some(libc::ENOMEM) {
                    continue;
                }
                return None;
            }
            if len == 0 || !len.is_multiple_of(KINFO_PROC) {
                return None;
            }
            let int = |entry: &[u8; KINFO_PROC], at: usize| i32::from_ne_bytes([entry[at], entry[at + 1], entry[at + 2], entry[at + 3]]);
            let mut all: Vec<(i32, i32, i32, bool)> = buf[..len]
                .as_chunks::<KINFO_PROC>()
                .0
                .iter()
                .map(|e| (int(e, E_TDEV), int(e, P_PID), int(e, E_PPID), e[P_STAT] == SZOMB))
                .filter(|&(_, pid, _, _)| pid != 0)
                .collect();
            all.sort_unstable_by_key(|&(tdev, pid, _, _)| (tdev, pid));
            return Some(all.into_iter().map(|(_, pid, ppid, ended)| (pid, ppid, ended)).collect());
        }
        None
    }

    /// `pid`'s resident size in bytes and its threads' summed `cpu_usage` (thousandths of a core), what `ps` prints
    /// as `rss` and `pcpu`; the error number when its task cannot be read (`EPERM` for another user's process).
    /// `threads` is room for the thread handles, kept between calls.
    pub(super) fn figures(pid: i32, threads: &mut Vec<u64>) -> Result<(u64, i32), i32> {
        // SAFETY: plain integers; all zeros is a valid value.
        let mut task: libc::proc_taskinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_taskinfo>() as libc::c_int;
        // SAFETY: `task` is the proc_taskinfo that PROC_PIDTASKINFO fills, `size` bytes.
        if unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTASKINFO, 0, (&raw mut task).cast(), size) } != size {
            return Err(std::io::Error::last_os_error().raw_os_error().unwrap_or(0));
        }
        // Threads can start meanwhile: a full answer may have left some out, so it is asked again with more room.
        let mut room = task.pti_threadnum.max(0) as usize + 16;
        let listed = loop {
            threads.resize(room, 0);
            let bytes = (room * 8).min(libc::c_int::MAX as usize) as libc::c_int;
            // SAFETY: `threads` holds `room` u64s, at least `bytes` bytes.
            let got = unsafe { libc::proc_pidinfo(pid, PROC_PIDLISTTHREADS, 0, threads.as_mut_ptr().cast(), bytes) };
            // None (it has just ended): no thread to count, as `ps` counts none when it cannot list them.
            if got <= 0 {
                break 0;
            }
            if got < bytes || room >= 1 << 20 {
                break got as usize / 8;
            }
            room *= 2;
        };
        let mut usage: i32 = 0;
        for &thread in &threads[..listed] {
            // SAFETY: plain integers and a byte array; all zeros is a valid value.
            let mut info: libc::proc_threadinfo = unsafe { std::mem::zeroed() };
            let size = std::mem::size_of::<libc::proc_threadinfo>() as libc::c_int;
            // SAFETY: `info` is the proc_threadinfo that PROC_PIDTHREADINFO fills, `size` bytes. A thread that has
            // ended since is not counted, as `ps` skips a thread it cannot read.
            if unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTHREADINFO, thread, (&raw mut info).cast(), size) } == size {
                usage = usage.saturating_add(info.pth_cpu_usage);
            }
        }
        Ok((task.pti_resident_size, usage))
    }

    /// Every process with its figures; `None` when the list cannot be read.
    pub(super) fn read() -> Option<Procs> {
        let mut procs = Procs::default();
        let mut threads = Vec::new();
        for (pid, ppid, ended) in list()? {
            procs.kids.entry(ppid).or_default().push(pid);
            // `ps` reads nothing from a process that has ended (one waiting to be collected, or gone since the list
            // was read) and prints 0 for both.
            let (resident, usage) = if ended {
                (0, 0)
            } else {
                match figures(pid, &mut threads) {
                    Ok(figures) => figures,
                    Err(libc::ESRCH) => (0, 0),
                    Err(_) => {
                        procs.others.insert(pid);
                        continue;
                    }
                }
            };
            // `ps` prints whole KiB, which `parse` turns back into bytes; CPU with one decimal (`cpu_usage` / 10).
            procs.rss.insert(pid, resident / 1024 * 1024);
            procs.cpu.insert(pid, usage as f32 / 10.0);
        }
        Some(procs)
    }
}

/// Activity Monitor's "Memory" for one process; `None` when it is gone, not ours to read, or not on macOS.
#[cfg(target_os = "macos")]
pub fn footprint(pid: i32) -> Option<u64> {
    let mut info: libc::rusage_info_v2 = unsafe { std::mem::zeroed() };
    // SAFETY: `info` is a rusage_info_v2, the struct the RUSAGE_INFO_V2 flavor fills.
    let rc = unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V2, &mut info as *mut _ as *mut libc::rusage_info_t) };
    (rc == 0).then_some(info.ri_phys_footprint)
}

#[cfg(not(target_os = "macos"))]
pub fn footprint(_pid: i32) -> Option<u64> {
    None
}

/// The kernel's judgement of memory pressure.
#[derive(Serialize, Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum Pressure {
    #[default]
    Normal,
    Warning,
    Critical,
}

impl Pressure {
    /// `kern.memorystatus_vm_pressure_level`: 1 normal, 2 warning, 4 critical. Anything else (0 when the kernel has
    /// not decided, or a level added later) is read by its size, so an unknown higher level is not taken as normal.
    pub fn from_level(level: u64) -> Pressure {
        match level {
            4.. => Pressure::Critical,
            2..=3 => Pressure::Warning,
            _ => Pressure::Normal,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Pressure::Normal => crate::lang::tr("正常", "normal"),
            Pressure::Warning => crate::lang::tr("紧张", "tight"),
            Pressure::Critical => crate::lang::tr("告急", "critical"),
        }
    }
}

/// The Mac's memory as a whole.
#[derive(Serialize, Debug, Default, Clone, Copy, PartialEq)]
pub struct Host {
    pub pressure: Pressure,
    /// The raw level the pressure was read from (1, 2, 4).
    pub pressure_level: u32,
    /// RAM, bytes.
    pub total: u64,
    /// 100 minus the kernel's free-memory percentage (`kern.memorystatus_level`).
    pub used_percent: u32,
    pub swap_used: u64,
    pub swap_total: u64,
}

impl Host {
    /// From the sysctls' values; a missing one reads as nothing known (normal pressure, nothing used).
    pub fn from_sysctls(level: Option<u64>, total: Option<u64>, free_percent: Option<u64>, swap: Option<(u64, u64)>) -> Host {
        let level = level.unwrap_or(1);
        let (swap_used, swap_total) = swap.unwrap_or((0, 0));
        Host {
            pressure: Pressure::from_level(level),
            pressure_level: level.min(u32::MAX as u64) as u32,
            total: total.unwrap_or(0),
            used_percent: 100 - free_percent.unwrap_or(100).min(100) as u32,
            swap_used,
            swap_total,
        }
    }

    /// Reads the sysctls (no subprocess, a few microseconds).
    pub fn read() -> Host {
        Host::from_sysctls(sysctl_u64("kern.memorystatus_vm_pressure_level"), sysctl_u64("hw.memsize"), sysctl_u64("kern.memorystatus_level"), swap_usage())
    }

    /// One line for `shifu status`: "Mac memory tight: 70% of 24.0 GB in use, swap 5.7 of 7.0 GB".
    pub fn summary(&self) -> String {
        let swap = if self.swap_total > 0 {
            crate::trf!("，交换 {} / {}", ", swap {} of {}", format_bytes(self.swap_used), format_bytes(self.swap_total))
        } else {
            String::new()
        };
        let (level, total, used) = (self.pressure.label(), format_bytes(self.total), self.used_percent);
        crate::trf!("本机内存{level}：{total} 用了 {used}%{swap}", "Mac memory {level}: {used}% of {total} in use{swap}")
    }
}

#[cfg(target_os = "macos")]
fn sysctl_raw(name: &str, buf: &mut [u8]) -> Option<usize> {
    let cname = std::ffi::CString::new(name).ok()?;
    let mut len = buf.len();
    // SAFETY: `buf` holds `len` bytes; the kernel writes at most `len` and updates it.
    let rc = unsafe { libc::sysctlbyname(cname.as_ptr(), buf.as_mut_ptr().cast(), &mut len, std::ptr::null_mut(), 0) };
    (rc == 0).then_some(len)
}

/// A 4- or 8-byte integer sysctl.
#[cfg(target_os = "macos")]
pub fn sysctl_u64(name: &str) -> Option<u64> {
    let mut buf = [0u8; 8];
    match sysctl_raw(name, &mut buf)? {
        4 => Some(u32::from_ne_bytes(buf[..4].try_into().ok()?) as u64),
        8 => Some(u64::from_ne_bytes(buf)),
        _ => None,
    }
}

#[cfg(not(target_os = "macos"))]
pub fn sysctl_u64(_name: &str) -> Option<u64> {
    None
}

/// `(used, total)` swap in bytes.
#[cfg(target_os = "macos")]
fn swap_usage() -> Option<(u64, u64)> {
    let mut buf = [0u8; std::mem::size_of::<libc::xsw_usage>()];
    if sysctl_raw("vm.swapusage", &mut buf)? != buf.len() {
        return None;
    }
    // SAFETY: the kernel filled all of `buf` with an xsw_usage; read unaligned since `buf` is bytes.
    let usage: libc::xsw_usage = unsafe { std::ptr::read_unaligned(buf.as_ptr().cast()) };
    Some((usage.xsu_used, usage.xsu_total))
}

#[cfg(not(target_os = "macos"))]
fn swap_usage() -> Option<(u64, u64)> {
    None
}

/// Binary units, as Activity Monitor counts them: "1.5 GB", "480 MB"; four-digit MB read as GB. The same as
/// `formatBytes` in app/src/memory.ts.
pub fn format_bytes(bytes: u64) -> String {
    let mb = bytes as f64 / (1024.0 * 1024.0);
    if mb >= 1000.0 { format!("{:.1} GB", mb / 1024.0) } else { format!("{} MB", mb.round() as u64) }
}

/// When to warn that memory is running out: once when pressure reaches warning, and again only after it has been
/// back to normal for `REARM_SECS` without a break. A Mac hovering at the edge (warning, normal for a minute,
/// warning again) is told once, not every time it crosses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WarnGate {
    armed: bool,
    /// Since when pressure has been normal, while disarmed.
    normal_since: Option<u64>,
}

impl Default for WarnGate {
    fn default() -> Self {
        WarnGate { armed: true, normal_since: None }
    }
}

impl WarnGate {
    /// How long pressure has to stay normal before another warning may go out.
    pub const REARM_SECS: u64 = 10 * 60;

    /// Records the pressure seen at `now` (Unix seconds); true when this is the moment to warn.
    pub fn observe(&mut self, pressure: Pressure, now: u64) -> bool {
        if pressure >= Pressure::Warning {
            self.normal_since = None;
            return std::mem::replace(&mut self.armed, false);
        }
        if !self.armed {
            let since = *self.normal_since.get_or_insert(now);
            if now.saturating_sub(since) >= Self::REARM_SECS {
                self.armed = true;
                self.normal_since = None;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tree_is_the_root_and_everything_under_it_and_adds_up() {
        let procs = Procs::parse("  1     0   100   0.0\n 10     1  2048  12.5\n 11    10  1024   0.3\n 12    10     0   0.0\n 13    11  4096 101.0\n 20     1  9999   0.0\nbad line\n");
        let mut t = procs.tree(10);
        t.sort();
        assert_eq!(t, [10, 11, 12, 13]);
        // RSS when no footprint answers: (2048 + 1024 + 0 + 4096) KiB.
        let u = procs.sum(&t, |_| None);
        assert_eq!(u.bytes, 7168 * 1024);
        assert_eq!(u.processes, 4);
        assert!((u.cpu - 113.8).abs() < 0.01, "{}", u.cpu);
        // A footprint replaces RSS for the processes it answers for.
        assert_eq!(procs.sum(&t, |p| (p == 13).then_some(1)).bytes, (2048 + 1024) * 1024 + 1);
        // A pane whose process is gone since the listing counts nothing, and is not measured at all.
        assert_eq!(procs.sum(&procs.tree(99), |_| Some(5)), Usage::default());
        assert_eq!(procs.measure(99), None);
        assert_eq!(procs.measure(13).map(|u| u.processes), Some(1));
    }

    #[test]
    fn cpu_is_read_under_a_comma_decimal_locale() {
        // `LC_ALL=de_DE.UTF-8 /bin/ps -axo pid=,ppid=,rss=,pcpu=` on macOS.
        let procs = Procs::parse("  1     0  19424   0,1\n 10     1   2048  12,5\n 11    10   1024 101,0\n");
        let u = procs.sum(&procs.tree(10), |_| None);
        assert!((u.cpu - 113.5).abs() < 0.01, "{}", u.cpu);
        // The listing itself is asked for in the C locale, whatever the environment says.
        let ps = Procs::ps_command();
        let lc_all = ps.get_envs().find(|(k, _)| *k == "LC_ALL").and_then(|(_, v)| v);
        assert_eq!(lc_all, Some(std::ffi::OsStr::new("C")));
    }

    #[test]
    fn ps_is_run_by_absolute_path() {
        let ps = Procs::ps_command();
        let program = std::path::Path::new(ps.get_program());
        assert!(program.is_absolute() && program.is_file(), "{}", program.display());
    }

    #[test]
    fn a_ps_that_hangs_is_given_up_on_and_reads_as_empty() {
        let mut hang = Command::new("/bin/sh");
        hang.args(["-c", "echo '10 1 2048 0.0'; exec sleep 30"]).stdin(Stdio::null());
        let started = std::time::Instant::now();
        let procs = Procs::list(&mut hang, Duration::from_millis(300), 1 << 20);
        assert!(started.elapsed() < Duration::from_secs(5), "waited {:?}", started.elapsed());
        assert!(!procs.contains(10));
    }

    #[test]
    fn a_listing_cut_at_the_size_limit_drops_its_half_line() {
        // Cut after "10 1 2048 0.0\n12": pid 1234 must not be read as a process 12.
        let mut ps = Command::new("/bin/sh");
        ps.args(["-c", "printf '10 1 2048 0.0\\n1234 1 99 0.0\\n'"]).stdin(Stdio::null());
        let procs = Procs::list(&mut ps, Duration::from_secs(5), 16);
        assert!(procs.contains(10));
        assert_eq!(procs.tree(1), [1, 10]);
    }

    #[test]
    fn sizes_too_big_to_add_up_saturate() {
        let procs = Procs::parse(&format!("10 1 {} 0.0\n11 10 2048 0.0\n", u64::MAX));
        assert_eq!(procs.sum(&[10, 11], |_| None).bytes, u64::MAX);
        assert_eq!(procs.sum(&[10, 11], |p| Some(u64::MAX - (p as u64))).bytes, u64::MAX);
    }

    #[test]
    fn looping_parent_links_end_and_list_each_process_once() {
        // kernel_task is its own parent; 30 and 31 name each other after a pid was reused mid-listing.
        let procs = Procs::parse("  0     0  1 0.0\n  1     0  1 0.0\n 30    31  1 0.0\n 31    30  1 0.0\n 32    31  1 0.0\n 32    30  1 0.0\n");
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send((procs.tree(0), procs.tree(30)));
        });
        let (mut a, mut b) = rx.recv_timeout(std::time::Duration::from_secs(5)).expect("tree never finished on a loop");
        a.sort();
        b.sort();
        assert_eq!(a, [0, 1]);
        assert_eq!(b, [30, 31, 32]);
    }

    #[test]
    fn pressure_levels_read_as_the_kernel_means_them() {
        assert_eq!(Pressure::from_level(1), Pressure::Normal);
        assert_eq!(Pressure::from_level(2), Pressure::Warning);
        assert_eq!(Pressure::from_level(4), Pressure::Critical);
        assert_eq!(Pressure::from_level(0), Pressure::Normal);
        assert_eq!(Pressure::from_level(3), Pressure::Warning);
        assert_eq!(Pressure::from_level(8), Pressure::Critical);
        assert!(Pressure::Critical > Pressure::Warning && Pressure::Warning > Pressure::Normal);
        assert_eq!(serde_json::to_value(Pressure::Warning).unwrap(), "warning");
    }

    #[test]
    fn host_figures_from_the_sysctls() {
        let gb = 1u64 << 30;
        let h = Host::from_sysctls(Some(2), Some(24 * gb), Some(30), Some((5 * gb + gb / 2, 7 * gb)));
        assert_eq!(h.pressure, Pressure::Warning);
        assert_eq!(h.pressure_level, 2);
        assert_eq!(h.used_percent, 70);
        assert_eq!(h.summary(), "本机内存紧张：24.0 GB 用了 70%，交换 5.5 GB / 7.0 GB");
        let unknown = Host::from_sysctls(None, None, None, None);
        assert_eq!((unknown.pressure, unknown.used_percent, unknown.swap_total), (Pressure::Normal, 0, 0));
        assert_eq!(Host::from_sysctls(Some(1), Some(gb), Some(250), None).used_percent, 0);
    }

    #[test]
    fn warns_once_and_again_only_after_a_long_enough_calm() {
        use Pressure::*;
        let mut g = WarnGate::default();
        assert!(!g.observe(Normal, 0));
        assert!(g.observe(Warning, 10), "first time at warning");
        assert!(!g.observe(Warning, 15));
        assert!(!g.observe(Critical, 20), "worse, but already told");
        // Back to normal for a while, but not long enough, then tight again: no second warning.
        assert!(!g.observe(Normal, 30));
        assert!(!g.observe(Normal, 30 + WarnGate::REARM_SECS - 1));
        assert!(!g.observe(Warning, 30 + WarnGate::REARM_SECS));
        // The calm counts from its own start: the earlier normal stretch does not carry over.
        let t = 1000;
        assert!(!g.observe(Normal, t));
        assert!(!g.observe(Normal, t + WarnGate::REARM_SECS / 2));
        assert!(!g.observe(Normal, t + WarnGate::REARM_SECS));
        assert!(g.observe(Critical, t + WarnGate::REARM_SECS + 5), "after a full calm a new warning goes out");
    }

    #[test]
    fn bytes_read_like_activity_monitor() {
        assert_eq!(format_bytes(480 * 1024 * 1024), "480 MB");
        assert_eq!(format_bytes(1001 * 1024 * 1024), "1.0 GB");
        assert_eq!(format_bytes(3 * (1 << 30) / 2), "1.5 GB");
    }

    #[test]
    fn this_mac_answers() {
        let procs = Procs::snapshot();
        let me = std::process::id() as i32;
        assert!(procs.contains(me), "ps lists this test");
        assert!(procs.usage(me).bytes > 1_000_000);
        assert!(procs.ran_ps());
        if cfg!(target_os = "macos") {
            assert!(footprint(me).unwrap() > 1_000_000);
            assert_eq!(footprint(-1), None);
            let h = Host::read();
            assert!(h.total > 1 << 30);
            assert!(h.pressure_level >= 1);
            assert!(h.swap_used <= h.swap_total);
        }
        // Read in this process: the same, with no `ps` started.
        let here = Procs::read();
        assert!(here.contains(me));
        assert!(here.sum(&[me], footprint).bytes > 1_000_000);
        assert_eq!(here.ran_ps(), !cfg!(target_os = "macos"));
    }

    /// The offsets `live` reads `struct kinfo_proc` at, checked on this process's own entry; pid 0 is left out, as
    /// `ps` leaves it out.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_process_list_names_this_process_and_its_parent() {
        let list = live::list().expect("the kernel's process list");
        let me = std::process::id() as i32;
        // SAFETY: a plain syscall.
        let parent = unsafe { libc::getppid() };
        assert_eq!(list.iter().filter(|(pid, _, _)| *pid == me).collect::<Vec<_>>(), [&(me, parent, false)]);
        assert!(list.len() > 50, "{} processes", list.len());
        assert!(!list.iter().any(|(pid, _, _)| *pid == 0));
        assert!(tree_now(parent).contains(&me) && !tree_now(me).contains(&parent));
        assert!(!Procs::read().contains(0) && !Procs::snapshot().contains(0));
        // In `ps`'s order (by terminal, then pid), so that a tree is walked, and its CPU added up, in the same order.
        // Processes start, end and take a terminal between the two looks: those that did not are compared, and
        // the comparison is tried again when another Mac process changed meanwhile.
        let same_order = || {
            let ps = String::from_utf8(Command::new("/bin/ps").args(["-axo", "pid="]).output().unwrap().stdout).unwrap();
            let printed: Vec<i32> = ps.lines().filter_map(|l| l.trim().parse().ok()).collect();
            let listed: Vec<i32> = live::list().unwrap().iter().map(|(pid, _, _)| *pid).filter(|p| printed.contains(p)).collect();
            let printed: Vec<i32> = printed.into_iter().filter(|p| listed.contains(p)).collect();
            (listed == printed, listed, printed)
        };
        let mut last = (false, Vec::new(), Vec::new());
        assert!((0..10).any(|_| { last = same_order(); last.0 }), "read here: {:?}\nps: {:?}", last.1, last.2);
    }

    /// The listing read in this process (`read`) has the processes, parent links and figures `ps` prints (#524), for
    /// a private tmux server whose pane's shell started two children, and for this test's own children: one
    /// running, and one that has ended and is not collected yet, which `ps` lists with 0 for both figures.
    #[cfg(target_os = "macos")]
    #[test]
    fn reading_processes_here_gives_what_ps_prints() {
        let pause = || std::thread::sleep(Duration::from_millis(100));
        let server = crate::test_common::test_dir::TmuxServer::new(crate::tmux::find_tmux_bin(), format!("shifu-procs-{}", std::process::id()));
        let pane = "sleep 300 & sleep 300 & wait";
        assert!(server.tmux().args(["-f", "/dev/null", "new-session", "-d", "-s", "procs", pane]).status().unwrap().success());
        let out = server.tmux().args(["display-message", "-p", "-t", "procs", "#{pid}"]).output().unwrap();
        let tmux_pid: i32 = String::from_utf8_lossy(&out.stdout).trim().parse().unwrap();
        let mut children = Children(Vec::new());
        let running_pid = children.start("/bin/sleep", &["300"]);
        let ended_pid = children.start("/usr/bin/true", &[]);
        let has_ended = || live::list().unwrap().contains(&(ended_pid, std::process::id() as i32, true));
        assert!((0..100).any(|_| has_ended() || { pause(); false }), "true never ended");
        let figures = |procs: &Procs| {
            let mut pids = procs.tree(tmux_pid);
            // Unsorted: the tree is walked in the same order as well.
            pids.extend([running_pid, ended_pid]);
            pids.iter().map(|&p| (p, procs.rss.get(&p).copied(), procs.cpu.get(&p).copied())).collect::<Vec<_>>()
        };
        // An idle process's CPU is a decaying average, and the server has just worked: the two listings, taken one
        // after the other, agree once it has settled.
        let mut last = (Vec::new(), Vec::new());
        // The server, the pane's shell and its two sleeps (once the shell has started them), and this test's two
        // children.
        let agreed = (0..100).any(|_| {
            last = (figures(&Procs::read()), figures(&Procs::snapshot()));
            (last.0.len() == 6 && last.0 == last.1) || { pause(); false }
        });
        assert!(agreed, "read here: {:?}\nps: {:?}", last.0, last.1);
        assert!(last.0.contains(&(ended_pid, Some(0), Some(0.0))), "{:?}", last.0);
        assert!(last.0.iter().filter(|(p, _, _)| *p != ended_pid).all(|(_, rss, _)| rss.is_some_and(|b| b > 0)), "{:?}", last.0);
        let here = Procs::read();
        let mine = here.tree(std::process::id() as i32);
        assert!(mine.contains(&running_pid) && mine.contains(&ended_pid), "{mine:?}");
        assert_eq!(here.sum(&here.tree(tmux_pid), footprint).processes, 4);
        assert!(!here.ran_ps());
        // A busy process's CPU moves from one moment to the next, so it is compared roughly: the same scale.
        let busy_pid = children.start("/usr/bin/yes", &[]);
        std::thread::sleep(Duration::from_millis(500));
        let (here, ps) = (Procs::read().cpu[&busy_pid], Procs::snapshot().cpu[&busy_pid]);
        drop(children);
        assert!(here > 5.0 && ps > 5.0 && here / ps > 0.5 && here / ps < 2.0, "busy: {here}% read here, {ps}% from ps");
    }

    /// A test's child processes, each in a process group of its own, ended with everything it started and
    /// collected when the test ends, passed or not.
    #[cfg(target_os = "macos")]
    struct Children(Vec<std::process::Child>);

    #[cfg(target_os = "macos")]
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

    #[cfg(target_os = "macos")]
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

    /// A process of another user (a `sudo` an agent ran, say) is listed by `read`, but only the setuid `ps` can read
    /// its figures: a sum that counts one takes them from a `ps` listing, and one that does not starts no `ps`.
    #[test]
    fn another_users_process_has_its_figures_from_a_ps_listing() {
        let mut procs = Procs::parse("10 1 2048 1.5\n");
        procs.kids.entry(10).or_default().push(11);
        procs.others.insert(11);
        assert!(procs.contains(11));
        assert_eq!(procs.pids(), [10, 11]);
        assert_eq!(procs.sum(&[10], |_| None).bytes, 2048 * 1024);
        assert!(!procs.ran_ps(), "nothing of another user's was counted");
        procs.ps.set(Box::new(Procs::parse("11 10 4096 2.5\n"))).unwrap();
        let u = procs.sum(&procs.tree(10), |_| None);
        assert_eq!((u.bytes, u.processes), ((2048 + 4096) * 1024, 2));
        assert!((u.cpu - 4.0).abs() < 0.01, "{}", u.cpu);
        // A footprint still comes first.
        assert_eq!(procs.sum(&[11], |_| Some(7)).bytes, 7);
        assert!(procs.ran_ps());
    }

    /// The same with a real one: launchd runs as root.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_root_process_is_counted_from_ps() {
        // SAFETY: a plain syscall.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let procs = Procs::read();
        assert!(procs.others.contains(&1) && procs.contains(1));
        assert!(!procs.ran_ps());
        let u = procs.sum(&[1], |_| None);
        assert_eq!(u.processes, 1);
        assert!(u.bytes > 0, "launchd's RSS from ps");
        assert!(procs.ran_ps());
    }
}
