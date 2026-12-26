//! Process-wide global shortcut registration.
//!
//! The backend is intentionally kept at the desktop platform boundary. The
//! application receives only a typed trigger and never handles native keyboard
//! events in a render callback.

use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState, hotkey::HotKey};
use std::sync::{Arc, Mutex, Once, Weak};

static EVENTS: Mutex<Weak<UnboundedSender<u32>>> = Mutex::new(Weak::new());

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GlobalShortcutError {
    Unsupported,
    Invalid,
    Conflict,
    Failed,
}

pub(crate) fn event_channel() -> (Arc<UnboundedSender<u32>>, UnboundedReceiver<u32>) {
    let (sender, receiver) = unbounded();
    let sender = Arc::new(sender);
    install_event_handler(&sender);
    (sender, receiver)
}

fn install_event_handler(sender: &Arc<UnboundedSender<u32>>) {
    *EVENTS.lock().unwrap_or_else(|error| error.into_inner()) = Arc::downgrade(sender);
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        GlobalHotKeyEvent::set_event_handler(Some(|event: GlobalHotKeyEvent| {
            if event.state() != HotKeyState::Pressed {
                return;
            }
            let Some(sender) = EVENTS
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .upgrade()
            else {
                return;
            };
            let _ = sender.unbounded_send(event.id());
        }));
    });
}

#[cfg(any(target_os = "linux", test))]
fn x11_session(display: Option<&str>, wayland: Option<&str>, session: Option<&str>) -> bool {
    display.is_some_and(|s| !s.is_empty())
        && wayland.is_none_or(str::is_empty)
        && !session.is_some_and(|s| s.eq_ignore_ascii_case("wayland"))
}

pub(crate) fn supported() -> bool {
    #[cfg(target_os = "linux")]
    {
        x11_session(
            std::env::var("DISPLAY").ok().as_deref(),
            std::env::var("WAYLAND_DISPLAY").ok().as_deref(),
            std::env::var("XDG_SESSION_TYPE").ok().as_deref(),
        )
    }
    #[cfg(not(target_os = "linux"))]
    {
        cfg!(any(windows, target_os = "macos"))
    }
}

fn parse(value: &str) -> Result<HotKey, GlobalShortcutError> {
    value
        .parse::<HotKey>()
        .ok()
        .filter(|key| !key.mods.is_empty())
        .ok_or(GlobalShortcutError::Invalid)
}

pub(crate) fn validate(value: &str) -> Result<(), GlobalShortcutError> {
    parse(value).map(|_| ())
}

/// Each reservation owns its native registration. An abandoned settings save
/// drops just the candidate, leaving the live key registered throughout.
pub(crate) struct Registration {
    _manager: GlobalHotKeyManager,
    key: HotKey,
    pub(crate) value: String,
}

#[cfg(not(target_os = "linux"))]
impl Drop for Registration {
    fn drop(&mut self) {
        let _ = self._manager.unregister(self.key);
    }
}

impl Registration {
    pub(crate) fn id(&self) -> u32 {
        self.key.id()
    }

    fn register(value: String) -> Result<Self, GlobalShortcutError> {
        let key = parse(&value)?;
        if !supported() {
            return Err(GlobalShortcutError::Unsupported);
        }
        // The X11 backend starts a worker and can report success if it exits
        // before answering. Check the server connection on this worker first.
        #[cfg(target_os = "linux")]
        x11rb::connect(None).map_err(|_| GlobalShortcutError::Failed)?;
        let manager = GlobalHotKeyManager::new().map_err(|_| GlobalShortcutError::Failed)?;
        manager.register(key).map_err(|error| match error {
            global_hotkey::Error::AlreadyRegistered(_) => GlobalShortcutError::Conflict,
            _ => GlobalShortcutError::Failed,
        })?;
        Ok(Self {
            _manager: manager,
            key,
            value,
        })
    }
}

pub(crate) fn reserve(
    value: String,
    cx: &gpui::App,
) -> gpui::Task<Result<Registration, GlobalShortcutError>> {
    // Windows and macOS dispatch via the main event loop. X11 waits on
    // server replies, so keep it off the foreground executor.
    #[cfg(target_os = "linux")]
    {
        cx.background_executor()
            .spawn(async move { Registration::register(value) })
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = cx;
        gpui::Task::ready(Registration::register(value))
    }
}

#[cfg(test)]
mod tests {
    use super::{GlobalShortcutError, validate, x11_session};

    #[test]
    fn quake_mode_requires_one_modified_key() {
        for value in ["", "q", "ctrl+shift", "alt++", "ctrl+k,ctrl+t", "ctrl+a+b"] {
            assert_eq!(
                validate(value),
                Err(GlobalShortcutError::Invalid),
                "{value}"
            );
        }
        for value in ["ctrl+alt+k", "meta+backquote", "ctrl+shift+f12"] {
            assert_eq!(validate(value), Ok(()));
        }
    }

    #[test]
    fn quake_mode_excludes_wayland_even_with_xwayland() {
        assert!(!x11_session(None, None, None));
        assert!(!x11_session(Some(":1"), Some("wayland-0"), None));
        assert!(!x11_session(Some(":1"), None, Some("Wayland")));
        assert!(x11_session(Some(":1"), None, Some("x11")));
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "run in an isolated Xvfb session with xdotool"]
    fn quake_mode_x11_conflict_keeps_the_original_key_live() {
        use super::{Registration, event_channel};
        use std::time::{Duration, Instant};
        let (_sender, mut events) = event_channel();
        let original = Registration::register("ctrl+alt+k".into()).unwrap();
        let _other = Registration::register("ctrl+alt+j".into()).unwrap();
        assert!(matches!(
            Registration::register("ctrl+alt+j".into()),
            Err(GlobalShortcutError::Conflict)
        ));
        assert!(
            std::process::Command::new("xdotool")
                .args(["key", "ctrl+alt+k"])
                .status()
                .unwrap()
                .success()
        );
        let start = Instant::now();
        loop {
            if let Ok(id) = events.try_recv() {
                assert_eq!(id, original.id());
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(3));
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(100));
        assert!(
            events.try_recv().is_err(),
            "key release must not toggle again"
        );
        drop(original);
        std::thread::sleep(Duration::from_millis(100));
        let _again = Registration::register("ctrl+alt+k".into()).unwrap();
    }
}
