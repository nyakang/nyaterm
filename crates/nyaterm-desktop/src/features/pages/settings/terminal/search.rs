use std::rc::Rc;

use gpui::{Context, IntoElement, Window};
use nyaterm_settings_gpui::sections::terminal_search::{
    TerminalSearchAction, render_online_search_engines_section,
};

use crate::features::pages::settings::panel::{DesktopSettingsHost, SettingsPanel};
use crate::features::settings::SearchEngineMenu;

impl SettingsPanel {
    pub(in crate::features) fn terminal_search_settings_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        self.online_search_engines_settings_section(cx)
    }

    pub(in crate::features) fn online_search_engines_settings_section(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let engines = self.settings.summary().search_custom_engines.clone();
        let interaction = self.settings.search_engine_presentation();
        let panel = cx.entity().downgrade();
        let on_action = Rc::new(
            move |action: TerminalSearchAction, window: &mut Window, cx: &mut gpui::App| {
                let _ = panel.update(cx, |panel, cx| match action {
                    TerminalSearchAction::AddEngine => {
                        panel.add_search_engine(cx);
                        window.focus(panel.settings.search_engine_focus(), cx);
                    }
                    TerminalSearchAction::ToggleIconPicker(index) => {
                        if panel.toggle_search_engine_menu(SearchEngineMenu::Icon, index, cx) {
                            cx.notify();
                        }
                    }
                    TerminalSearchAction::ToggleShowInMenu(index) => {
                        panel.toggle_search_engine_in_menu(index, cx);
                    }
                    TerminalSearchAction::ExpandEngine(index) => {
                        panel.expand_search_engine(index, cx);
                    }
                    TerminalSearchAction::TestEngine(index) => {
                        panel.close_search_engine_menus(cx);
                        panel.test_search_engine(index, cx);
                    }
                    TerminalSearchAction::RemoveEngine(index) => {
                        panel.remove_search_engine(index, cx);
                    }
                    TerminalSearchAction::SetEngineIcon(index, icon) => {
                        panel.set_search_engine_icon(index, icon.as_deref(), cx);
                    }
                });
            },
        );
        let mut host = DesktopSettingsHost::new(self, cx);
        render_online_search_engines_section(
            palette,
            &engines,
            interaction.expanded_index,
            interaction.icon_picker_index,
            &mut host,
            on_action,
        )
    }
}
