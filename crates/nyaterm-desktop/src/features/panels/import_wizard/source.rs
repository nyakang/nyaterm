//! Step 1: pick a source and its data files, then start parsing.
//!
//! Passwords are typed in this step and read straight from the masked fields
//! when parsing starts, so no secret is copied into the wizard state.

use nyaterm_i18n::t;

use gpui::{
    AnyElement, Context, IntoElement, SharedString, Window, div,
    prelude::{ParentElement as _, Styled as _},
    px, rgb,
};
use nyaterm_ui::NyaInputShell;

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
            wizard.draft.master_password_required || wizard.draft.needs_master_password();
        // A backup is encrypted as a whole, so its password is never optional.
        let master_mandatory = wizard.draft.master_password_mandatory();
        let needs_onekey = wizard.draft.needs_onekey_password();
        let picks_directory = wizard.draft.picks_directory();
        let session_path = wizard.draft.session_path.clone();
        let passwords_path = wizard.draft.passwords_path.clone();
        let has_password = self.import_wizard_has_master_password(cx);
        let missing = wizard.missing_requirement(has_password);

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
                    if master_mandatory || missing == Some(MissingRequirement::MasterPassword) {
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

            if let Some(missing) = missing {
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

/// Step 1 holds a tile grid plus a variable detail panel, which is taller than
/// the fixed body on short dialogs; it scrolls so every row stays reachable and
/// hit-testable instead of spilling under the footer.
use nyaterm_connections_gpui::import_wizard::source::{
    loading_card, missing_hint, scroll_body, slot_row, source_tile, toggle_row,
};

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
