use std::rc::Rc;

use gpui::{Context, IntoElement};
use nyaterm_settings_gpui::sections::recording::{
    RecordingSectionAction, render_recording_settings_section,
};

use crate::features::pages::settings::panel::{DesktopSettingsHost, SettingsPanel};

impl SettingsPanel {
    pub(in crate::features) fn recording_settings_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let content_width = self.content_width;
        let summary = self.settings.summary.clone();
        let example = nyaterm_recording::recording::recording_relative_path(
            &summary.recording_path_template,
            summary.recording_default_mode.into(),
            &nyaterm_recording::recording::RecordingContext {
                session_id: "12345678".into(),
                session_name: "demo".into(),
                connection_id: Some("12345678".into()),
                connection_name: Some("demo".into()),
                group_path: Some("work".into()),
                protocol: "ssh".into(),
                host: Some("example.org".into()),
                port: Some(22),
                username: Some("user".into()),
                cols: 80,
                rows: 24,
                term_type: None,
                encoding: "UTF-8".into(),
                started_at: time::macros::datetime!(2026-01-01 12:00 UTC),
            },
        );
        let panel = cx.entity().downgrade();
        let on_action = Rc::new(
            move |action: RecordingSectionAction, _: &mut gpui::Window, cx: &mut gpui::App| {
                let _ = panel.update(cx, |panel, cx| match action {
                    RecordingSectionAction::BrowsePath => panel.prompt_recording_path_setting(cx),
                    RecordingSectionAction::ToggleCompression => {
                        panel.toggle_recording_compression(cx)
                    }
                    RecordingSectionAction::ToggleAutoStart => {
                        panel.toggle_recording_auto_start(cx)
                    }
                    RecordingSectionAction::ToggleSessionMetadata => {
                        panel.toggle_recording_session_metadata(cx)
                    }
                    RecordingSectionAction::ToggleIncludeInput => panel.toggle_recording_input(cx),
                    RecordingSectionAction::ToggleIoLabels => panel.toggle_recording_io_labels(cx),
                    RecordingSectionAction::ToggleTimestamps => {
                        panel.toggle_recording_timestamps(cx)
                    }
                    RecordingSectionAction::ToggleBinaryTransferPayloads => {
                        panel.toggle_recording_binary_transfer_payloads(cx)
                    }
                });
            },
        );
        let mut host = DesktopSettingsHost::new(self, cx);
        render_recording_settings_section(
            palette,
            content_width,
            &summary,
            &example.to_string_lossy(),
            &mut host,
            on_action,
        )
    }
}
