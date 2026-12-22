//! In macOS full screen the window's content runs to the top of the screen, and the menu bar plus the title bar
//! strip (it holds the traffic lights) are drawn over it. With the overlay title bar that strip covers the sidebar
//! head and the tab bars. AppKit hosts the strip in a separate window and slides it in and out with the menu bar,
//! so its frame says how much of the top is covered right now; the page pads its top by that much.
//!
//! tao re-applies `trafficLightPosition` after every title change by moving the title bar view to
//! `window height - inset`. In full screen that view sits in the 32pt strip, so the move pushes it (and the close,
//! minimize and full-screen buttons) out of sight; the watcher puts it back while the window is full screen.
//!
//! Each look hops to the main thread, where AppKit's objects live. The watcher looks a few times a second only while
//! the window is full screen; otherwise when the window is resized (entering full screen resizes it, and tao marks
//! the window full screen before that, in `windowWillEnterFullScreen`) and every two seconds besides (#524).

use crate::hidden::Visibility;
use serde::Serialize;
use std::ops::ControlFlow;
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};

#[derive(Clone, Copy, Default, PartialEq, Serialize)]
pub struct Inset {
    pub fullscreen: bool,
    /// Points covered at the top of the window; 0 when the strip is hidden or the window is not full screen.
    pub top: f64,
}

static LAST: Mutex<Inset> = Mutex::new(Inset { fullscreen: false, top: 0.0 });

#[tauri::command]
pub fn fullscreen_inset() -> Inset {
    *LAST.lock().unwrap()
}

/// How often the watcher looks while the window is full screen: while it shows, and while it is hidden.
const SHOWN: Duration = Duration::from_millis(150);
const HIDDEN: Duration = Duration::from_secs(2);
/// Outside full screen: at the latest this long after the last look, in case a window became full screen without
/// being resized.
const SLOW: Duration = Duration::from_secs(2);

/// Set by a resize of the main window; the watcher, waiting outside full screen, looks then.
static RESIZED: Wake = Wake::new();

/// Called on the main thread for every resize of the main window (main.rs `on_window_event`). Cheap: no I/O.
pub fn window_resized() {
    RESIZED.set();
}

/// Called when the window's flag (`hidden::WINDOW`) changed: a resize wait begun while the window was hidden takes
/// the shown window's shorter wait from now on.
pub fn visibility_changed() {
    RESIZED.nudge();
}

/// Looks at the main window as `watch` says (the strip has no notification of its own) and emits `fullscreen-inset`
/// when the covered height changes. In full screen a few times a second; while the window is hidden nothing of it
/// can be seen, so every `HIDDEN`, and shown again (also after moving into or out of a full-screen Space), at once.
pub fn spawn_watcher(app: AppHandle) {
    std::thread::spawn(move || watch(&crate::hidden::WINDOW, &RESIZED, || ControlFlow::Continue(look(&app))));
}

/// The watcher's loop: waits, then looks, until `look` breaks (only a test's does). A look says whether the window is
/// full screen, or nothing when it could not look (no window yet); then the watcher waits as it did. While the last
/// look found full screen, and until a look first answers, it polls, every `SHOWN` (`HIDDEN` while the window is
/// hidden); otherwise it looks after a resize, but not sooner than `SHOWN` after the last look (`HIDDEN` while the
/// window is hidden, asked again when it is shown), or else after `SLOW`.
fn watch(window: &Visibility, resized: &Wake, mut look: impl FnMut() -> ControlFlow<(), Option<bool>>) {
    let mut fullscreen = true;
    loop {
        if fullscreen {
            window.pause(SHOWN, HIDDEN);
        } else {
            resized.wait(|| if window.hidden() { HIDDEN } else { SHOWN }, SLOW);
        }
        match look() {
            ControlFlow::Break(()) => return,
            ControlFlow::Continue(seen) => fullscreen = seen.unwrap_or(fullscreen),
        }
    }
}

/// A flag one thread sets and another waits on.
struct Wake {
    set: Mutex<bool>,
    changed: Condvar,
}

impl Wake {
    const fn new() -> Self {
        Wake { set: Mutex::new(false), changed: Condvar::new() }
    }

    fn set(&self) {
        *self.set.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.changed.notify_all();
    }

    /// Wakes a wait without setting the flag, so that it asks `min` again. Taken under the lock: a wait between its
    /// look at `min` and its sleep is not missed.
    fn nudge(&self) {
        let _held = self.set.lock().unwrap_or_else(|e| e.into_inner());
        self.changed.notify_all();
    }

    /// Waits until the flag is set, but at least `min()` and at most `max` from now, and clears it. `min` is asked
    /// again whenever the wait is woken (`nudge`). A flag set before the wait began counts: a resize while the last
    /// look ran is not missed.
    fn wait(&self, min: impl Fn() -> Duration, max: Duration) {
        let started = Instant::now();
        let mut set = self.set.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            let until = if *set { min() } else { max };
            let Some(left) = until.checked_sub(started.elapsed()).filter(|left| !left.is_zero()) else { break };
            set = self.changed.wait_timeout(set, left).unwrap_or_else(|e| e.into_inner()).0;
        }
        *set = false;
    }
}

/// One look at the main window, on the main thread (AppKit's objects live there): restores the strip's buttons in
/// full screen, and emits the inset when it changed. Waits for the main thread to have looked and answers whether
/// the window is full screen; nothing when there is no window yet or the main thread did not run the look.
fn look(app: &AppHandle) -> Option<bool> {
    let window = app.get_webview_window("main")?;
    let handle = app.clone();
    let w = window.clone();
    let (seen, answer) = std::sync::mpsc::sync_channel(1);
    window.run_on_main_thread(move || {
        let fullscreen = w.is_fullscreen().unwrap_or(false);
        if fullscreen {
            restore_strip_buttons(&w);
        }
        let inset = Inset { fullscreen, top: if fullscreen { covered_top(&w) } else { 0.0 } };
        let mut last = LAST.lock().unwrap();
        if *last != inset {
            *last = inset;
            if let Err(e) = handle.emit("fullscreen-inset", inset) {
                eprintln!("shifu-app: emit fullscreen-inset failed: {e}");
            }
        }
        let _ = seen.send(fullscreen);
    })
    .ok()?;
    // A look the main thread drops without running drops `seen` with it, which ends this wait.
    answer.recv().ok()
}

#[cfg(target_os = "macos")]
fn ns_window(window: &tauri::WebviewWindow) -> Option<objc2::rc::Retained<objc2_app_kit::NSWindow>> {
    // AppKit objects may only be touched on the main thread; the watcher hops there before calling this.
    objc2::MainThreadMarker::new()?;
    retain_window(window.ns_window().ok()?)
}

/// A strong reference to the NSWindow behind `ptr`, or `None` for a null pointer (a window being torn down).
#[cfg(target_os = "macos")]
fn retain_window(ptr: *mut std::ffi::c_void) -> Option<objc2::rc::Retained<objc2_app_kit::NSWindow>> {
    // SAFETY: `ptr` is null or what tao's `ns_window()` returns: a pointer to a live NSWindow, which it keeps alive
    // until we return. `Retained::retain` checks for null and takes its own +1 reference, so the result stays
    // valid for as long as it is held, with no lifetime borrowed from `window`.
    unsafe { objc2::rc::Retained::retain(ptr.cast::<objc2_app_kit::NSWindow>()) }
}

/// The view holding the traffic lights, and the strip window it lives in when that is not the main window.
#[cfg(target_os = "macos")]
fn strip_of(ns: &objc2_app_kit::NSWindow) -> Option<(objc2::rc::Retained<objc2_app_kit::NSView>, objc2::rc::Retained<objc2_app_kit::NSWindow>)> {
    use objc2_app_kit::NSWindowButton;
    let close = ns.standardWindowButton(NSWindowButton::CloseButton)?;
    // SAFETY: plain view hierarchy reads on the main thread.
    let container = unsafe { close.superview()?.superview()? };
    let strip = container.window().filter(|strip| !std::ptr::eq(&**strip, ns))?;
    Some((container, strip))
}

#[cfg(target_os = "macos")]
fn covered_top(window: &tauri::WebviewWindow) -> f64 {
    let Some(ns) = ns_window(window) else { return 0.0 };
    let ns = &*ns;
    let Some(screen) = ns.screen() else { return 0.0 };
    let frame = screen.frame();
    let screen_top = frame.origin.y + frame.size.height;
    // The menu bar alone, when it shows without the strip.
    let visible = screen.visibleFrame();
    let menu_bar = screen_top - (visible.origin.y + visible.size.height);
    let strip = strip_of(ns).map_or(0.0, |(_, strip)| screen_top - strip.frame().origin.y);
    // A hidden strip parks above the screen; never pad more than a generous menu bar plus title bar.
    strip.max(menu_bar).clamp(0.0, 120.0).round()
}

#[cfg(target_os = "macos")]
fn restore_strip_buttons(window: &tauri::WebviewWindow) {
    let Some(ns) = ns_window(window) else { return };
    let Some((container, _)) = strip_of(&ns) else { return };
    // SAFETY: plain view hierarchy access on the main thread.
    let Some(parent) = (unsafe { container.superview() }) else { return };
    let bounds = parent.bounds();
    if container.frame() != bounds {
        container.setFrame(bounds);
    }
}

#[cfg(not(target_os = "macos"))]
fn covered_top(_window: &tauri::WebviewWindow) -> f64 {
    0.0
}

#[cfg(not(target_os = "macos"))]
fn restore_strip_buttons(_window: &tauri::WebviewWindow) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn a_null_window_pointer_is_no_window_not_a_dereference() {
        assert!(super::retain_window(std::ptr::null_mut()).is_none());
    }

    const MS: Duration = Duration::from_millis(1);

    /// The watcher's loop on flags of the test's own: its `n`th look (from 0) finds full screen when `full(n)`, and it
    /// stops at the look after which `done` holds. When each look came, from `started`.
    fn looks(started: Instant, window: &Visibility, resized: &Wake, full: impl Fn(usize) -> bool, done: impl Fn(&[Duration]) -> bool) -> Vec<Duration> {
        let mut looks = Vec::new();
        watch(window, resized, || {
            looks.push(started.elapsed());
            if done(&looks) {
                return ControlFlow::Break(());
            }
            ControlFlow::Continue(Some(full(looks.len() - 1)))
        });
        looks
    }

    /// On main it looked every 150 ms whatever it found: some 400 hops to the main thread a minute.
    #[test]
    fn outside_full_screen_it_looks_after_a_resize_and_every_two_seconds_not_seven_times_a_second() {
        let (window, resized, started) = (Visibility::new(), Wake::new(), Instant::now());
        let seen = std::thread::scope(|s| {
            s.spawn(|| {
                std::thread::sleep((500 * MS).saturating_sub(started.elapsed()));
                resized.set();
            });
            looks(started, &window, &resized, |_| false, |looks| looks.len() == 3)
        });
        assert!(seen[0] >= SHOWN && seen[0] < 400 * MS, "the first look, at start: {seen:?}");
        assert!(seen[1] >= 500 * MS && seen[1] < 1500 * MS, "none until the resize, then one at once: {seen:?}");
        assert!(seen[2] - seen[1] >= SLOW - 50 * MS, "then none for two seconds: {seen:?}");
    }

    #[test]
    fn a_window_being_resized_is_looked_at_no_more_than_every_150_ms() {
        let (window, resized, started) = (Visibility::new(), Wake::new(), Instant::now());
        let seen = std::thread::scope(|s| {
            s.spawn(|| {
                while started.elapsed() < 1000 * MS {
                    resized.set();
                    std::thread::sleep(5 * MS);
                }
            });
            looks(started, &window, &resized, |_| false, |looks| looks.last().is_some_and(|t| *t >= 1000 * MS))
        });
        assert!(seen.len() >= 3 && seen.len() <= 8, "some 200 resizes in a second: {seen:?}");
        assert!(seen.windows(2).all(|w| w[1] - w[0] >= SHOWN), "{seen:?}");
    }

    #[test]
    fn a_hidden_window_being_resized_is_looked_at_no_more_than_every_two_seconds() {
        let (window, resized, started) = (Visibility::new(), Wake::new(), Instant::now());
        window.set(true);
        let seen = std::thread::scope(|s| {
            s.spawn(|| {
                while started.elapsed() < 3000 * MS {
                    resized.set();
                    std::thread::sleep(5 * MS);
                }
            });
            looks(started, &window, &resized, |_| false, |looks| looks.len() == 2)
        });
        assert!(seen[1] - seen[0] >= HIDDEN - 50 * MS, "{seen:?}");
    }

    #[test]
    fn a_resize_wait_begun_while_hidden_takes_the_shown_pace_once_the_window_is_shown() {
        let (window, resized, started) = (Visibility::new(), Wake::new(), Instant::now());
        window.set(true);
        let seen = std::thread::scope(|s| {
            s.spawn(|| {
                // The first look comes at 2 s, hidden; then a resize, and the window is shown again: what
                // `hidden::report` does on the page's word.
                std::thread::sleep((2300 * MS).saturating_sub(started.elapsed()));
                resized.set();
                std::thread::sleep((2500 * MS).saturating_sub(started.elapsed()));
                window.set(false);
                resized.nudge();
            });
            looks(started, &window, &resized, |_| false, |looks| looks.len() == 2)
        });
        assert!(seen[0] >= HIDDEN - 50 * MS && seen[0] < 2300 * MS, "the first look, hidden: {seen:?}");
        assert!(seen[1] >= 2500 * MS && seen[1] < 3300 * MS, "shown again after the resize: a look at once, not at 4 s: {seen:?}");
    }

    #[test]
    fn full_screen_is_polled_every_150_ms_until_a_look_finds_it_left() {
        let (window, resized) = (Visibility::new(), Wake::new());
        // The first six looks find the window full screen, the seventh finds it left.
        let seen = looks(Instant::now(), &window, &resized, |n| n < 6, |looks| looks.len() == 8);
        assert!(seen[0] < 1000 * MS, "the first look, at start: {seen:?}");
        assert!(seen[..7].windows(2).all(|w| w[1] - w[0] >= SHOWN && w[1] - w[0] < 1000 * MS), "every 150 ms in full screen: {seen:?}");
        assert!(seen[7] - seen[6] >= SLOW - 50 * MS, "out of full screen, waiting again: {seen:?}");
    }

    #[test]
    fn a_resize_while_the_last_look_ran_is_not_missed() {
        let wake = Wake::new();
        wake.set();
        let started = Instant::now();
        wake.wait(|| 50 * MS, Duration::from_secs(30));
        assert!(started.elapsed() >= 50 * MS && started.elapsed() < Duration::from_secs(5), "{:?}", started.elapsed());
        // The flag is cleared: the next wait runs to its end.
        let started = Instant::now();
        wake.wait(|| 10 * MS, 200 * MS);
        assert!(started.elapsed() >= 200 * MS, "{:?}", started.elapsed());
    }

    /// Measures the watcher's looks a minute, each one hop to the main thread (#524): the real loop and pace, with the
    /// window shown or hidden, full screen or not, no window event. `WATCH_SECONDS` per scene (10):
    /// `scripts/dev/isolated-test.sh cargo test --locked --manifest-path app/src-tauri/Cargo.toml idle_cpu_fullscreen_hops -- --ignored --nocapture`
    #[test]
    #[ignore = "measurement; runs for 40 seconds"]
    fn idle_cpu_fullscreen_hops() {
        let seconds: u64 = std::env::var("WATCH_SECONDS").ok().and_then(|t| t.parse().ok()).unwrap_or(10);
        let mut report = Vec::new();
        for (scene, hidden, fullscreen) in [("shown, not full screen", false, false), ("shown, full screen", false, true), ("hidden, not full screen", true, false), ("hidden, full screen", true, true)] {
            let (window, resized) = (Visibility::new(), Wake::new());
            window.set(hidden);
            let started = Instant::now();
            let mut looks: Vec<Duration> = Vec::new();
            watch(&window, &resized, || {
                let now = started.elapsed();
                if now >= Duration::from_secs(seconds) {
                    return ControlFlow::Break(());
                }
                looks.push(now);
                ControlFlow::Continue(Some(fullscreen))
            });
            // The steady pace, from the first look to the last: neither the wait before the first nor the one the end of
            // the scene cut short is counted.
            let span = looks.last().zip(looks.first()).map_or(Duration::ZERO, |(last, first)| *last - *first);
            let per_minute = looks.len().saturating_sub(1) as f64 * 60.0 / span.as_secs_f64().max(f64::MIN_POSITIVE);
            report.push(format!("{scene:<24} {:>4} looks in {:>4.1} s: {per_minute:>4.0} main-thread hops a minute", looks.len(), span.as_secs_f64()));
        }
        println!("\n{}", report.join("\n"));
    }
}
