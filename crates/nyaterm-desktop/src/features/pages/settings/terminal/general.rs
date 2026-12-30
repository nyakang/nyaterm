use std::rc::Rc;

use gpui::{Context, IntoElement};
use nyaterm_settings_gpui::sections::terminal_general::{
    TerminalGeneralAction, TerminalGeneralSlots, render_terminal_general_settings_section,
};

use crate::features::pages::settings::panel::{DesktopSettingsHost, SettingsPanel};

impl SettingsPanel {
    pub(in crate::features) fn terminal_general_settings_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let content_width = self.content_width;
        let summary = self.settings.summary.clone();
        let slots = TerminalGeneralSlots {
            local_shell: self.local_shell_settings_section(cx).into_any_element(),
            keyword_highlights: self
                .keyword_highlights_settings_section(cx)
                .into_any_element(),
            recording: self.recording_settings_section(cx).into_any_element(),
        };
        let panel = cx.entity().downgrade();
        let on_action = Rc::new(
            move |action: TerminalGeneralAction, _: &mut gpui::Window, cx: &mut gpui::App| {
                let _ = panel.update(cx, |panel, cx| match action {
                    TerminalGeneralAction::ToggleDockerRelay => panel.toggle_docker_relay(cx),
                    TerminalGeneralAction::ToggleBell => panel.toggle_terminal_bell(cx),
                    TerminalGeneralAction::ToggleTabBell => panel.toggle_terminal_tab_bell(cx),
                    TerminalGeneralAction::ToggleTabActivity => {
                        panel.toggle_terminal_tab_activity(cx)
                    }
                    TerminalGeneralAction::ToggleTaskbarFlash => {
                        panel.toggle_terminal_taskbar_flash(cx)
                    }
                    TerminalGeneralAction::ToggleX11Clipboard => panel.toggle_x11_clipboard(cx),
                    TerminalGeneralAction::ToggleZebraStripes => {
                        panel.toggle_terminal_zebra_stripes(cx)
                    }
                    TerminalGeneralAction::ToggleZebraStripesByRow => {
                        panel.toggle_terminal_zebra_stripes_by_row(cx)
                    }
                    TerminalGeneralAction::ToggleMultiLinePasteDialog => {
                        panel.toggle_multi_line_paste_dialog(cx)
                    }
                    TerminalGeneralAction::TogglePasteImageAsPath => {
                        panel.toggle_paste_image_as_path(cx)
                    }
                    TerminalGeneralAction::ToggleReconnectRestoreCwd => {
                        panel.toggle_terminal_reconnect_restore_cwd(cx)
                    }
                    TerminalGeneralAction::ToggleDuplicateInheritCwd => {
                        panel.toggle_terminal_duplicate_inherit_cwd(cx)
                    }
                    TerminalGeneralAction::ToggleSerialReconnectSendEnter => {
                        panel.toggle_terminal_serial_reconnect_send_enter(cx)
                    }
                    TerminalGeneralAction::ToggleActionLinks => {
                        panel.toggle_terminal_action_links(cx)
                    }
                    TerminalGeneralAction::ToggleActionLinksInsertCommands => {
                        panel.toggle_terminal_action_links_insert_commands(cx)
                    }
                    TerminalGeneralAction::ToggleActionLinksMatcher(matcher) => {
                        panel.toggle_terminal_action_links_matcher(matcher, cx)
                    }
                });
            },
        );
        let mut host = DesktopSettingsHost::new(self, cx);
        render_terminal_general_settings_section(
            palette,
            content_width,
            &summary,
            slots,
            &mut host,
            on_action,
        )
    }
}
