use super::{
    format_owner_group, format_sftp_modified, parse_transfer_mode, property_row,
    property_section_heading, remote_parent_path,
};
use crate::features::{NyaTermApp, text_inputs::TextInputSetup, transfers::format_file_size};
use crate::models::{TransferPermissionTarget, TransferPropertiesField, TransferPropertiesState};
use crate::theme::ThemePalette;
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, px, rgb};
use nyaterm_core::truncate_preview;
use nyaterm_files::sftp::{SftpFileProperties, SftpFileType};
use nyaterm_ui::{
    NyaButton, NyaCheckbox, NyaPopover, NyaPopoverAlign, NyaPopoverPlacement, NyaScrollable,
};
use rust_i18n::t;

impl NyaTermApp {
    pub(in crate::features) fn transfer_properties_dialog_content(
        &mut self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let Some(state) = self.transfer.properties_dialog().cloned() else {
            return div().into_any_element();
        };
        let entry = state.entry.clone();
        let properties = state.properties.clone();
        let loading = properties.is_none();
        let manager_properties = self.transfer.properties_target().is_some();
        let location = self
            .transfer
            .properties_target()
            .map(|target| {
                nyaterm_files::file_browser::file_browser_parent(
                    self.file_browser_backend_for_endpoint(&target.endpoint),
                    &entry.path,
                )
            })
            .unwrap_or_else(|| remote_parent_path(&entry.path));
        let editable =
            if let Some(target) = self.transfer.properties_target() {
                self.file_browser_backend_for_endpoint(&target.endpoint)
                    == nyaterm_files::file_browser::FileBrowserBackendKind::Remote
            } else {
                state.session_id.as_deref().and_then(|session_id| {
                    self.session.file_browser_backend_for_session(session_id)
                }) == Some(nyaterm_files::file_browser::FileBrowserBackendKind::Remote)
            };
        let property_mode = parse_transfer_mode(&state.mode_value)
            .or(entry.permissions)
            .unwrap_or(0o644);
        let owner_input = self
            .text_input_box(
                "transfer.properties.owner",
                &state.owner_value,
                TextInputSetup::placeholder(t!("fileExplorer.owner")),
                cx,
            )
            .into_any_element();
        let group_input = self
            .text_input_box(
                "transfer.properties.group",
                &state.group_value,
                TextInputSetup::placeholder(t!("fileExplorer.group")),
                cx,
            )
            .into_any_element();
        let owner_input = self.transfer_identity_picker(
            TransferPropertiesField::Owner,
            owner_input,
            &state.owner_value,
            palette,
            cx,
        );
        let group_input = self.transfer_identity_picker(
            TransferPropertiesField::Group,
            group_input,
            &state.group_value,
            palette,
            cx,
        );
        let mode_input = self
            .text_input_box(
                "transfer.properties.mode",
                &state.mode_value,
                TextInputSetup::placeholder("0644"),
                cx,
            )
            .into_any_element();
        let symlink = properties
            .as_ref()
            .is_some_and(|properties| properties.file_type == SftpFileType::Symlink);
        let link_input = self
            .text_input_box(
                "transfer.properties.symlink-target",
                &state.symlink_target_value,
                TextInputSetup::placeholder(t!("fileExplorer.symlinkTarget")),
                cx,
            )
            .into_any_element();
        let app = cx.weak_entity();

        div()
            .id("transfer-properties-dialog-content")
            .max_h(px(560.))
            // This inner viewport also clips the controls' outside focus rings.
            .p(px(3.))
            .overflow_y_scrollbar()
            .when_some(properties, |this, properties| {
                this.child(properties_summary(palette, &state, &properties, location))
                    .when(symlink && (!manager_properties || editable), |this| {
                        this.child(property_input(
                            palette,
                            t!("fileExplorer.symlinkTarget"),
                            link_input,
                        ))
                    })
                    .when(symlink && manager_properties && !editable, |this| {
                        this.child(property_row(
                            palette,
                            t!("fileExplorer.symlinkTarget"),
                            state.symlink_target_value.clone(),
                        ))
                    })
                    .when(editable, |this| {
                        this.child(
                            div()
                                .mt_5()
                                .pt_5()
                                .border_t_1()
                                .border_color(rgb(palette.border))
                                .child(property_section_heading(
                                    palette,
                                    t!("fileExplorer.ownership"),
                                )),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .when(symlink, |this| this.hidden())
                            .when(manager_properties && !editable, |this| this.hidden())
                            .flex_col()
                            .gap_3()
                            .child(property_input(
                                palette,
                                t!("fileExplorer.owner"),
                                owner_input,
                            ))
                            .child(property_input(
                                palette,
                                t!("fileExplorer.group"),
                                group_input,
                            ))
                            .child(
                                div()
                                    .mt_1()
                                    .pt_4()
                                    .border_t_1()
                                    .border_color(rgb(palette.border))
                                    .child(property_section_heading(
                                        palette,
                                        t!("fileExplorer.permissions"),
                                    )),
                            )
                            .child(self.transfer_permission_grid(
                                palette,
                                property_mode,
                                TransferPermissionTarget::Properties,
                                cx,
                            ))
                            .child(property_input(
                                palette,
                                t!("fileExplorer.octal"),
                                mode_input,
                            ))
                            .when(entry.is_directory(), |this| {
                                this.child(
                                    NyaCheckbox::new("transfer-properties-recursive")
                                        .checked(state.recursive)
                                        .label(t!("fileExplorer.applyRecursively"))
                                        .disabled(state.saving)
                                        .on_click(move |_, _, cx| {
                                            let _ = app.update(cx, |app, cx| {
                                                app.transfer.toggle_properties_recursive();
                                                cx.notify();
                                            });
                                        }),
                                )
                            }),
                    )
            })
            .when(loading, |this| {
                this.child(
                    div()
                        .min_h(px(220.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("fileExplorer.loading")),
                )
            })
            .when_some(state.error, |this, error| {
                this.child(
                    div()
                        .mt_3()
                        .rounded_sm()
                        .bg(rgb(0x351216))
                        .px_3()
                        .py_2()
                        .text_xs()
                        .text_color(rgb(0xfca5a5))
                        .child(error),
                )
            })
            .when(state.saving, |this| {
                this.child(
                    div()
                        .mt_3()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("common.saving")),
                )
            })
            .into_any_element()
    }

    fn transfer_identity_picker(
        &mut self,
        field: TransferPropertiesField,
        input: AnyElement,
        value: &str,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(state) = self.transfer.properties_dialog() else {
            return input;
        };
        let open = match field {
            TransferPropertiesField::Owner => state.owner_picker_open,
            TransferPropertiesField::Group => state.group_picker_open,
            _ => return input,
        };
        let loading = match field {
            TransferPropertiesField::Owner => state.owner_catalog_loading,
            TransferPropertiesField::Group => state.group_catalog_loading,
            _ => return input,
        };
        let candidates = match field {
            TransferPropertiesField::Owner => &state.owner_candidates,
            TransferPropertiesField::Group => &state.group_candidates,
            _ => return input,
        };
        let query = value.trim().to_ascii_lowercase();
        let mut visible = candidates
            .iter()
            .filter(|identity| {
                query.is_empty()
                    || identity.name.to_ascii_lowercase().contains(&query)
                    || identity.id.to_string().contains(&query)
            })
            .cloned()
            .collect::<Vec<_>>();
        visible.truncate(100);
        let app = cx.weak_entity();
        let rows = visible
            .into_iter()
            .map(|identity| {
                let label = format!("{} [{}]", identity.name, identity.id);
                let id = format!(
                    "transfer-properties-identity-{}-{}",
                    field_name(field),
                    identity.id
                );
                let selected =
                    value.trim() == identity.name || value.trim() == identity.id.to_string();
                let row_app = app.clone();
                NyaButton::new(id, label)
                    .small()
                    .full_width()
                    .label_left()
                    .selected(selected)
                    .on_click(move |_, _, cx| {
                        let identity = identity.clone();
                        let _ = row_app.update(cx, |app, cx| {
                            app.select_transfer_properties_identity(field, identity, cx);
                        });
                    })
            })
            .collect::<Vec<_>>();
        let rows = div()
            .flex()
            .flex_col()
            .gap_1()
            .when(loading, |this| {
                this.child(
                    div()
                        .px_2()
                        .py_2()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("fileExplorer.loading")),
                )
            })
            .when(!loading && rows.is_empty(), |this| {
                this.child(
                    div()
                        .px_2()
                        .py_2()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("credentialManager.noMatchingAccounts")),
                )
            })
            .children(rows);
        let content = div()
            .key_context("TransferPropertiesIdentityPicker")
            .w(px(280.))
            .p(px(4.))
            .child(rows.max_h(px(260.)).overflow_y_scrollbar());
        let picker_app = cx.weak_entity();
        let trigger_app = cx.weak_entity();
        let trigger = NyaButton::new(
            format!("transfer-properties-{}-picker", field_name(field)),
            "▼",
        )
        .small()
        .input_surface()
        .width(px(32.))
        .on_click(move |_, _, cx| {
            let _ = trigger_app.update(cx, |app, cx| {
                app.toggle_transfer_properties_identity_picker(field, cx);
            });
        });
        let popover = NyaPopover::new(
            format!("transfer-properties-{}-popover", field_name(field)),
            trigger,
            content,
        )
        .placement(NyaPopoverPlacement::Bottom)
        .align(NyaPopoverAlign::End)
        .trigger_click(false)
        .open(open)
        .on_open_change(move |open, _, cx| {
            if !*open {
                let _ = picker_app.update(cx, |app, cx| {
                    app.transfer.set_properties_picker_open(field, false);
                    cx.notify();
                });
            }
        });
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(div().flex_1().min_w_0().child(input))
            .child(popover)
            .into_any_element()
    }
}

fn field_name(field: TransferPropertiesField) -> &'static str {
    match field {
        TransferPropertiesField::Owner => "owner",
        TransferPropertiesField::Group => "group",
        TransferPropertiesField::SymlinkTarget => "symlink-target",
        TransferPropertiesField::Mode => "mode",
    }
}

fn properties_summary(
    palette: ThemePalette,
    state: &TransferPropertiesState,
    properties: &SftpFileProperties,
    location: String,
) -> impl IntoElement {
    let entry = &state.entry;
    let entry_type_label = match entry.file_type {
        SftpFileType::Directory => t!("fileExplorer.folder"),
        SftpFileType::File => t!("fileExplorer.file"),
        SftpFileType::Symlink => t!("fileExplorer.newSymlink"),
        SftpFileType::Other => t!("fileExplorer.special"),
    };
    div()
        .child(property_section_heading(
            palette,
            t!("fileExplorer.general"),
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(property_row(
                    palette,
                    t!("fileExplorer.type"),
                    entry_type_label,
                ))
                .child(property_row(
                    palette,
                    t!("fileExplorer.location"),
                    truncate_preview(&location, 76),
                ))
                .child(property_row(
                    palette,
                    t!("fileExplorer.size"),
                    format_file_size(properties.size.or(entry.size)),
                ))
                .child(property_row(
                    palette,
                    t!("fileExplorer.mtime"),
                    format_sftp_modified(properties.modified_at.or(entry.modified_at)),
                ))
                .child(property_row(
                    palette,
                    t!("fileExplorer.atime"),
                    format_sftp_modified(properties.accessed_at),
                ))
                .child(property_row(
                    palette,
                    t!("fileExplorer.owner"),
                    format_owner_group(&properties.owner, properties.uid),
                ))
                .child(property_row(
                    palette,
                    t!("fileExplorer.group"),
                    format_owner_group(&properties.group, properties.gid),
                )),
        )
}

fn property_input(
    palette: ThemePalette,
    label: impl IntoElement,
    input: impl IntoElement,
) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .w(px(88.))
                .flex_none()
                .text_xs()
                .text_color(rgb(palette.text_muted))
                .child(label),
        )
        .child(div().flex_1().min_w_0().child(input))
}
