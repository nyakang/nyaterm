//! Ephemeral connection inputs. Never persist a pasted link or include it in diagnostics.
use super::{
    DEFAULT_SERIAL_BAUD_RATE, TemporaryLinkError, TemporaryLinkProtocol as Protocol,
    TemporarySerialLinkConfig, TemporarySshLinkConfig, TemporaryTelnetLinkConfig,
    build_temporary_serial_link, parse_temporary_adb_link, parse_temporary_et_link,
    parse_temporary_mosh_link, parse_temporary_ssh_link, parse_temporary_telnet_link,
};
use crate::models::android::AdbDeviceSelector;

pub enum Target {
    Ssh(TemporarySshLinkConfig),
    Mosh(TemporarySshLinkConfig),
    Et(TemporarySshLinkConfig),
    Telnet(TemporaryTelnetLinkConfig),
    Serial(TemporarySerialLinkConfig),
    Adb(AdbDeviceSelector),
}

pub struct Draft {
    pub protocol: Protocol,
    pub link: String,
    pub port: String,
    baud: String,
}

impl Default for Draft {
    fn default() -> Self {
        Self {
            protocol: Protocol::Ssh,
            link: String::new(),
            port: String::new(),
            baud: DEFAULT_SERIAL_BAUD_RATE.to_string(),
        }
    }
}

impl Draft {
    pub fn set_baud(&mut self, value: &str) {
        self.baud.clear();
        self.baud.extend(value.chars().filter(char::is_ascii_digit));
    }

    pub fn baud(&self) -> &str {
        &self.baud
    }

    pub fn parse(&self) -> Result<Target, TemporaryLinkError> {
        match self.protocol {
            Protocol::Ssh => parse_temporary_ssh_link(&self.link).map(Target::Ssh),
            Protocol::Mosh => parse_temporary_mosh_link(&self.link).map(Target::Mosh),
            Protocol::Et => parse_temporary_et_link(&self.link).map(Target::Et),
            Protocol::Telnet => parse_temporary_telnet_link(&self.link).map(Target::Telnet),
            Protocol::Serial => {
                build_temporary_serial_link(&self.port, &self.baud).map(Target::Serial)
            }
            Protocol::Adb => parse_temporary_adb_link(&self.link).map(Target::Adb),
        }
    }

    /// Empty fields stay quiet until the user explicitly tries to connect.
    pub fn live_error(&self) -> Option<TemporaryLinkError> {
        match self.protocol {
            Protocol::Serial if self.port.trim().is_empty() && self.baud == "115200" => None,
            Protocol::Serial => self.parse().err(),
            _ if self.link.trim().is_empty() => None,
            _ => self.parse().err(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Draft, Protocol, Target, TemporaryLinkError};

    #[test]
    fn switching_protocol_preserves_only_the_current_dialog_inputs() {
        let mut draft = Draft::default();
        assert_eq!(draft.live_error(), None);
        assert_eq!(draft.parse().err(), Some(TemporaryLinkError::Empty));
        draft.link = "user@example.test".into();
        assert!(matches!(draft.parse(), Ok(Target::Ssh(_))));
        draft.protocol = Protocol::Serial;
        assert_eq!(draft.protocol, Protocol::Serial);
        assert_eq!(draft.live_error(), None);
        assert_eq!(
            draft.parse().err(),
            Some(TemporaryLinkError::MissingSerialPort)
        );
        draft.port = "COM7".into();
        draft.set_baud("115200x");
        assert_eq!(draft.port, "COM7");
        assert_eq!(draft.baud(), "115200");
        assert!(matches!(draft.parse(), Ok(Target::Serial(config)) if config.baud_rate == 115200));
        draft.protocol = Protocol::Ssh;
        assert_eq!(draft.link, "user@example.test");
        let reopened = Draft::default();
        assert_eq!(reopened.protocol, Protocol::Ssh);
        assert!(reopened.link.is_empty());
        assert!(reopened.port.is_empty());
        assert_eq!(reopened.baud(), "115200");
    }

    #[test]
    fn preview_and_submit_apply_the_same_protocol_rules() {
        let mut draft = Draft::default();
        for protocol in [Protocol::Ssh, Protocol::Et, Protocol::Mosh] {
            draft.protocol = protocol;
            draft.link = format!("{}://user:invalid@example.test", protocol.as_str());
            assert_eq!(draft.live_error(), Some(TemporaryLinkError::InlinePassword));
            assert_eq!(draft.parse().err(), draft.live_error());
            draft.link = format!("{}://user@example.test", protocol.as_str());
            assert!(matches!(
                (protocol, draft.parse()),
                (Protocol::Ssh, Ok(Target::Ssh(_)))
                    | (Protocol::Mosh, Ok(Target::Mosh(_)))
                    | (Protocol::Et, Ok(Target::Et(_)))
            ));
        }
        draft.protocol = Protocol::Adb;
        draft.link = "emulator-5554".into();
        assert!(matches!(draft.parse(), Ok(Target::Adb(_))));
        draft.protocol = Protocol::Telnet;
        draft.link = "telnet://example.test".into();
        assert!(matches!(draft.parse(), Ok(Target::Telnet(_))));
    }
}
