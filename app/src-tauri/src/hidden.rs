//! Whether the window can be seen, as the page reports it (`document.hidden`: minimized, on another Space, covered,
//! or the app hidden), so the backend's polling loops can slow down while nobody looks (performance plan, row 10).
//! The page sends the flag once at start and once per change (`window_hidden_set`). A loop waits with `pause`: the
//! short period while the window shows, the long one while it is hidden; shown again, a loop whose last round is
//! older than its short period runs at once, so what comes back on screen is read fresh.
//!
//! Nothing that needs-you notifications depend on waits here: the agents watcher (records, pane table, inbox
//! delivery) and the pending-question scan keep their pace. Nor does the computer-use Stop switch, which is written
//! directly. Only what the window alone shows slows down: full screen, limits, the usage readers, the computer-use
//! record. The quota readers (`limits.rs`, each round a CLI or a request) hear the same flag through `report`, and so
//! does the full-screen watcher while it waits for a resize (`fullscreen::visibility_changed`).

use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub struct Visibility {
    state: Mutex<State>,
    changed: Condvar,
}

struct State {
    hidden: bool,
}

/// The window's flag. Starts as shown: until the page says otherwise, every loop runs at its normal speed.
pub static WINDOW: Visibility = Visibility::new();

impl Visibility {
    pub const fn new() -> Self {
        Visibility { state: Mutex::new(State { hidden: false }), changed: Condvar::new() }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn hidden(&self) -> bool {
        self.lock().hidden
    }

    /// Records what the page reported. Showing wakes every loop waiting in `pause`.
    pub fn set(&self, hidden: bool) {
        let mut state = self.lock();
        if state.hidden == hidden {
            return;
        }
        state.hidden = hidden;
        self.changed.notify_all();
    }

    /// Waits `visible` while the window shows, `hidden` while it is hidden, counted from now; a change of the flag
    /// in between applies to the rest of the wait. So when the window is shown again, a loop whose last round is
    /// older than `visible` runs at once, and one that ran moments ago (the window flapping between Spaces) waits out
    /// its normal period, as the page's `whileShown` does.
    pub fn pause(&self, visible: Duration, hidden: Duration) {
        let started = Instant::now();
        let mut state = self.lock();
        loop {
            let period = if state.hidden { hidden } else { visible };
            let Some(left) = period.checked_sub(started.elapsed()).filter(|left| !left.is_zero()) else { return };
            state = self.changed.wait_timeout(state, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

/// The page's report: sent once when it starts and on every change of `document.hidden`. Cheap: no I/O.
#[tauri::command]
pub fn window_hidden_set(app: tauri::AppHandle, hidden: bool) {
    report(&app, hidden);
}

/// The one way the window's flag changes: the page's report, or a page load (shown until the new page says). The
/// quota readers (`limits::Refresh`) wait on their own lock, which also holds the page's refresh requests, so they
/// are told here rather than through `pause`; they mean the same thing by hidden. So is the full-screen watcher
/// while it waits for a resize on a flag of its own.
pub fn report(app: &tauri::AppHandle, hidden: bool) {
    use tauri::Manager;
    WINDOW.set(hidden);
    crate::fullscreen::visibility_changed();
    if let Some(slow) = app.try_state::<crate::limits::SlowLimits>() {
        slow.refresh.set_shown(!hidden);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    const SHORT: Duration = Duration::from_millis(40);
    const LONG: Duration = Duration::from_secs(30);

    fn timed(flag: &Visibility) -> Duration {
        let started = Instant::now();
        flag.pause(SHORT, LONG);
        started.elapsed()
    }

    #[test]
    fn shown_waits_the_short_period() {
        let flag = Visibility::new();
        assert!(!flag.hidden(), "a window nobody reported on counts as shown");
        let waited = timed(&flag);
        assert!(waited >= SHORT && waited < Duration::from_secs(5), "{waited:?}");
    }

    #[test]
    fn hidden_waits_the_long_period_and_showing_ends_it_at_once() {
        let flag = Arc::new(Visibility::new());
        flag.set(true);
        assert!(flag.hidden());
        let waiter = { let flag = Arc::clone(&flag); std::thread::spawn(move || timed(&flag)) };
        std::thread::sleep(SHORT * 3);
        assert!(!waiter.is_finished(), "still waiting out the hidden period");
        flag.set(false);
        let waited = waiter.join().unwrap();
        assert!(waited < Duration::from_secs(5), "returned when shown, not after the hidden period: {waited:?}");
    }

    #[test]
    fn shown_again_moments_after_a_round_keeps_the_normal_period() {
        let flag = Arc::new(Visibility::new());
        flag.set(true);
        let normal = Duration::from_millis(400);
        let waiter = { let flag = Arc::clone(&flag); std::thread::spawn(move || { let t = Instant::now(); flag.pause(normal, LONG); t.elapsed() }) };
        std::thread::sleep(Duration::from_millis(20));
        flag.set(false);
        let waited = waiter.join().unwrap();
        assert!(waited >= normal && waited < Duration::from_secs(5), "a round 20 ms ago is not run again on showing: {waited:?}");
    }

    #[test]
    fn hiding_during_a_short_wait_stretches_it_and_repeating_a_flag_changes_nothing() {
        let flag = Arc::new(Visibility::new());
        let waiter = { let flag = Arc::clone(&flag); std::thread::spawn(move || timed(&flag)) };
        flag.set(true);
        flag.set(true);
        std::thread::sleep(SHORT * 3);
        assert!(!waiter.is_finished(), "hidden: the rest of the wait is the long period");
        flag.set(false);
        waiter.join().unwrap();
        // Shown twice in a row changes nothing: a wait that starts after it is the normal short one.
        flag.set(false);
        let waited = timed(&flag);
        assert!(waited >= SHORT, "{waited:?}");
    }
}
