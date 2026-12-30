use std::rc::Rc;

use gpui::{Context, IntoElement};
use nyaterm_settings_gpui::sections::transfer::{
    TransferSectionAction, render_transfer_settings_section,
};

use crate::features::{
    pages::settings::panel::{DesktopSettingsHost, SettingsPanel},
    transfers::duplicate_policy_label,
};

impl SettingsPanel {
    pub(in crate::features) fn transfer_settings_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let content_width = self.content_width;
        let summary = self.settings.summary.clone();
        let selected_policy = duplicate_policy_label(self.transfer.duplicate_policy());
        let panel = cx.entity().downgrade();
        let on_action = Rc::new(
            move |action: TransferSectionAction, _: &mut gpui::Window, cx: &mut gpui::App| {
                let _ = panel.update(cx, |panel, cx| match action {
                    TransferSectionAction::BrowseDownloadPath => {
                        panel.prompt_transfer_download_path_setting(cx);
                    }
                    TransferSectionAction::ToggleAskSaveLocation => {
                        panel.toggle_transfer_ask_save_location(cx);
                    }
                    TransferSectionAction::ToggleFileManagerAutoCollapse => {
                        panel.toggle_file_manager_auto_collapse(cx);
                    }
                    TransferSectionAction::ToggleFileExplorerTypingMode => {
                        panel.toggle_file_explorer_typing_mode(cx);
                    }
                    TransferSectionAction::BrowseDefaultEditor => {
                        panel.prompt_transfer_default_editor_setting(cx);
                    }
                    TransferSectionAction::ToggleExternalEditorAutoUpload => {
                        panel.toggle_transfer_external_editor_auto_upload(cx);
                    }
                    TransferSectionAction::TogglePreserveTimestamps => {
                        panel.toggle_transfer_preserve_timestamps(cx);
                    }
                    TransferSectionAction::ToggleResumeBrokenTransfer => {
                        panel.toggle_transfer_resume_broken(cx);
                    }
                });
            },
        );
        let mut host = DesktopSettingsHost::new(self, cx);
        render_transfer_settings_section(
            palette,
            content_width,
            &summary,
            selected_policy,
            &mut host,
            on_action,
        )
    }
}
