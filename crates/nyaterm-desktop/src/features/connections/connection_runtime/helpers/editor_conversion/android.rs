use super::super::validation::ConnectionEditorValidationError;
use super::super::validation::parse_port;
use crate::models::ConnectionEditorState;
use crate::models::ConnectionKindTab;
use nyaterm_core::ConnectionType;

pub(super) fn restore(editor: &mut ConnectionEditorState, config: ConnectionType) {
    match config {
        ConnectionType::Adb {
            device,
            directory,
            screen,
        } => {
            editor.android_mtp = device.is_mtp();
            editor.android_usb = matches!(
                device,
                nyaterm_core::models::android::AdbDeviceSelector::Usb { .. }
            );
            match device {
                nyaterm_core::models::android::AdbDeviceSelector::Unsupported(_) => {
                    editor.android_unsupported = true;
                    editor.host.clear();
                    editor.error = Some("Unsupported Android connection settings".into());
                }
                nyaterm_core::models::android::AdbDeviceSelector::Mtp { id } => {
                    editor.host = id;
                    editor.port.clear();
                }
                nyaterm_core::models::android::AdbDeviceSelector::Usb { serial } => {
                    editor.host = serial;
                    editor.port.clear();
                }
                nyaterm_core::models::android::AdbDeviceSelector::Tcp { host, port } => {
                    editor.host = host;
                    editor.port = port.to_string();
                }
            }
            editor.working_dir = directory;
            editor.android_screen = screen;
        }
        _ => unreachable!("conversion dispatcher selects the protocol"),
    }
}

pub(super) fn build(
    editor: &ConnectionEditorState,
) -> Result<ConnectionType, ConnectionEditorValidationError> {
    Ok(match editor.kind {
        ConnectionKindTab::Adb => {
            let host = editor.host.trim().to_string();
            if host.is_empty() {
                return Err(if editor.android_usb || editor.android_mtp {
                    ConnectionEditorValidationError::AndroidDeviceRequired
                } else {
                    ConnectionEditorValidationError::AndroidHostInvalid
                });
            }
            let device = if editor.android_mtp {
                nyaterm_core::models::android::AdbDeviceSelector::Mtp { id: host }
            } else if editor.android_usb {
                nyaterm_core::models::android::AdbDeviceSelector::Usb { serial: host }
            } else {
                nyaterm_core::models::android::AdbDeviceSelector::Tcp {
                    host,
                    port: parse_port(&editor.port)?,
                }
            };
            device.validate().map_err(|_| {
                if editor.android_usb || editor.android_mtp {
                    ConnectionEditorValidationError::AndroidDeviceRequired
                } else {
                    ConnectionEditorValidationError::AndroidHostInvalid
                }
            })?;
            let directory = if editor.working_dir.is_empty() {
                if editor.android_mtp {
                    "/".into()
                } else {
                    "/sdcard/".into()
                }
            } else {
                editor.working_dir.clone()
            };
            if directory.contains('\0') {
                return Err(ConnectionEditorValidationError::AndroidDirectoryNul);
            }
            if !directory.starts_with('/') {
                return Err(ConnectionEditorValidationError::AndroidDirectoryInvalid);
            }
            editor
                .android_screen
                .validate()
                .map_err(ConnectionEditorValidationError::AndroidSettings)?;
            ConnectionType::Adb {
                device,
                directory,
                screen: editor.android_screen,
            }
        }
        _ => unreachable!("conversion dispatcher selects the protocol"),
    })
}
