use crate::features::pages::settings::global_search::item;
use crate::features::pages::settings::panel::SettingsPanel;
use gpui::{Context, IntoElement, div, prelude::*};
use nyaterm_core::models::settings::action_layout::ActionSurface;
use nyaterm_ui::action_layout::{LayoutEditorLabels, LayoutRow, layout_editor};
use nyaterm_ui::presentation::forms::{SettingsSectionStyle, settings_section_body};
use nyaterm_ui::{NyaButton, NyaButtonVariant};
use rust_i18n::t;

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
        let mut sections = div().flex().flex_col().gap_6();
        for surface in ActionSurface::ALL {
            let layout = self.settings.summary().action_layouts.get(surface);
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
            let editor = layout_editor(
                surface.id(),
                palette,
                rows,
                layout.is_default_for(surface.catalog()),
                LayoutEditorLabels {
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
            );
            let expanded = self.action_layout_expanded == Some(surface);
            let heading = NyaButton::new(
                format!("{}-disclosure", surface.id()),
                t!(surface.settings_key()),
            )
            .variant(NyaButtonVariant::Ghost)
            .full_width()
            .label_left()
            .icon(if expanded {
                "icons/chevron-down.svg"
            } else {
                "icons/fe/forward.svg"
            })
            .on_click(cx.listener(move |panel, _, _, cx| {
                panel.action_layout_expanded = if expanded { None } else { Some(surface) };
                cx.notify();
            }));
            sections = sections.child(item(
                surface.settings_key(),
                settings_section_body(
                    palette,
                    Some(heading.into_any_element()),
                    Some(
                        t!(if surface == ActionSurface::TerminalMenu {
                            "settings.terminalMenuLayoutDescription"
                        } else {
                            "settings.toolbarLayoutDescription"
                        })
                        .into(),
                    ),
                    None,
                    div()
                        .when(expanded, |el| el.child(editor))
                        .into_any_element(),
                    SettingsSectionStyle::Plain,
                ),
                cx,
            ));
        }
        sections
    }
}
