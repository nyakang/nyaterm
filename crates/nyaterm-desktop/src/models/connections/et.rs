use nyaterm_core::et::EtSettings;
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EtEditorDraft {
    pub server_path: String,
    pub tcp_host: String,
    pub tcp_port: String,
}
impl Default for EtEditorDraft {
    fn default() -> Self {
        EtSettings::default().into()
    }
}
impl From<EtSettings> for EtEditorDraft {
    fn from(settings: EtSettings) -> Self {
        Self {
            server_path: settings.server_path,
            tcp_host: settings.tcp_host,
            tcp_port: settings.tcp_port.to_string(),
        }
    }
}
impl EtEditorDraft {
    pub fn settings(&self) -> Result<EtSettings, &'static str> {
        let settings = EtSettings {
            server_path: self.server_path.trim().into(),
            tcp_host: self.tcp_host.trim().into(),
            tcp_port: self
                .tcp_port
                .trim()
                .parse()
                .map_err(|_| "Invalid ET TCP port")?,
        };
        settings.validate()?;
        Ok(settings)
    }
}
