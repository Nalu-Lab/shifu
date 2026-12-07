//! AppKit's input context also needs modifier events for input-method shortcuts such as holding Fn.
//! WKWebView does not consistently offer these events to it through the normal responder chain.

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2::rc::{Retained, Weak};
use objc2::runtime::AnyObject;
use objc2_app_kit::{
    NSEvent, NSEventMask, NSEventModifierFlags, NSTextInputContext, NSView, NSWindow,
};
use std::cell::{Cell, RefCell};
use std::ptr::{self, NonNull};

/// kVK_Function: the Fn (Globe) key.
const FN_KEY_CODE: u16 = 63;

struct Monitor(Retained<AnyObject>);

impl Drop for Monitor {
    fn drop(&mut self) {
        // AppKit monitors may only be removed on the main thread. The monitor is installed and
        // removed there; should that ever change, leaking the token is safer than a removal from
        // another thread.
        if MainThreadMarker::new().is_none() {
            return;
        }
        // SAFETY: this is the token returned by addLocalMonitor, removed on the main thread.
        unsafe { NSEvent::removeMonitor(&self.0) };
    }
}

thread_local! {
    static MONITOR: RefCell<Option<Monitor>> = const { RefCell::new(None) };
}

/// Clears a flag when the callback that set it returns, unwinding included.
struct Active<'a>(&'a Cell<bool>);

impl Drop for Active<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

/// Which way a Fn press goes, decided once on Fn-down and kept for its Fn-up.
///
/// Rule: a Fn press is either wholly offered to the input context or wholly left to AppKit.
/// - Offered: the Fn-down and its Fn-up both go to the input context, and both are consumed
///   whatever the input method answers. Returning the event after the input method declined it
///   would let WKWebView hand the same event to the same input context a second time, and
///   consuming only the transitions the input method accepted could leave WKWebView with a
///   Fn-down and no Fn-up (or the reverse). Shifu's web UI does not read the Fn key, so it loses
///   nothing by never seeing an offered press.
/// - Not offered (a chord such as Shift+Fn, focus outside an editable field, another window):
///   both transitions pass through untouched; a Fn-up is never offered without its Fn-down.
///
/// The Fn-up of an offered press goes to the same input context even if modifiers were added or
/// focus moved in between, so the input method never sees a press without its release.
#[derive(Default)]
struct Press {
    offered_to: RefCell<Option<Weak<NSTextInputContext>>>,
}

pub fn install(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    window.with_webview(|webview| {
        // SAFETY: with_webview runs on the main thread and provides this WKWebView (an NSView)
        // and its NSWindow; as_ref turns a null pointer into None. Weak references let either
        // native object be destroyed independently.
        let (view, window) = unsafe {
            (
                (webview.inner() as *const NSView).as_ref().map(Weak::new),
                (webview.ns_window() as *const NSWindow).as_ref().map(Weak::new),
            )
        };
        let (Some(view), Some(window)) = (view, window) else {
            eprintln!("shifu-app: no native web view or window for the Fn input-method monitor");
            return;
        };
        let active = Cell::new(false);
        let press = Press::default();
        let handler = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            let original = event.as_ptr();
            let Some(mtm) = MainThreadMarker::new() else {
                return original;
            };
            // SAFETY: AppKit lends the live event for the duration of the monitor callback.
            let event = unsafe { event.as_ref() };
            if event.keyCode() != FN_KEY_CODE {
                return original;
            }
            // handleEvent: calls into the input method synchronously and may spin a nested run
            // loop that delivers another Fn event to this monitor; leave that one to AppKit.
            if active.replace(true) {
                return original;
            }
            let _active = Active(&active);

            let flags = event.modifierFlags() & NSEventModifierFlags::DeviceIndependentFlagsMask;
            if !flags.contains(NSEventModifierFlags::Function) {
                // Fn-up: offer it only where its Fn-down went.
                let Some(context) = press.offered_to.take() else {
                    return original;
                };
                if let Some(context) = context.load() {
                    context.handleEvent(event);
                }
                return ptr::null_mut();
            }

            // Fn-down. A Fn-down whose release we never saw (focus left the app) is forgotten.
            press.offered_to.replace(None);
            let chord = NSEventModifierFlags::Shift
                | NSEventModifierFlags::Control
                | NSEventModifierFlags::Option
                | NSEventModifierFlags::Command;
            if flags.intersects(chord) {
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
            // WKWebView has an input context only while an editable element has focus; offer the
            // event only when that context is the one AppKit has activated.
            let (Some(context), Some(current)) =
                (view.inputContext(), NSTextInputContext::currentInputContext(mtm))
            else {
                return original;
            };
            if !ptr::eq(Retained::as_ptr(&context), Retained::as_ptr(&current)) {
                return original;
            }
            press.offered_to.replace(Some(Weak::new(&context)));
            // No key is reposted and the web view keeps both its focus and its input client.
            context.handleEvent(event);
            ptr::null_mut()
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
