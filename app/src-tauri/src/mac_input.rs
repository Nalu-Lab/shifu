//! AppKit's input context also needs modifier events for input-method shortcuts such as holding Fn.
//! WKWebView does not consistently offer these events to it through the normal responder chain.

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::{Retained, Weak};
use objc2::runtime::AnyObject;
use objc2_app_kit::{NSEvent, NSEventMask, NSView, NSWindow};
use std::cell::RefCell;
use std::ptr::{self, NonNull};

struct Monitor(Retained<AnyObject>);

impl Drop for Monitor {
    fn drop(&mut self) {
        // SAFETY: this is the token returned by addLocalMonitor, kept and removed on the main thread.
        unsafe { NSEvent::removeMonitor(&self.0) };
    }
}

thread_local! {
    static MONITOR: RefCell<Option<Monitor>> = const { RefCell::new(None) };
}

pub fn install(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    window.with_webview(|webview| {
        // SAFETY: with_webview runs on the main thread and provides this live WKWebView (an NSView)
        // and its NSWindow. Weak references let either native object be destroyed independently.
        let (view, window) = unsafe {
            (
                Weak::new(&*(webview.inner() as *const NSView)),
                Weak::new(&*(webview.ns_window() as *const NSWindow)),
            )
        };
        let handler = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            let original = event.as_ptr();
            let Some(_main_thread) = MainThreadMarker::new() else {
                return original;
            };
            // SAFETY: AppKit lends the live event for the duration of the monitor callback.
            let event = unsafe { event.as_ref() };
            if event.keyCode() != 63 {
                return original;
            }
            let (Some(view), Some(window)) = (view.load(), window.load()) else {
                return original;
            };
            let event_window = event.windowNumber();
            if !window.isKeyWindow() || (event_window != 0 && event_window != window.windowNumber())
            {
                return original;
            }
            let Some(responder) = window.firstResponder() else {
                return original;
            };
            if !ptr::eq(
                Retained::as_ptr(&responder).cast::<AnyObject>(),
                Retained::as_ptr(&view).cast::<AnyObject>(),
            ) {
                return original;
            }
            // Keep the original event in the responder chain unless the input method consumed it.
            // No key is reposted and the webview keeps both its focus and its input client.
            if view
                .inputContext()
                .is_some_and(|context| context.handleEvent(event))
            {
                ptr::null_mut()
            } else {
                original
            }
        });
        // SAFETY: the block returns the borrowed event pointer or null, as required by AppKit.
        let monitor = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                NSEventMask::FlagsChanged,
                &handler,
            )
        };
        if monitor.is_none() {
            eprintln!("shifu-app: could not install the Fn input-method event monitor");
        }
        MONITOR.with(|slot| *slot.borrow_mut() = monitor.map(Monitor));
    })
}

pub fn remove() {
    MONITOR.with(|slot| {
        slot.borrow_mut().take();
    });
}
