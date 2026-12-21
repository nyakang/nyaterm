use super::super::ConnectionEditorValidationError;
use super::super::build_saved_connection_from_editor;
use super::super::connection_editor_from_saved;
use nyaterm_core::SavedConnection;

#[test]
fn unsupported_android_settings_cannot_be_replaced_by_editing_a_draft() {
    let saved: SavedConnection = serde_json::from_value(serde_json::json!({"id":"android", "name":"Android", "type":"adb", "device":{"kind":"mtp","id":"fixture","future":true}})).unwrap();
    let mut editor = connection_editor_from_saved(saved, false);
    editor.host = "replacement".into();
    editor.error = None;
    assert_eq!(
        build_saved_connection_from_editor(&editor).unwrap_err(),
        ConnectionEditorValidationError::AndroidUnsupported
    );
}

#[test]
fn android_editor_round_trips_usb_tcp_and_screen_settings() {
    for device in [
        serde_json::json!({"kind":"usb","serial":"fixture-usb"}),
        serde_json::json!({"kind":"tcp","host":"example.test","port":5555}),
    ] {
        let original: SavedConnection = serde_json::from_value(serde_json::json!({
            "id":"android", "name":"Android", "type":"adb", "device":device,
            "directory":"/sdcard/", "screen":{"max_size":1920,"max_fps":60,"bit_rate":12_000_000}
        }))
        .unwrap();
        let editor = connection_editor_from_saved(original.clone(), false);
        let saved = build_saved_connection_from_editor(&editor).unwrap();
        assert_eq!(saved.config, original.config);
        let reopened = connection_editor_from_saved(saved, false);
        assert_eq!(reopened.android_screen, editor.android_screen);
        assert_eq!(reopened.android_usb, editor.android_usb);
        assert_eq!(reopened.host, editor.host);
        assert_eq!(reopened.port, editor.port);
    }
}

#[test]
fn android_editor_distinguishes_device_paths_from_windows_paths_and_nul() {
    let saved: SavedConnection = serde_json::from_value(serde_json::json!({
        "id":"android", "name":"Android", "type":"adb",
        "device":{"kind":"usb","serial":"fixture-usb"}
    }))
    .unwrap();
    let mut editor = connection_editor_from_saved(saved, false);
    for (path, error) in [
        (
            r"C:\temp",
            ConnectionEditorValidationError::AndroidDirectoryInvalid,
        ),
        (
            "~/workspace",
            ConnectionEditorValidationError::AndroidDirectoryInvalid,
        ),
        (
            "/sdcard/\0",
            ConnectionEditorValidationError::AndroidDirectoryNul,
        ),
    ] {
        editor.working_dir = path.into();
        assert_eq!(
            build_saved_connection_from_editor(&editor).unwrap_err(),
            error
        );
    }
    for path in ["", "/sdcard/My Files", "/data/local/tmp"] {
        editor.working_dir = path.into();
        let saved = build_saved_connection_from_editor(&editor).unwrap();
        let reopened = connection_editor_from_saved(saved, false);
        assert_eq!(
            reopened.working_dir,
            if path.is_empty() { "/sdcard/" } else { path }
        );
    }
}
