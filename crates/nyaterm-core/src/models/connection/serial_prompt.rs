//! Deferred serial settings apply to one start and never edit the saved connection.
use super::SerialConnectPrompt;
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SerialConnectSelection {
    pub port_name: String,
    pub baud_rate: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionError {
    MissingPort,
    InvalidBaud,
    Busy,
}

pub struct Draft {
    pub questions: SerialConnectPrompt,
    default_baud_rate: u32,
    port_name: String,
    baud_rate: String,
    custom_port: bool,
    device_edited: bool,
}

impl Draft {
    pub fn new<'a>(
        questions: SerialConnectPrompt,
        port_hint: String,
        baud_hint: u32,
        ports: impl Iterator<Item = &'a str>,
        in_use: &HashSet<String>,
    ) -> Self {
        let mut draft = Self {
            questions,
            default_baud_rate: baud_hint,
            port_name: port_hint,
            baud_rate: baud_hint.to_string(),
            custom_port: true,
            device_edited: false,
        };
        draft.seed(ports, in_use);
        draft
    }

    pub fn port_name(&self) -> &str {
        &self.port_name
    }
    pub fn baud_rate(&self) -> &str {
        &self.baud_rate
    }
    pub fn custom_port(&self) -> bool {
        self.custom_port
    }

    pub fn set_port_text(&mut self, text: &str) {
        self.device_edited = true;
        text.clone_into(&mut self.port_name);
    }

    pub fn select_port(&mut self, port: Option<&str>) {
        self.device_edited = true;
        self.custom_port = port.is_none();
        if let Some(port) = port {
            port.clone_into(&mut self.port_name);
        }
    }

    pub fn set_baud_text(&mut self, text: &str) {
        self.baud_rate = text.chars().filter(char::is_ascii_digit).collect();
    }

    /// Discovery can fill a blank hint until the first explicit edit, even an
    /// edit that clears the field. Never replace a missing saved device.
    pub fn refresh<'a>(
        &mut self,
        ports: impl Iterator<Item = &'a str>,
        in_use: &HashSet<String>,
    ) -> bool {
        if !self.questions.port || self.device_edited {
            return false;
        }
        self.seed(ports, in_use)
    }

    fn seed<'a>(
        &mut self,
        mut ports: impl Iterator<Item = &'a str>,
        in_use: &HashSet<String>,
    ) -> bool {
        let old_custom = self.custom_port;
        if self.port_name.trim().is_empty() {
            let previous = std::mem::take(&mut self.port_name);
            self.port_name = ports
                .find(|name| !in_use.contains(*name))
                .unwrap_or_default()
                .to_owned();
            self.custom_port = self.port_name.is_empty();
            previous != self.port_name || self.custom_port != old_custom
        } else {
            self.custom_port = !ports.any(|name| name == self.port_name);
            old_custom != self.custom_port
        }
    }

    pub fn selection(
        &self,
        in_use: &HashSet<String>,
    ) -> Result<SerialConnectSelection, SelectionError> {
        let port_name = self.port_name.trim();
        if self.questions.port && port_name.is_empty() {
            return Err(SelectionError::MissingPort);
        }
        let baud = self.baud_rate.trim().parse::<u32>().ok();
        if self.questions.baud_rate && !baud.is_some_and(|value| (1..=4_000_000).contains(&value)) {
            return Err(SelectionError::InvalidBaud);
        }
        if in_use.contains(port_name) {
            return Err(SelectionError::Busy);
        }
        Ok(SerialConnectSelection {
            port_name: port_name.to_owned(),
            baud_rate: baud.unwrap_or(self.default_baud_rate),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Draft, SelectionError, SerialConnectPrompt};
    use std::collections::HashSet;

    fn questions() -> SerialConnectPrompt {
        SerialConnectPrompt {
            port: true,
            baud_rate: true,
        }
    }

    #[test]
    fn discovery_prefers_idle_devices_and_preserves_explicit_empty_edits() {
        let busy = HashSet::from(["COM1".to_string()]);
        let mut draft = Draft::new(questions(), String::new(), 9600, std::iter::empty(), &busy);
        assert!(draft.custom_port());
        assert!(draft.refresh(["COM1", "COM7"].into_iter(), &busy));
        assert_eq!(draft.port_name(), "COM7");
        assert!(!draft.custom_port());
        draft.select_port(None);
        assert_eq!(draft.port_name(), "COM7");
        draft.set_port_text("");
        assert!(!draft.refresh(["COM8"].into_iter(), &busy));
        assert_eq!(draft.selection(&busy), Err(SelectionError::MissingPort));
    }

    #[test]
    fn user_selection_is_validated_against_current_occupancy() {
        let mut draft = Draft::new(
            questions(),
            " COM7 ".into(),
            9600,
            ["COM9"].into_iter(),
            &HashSet::new(),
        );
        assert!(draft.custom_port());
        assert_eq!(
            draft.selection(&HashSet::from(["COM7".to_string()])),
            Err(SelectionError::Busy)
        );
        draft.select_port(Some("COM9"));
        assert!(!draft.custom_port());
        for text in ["", "0", "4000001", "4294967296"] {
            draft.set_baud_text(text);
            assert_eq!(
                draft.selection(&HashSet::new()),
                Err(SelectionError::InvalidBaud)
            );
        }
        draft.set_baud_text("4,000,000");
        assert_eq!(
            draft.selection(&HashSet::new()).unwrap().baud_rate,
            4_000_000
        );
    }

    #[test]
    fn unasked_parameters_keep_their_defaults() {
        let mut draft = Draft::new(
            SerialConnectPrompt {
                port: true,
                baud_rate: false,
            },
            "COM7".into(),
            9600,
            std::iter::empty(),
            &HashSet::new(),
        );
        draft.set_baud_text("bad");
        assert_eq!(draft.selection(&HashSet::new()).unwrap().baud_rate, 9600);
        let mut draft = Draft::new(
            SerialConnectPrompt {
                port: false,
                baud_rate: true,
            },
            String::new(),
            1,
            std::iter::empty(),
            &HashSet::new(),
        );
        assert!(!draft.refresh(["COM9"].into_iter(), &HashSet::new()));
        assert_eq!(draft.selection(&HashSet::new()).unwrap().port_name, "");
    }
}
