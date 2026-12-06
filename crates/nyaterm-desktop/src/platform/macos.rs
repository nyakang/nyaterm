use std::ptr::NonNull;

use block2::RcBlock;
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use objc2::{MainThreadMarker, rc::Retained, runtime::ProtocolObject};
use objc2_app_kit::{
    NSApplication, NSApplicationDidBecomeActiveNotification,
    NSApplicationDidResignActiveNotification, NSRequestUserAttentionType, NSWorkspace,
    NSWorkspaceDidWakeNotification, NSWorkspaceWillSleepNotification,
};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSObjectProtocol};

use super::SystemPowerEvent;

pub(crate) fn request_critical_user_attention() -> Option<isize> {
    let marker = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(marker);
    if app.isActive() {
        return None;
    }
    Some(app.requestUserAttention(NSRequestUserAttentionType::CriticalRequest))
}

pub(crate) fn cancel_user_attention_request(request: isize) {
    if let Some(marker) = MainThreadMarker::new() {
        NSApplication::sharedApplication(marker).cancelUserAttentionRequest(request);
    }
}

pub(crate) fn application_is_active() -> bool {
    MainThreadMarker::new().is_none_or(|marker| NSApplication::sharedApplication(marker).isActive())
}

pub(crate) struct ApplicationActivationObserver {
    center: Retained<NSNotificationCenter>,
    observers: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
}

impl Drop for ApplicationActivationObserver {
    fn drop(&mut self) {
        for observer in &self.observers {
            // SAFETY: these are the retained observer tokens returned by this center.
            unsafe { self.center.removeObserver((**observer).as_ref()) };
        }
    }
}

pub(crate) fn observe_application_activation()
-> Option<(ApplicationActivationObserver, UnboundedReceiver<bool>)> {
    let marker = MainThreadMarker::new()?;
    let app = NSApplication::sharedApplication(marker);
    let center = NSNotificationCenter::defaultCenter();
    let (sender, receiver) = unbounded();
    let mut observers = Vec::new();
    // SAFETY: AppKit's notification names are immutable framework constants.
    let names = unsafe {
        [
            (NSApplicationDidBecomeActiveNotification, true),
            (NSApplicationDidResignActiveNotification, false),
        ]
    };
    for (name, active) in names {
        let sender = sender.clone();
        let callback = RcBlock::new(move |_: NonNull<NSNotification>| {
            let _ = sender.unbounded_send(active);
        });
        // SAFETY: the object is NSApplication, the callback captures only a Send
        // channel sender, and a nil queue delivers on the posting thread. GPUI
        // entities are only accessed after the channel hop to the foreground task.
        observers.push(unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(name),
                Some(&app),
                None,
                &callback,
            )
        });
    }
    Some((
        ApplicationActivationObserver { center, observers },
        receiver,
    ))
}

/// Owns the NSWorkspace sleep/wake observers for as long as the application
/// runs. AppKit posts these on the workspace's own notification center.
pub(crate) struct SystemPowerObserver {
    center: Retained<NSNotificationCenter>,
    observers: Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>,
}

impl Drop for SystemPowerObserver {
    fn drop(&mut self) {
        for observer in &self.observers {
            // SAFETY: these are the retained observer tokens returned by this center.
            unsafe { self.center.removeObserver((**observer).as_ref()) };
        }
    }
}

pub(crate) fn observe_system_power()
-> Option<(SystemPowerObserver, UnboundedReceiver<SystemPowerEvent>)> {
    MainThreadMarker::new()?;
    let workspace = NSWorkspace::sharedWorkspace();
    let center = workspace.notificationCenter();
    let (sender, receiver) = unbounded();
    let mut observers = Vec::new();
    // SAFETY: AppKit's notification names are immutable framework constants.
    let names = unsafe {
        [
            (
                NSWorkspaceWillSleepNotification,
                SystemPowerEvent::Suspended,
            ),
            (NSWorkspaceDidWakeNotification, SystemPowerEvent::Resumed),
        ]
    };
    for (name, event) in names {
        let sender = sender.clone();
        let callback = RcBlock::new(move |_: NonNull<NSNotification>| {
            let _ = sender.unbounded_send(event);
        });
        // SAFETY: the object is the shared workspace, the callback captures only
        // a Send channel sender, and a nil queue delivers on the posting thread.
        observers.push(unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(name),
                Some(&workspace),
                None,
                &callback,
            )
        });
    }
    Some((SystemPowerObserver { center, observers }, receiver))
}
