//! Parameter contracts shared by static diagnostics and runtime validation.

use std::time::Duration;

use crate::host::{AutomationError, ErrorKind};

pub(crate) const TERMINAL_KEYS: &[&str] = &[
    "enter",
    "tab",
    "escape",
    "backspace",
    "delete",
    "up",
    "down",
    "left",
    "right",
    "home",
    "end",
    "ctrl+c",
    "ctrl+d",
];

pub(crate) fn terminal_key(key: &str) -> Result<(), AutomationError> {
    if TERMINAL_KEYS.contains(&key) {
        Ok(())
    } else {
        Err(AutomationError::new(
            ErrorKind::Type,
            "Unsupported terminal key",
        ))
    }
}

pub(crate) fn duration(milliseconds: i64) -> Result<Duration, AutomationError> {
    if !(0..=86_400_000).contains(&milliseconds) {
        return Err(AutomationError::new(
            ErrorKind::Type,
            "Duration must be between 0 and 86400000 milliseconds",
        ));
    }
    Ok(Duration::from_millis(milliseconds as u64))
}
