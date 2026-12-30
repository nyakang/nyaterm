use crate::features::pages::settings::global_search::item;
use crate::features::pages::settings::panel::SettingsPanel;
use crate::features::pages::settings::{
    settings_preference_disclosure_row, settings_preference_rows, settings_preference_section,
};
use gpui::{Context, IntoElement, SharedString, div, prelude::*};
use nyaterm_core::models::settings::action_layout::ActionSurface;
use nyaterm_i18n::t;
use nyaterm_ui::action_layout::{
    DualLayoutEditorLabels, LayoutEditorLabels, LayoutRow, dual_layout_editor, layout_editor,
};

fn action_label(id: &str) -> String {
    let key = match id {
        "new_folder" => "fileExplorer.newFolder",
        "new_file" => "fileExplorer.newFile",
        "upload" => "fileExplorer.upload",
        "download" => "fileExplorer.downloadSelected",
        "delete" => "fileExplorer.delete",
        "go_up" => "fileExplorer.goUp",
        "refresh" => "fileExplorer.refresh",
        "reveal" => "fileExplorer.revealCurrentPath",
        "view" => "settings.actionLayoutView",
        "search" => "fileExplorer.search",
        "hidden_files" => "fileExplorer.showHiddenFiles",
        "sort" => "savedConnections.sortDefault",
        "temporary_ssh" => "temporarySsh.title",
        "new_connection" => "savedConnections.newConnection",
        "quick_command" => "terminalCtx.saveAsQuickCommand",
        "online_search" => "terminalCtx.searchOnline",
        "ai" => "ai.title",
        "translate" => "terminalCtx.translate",
        "serial_upload" => "terminalCtx.serialUpload",
        "clear" => "settings.actionLayoutClear",
        "automation" => "automation.title",
        "recording" => "terminalCtx.recordingLogs",
        "highlight" => "terminalCtx.keywordHighlight",
        "local_mode" => "settings.shortcutLabels.localMode",
        "encoding" => "terminalCtx.encoding",
        "extensions" => "settings.actionLayoutExtensions",
        _ => return id.to_owned(),
    };
    t!(key).to_string()
}

impl SettingsPanel {
    pub(super) fn action_layouts_settings_section(
        &self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let mut rows = settings_preference_rows(palette);
        for surface in ActionSurface::ALL {
            let expanded = self.action_layout_expanded == Some(surface);
            let title = SharedString::from(t!(surface.settings_key()));
            let description = SharedString::from(t!(if surface == ActionSurface::TerminalMenu {
                "settings.terminalMenuLayoutDescription"
            } else {
                "settings.toolbarLayoutDescription"
            }));
            let heading = settings_preference_disclosure_row(
                palette,
                self.content_width,
                format!("{}-disclosure", surface.id()),
                title,
                description,
                expanded,
            )
            .on_click(cx.listener(move |panel, _, _, cx| {
                panel.action_layout_expanded = (!expanded).then_some(surface);
                cx.notify();
            }));
            let row = div().child(heading).when(expanded, |row| {
                row.pb_2().child(self.action_layout_editor(surface, cx))
            });
            rows = rows.child(item(surface.settings_key(), row, cx));
        }
        settings_preference_section(palette, Some(t!("settings.menusAndToolbars")), None, rows)
    }

    fn action_layout_editor(
        &self,
        surface: ActionSurface,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let layout = self.settings.summary().action_layouts.get(surface);
        if surface != ActionSurface::TerminalMenu {
            let header_rows = layout
                .header_ordered(surface.catalog())
                .into_iter()
                .map(|id| LayoutRow {
                    id,
                    label: action_label(id).into(),
                    visible: layout.is_visible(id),
                })
                .collect();
            let toolbar_rows = layout
                .toolbar_ordered(surface.catalog())
                .into_iter()
                .map(|id| LayoutRow {
                    id,
                    label: action_label(id).into(),
                    visible: layout.is_visible(id),
                })
                .collect();
            let panel = cx.weak_entity();
            return dual_layout_editor(
                surface.id(),
                self.theme_palette(),
                header_rows,
                toolbar_rows,
                layout.is_default_for(surface.catalog()),
                DualLayoutEditorLabels {
                    hint: t!("settings.actionLayoutDualHint").into(),
                    reset: t!("settings.connectionTypesReset").into(),
                    header: t!("settings.actionLayoutHeader").into(),
                    toolbar: t!("settings.actionLayoutToolbar").into(),
                    up: t!("settings.startupMoveUp").into(),
                    down: t!("settings.startupMoveDown").into(),
                    visibility: t!("settings.actionLayoutPin").into(),
                    move_to_header: t!("settings.actionLayoutMoveToHeader").into(),
                    move_to_toolbar: t!("settings.actionLayoutMoveToToolbar").into(),
                },
                move |edit, _, cx| {
                    let _ = panel.update(cx, |panel, cx| {
                        panel.with_app(cx, |app, cx| app.edit_action_layout(surface, edit, cx))
                    });
                },
            )
            .into_any_element();
        }
        let rows = layout
            .ordered(surface.catalog())
            .into_iter()
            .map(|id| LayoutRow {
                id,
                label: action_label(id).into(),
                visible: layout.is_visible(id),
            })
            .collect();
        let panel = cx.weak_entity();
        layout_editor(
            surface.id(),
            self.theme_palette(),
            rows,
            layout.is_default_for(surface.catalog()),
            LayoutEditorLabels {
                hint: t!(if surface == ActionSurface::TerminalMenu {
                    "settings.actionLayoutShowHint"
                } else {
                    "settings.actionLayoutPinHint"
                })
                .into(),
                reset: t!("settings.connectionTypesReset").into(),
                up: t!("settings.startupMoveUp").into(),
                down: t!("settings.startupMoveDown").into(),
                visibility: t!(if surface == ActionSurface::TerminalMenu {
                    "settings.actionLayoutShow"
                } else {
                    "settings.actionLayoutPin"
                })
                .into(),
            },
            move |edit, _, cx| {
                let _ = panel.update(cx, |panel, cx| {
                    panel.with_app(cx, |app, cx| app.edit_action_layout(surface, edit, cx))
                });
            },
        )
        .into_any_element()
    }
}
