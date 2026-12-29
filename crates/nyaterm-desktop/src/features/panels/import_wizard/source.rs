//! Step 1: pick a source and its data files, then start parsing.
//!
//! Passwords are typed in this step and read straight from the masked fields
//! when parsing starts, so no secret is copied into the wizard state.

use std::path::PathBuf;

use rust_i18n::t;

use gpui::{
    AnyElement, Context, IntoElement, SharedString, Window, div,
    prelude::{
        InteractiveElement as _, ParentElement as _, StatefulInteractiveElement as _, Styled as _,
    },
    px, rgb,
};
use nyaterm_ui::icons::{color_icon, mono_icon};
use nyaterm_ui::{NyaButton, NyaButtonVariant, NyaInputShell, NyaScrollable as _};

use crate::features::NyaTermApp;
use crate::features::connections::state::import_wizard::{MissingRequirement, WizardSlot};
use crate::features::text_inputs::TextInputSetup;
use crate::models::ConnectionImportSource;
use crate::theme::ThemePalette;

use super::rows::table_row;

const MASTER_PASSWORD_ID: &str = "import-wizard.master-password";
const ONEKEY_PASSWORD_ID: &str = "import-wizard.onekey-password";

/// Grid order, element id, brand icon and extension hint for every source.
pub(super) const SOURCES: [(ConnectionImportSource, &str, &str, &str); 10] = [
    (
        ConnectionImportSource::Xshell,
        "import-wizard-source-xshell",
        "color/brand/xshell.png",
        ".xts",
    ),
    (
        ConnectionImportSource::MobaXterm,
        "import-wizard-source-mobaxterm",
        "color/brand/mobaxterm.png",
        ".mxtsessions / .ini",
    ),
    (
        ConnectionImportSource::WindTerm,
        "import-wizard-source-windterm",
        "color/brand/windterm.png",
        ".sessions",
    ),
    (
        ConnectionImportSource::SecureCrt,
        "import-wizard-source-securecrt",
        "color/brand/securecrt.png",
        ".xml",
    ),
    (
        ConnectionImportSource::FinalShell,
        "import-wizard-source-finalshell",
        "color/brand/finalshell.png",
        "conn 目录",
    ),
    (
        ConnectionImportSource::Termius,
        "import-wizard-source-termius",
        "color/brand/termius.png",
        "local IndexedDB",
    ),
    (
        ConnectionImportSource::SshConfig,
        "import-wizard-source-ssh-config",
        "icons/conn/terminal.svg",
        "~/.ssh/config",
    ),
    (
        ConnectionImportSource::Electerm,
        "import-wizard-source-electerm",
        "color/brand/electerm.png",
        ".json",
    ),
    (
        ConnectionImportSource::NyatermJson,
        "import-wizard-source-json",
        "color/brand/nyaterm-json.svg",
        ".json",
    ),
    (
        ConnectionImportSource::NyatermBackup,
        "import-wizard-source-backup",
        "color/brand/nyaterm-backup.svg",
        ".nya",
    ),
];

impl NyaTermApp {
    pub(super) fn import_wizard_source_step(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let Some(wizard) = self.connection_state.import_wizard() else {
            return div().into_any_element();
        };
        let selected = wizard.draft.source;
        let parsing = wizard.is_parsing();
        let error = wizard.parse_error.clone();
        let password_rejected = wizard.password_rejected;
        let termius_auto = wizard.draft.termius_automatic();
        let skip_encrypted = wizard.draft.skip_encrypted_credentials;
        let needs_passwords_slot = wizard.draft.needs_passwords_slot();
        let needs_master =
            wizard.draft.master_password_required || wizard.draft.master_password_optional();
        let needs_onekey = wizard.draft.needs_onekey_password();
        let picks_directory = wizard.draft.picks_directory();
        let session_path = wizard.draft.session_path.clone();
        let passwords_path = wizard.draft.passwords_path.clone();
        let missing = wizard.missing_requirement(has_backup_password_hint(selected));
        let backup_source = selected == Some(ConnectionImportSource::NyatermBackup);

        // Tiles reflow with the window instead of sitting in a fixed five-column
        // grid: a wide wizard keeps all ten on one row, a narrow one wraps them.
        let mut grid = div().flex().flex_wrap().gap_2().w_full();
        for (source, id, icon, hint) in SOURCES {
            let is_selected = selected == Some(source);
            grid = grid.child(source_tile(
                palette,
                id,
                icon,
                SharedString::from(source.display_name()),
                SharedString::from(hint),
                is_selected,
                cx.listener(move |app, _, window, cx| {
                    app.import_wizard_select_source(source, window, cx);
                }),
            ));
        }

        let mut body = div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(t!("savedConnections.importWizardSourceDesc")),
            )
            .child(grid);

        if let Some(error) = error {
            body = body.child(
                table_row(palette)
                    .border_color(rgb(palette.danger))
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.danger))
                            .child(SharedString::from(error)),
                    )
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(if password_rejected {
                                t!("savedConnections.importWizardPasswordRetryHint").to_string()
                            } else {
                                t!("savedConnections.importWizardRetryHint").to_string()
                            }),
                    ),
            );
        }

        if parsing {
            return scroll_body(
                body.child(loading_card(
                    palette,
                    t!("savedConnections.importWizardParsing").to_string(),
                ))
                .into_any_element(),
            );
        }

        if let Some(source) = selected {
            let mut detail = div()
                .flex()
                .flex_col()
                .gap_2()
                .w_full()
                .rounded(px(6.))
                .border_1()
                .border_color(rgb(palette.border))
                .bg(rgb(palette.surface))
                .p_3()
                .child(
                    div().flex().items_center().gap_2().child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text))
                            .child(SharedString::from(source.display_name())),
                    ),
                );

            if backup_source {
                // Picking the tile must not close the wizard; the handoff to the
                // snapshot restore flow is an explicit action.
                detail = detail
                    .child(
                        div()
                            .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                            .text_color(rgb(palette.text_muted))
                            .child(t!("savedConnections.importWizardBackupHandoff")),
                    )
                    .child(
                        div().flex().items_center().child(
                            NyaButton::new(
                                "import-wizard.backup-restore",
                                t!("savedConnections.importWizardBackupStart").to_string(),
                            )
                            .variant(NyaButtonVariant::Primary)
                            .small()
                            .on_click(cx.listener(
                                |app, _, window, cx| {
                                    app.import_wizard_start_backup_restore(window, cx);
                                },
                            )),
                        ),
                    );
            } else {
                if source == ConnectionImportSource::Termius {
                    detail = detail.child(toggle_row(
                        palette,
                        t!("savedConnections.importWizardTermiusAutomatic").to_string(),
                        termius_auto,
                        cx.listener(|app, _, window, cx| {
                            app.toggle_import_wizard_termius(window, cx);
                        }),
                    ));
                }

                if !termius_auto {
                    detail = detail.child(slot_row(
                        palette,
                        if picks_directory {
                            t!("savedConnections.importWizardSlotDirectory").to_string()
                        } else {
                            t!("savedConnections.importWizardSlotFile").to_string()
                        },
                        session_path,
                        false,
                        WizardSlot::Session,
                        cx.listener(|app, _, window, cx| {
                            app.import_wizard_browse(WizardSlot::Session, window, cx);
                        }),
                        cx.listener(|app, _, _, cx| {
                            app.import_wizard_clear_slot(WizardSlot::Session, cx);
                        }),
                        cx,
                    ));
                }

                if needs_passwords_slot {
                    // The companion file is picked up automatically, so leaving
                    // this empty is the normal case and must read that way.
                    detail = detail
                        .child(slot_row(
                            palette,
                            t!("savedConnections.importWizardSlotPasswords").to_string(),
                            passwords_path,
                            false,
                            WizardSlot::Passwords,
                            cx.listener(|app, _, window, cx| {
                                app.import_wizard_browse(WizardSlot::Passwords, window, cx);
                            }),
                            cx.listener(|app, _, _, cx| {
                                app.import_wizard_clear_slot(WizardSlot::Passwords, cx);
                            }),
                            cx,
                        ))
                        .child(
                            div()
                                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                .text_color(rgb(palette.text_muted))
                                .child(t!("savedConnections.importWizardSlotPasswordsHint")),
                        );
                }

                if needs_master {
                    detail = detail.child(self.import_wizard_password_row(
                        palette,
                        MASTER_PASSWORD_ID,
                        if needs_master && missing == Some(MissingRequirement::MasterPassword) {
                            t!("savedConnections.importWizardMasterPassword").to_string()
                        } else {
                            t!("savedConnections.importWizardMasterPasswordOptional").to_string()
                        },
                        password_rejected,
                        cx,
                    ));
                }

                if needs_onekey {
                    detail = detail.child(self.import_wizard_password_row(
                        palette,
                        ONEKEY_PASSWORD_ID,
                        t!("savedConnections.importWizardOnekeyPassword").to_string(),
                        false,
                        cx,
                    ));
                }

                if source == ConnectionImportSource::MobaXterm {
                    detail = detail.child(toggle_row(
                        palette,
                        t!("savedConnections.importWizardSkipEncrypted").to_string(),
                        skip_encrypted,
                        cx.listener(|app, _, _, cx| {
                            app.import_wizard_toggle_skip_encrypted(cx);
                        }),
                    ));
                }
            }

            if let Some(missing) = missing.filter(|_| !backup_source) {
                detail = detail.child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                        .text_color(rgb(palette.warning))
                        .child(missing_hint(missing)),
                );
            }

            body = body.child(detail);
        }

        scroll_body(body.into_any_element())
    }

    fn import_wizard_password_row(
        &mut self,
        palette: ThemePalette,
        id: &'static str,
        caption: String,
        rejected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let field = if let Some(field) = self.existing_text_input(id) {
            field
        } else {
            self.text_input(id, "", TextInputSetup::secret(), cx)
        };
        div()
            .flex()
            .flex_col()
            .gap_1()
            .w_full()
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .text_color(rgb(if rejected {
                        palette.danger
                    } else {
                        palette.text_muted
                    }))
                    .child(SharedString::from(caption)),
            )
            .child(NyaInputShell::new(id, &field).height(px(30.)))
            .into_any_element()
    }

    /// Termius can read its local store automatically; the switch also clears a
    /// manually chosen folder so the two never disagree.
    pub(in crate::features) fn toggle_import_wizard_termius(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let automatic = self
            .connection_state
            .import_wizard()
            .is_some_and(|wizard| wizard.draft.termius_automatic());
        if let Some(wizard) = self.connection_state.import_wizard_mut() {
            wizard.set_termius_auto(!automatic);
        }
        cx.notify();
    }
}

fn has_backup_password_hint(source: Option<ConnectionImportSource>) -> bool {
    matches!(source, Some(ConnectionImportSource::NyatermBackup))
}

/// Step 1 holds a tile grid plus a variable detail panel, which is taller than
/// the fixed body on short dialogs; it scrolls so every row stays reachable and
/// hit-testable instead of spilling under the footer.
fn scroll_body(body: AnyElement) -> AnyElement {
    div()
        .id("import-wizard-source-scroll")
        .w_full()
        .h_full()
        .min_h_0()
        .overflow_y_scrollbar()
        .child(body)
        .into_any_element()
}

/// Compact source tile: the program name is the title, the accepted file type
/// is the caption. The shared vendor card is a third taller and is still used by
/// the quick-command importer.
fn source_tile(
    palette: ThemePalette,
    id: &'static str,
    icon: &'static str,
    name: SharedString,
    hint: SharedString,
    selected: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    let icon_element = if icon.starts_with("color/") {
        color_icon(icon, 24.).into_any_element()
    } else {
        mono_icon(icon, rgb(palette.primary).into(), 24.).into_any_element()
    };
    div()
        .id(id)
        .flex_none()
        .w(px(132.))
        .min_h(px(78.))
        .rounded(px(6.))
        .border_1()
        .border_color(rgb(if selected {
            palette.primary
        } else {
            palette.border
        }))
        .bg(rgb(if selected {
            palette.surface_elevated
        } else {
            palette.surface
        }))
        .p_2()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_1()
        .text_center()
        .cursor_pointer()
        .hover(|this| this.border_color(rgb(palette.primary)))
        .child(icon_element)
        .child(
            div()
                .max_w_full()
                .truncate()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .font_weight(nyaterm_ui::typography::UI_WEIGHT_HEADING)
                .text_color(rgb(palette.text))
                .child(name),
        )
        .child(
            div()
                .max_w_full()
                .truncate()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.text_dimmed))
                .child(if selected {
                    SharedString::from(format!("✓ {hint}"))
                } else {
                    hint
                }),
        )
        .on_click(on_click)
}

fn missing_hint(missing: MissingRequirement) -> SharedString {
    match missing {
        MissingRequirement::Source => t!("savedConnections.importWizardNeedSource").into(),
        MissingRequirement::SessionPath => t!("savedConnections.importWizardNeedFile").into(),
        MissingRequirement::MasterPassword => {
            t!("savedConnections.importWizardNeedPassword").into()
        }
    }
}

fn loading_card(palette: ThemePalette, message: String) -> AnyElement {
    table_row(palette)
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_muted))
                .child(SharedString::from(message)),
        )
        .into_any_element()
}

/// A labeled file (or folder) slot with browse and clear actions.
#[allow(clippy::too_many_arguments)]
fn slot_row(
    palette: ThemePalette,
    caption: String,
    path: Option<PathBuf>,
    required: bool,
    slot: WizardSlot,
    on_browse: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    on_clear: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    cx: &mut Context<NyaTermApp>,
) -> AnyElement {
    let _ = cx;
    let filled = path.is_some();
    let mut row = table_row(palette)
        .child(
            div()
                .flex_none()
                .w(px(150.))
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(if required && !filled {
                    palette.warning
                } else {
                    palette.text_muted
                }))
                .child(SharedString::from(caption)),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(if filled {
                    palette.text
                } else {
                    palette.text_dimmed
                }))
                .truncate()
                .child(SharedString::from(match &path {
                    Some(path) => path.display().to_string(),
                    None => t!("savedConnections.importWizardSlotEmpty").to_string(),
                })),
        )
        .child(
            NyaButton::new(
                format!("import-wizard.browse.{}", slot_key(slot)),
                t!("savedConnections.importWizardBrowse").to_string(),
            )
            .variant(NyaButtonVariant::Secondary)
            .small()
            .compact()
            .on_click(on_browse),
        );
    if filled {
        row = row.child(
            NyaButton::new(
                format!("import-wizard.clear.{}", slot_key(slot)),
                t!("savedConnections.importWizardClear").to_string(),
            )
            .variant(NyaButtonVariant::Ghost)
            .small()
            .compact()
            .on_click(on_clear),
        );
    }
    row.into_any_element()
}

fn slot_key(slot: WizardSlot) -> &'static str {
    match slot {
        WizardSlot::Session => "session",
        WizardSlot::Passwords => "passwords",
    }
}

fn toggle_row(
    palette: ThemePalette,
    label: String,
    on: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> AnyElement {
    table_row(palette)
        .id("import-wizard-toggle")
        .cursor_pointer()
        .on_click(on_click)
        .child(super::rows::check_box(palette, on))
        .child(
            div()
                .min_w_0()
                .flex_1()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text))
                .child(SharedString::from(label)),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::SOURCES;
    use crate::models::ConnectionImportSource;

    #[test]
    fn nyaterm_import_sources_use_distinct_brand_icons() {
        let icon_for = |target| {
            SOURCES
                .iter()
                .find_map(|(source, _, icon, _)| (*source == target).then_some(*icon))
                .expect("import source entry")
        };

        let json_icon = icon_for(ConnectionImportSource::NyatermJson);
        let backup_icon = icon_for(ConnectionImportSource::NyatermBackup);

        assert_eq!(json_icon, "color/brand/nyaterm-json.svg");
        assert_eq!(backup_icon, "color/brand/nyaterm-backup.svg");
        assert_ne!(json_icon, backup_icon);
    }
}
