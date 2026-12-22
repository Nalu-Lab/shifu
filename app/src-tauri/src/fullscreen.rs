//! In macOS full screen the window's content runs to the top of the screen, and the menu bar plus the title bar
//! strip (it holds the traffic lights) are drawn over it. With the overlay title bar that strip covers the sidebar
//! head and the tab bars. AppKit hosts the strip in a separate window and slides it in and out with the menu bar,
//! so its frame says how much of the top is covered right now; the page pads its top by that much.
//!
//! tao re-applies `trafficLightPosition` after every title change by moving the title bar view to
//! `window height - inset`. In full screen that view sits in the 32pt strip, so the move pushes it (and the close,
//! minimize and full-screen buttons) out of sight; the watcher puts it back while the window is full screen.

use crate::hidden::Visibility;
use serde::Serialize;
use std::ops::ControlFlow;
use std::sync::Mutex;
use std::time::Duration;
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

/// How often the watcher looks while the window shows, and while it is hidden.
const SHOWN: Duration = Duration::from_millis(150);
const HIDDEN: Duration = Duration::from_secs(2);

/// Polls the main window a few times a second (the strip has no notification of its own) and emits
/// `fullscreen-inset` when the covered height changes. While the window is hidden nothing of it can be seen, so every
/// `HIDDEN`; shown again (also after moving into or out of a full-screen Space), at once.
pub fn spawn_watcher(app: AppHandle) {
    std::thread::spawn(move || {
        watch(&crate::hidden::WINDOW, || {
            look(&app);
            ControlFlow::Continue(())
        })
    });
}

/// The watcher's loop: waits as the window's visibility says, then looks, until `look` breaks (only a test's does).
fn watch(window: &Visibility, mut look: impl FnMut() -> ControlFlow<()>) {
    loop {
        window.pause(SHOWN, HIDDEN);
        if look().is_break() {
            return;
        }
    }
}

/// One look at the main window, on the main thread (AppKit's objects live there): restores the strip's buttons in
/// full screen, and emits the inset when it changed.
fn look(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else { return };
    let handle = app.clone();
    let w = window.clone();
    let _ = window.run_on_main_thread(move || {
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
    });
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
    use std::time::Instant;

    #[cfg(target_os = "macos")]
    #[test]
    fn a_null_window_pointer_is_no_window_not_a_dereference() {
        assert!(super::retain_window(std::ptr::null_mut()).is_none());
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
            let window = Visibility::new();
            window.set(hidden);
            let started = Instant::now();
            let mut looks: Vec<Duration> = Vec::new();
            watch(&window, || {
                let now = started.elapsed();
                if now >= Duration::from_secs(seconds) {
                    return ControlFlow::Break(());
                }
                looks.push(now);
                // Main's loop waits the same whatever a look finds.
                let _ = fullscreen;
                ControlFlow::Continue(())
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
