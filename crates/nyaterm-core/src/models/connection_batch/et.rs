use super::{BatchField, ConnectionBatchApplyReport, ConnectionBatchSkipReason};
use crate::et::EtSettings;
use crate::models::ConnectionType;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EtBatchEdit {
    pub server_path: BatchField<String>,
    pub tcp_host: BatchField<String>,
    pub tcp_port: BatchField<u16>,
}
impl EtBatchEdit {
    pub fn is_empty(&self) -> bool {
        self.server_path.is_unchanged()
            && self.tcp_host.is_unchanged()
            && self.tcp_port.is_unchanged()
    }
    pub(super) fn apply(
        &self,
        config: &mut ConnectionType,
        report: &mut ConnectionBatchApplyReport,
    ) {
        let defaults = EtSettings::default();
        if !self.server_path.is_unchanged() {
            if let ConnectionType::Et { et, .. } = config {
                et.server_path = match &self.server_path {
                    BatchField::Set(value) => value.clone(),
                    BatchField::Clear => defaults.server_path.clone(),
                    BatchField::Unchanged => unreachable!(),
                };
                report.record(true, None);
            } else {
                report.record(true, Some(ConnectionBatchSkipReason::UnsupportedProtocol));
            }
        }
        if !self.tcp_host.is_unchanged() {
            if let ConnectionType::Et { et, .. } = config {
                et.tcp_host = match &self.tcp_host {
                    BatchField::Set(value) => value.clone(),
                    BatchField::Clear => defaults.tcp_host.clone(),
                    BatchField::Unchanged => unreachable!(),
                };
                report.record(true, None);
            } else {
                report.record(true, Some(ConnectionBatchSkipReason::UnsupportedProtocol));
            }
        }
        if !self.tcp_port.is_unchanged() {
            if let ConnectionType::Et { et, .. } = config {
                et.tcp_port = match &self.tcp_port {
                    BatchField::Set(value) => *value,
                    BatchField::Clear => defaults.tcp_port,
                    BatchField::Unchanged => unreachable!(),
                };
                report.record(true, None);
            } else {
                report.record(true, Some(ConnectionBatchSkipReason::UnsupportedProtocol));
            }
        }
    }
}
