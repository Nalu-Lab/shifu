use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::Serialize;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::BorrowedFd;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

#[derive(Clone, Serialize)]
struct PtyData {
    id: u32,
    data: String,
    /// Bytes emitted for this PTY so far, this event included. The page hands it back through `pty_ack` once its
    /// terminal has taken the text in (`Ptys::ack`).
    seq: u64,
}

#[derive(Clone, Serialize)]
struct PtyExit {
    id: u32,
    code: Option<u32>,
}

struct Session {
    master: Mutex<Box<dyn MasterPty + Send>>,
    writer: InputQueue,
    input: Arc<PaneGate>,
    pane: String,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    flow: Arc<Flow>,
}

/// All live PTYs, keyed by the id handed to the frontend.
#[derive(Default, Clone)]
pub struct Ptys {
    next_id: Arc<AtomicU32>,
    sessions: Arc<Mutex<HashMap<u32, Arc<Session>>>>,
    inputs: Arc<Mutex<HashMap<String, Arc<PaneGate>>>>,
}

impl Ptys {
    pub fn spawn(
        &self,
        app: AppHandle,
        program: &str,
        args: &[String],
        size: PtySize,
        cwd: Option<&str>,
        env: &[(String, String)],
        pane: &str,
    ) -> Result<u32, String> {
        let pair = native_pty_system().openpty(size).map_err(|e| e.to_string())?;

        let mut cmd = CommandBuilder::new(program);
        cmd.args(args);
        if let Some(cwd) = cwd {
            cmd.cwd(cwd);
        }
        // A GUI app launched from Finder has no locale; without UTF-8 tmux mangles Chinese.
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("LANG", "en_US.UTF-8");
        // tmux refuses to nest when TMUX is set (the app may be started from inside tmux).
        cmd.env_remove("TMUX");
        for (k, v) in env {
            cmd.env(k, v);
        }

        let mut child = pair.slave.spawn_command(cmd).map_err(|e| e.to_string())?;
        // Keeping our copy of the slave open would stop the reader from ever seeing EOF.
        drop(pair.slave);
        let reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer = InputQueue::spawn(input_writer(&*pair.master)?);
        // Flow-controlled from the start: the page owns this PTY from the moment it asked for it, so even a quiet
        // PTY that later floods stays within the window before the terminal's first write completes.
        let flow = Arc::new(Flow::controlled());

        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.sessions.lock().unwrap().insert(
            id,
            Arc::new(Session {
                master: Mutex::new(pair.master),
                writer,
                killer: Mutex::new(child.clone_killer()),
                input: self.input_lock(pane),
                pane: pane.to_string(),
                flow: Arc::clone(&flow),
            }),
        );

        let sessions = Arc::clone(&self.sessions);
        std::thread::spawn(move || {
            pump_output(reader, &flow, |data, seq| {
                let _ = app.emit("pty-data", PtyData { id, data, seq });
            });
            let code = child.wait().ok().map(|s| s.exit_code());
            sessions.lock().unwrap().remove(&id);
            let _ = app.emit("pty-exit", PtyExit { id, code });
        });
        Ok(id)
    }

    fn session(&self, id: u32) -> Result<Arc<Session>, String> {
        self.sessions.lock().unwrap().get(&id).cloned().ok_or_else(|| "no such pty".into())
    }

    fn input_lock(&self, pane: &str) -> Arc<PaneGate> {
        self.inputs.lock().unwrap().entry(pane.to_string()).or_default().clone()
    }

    /// Types `data` into the PTY. The caller waits at most `INPUT_WAIT`; a terminal that stopped reading its input
    /// (a wedged `tmux attach`) answers with an error instead. The pane's gate stays held until the bytes are
    /// really written (or the write fails as the terminal closes), so late keys can never land inside a queued
    /// message's composer check, paste and submit.
    pub fn write(&self, id: u32, data: &str) -> Result<(), String> {
        self.write_within(id, data, INPUT_WAIT)
    }

    /// `wait` covers the whole call: waiting for the pane and then for the write share one deadline.
    fn write_within(&self, id: u32, data: &str, wait: Duration) -> Result<(), String> {
        let deadline = Instant::now() + wait;
        let s = self.session(id)?;
        let held = s.input.acquire(wait).ok_or_else(not_taking_input)?;
        if !self.is_current(id, &s) {
            return Err("pty detached while input was waiting".into());
        }
        // Queued with the pane even when no time is left: the bytes keep the pane until they are in.
        s.writer.write(data.as_bytes(), Some(held), deadline.saturating_duration_since(Instant::now()))
    }

    fn is_current(&self, id: u32, s: &Arc<Session>) -> bool {
        self.sessions.lock().unwrap().get(&id).is_some_and(|current| Arc::ptr_eq(current, s))
    }

    /// The page has taken in this PTY's output up to `seq` (see `PtyData::seq`). An unknown id is a terminal that
    /// already ended: nothing waits on its acknowledgements.
    pub fn ack(&self, id: u32, seq: u64) {
        if let Ok(s) = self.session(id) {
            s.flow.ack(seq);
        }
    }

    /// All attachments of a pane share its final composer-check/paste/submit gate.
    /// The registry lock is released before waiting; unrelated panes remain usable. Waits at most `INPUT_WAIT`
    /// for a pane whose terminal is not taking a keystroke.
    pub fn serialize_input<T>(&self, pane: &str, action: impl FnOnce() -> T) -> Result<T, String> {
        let _held = self.input_lock(pane).acquire(INPUT_WAIT).ok_or_else(not_taking_input)?;
        Ok(action())
    }

    /// `serialize_input` without waiting: `None` when the pane is busy, so a caller with other panes to serve
    /// (the agents watcher's queued input) comes back to this one later.
    pub fn try_serialize_input<T>(&self, pane: &str, action: impl FnOnce() -> T) -> Option<T> {
        let _held = self.input_lock(pane).acquire(Duration::ZERO)?;
        Some(action())
    }

    pub fn session_input<T>(&self, id: u32, action: impl FnOnce(&str) -> Result<T, String>) -> Result<T, String> {
        let s = self.session(id)?;
        let _held = s.input.acquire(INPUT_WAIT).ok_or_else(not_taking_input)?;
        if !self.is_current(id, &s) {
            return Err("pty detached while input was waiting".into());
        }
        action(&s.pane)
    }

    pub fn resize(&self, id: u32, size: PtySize) -> Result<(), String> {
        let s = self.session(id)?;
        s.master.lock().unwrap().resize(size).map_err(|e| e.to_string())
    }

    pub fn kill(&self, id: u32) -> Result<(), String> {
        let s = self.sessions.lock().unwrap().remove(&id).ok_or("no such pty")?;
        // Its panel is gone: the pump must not wait for acknowledgements while the client drains and exits.
        s.flow.close();
        s.killer.lock().unwrap().kill().map_err(|e| e.to_string())
    }
}

/// A writer onto the PTY master that does NOT send EOF when dropped.
///
/// `MasterPty::take_writer()` returns a writer whose `Drop` types `"\n"` + the EOF character into the PTY so the
/// child sees end of input. When we close a panel the `tmux attach` client may still be alive for a moment, reads
/// that Enter + Ctrl-D as keystrokes and forwards them to the agent's pane (Ctrl-D twice quits Claude Code).
/// A plain duplicate of the master descriptor writes the same bytes and has no such `Drop`.
fn input_writer(master: &dyn MasterPty) -> Result<File, String> {
    let fd = master.as_raw_fd().ok_or("pty has no file descriptor")?;
    // SAFETY: `fd` belongs to `master`, which outlives this call; the duplicate is owned by the returned File.
    let owned = unsafe { BorrowedFd::borrow_raw(fd) }.try_clone_to_owned().map_err(|e| e.to_string())?;
    Ok(File::from(owned))
}

/// How long a keystroke or paste waits for the terminal to take it before the caller is told it is stuck.
const INPUT_WAIT: Duration = Duration::from_secs(5);
/// Writes queued behind one that has not finished; more are refused at once.
const INPUT_QUEUE: usize = 64;

type InputJob = (Vec<u8>, SyncSender<std::io::Result<()>>, Option<GateHeld>);

fn not_taking_input() -> String {
    crate::tr("终端没有在接收输入，这次的按键没有送出", "The terminal is not taking input; these keys were not sent").to_string()
}

/// One pane's input gate: whoever holds it is the only one typing into or pasting into that pane. Unlike a
/// `MutexGuard`, the hold (`GateHeld`) can move to another thread, so a write that outlives its caller's wait keeps
/// the pane until the bytes are really in.
#[derive(Default)]
pub(crate) struct PaneGate {
    busy: Mutex<bool>,
    freed: Condvar,
}

pub(crate) struct GateHeld(Arc<PaneGate>);

impl PaneGate {
    /// Takes the gate, waiting at most `wait` for it; `None` when it stayed busy.
    fn acquire(self: &Arc<Self>, wait: Duration) -> Option<GateHeld> {
        let busy = self.busy.lock().unwrap_or_else(|e| e.into_inner());
        let (mut busy, _) = self.freed.wait_timeout_while(busy, wait, |busy| *busy).unwrap_or_else(|e| e.into_inner());
        if *busy {
            return None;
        }
        *busy = true;
        Some(GateHeld(Arc::clone(self)))
    }
}

impl Drop for GateHeld {
    fn drop(&mut self) {
        *self.0.busy.lock().unwrap_or_else(|e| e.into_inner()) = false;
        self.0.freed.notify_one();
    }
}

/// Input for one PTY, written in order by its own thread. A write into a PTY blocks while the program on the other
/// end does not read, and the descriptor shares its open file with the output reader, so it cannot be made
/// non-blocking; instead the caller waits a bounded time for its write to finish, while the job carries the
/// pane's gate until it is done.
struct InputQueue {
    jobs: SyncSender<InputJob>,
}

impl InputQueue {
    fn spawn(mut writer: impl Write + Send + 'static) -> Self {
        let (jobs, queue) = sync_channel::<InputJob>(INPUT_QUEUE);
        // Ends once the session (the only sender) is dropped and the queue is drained.
        std::thread::spawn(move || {
            for (bytes, done, held) in queue {
                let result = writer.write_all(&bytes).and_then(|()| writer.flush());
                // The pane is free again only once the bytes are in (or the write failed).
                drop(held);
                let _ = done.send(result);
            }
        });
        InputQueue { jobs }
    }

    /// Queues `bytes` with the pane's gate and waits up to `wait` for them to be written. After a timeout they stay
    /// queued, still holding the gate, and go in, in order, if the terminal starts reading again.
    fn write(&self, bytes: &[u8], held: Option<GateHeld>, wait: Duration) -> Result<(), String> {
        let stuck = || crate::tr("终端没有在接收输入，按键可能稍后才到", "The terminal is not taking input; keys may arrive late").to_string();
        let (done, finished) = sync_channel(1);
        match self.jobs.try_send((bytes.to_vec(), done, held)) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => return Err(stuck()),
            Err(TrySendError::Disconnected(_)) => return Err("pty closed".into()),
        }
        match finished.recv_timeout(wait) {
            Ok(result) => result.map_err(|e| e.to_string()),
            Err(RecvTimeoutError::Timeout) => Err(stuck()),
            Err(RecvTimeoutError::Disconnected) => Err("pty closed".into()),
        }
    }
}

/// Reads the PTY on one thread and emits on another, merging what arrives within `COALESCE` of the previous read
/// into one event. A TUI repaint arrives as many small reads; each event is a hop through the main thread into
/// the page, so one per read kept the main thread busy while agents streamed (Orca batches the same way, 2 ms).
const COALESCE: Duration = Duration::from_millis(3);
const MAX_EVENT_BYTES: usize = 64 * 1024;
const READ_BYTES: usize = 16 * 1024;
/// Reads held between the reader and the emitter. When it is full the reader stops reading, the kernel's PTY
/// buffer fills, and the program writing (the `tmux attach` client) waits: output never piles up in this process.
const READ_QUEUE: usize = 8;
/// Output emitted but not yet acknowledged by the page. Past it the emitter waits for the terminal to catch up, so
/// a flood cannot queue unbounded events between the main thread and the page. Ten full events: ordinary output
/// never comes near it, and a page that keeps up never waits.
const IN_FLIGHT: u64 = 10 * MAX_EVENT_BYTES as u64;
/// A page that stops acknowledging (a bug, a lost call) still gets one event per this long: slowed, never frozen.
const ACK_STALL: Duration = Duration::from_secs(2);

/// Flow control between the emitter and the page. `sent` counts emitted bytes; the page acknowledges the `seq` of the
/// last event its terminal has written. A `Flow::default()` waits for nothing until its first acknowledgement; the
/// app's PTYs start `controlled`, as if 0 had been acknowledged.
#[derive(Default)]
struct Flow {
    state: Mutex<FlowState>,
    changed: Condvar,
}

#[derive(Default)]
struct FlowState {
    sent: u64,
    acked: Option<u64>,
    closed: bool,
}

impl Flow {
    fn controlled() -> Self {
        Flow { state: Mutex::new(FlowState { acked: Some(0), ..FlowState::default() }), changed: Condvar::new() }
    }

    /// Records `bytes` more emitted; returns the event's `seq`.
    fn sent(&self, bytes: usize) -> u64 {
        let mut s = self.state.lock().unwrap();
        s.sent += bytes as u64;
        s.sent
    }

    fn ack(&self, seq: u64) {
        let mut s = self.state.lock().unwrap();
        let seq = seq.min(s.sent);
        if s.acked.is_none_or(|acked| seq > acked) {
            s.acked = Some(seq);
            self.changed.notify_all();
        }
    }

    fn close(&self) {
        self.state.lock().unwrap().closed = true;
        self.changed.notify_all();
    }

    /// Waits while more than `limit` bytes are unacknowledged, for at most `stall`. False when it gave up waiting.
    fn wait_for_room(&self, limit: u64, stall: Duration) -> bool {
        let behind = |s: &mut FlowState| !s.closed && s.acked.is_some_and(|acked| s.sent - acked > limit);
        let (_state, waited) = self.changed.wait_timeout_while(self.state.lock().unwrap(), stall, behind).unwrap();
        !waited.timed_out()
    }
}

/// The next event's bytes: one read, plus whatever follows within `window` of the previous one, up to `max` bytes.
/// `None` once the reader has finished and everything it read was taken.
fn next_batch(reads: &Receiver<Vec<u8>>, window: Duration, max: usize) -> Option<Vec<u8>> {
    let mut batch = reads.recv().ok()?;
    while batch.len() < max {
        match reads.recv_timeout(window) {
            Ok(more) => batch.extend_from_slice(&more),
            Err(_) => break,
        }
    }
    Some(batch)
}

/// Runs until the PTY's output ends: reads on a second thread into a bounded queue, and hands each coalesced,
/// UTF-8-whole piece to `emit` with its `seq`, first waiting while the page is behind.
fn pump_output(mut reader: Box<dyn Read + Send>, flow: &Flow, mut emit: impl FnMut(String, u64)) {
    let (tx, rx) = sync_channel::<Vec<u8>>(READ_QUEUE);
    std::thread::spawn(move || {
        let mut buf = [0u8; READ_BYTES];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    // Blocks while the queue is full: the PTY is not read until the emitter catches up.
                    if tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    let mut chunker = Utf8Chunker::default();
    let mut send = |data: String| {
        if !data.is_empty() {
            let seq = flow.sent(data.len());
            emit(data, seq);
        }
    };
    // Ends when the reader thread has hit EOF and dropped its sender.
    while let Some(batch) = next_batch(&rx, COALESCE, MAX_EVENT_BYTES) {
        flow.wait_for_room(IN_FLIGHT, ACK_STALL);
        send(chunker.push(&batch));
    }
    send(chunker.finish());
}

/// Turns a byte stream read in arbitrary chunks into Strings without splitting a
/// multi-byte character: an incomplete trailing sequence is held back until the
/// next chunk completes it. Bytes that can never be valid UTF-8 become U+FFFD.
#[derive(Default)]
struct Utf8Chunker {
    pending: Vec<u8>,
}

impl Utf8Chunker {
    fn push(&mut self, bytes: &[u8]) -> String {
        let mut buf = std::mem::take(&mut self.pending);
        buf.extend_from_slice(bytes);
        let mut out = String::new();
        let mut rest = &buf[..];
        loop {
            match std::str::from_utf8(rest) {
                Ok(s) => {
                    out.push_str(s);
                    rest = &[];
                    break;
                }
                Err(e) => {
                    let (valid, after) = rest.split_at(e.valid_up_to());
                    out.push_str(&String::from_utf8_lossy(valid));
                    match e.error_len() {
                        Some(n) => {
                            out.push('\u{FFFD}');
                            rest = &after[n..];
                        }
                        None => {
                            rest = after;
                            break;
                        }
                    }
                }
            }
        }
        self.pending = rest.to_vec();
        out
    }

    /// At end of stream, whatever is still held back is a truncated character.
    fn finish(&mut self) -> String {
        String::from_utf8_lossy(&std::mem::take(&mut self.pending)).into_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pane_gate_blocks_same_pane_but_not_other_panes_or_registry() {
        let ptys = Ptys::default();
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (same_tx, same_rx) = std::sync::mpsc::channel();
        let (other_tx, other_rx) = std::sync::mpsc::channel();
        std::thread::scope(|threads| {
            ptys.serialize_input("%1", || {
                threads.spawn(|| {
                    started_tx.send(()).unwrap();
                    ptys.serialize_input("%1", || same_tx.send(()).unwrap()).unwrap();
                });
                started_rx.recv().unwrap();
                threads.spawn(|| {
                    ptys.serialize_input("%2", || other_tx.send(()).unwrap()).unwrap();
                });
                other_rx.recv_timeout(Duration::from_secs(2)).unwrap();
                assert!(ptys.sessions.try_lock().is_ok());
                assert!(same_rx.recv_timeout(Duration::from_millis(30)).is_err());
            }).unwrap();
            same_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        });
    }

    #[test]
    fn waiting_paste_keeps_other_keyboard_resize_and_detach_working() {
        let ptys = Ptys::default();
        let mut children = Vec::new();
        for (id, pane) in [(1, "%1"), (2, "%1"), (3, "%2")] {
            let pair = native_pty_system().openpty(PtySize { rows: 24, cols: 80, pixel_width: 0, pixel_height: 0 }).unwrap();
            let child = pair.slave.spawn_command(CommandBuilder::new("cat")).unwrap();
            drop(pair.slave);
            let writer = input_writer(&*pair.master).unwrap();
            ptys.sessions.lock().unwrap().insert(id, Arc::new(Session {
                master: Mutex::new(pair.master), writer: InputQueue::spawn(writer),
                killer: Mutex::new(child.clone_killer()), input: ptys.input_lock(pane), pane: pane.to_string(),
                flow: Arc::default(),
            }));
            children.push(child);
        }
        let (same_tx, same_rx) = std::sync::mpsc::channel();
        let (other_tx, other_rx) = std::sync::mpsc::channel();
        std::thread::scope(|threads| {
            ptys.serialize_input("%1", || {
                threads.spawn(|| { same_tx.send(ptys.write(2, "draft")).unwrap(); });
                threads.spawn(|| {
                    ptys.write(3, "hello").unwrap();
                    ptys.resize(3, PtySize { rows: 30, cols: 90, pixel_width: 0, pixel_height: 0 }).unwrap();
                    ptys.kill(3).unwrap();
                    other_tx.send(()).unwrap();
                });
                other_rx.recv_timeout(Duration::from_secs(2)).unwrap();
                assert!(same_rx.recv_timeout(Duration::from_millis(30)).is_err());
            }).unwrap();
            same_rx.recv_timeout(Duration::from_secs(2)).unwrap().unwrap();
        });
        for mut child in children { child.kill().ok(); child.wait().ok(); }
    }

    /// Closing our input side must not look like Enter + Ctrl-D to whatever is on the other end.
    /// `cat` quits on Ctrl-D at the start of a line, so it is a reliable detector.
    fn child_survives_dropping(use_input_writer: bool) -> bool {
        let pair = native_pty_system().openpty(PtySize { rows: 24, cols: 80, pixel_width: 0, pixel_height: 0 }).unwrap();
        let mut child = pair.slave.spawn_command(CommandBuilder::new("cat")).unwrap();
        drop(pair.slave);
        // Keep reading so the child never blocks on output.
        let mut reader = pair.master.try_clone_reader().unwrap();
        std::thread::spawn(move || while matches!(reader.read(&mut [0u8; 256]), Ok(n) if n > 0) {});
        if use_input_writer {
            drop(input_writer(&*pair.master).unwrap());
        } else {
            drop(pair.master.take_writer().unwrap());
        }
        std::thread::sleep(Duration::from_millis(400));
        let alive = child.try_wait().unwrap().is_none();
        child.kill().ok();
        alive
    }

    #[test]
    fn dropping_our_writer_sends_no_eof_to_the_child() {
        assert!(child_survives_dropping(true));
    }

    #[test]
    fn the_stock_writer_does_send_eof_which_is_why_we_avoid_it() {
        assert!(!child_survives_dropping(false));
    }

    #[test]
    fn every_split_point_of_mixed_text_decodes_intact() {
        let text = "echo 你好 shifu — 😀 café\r\n";
        let bytes = text.as_bytes();
        for cut in 0..=bytes.len() {
            let mut c = Utf8Chunker::default();
            let mut out = c.push(&bytes[..cut]);
            out += &c.push(&bytes[cut..]);
            out += &c.finish();
            assert_eq!(out, text, "split at byte {cut}");
        }
    }

    #[test]
    fn one_byte_at_a_time_decodes_intact() {
        let text = "汉字输出 ok";
        let mut c = Utf8Chunker::default();
        let mut out = String::new();
        for b in text.as_bytes() {
            out += &c.push(&[*b]);
        }
        assert_eq!(out, text);
    }

    #[test]
    fn incomplete_tail_is_held_back_not_replaced() {
        let mut c = Utf8Chunker::default();
        assert_eq!(c.push(&"你".as_bytes()[..2]), "");
        assert_eq!(c.push(&"你".as_bytes()[2..]), "你");
    }

    #[test]
    fn invalid_bytes_become_replacement_and_stream_continues() {
        let mut c = Utf8Chunker::default();
        assert_eq!(c.push(b"a\xffb"), "a\u{FFFD}b");
        // A lead byte followed by a non-continuation byte is invalid, not pending.
        assert_eq!(c.push(b"\xe4\xbdx"), "\u{FFFD}x");
    }

    #[test]
    fn truncated_character_at_eof_is_flushed_as_replacement() {
        let mut c = Utf8Chunker::default();
        assert_eq!(c.push(&"你".as_bytes()[..1]), "");
        assert_eq!(c.finish(), "\u{FFFD}");
    }
}

#[cfg(test)]
mod backpressure {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc::{channel, Sender};

    /// Endless-looking output of `total` bytes, counting how much has been read so far.
    struct Flood {
        left: usize,
        read: Arc<AtomicUsize>,
    }

    impl Read for Flood {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = buf.len().min(self.left);
            buf[..n].fill(b'x');
            self.left -= n;
            self.read.fetch_add(n, Ordering::SeqCst);
            Ok(n)
        }
    }

    #[test]
    fn a_flood_is_not_read_ahead_of_a_page_that_has_fallen_behind() {
        const TOTAL: usize = 16 * 1024 * 1024;
        let read = Arc::new(AtomicUsize::new(0));
        let flow = Arc::new(Flow::default());
        // The page has acknowledged once (it does flow control) and then stops keeping up.
        flow.ack(0);
        let emitted = Arc::new(AtomicUsize::new(0));
        let pump = {
            let (reader, flow, emitted) = (Flood { left: TOTAL, read: read.clone() }, flow.clone(), emitted.clone());
            std::thread::spawn(move || {
                let mut last = 0;
                pump_output(Box::new(reader), &flow, |data, seq| {
                    assert_eq!(seq, last + data.len() as u64);
                    last = seq;
                    emitted.fetch_add(data.len(), Ordering::SeqCst);
                });
            })
        };
        std::thread::sleep(Duration::from_millis(300));
        // Emitted: up to the in-flight window plus one event; read: that plus what the bounded queue and the reader hold.
        let bound = IN_FLIGHT as usize + MAX_EVENT_BYTES + (READ_QUEUE + 2) * READ_BYTES + MAX_EVENT_BYTES;
        let (got, out) = (read.load(Ordering::SeqCst), emitted.load(Ordering::SeqCst));
        assert!(out <= IN_FLIGHT as usize + MAX_EVENT_BYTES, "emitted {out} without acknowledgement");
        assert!(got <= bound, "read {got} bytes ahead of a page that is behind (bound {bound})");
        assert!(got < TOTAL);
        // The page catches up: the rest comes through, every byte once.
        let catch_up = {
            let flow = flow.clone();
            std::thread::spawn(move || while !pump.is_finished() {
                flow.ack(u64::MAX);
                std::thread::sleep(Duration::from_millis(1));
            })
        };
        catch_up.join().unwrap();
        assert_eq!(read.load(Ordering::SeqCst), TOTAL);
        assert_eq!(emitted.load(Ordering::SeqCst), TOTAL);
    }

    /// Output that starts after a quiet spell.
    struct QuietThenFlood(Flood, bool);

    impl Read for QuietThenFlood {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if !self.1 {
                self.1 = true;
                std::thread::sleep(Duration::from_millis(100));
            }
            self.0.read(buf)
        }
    }

    #[test]
    fn a_quiet_pty_that_starts_flooding_stays_within_the_window_before_any_ack() {
        let read = Arc::new(AtomicUsize::new(0));
        // As `Ptys::spawn` makes it: no acknowledgement has arrived yet.
        let flow = Arc::new(Flow::controlled());
        let emitted = Arc::new(AtomicUsize::new(0));
        {
            let (reader, flow, emitted) = (QuietThenFlood(Flood { left: 8 << 20, read: read.clone() }, false), flow.clone(), emitted.clone());
            std::thread::spawn(move || pump_output(Box::new(reader), &flow, |data, _| { emitted.fetch_add(data.len(), Ordering::SeqCst); }));
        }
        std::thread::sleep(Duration::from_millis(500));
        let out = emitted.load(Ordering::SeqCst);
        assert!(out > 0, "the flood started");
        assert!(out <= IN_FLIGHT as usize + MAX_EVENT_BYTES, "emitted {out} before the page acknowledged anything");
        flow.close();
    }

    #[test]
    fn nothing_waits_until_the_page_first_acknowledges() {
        let flow = Flow::default();
        flow.sent(10 * IN_FLIGHT as usize);
        assert!(flow.wait_for_room(IN_FLIGHT, Duration::from_secs(5)));
        flow.ack(0);
        let started = Instant::now();
        assert!(!flow.wait_for_room(IN_FLIGHT, Duration::from_millis(50)), "behind after the first acknowledgement");
        assert!(started.elapsed() >= Duration::from_millis(50));
    }

    #[test]
    fn an_acknowledgement_or_a_kill_releases_the_waiting_emitter() {
        for release in [|f: &Flow| f.ack(u64::MAX), |f: &Flow| f.close()] {
            let flow = Arc::new(Flow::default());
            flow.sent(2 * IN_FLIGHT as usize);
            flow.ack(0);
            let waiter = { let flow = flow.clone(); std::thread::spawn(move || flow.wait_for_room(IN_FLIGHT, Duration::from_secs(10))) };
            std::thread::sleep(Duration::from_millis(30));
            release(&flow);
            assert!(waiter.join().unwrap());
        }
        // An acknowledgement past what was sent, or an older one, cannot open the window wider than real.
        let flow = Flow::default();
        flow.sent(100);
        flow.ack(1_000_000);
        flow.ack(5);
        flow.sent(IN_FLIGHT as usize + 1);
        assert!(!flow.wait_for_room(IN_FLIGHT, Duration::from_millis(10)));
    }

    #[test]
    fn reads_close_together_become_one_event_up_to_the_cap() {
        let (tx, rx) = sync_channel(READ_QUEUE);
        for _ in 0..3 { tx.send(vec![b'a'; 1000]).unwrap(); }
        assert_eq!(next_batch(&rx, Duration::from_millis(50), MAX_EVENT_BYTES).unwrap().len(), 3000);
        for _ in 0..5 { tx.send(vec![b'b'; 1000]).unwrap(); }
        // The cap ends an event; the rest starts the next one.
        assert_eq!(next_batch(&rx, Duration::from_millis(50), 2500).unwrap().len(), 3000);
        assert_eq!(next_batch(&rx, Duration::from_millis(50), 2500).unwrap().len(), 2000);
        drop(tx);
        assert_eq!(next_batch(&rx, Duration::from_millis(50), MAX_EVENT_BYTES), None);
    }

    /// A terminal that has stopped reading: each write waits until the test lets it through.
    struct Stuck(std::sync::mpsc::Receiver<()>, Sender<Vec<u8>>);

    impl Write for Stuck {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.recv().ok();
            self.1.send(buf.to_vec()).ok();
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
    }

    #[test]
    fn a_stuck_terminal_answers_in_bounded_time_and_keeps_the_order() {
        let (release, held) = channel();
        let (wrote, written) = channel();
        let queue = InputQueue::spawn(Stuck(held, wrote));
        let started = Instant::now();
        assert!(queue.write(b"first", None, Duration::from_millis(50)).is_err());
        assert!(queue.write(b"second", None, Duration::from_millis(50)).is_err());
        assert!(started.elapsed() < Duration::from_secs(2));
        // The terminal reads again: what was typed goes in once, in order.
        for _ in 0..3 { release.send(()).unwrap(); }
        assert_eq!(queue.write(b"third", None, Duration::from_secs(2)), Ok(()));
        let got: Vec<Vec<u8>> = written.try_iter().collect();
        assert_eq!(got, [b"first".to_vec(), b"second".to_vec(), b"third".to_vec()]);
    }

    #[test]
    fn a_full_input_queue_refuses_at_once() {
        let (_release, held) = channel();
        let (wrote, _written) = channel();
        let queue = InputQueue::spawn(Stuck(held, wrote));
        // One write is in progress, INPUT_QUEUE wait behind it.
        for _ in 0..=INPUT_QUEUE { let _ = queue.write(b"k", None, Duration::from_millis(1)); }
        let started = Instant::now();
        assert!(queue.write(b"k", None, Duration::from_secs(5)).is_err());
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn waiting_for_the_pane_and_for_the_write_share_one_allowance() {
        let ptys = Ptys::default();
        let (_release, held) = channel();
        let (wrote, _written) = channel();
        let pair = native_pty_system().openpty(PtySize { rows: 24, cols: 80, pixel_width: 0, pixel_height: 0 }).unwrap();
        let mut child = pair.slave.spawn_command(CommandBuilder::new("cat")).unwrap();
        drop(pair.slave);
        ptys.sessions.lock().unwrap().insert(1, Arc::new(Session {
            master: Mutex::new(pair.master), writer: InputQueue::spawn(Stuck(held, wrote)),
            killer: Mutex::new(child.clone_killer()), input: ptys.input_lock("%7"), pane: "%7".into(), flow: Arc::default(),
        }));
        std::thread::scope(|threads| {
            let (holding, held_now) = channel();
            let ptys = &ptys;
            threads.spawn(move || ptys.serialize_input("%7", || {
                holding.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(80));
            }).unwrap());
            held_now.recv().unwrap();
            let started = Instant::now();
            assert!(ptys.write_within(1, "k", Duration::from_millis(120)).is_err());
            let took = started.elapsed();
            assert!(took < Duration::from_millis(170), "one keystroke took {took:?} of a 120 ms allowance");
        });
        child.kill().ok();
        child.wait().ok();
    }

    #[test]
    fn a_timed_out_write_never_lands_inside_another_holders_critical_section() {
        let ptys = Ptys::default();
        let (release, held) = channel();
        let (wrote, written) = channel();
        let pair = native_pty_system().openpty(PtySize { rows: 24, cols: 80, pixel_width: 0, pixel_height: 0 }).unwrap();
        let mut child = pair.slave.spawn_command(CommandBuilder::new("cat")).unwrap();
        drop(pair.slave);
        ptys.sessions.lock().unwrap().insert(1, Arc::new(Session {
            master: Mutex::new(pair.master), writer: InputQueue::spawn(Stuck(held, wrote)),
            killer: Mutex::new(child.clone_killer()), input: ptys.input_lock("%9"), pane: "%9".into(), flow: Arc::default(),
        }));
        // The keystroke's caller gives up; its bytes are still on their way and keep the pane.
        assert!(ptys.write_within(1, "typed", Duration::from_millis(50)).is_err());
        // The agents watcher defers this pane and still serves another.
        assert_eq!(ptys.try_serialize_input("%9", || ()), None);
        assert_eq!(ptys.try_serialize_input("%8", || "served"), Some("served"));
        let written = Mutex::new(written);
        let landed = || written.lock().unwrap().try_iter().count();
        std::thread::scope(|threads| {
            // A queued paste waits for the pane: whatever the late keystroke does, it is not inside this section.
            let section = threads.spawn(|| ptys.serialize_input("%9", || {
                let at_entry = landed();
                std::thread::sleep(Duration::from_millis(50));
                (at_entry, landed())
            }).unwrap());
            std::thread::sleep(Duration::from_millis(50));
            release.send(()).unwrap();
            let (at_entry, during) = section.join().unwrap();
            assert_eq!(at_entry, 1, "the late keystroke had landed before the section began");
            assert_eq!(during, 0, "nothing landed inside the section");
        });
        child.kill().ok();
        child.wait().ok();
    }
}
