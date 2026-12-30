use super::{
    format_owner_group, format_permissions_symbolic, format_sftp_modified, parse_transfer_mode,
    property_row, property_section_heading, remote_parent_path,
};
use crate::features::{
    NyaTermApp, shell::gpui_code_font_family, text_inputs::TextInputSetup,
    transfers::format_file_size,
};
use crate::models::{TransferPermissionTarget, TransferPropertiesField, TransferPropertiesState};
use crate::theme::ThemePalette;
use gpui::{AnyElement, Context, Hsla, IntoElement, MouseButton, div, prelude::*, px, rgb, svg};
use nyaterm_core::truncate_preview;
use nyaterm_files::sftp::{SftpFileProperties, SftpFileType};
use nyaterm_i18n::t;
use nyaterm_ui::{
    NyaCheckbox, NyaIconButton, NyaInputShell, NyaPopover, NyaPopoverAlign, NyaPopoverGroup,
    NyaPopoverPlacement, NyaScrollable,
};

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
        let owner_input = self.text_input_box(
            "transfer.properties.owner",
            &state.owner_value,
            TextInputSetup::placeholder(t!("fileExplorer.owner")),
            cx,
        );
        let group_input = self.text_input_box(
            "transfer.properties.group",
            &state.group_value,
            TextInputSetup::placeholder(t!("fileExplorer.group")),
            cx,
        );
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
        let symbolic_mode = format_permissions_symbolic(property_mode);
        let mode_input = self
            .text_input_box(
                "transfer.properties.mode",
                &state.mode_value,
                TextInputSetup::placeholder("0644"),
                cx,
            )
            .trailing(
                div()
                    .flex_none()
                    .px_1p5()
                    .py_0p5()
                    .rounded(px(4.))
                    .bg(rgb(palette.surface_elevated))
                    .font_family(gpui_code_font_family())
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .debug_selector(|| "transfer-properties-mode-symbolic".into())
                    .child(symbolic_mode),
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

        // Let `NyaDialog`'s own padded scroll body manage overflow so the
        // dialog scrollbar stays inside the outer 16px gutter instead of
        // painting over trailing controls and values.
        div()
            .id("transfer-properties-dialog-content")
            .debug_selector(|| "transfer-properties-dialog-content".into())
            .w_full()
            .min_w_0()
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
                let danger = Hsla::from(rgb(palette.danger));
                this.child(
                    div()
                        .mt_3()
                        .rounded_md()
                        .border_1()
                        .border_color(danger.opacity(0.35))
                        .bg(danger.opacity(0.12))
                        .px_3()
                        .py_2()
                        .text_xs()
                        .text_color(rgb(palette.danger))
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
        input: NyaInputShell,
        value: &str,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(state) = self.transfer.properties_dialog() else {
            return input.into_any_element();
        };
        let (open, filtering, loading, candidates) = match field {
            TransferPropertiesField::Owner => (
                state.owner_picker_open,
                state.owner_picker_filtering,
                state.owner_catalog_loading,
                &state.owner_candidates,
            ),
            TransferPropertiesField::Group => (
                state.group_picker_open,
                state.group_picker_filtering,
                state.group_catalog_loading,
                &state.group_candidates,
            ),
            _ => return input.into_any_element(),
        };
        let saving = state.saving;
        let query = value.trim().to_ascii_lowercase();
        let mut visible = candidates
            .iter()
            .filter(|identity| {
                !filtering
                    || query.is_empty()
                    || identity.name.to_ascii_lowercase().contains(&query)
                    || identity.id.to_string().contains(&query)
            })
            .cloned()
            .collect::<Vec<_>>();
        visible.truncate(200);

        let row_height = self.effective_ui_metrics().menu_row_height();
        let max_visible_rows = 8usize;
        let needs_scrollbar = visible.len() > max_visible_rows;
        let app = cx.weak_entity();
        let trimmed_value = value.trim();
        let rows = visible
            .into_iter()
            .map(|identity| {
                let id = format!(
                    "transfer-properties-identity-{}-{}",
                    field_name(field),
                    identity.id
                );
                let selector = id.clone();
                let selected =
                    trimmed_value == identity.name || trimmed_value == identity.id.to_string();
                let row_app = app.clone();
                let name = identity.name.clone();
                let numeric_id = identity.id.to_string();
                div()
                    .id(id)
                    .debug_selector(move || selector.clone())
                    .w_full()
                    .h(px(row_height))
                    .flex_none()
                    .px(px(10.))
                    .rounded(px(5.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .cursor_pointer()
                    .when(selected, |row| row.bg(rgb(palette.surface_elevated)))
                    .hover(|style| style.bg(rgb(palette.hover)))
                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        let identity = identity.clone();
                        let _ = row_app.update(cx, |app, cx| {
                            app.select_transfer_properties_identity(field, identity, cx);
                        });
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                            .text_color(rgb(if selected {
                                palette.accent
                            } else {
                                palette.text
                            }))
                            .child(name),
                    )
                    .child(
                        div()
                            .flex_none()
                            .font_family(gpui_code_font_family())
                            .text_xs()
                            .text_color(rgb(palette.text_muted))
                            .child(numeric_id),
                    )
                    .child(
                        div()
                            .w(px(14.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(selected, |slot| {
                                slot.child(
                                    svg()
                                        .path("icons/check.svg")
                                        .size(px(14.))
                                        .text_color(rgb(palette.accent)),
                                )
                            }),
                    )
            })
            .collect::<Vec<_>>();
        let empty = rows.is_empty();
        let list = div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .pl(px(4.))
            .pr(px(if needs_scrollbar { 14. } else { 4. }))
            .when(loading, |this| {
                this.child(
                    div()
                        .px(px(10.))
                        .py_2()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("fileExplorer.loading")),
                )
            })
            .when(!loading && empty, |this| {
                this.child(
                    div()
                        .px(px(10.))
                        .py_2()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("credentialManager.noMatchingAccounts")),
                )
            })
            .children(rows)
            .max_h(px(row_height * max_visible_rows as f32 + 14.))
            .overflow_y_scrollbar();
        let menu_selector = format!("transfer-properties-{}-menu", field_name(field));
        let content = div()
            .key_context("TransferPropertiesIdentityPicker")
            .debug_selector(move || menu_selector.clone())
            .w(px(328.))
            .py(px(4.))
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface))
            .shadow_md()
            .child(list);

        let picker_app = cx.weak_entity();
        let trigger_app = cx.weak_entity();
        let escape_app = cx.weak_entity();
        let trigger_id = format!("transfer-properties-{}-picker", field_name(field));
        let trigger_selector = trigger_id.clone();
        let trigger_label = match field {
            TransferPropertiesField::Owner => t!("fileExplorer.owner").to_string(),
            TransferPropertiesField::Group => t!("fileExplorer.group").to_string(),
            _ => String::new(),
        };
        let trigger = div()
            .debug_selector(move || trigger_selector.clone())
            .flex()
            .items_center()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .child(
                NyaIconButton::new(
                    trigger_id,
                    if open {
                        "icons/chevron-up.svg"
                    } else {
                        "icons/chevron-down.svg"
                    },
                )
                .size(px(22.))
                .icon_size(px(14.))
                .radius(px(4.))
                .color(rgb(if open {
                    palette.text
                } else {
                    palette.text_muted
                }))
                .toggled(open)
                .disabled(saving)
                .tab_stop(false)
                .tooltip(trigger_label)
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    let _ = trigger_app.update(cx, |app, cx| {
                        app.toggle_transfer_properties_identity_picker(field, window, cx);
                    });
                }),
            );
        let combobox = input.trailing(trigger).when(open, |shell| {
            shell.on_escape(move |_, cx| {
                let _ = escape_app.update(cx, |app, cx| {
                    if app.transfer.set_properties_picker_open(field, false) {
                        cx.notify();
                    }
                });
            })
        });
        let dismissal_group = NyaPopoverGroup::default();
        NyaPopover::new(
            format!("transfer-properties-{}-popover", field_name(field)),
            combobox,
            content,
        )
        .placement(NyaPopoverPlacement::Bottom)
        .align(NyaPopoverAlign::Start)
        .offset(px(4.))
        .appearance(false)
        .trigger_click(false)
        .dismissal_group_root(&dismissal_group)
        .open(open)
        .on_open_change(move |open, _, cx| {
            if !*open {
                let _ = picker_app.update(cx, |app, cx| {
                    if app.transfer.set_properties_picker_open(field, false) {
                        cx.notify();
                    }
                });
            }
        })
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

#[cfg(test)]
mod tests {
    use gpui::{
        AppContext as _, Context, FocusHandle, InteractiveElement as _, IntoElement, Render,
        Styled as _, TestAppContext, VisualTestContext, Window, div, px, size,
    };
    use nyaterm_files::sftp::{
        SftpFileEntry, SftpFileProperties, SftpFileType, SftpRemoteIdentity,
    };
    use nyaterm_ui::{init_components, nya_root};

    use crate::features::{NyaTermApp, test_support::app_with_visible_ssh_session};
    use crate::models::TransferPropertiesState;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    struct Host {
        focus: FocusHandle,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().track_focus(&self.focus)
        }
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            _ = window.draw(cx);
        });
    }

    fn sample_properties_state(
        session_id: &str,
        owner_candidates: Vec<SftpRemoteIdentity>,
    ) -> TransferPropertiesState {
        let entry = SftpFileEntry {
            mtp_object: None,
            name: ".bash_history-27670.tmp".into(),
            path: "/root/.bash_history-27670.tmp".into(),
            file_type: SftpFileType::Directory,
            size: Some(0),
            permissions: Some(0o600),
            owner: "root".into(),
            group: "root".into(),
            modified_at: Some(1_791_518_940),
            raw_path_token: None,
            symlink_target_is_directory: false,
        };
        let properties = SftpFileProperties {
            name: entry.name.clone(),
            path: entry.path.clone(),
            file_type: SftpFileType::Directory,
            size: Some(0),
            permissions: Some(0o600),
            permissions_symbolic: "drwx------".into(),
            uid: Some(0),
            gid: Some(0),
            owner: "root".into(),
            group: "root".into(),
            accessed_at: Some(1_791_518_940),
            modified_at: Some(1_791_518_940),
            symlink_target: None,
            raw_path_token: None,
            mtp_object: None,
            symlink_target_is_directory: false,
        };
        TransferPropertiesState {
            symlink_target_value: String::new(),
            session_id: Some(session_id.into()),
            entry,
            properties: Some(properties),
            mode_value: "0600".into(),
            owner_value: "root".into(),
            group_value: "root".into(),
            owner_candidates,
            group_candidates: vec![
                SftpRemoteIdentity {
                    id: 0,
                    name: "root".into(),
                },
                SftpRemoteIdentity {
                    id: 1000,
                    name: "ubuntu".into(),
                },
            ],
            owner_picker_open: false,
            group_picker_open: false,
            owner_picker_filtering: false,
            group_picker_filtering: false,
            owner_catalog_loaded: true,
            group_catalog_loaded: true,
            owner_catalog_loading: false,
            group_catalog_loading: false,
            owner_catalog_generation: 1,
            group_catalog_generation: 1,
            recursive: false,
            saving: false,
            error: None,
        }
    }

    fn open_populated_properties_dialog(
        app: &gpui::Entity<NyaTermApp>,
        owner_candidates: Vec<SftpRemoteIdentity>,
        cx: &mut VisualTestContext,
    ) {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.forget_text_inputs("transfer.properties.");
                app.transfer
                    .open_properties_dialog(sample_properties_state("ssh-props", owner_candidates));
                app.open_transfer_properties_component_dialog(window, cx);
            });
        });
        draw(cx);
    }

    #[test]
    fn properties_combobox_integrates_trigger_toggles_cleanly_and_filters_on_edit() {
        let root = TestConfigDir::new("nyaterm-properties-combobox");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        cx.update(|cx| {
            init_components(cx);
            cx.set_reduce_motion(true);
        });
        let app = app_with_visible_ssh_session(&mut cx, root.path(), "ssh-props");
        app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
        let host = cx.new(|cx| Host {
            focus: cx.focus_handle(),
        });
        let (_, mut cx) = cx.add_window_view(move |window, cx| nya_root(host, window, cx));
        cx.simulate_resize(size(px(1024.), px(860.)));

        open_populated_properties_dialog(
            &app,
            vec![
                SftpRemoteIdentity {
                    id: 0,
                    name: "root".into(),
                },
                SftpRemoteIdentity {
                    id: 1,
                    name: "daemon".into(),
                },
                SftpRemoteIdentity {
                    id: 1000,
                    name: "ubuntu".into(),
                },
            ],
            &mut cx,
        );

        let owner_box = cx.debug_bounds("transfer.properties.owner").unwrap();
        let group_box = cx.debug_bounds("transfer.properties.group").unwrap();
        let mode_box = cx.debug_bounds("transfer.properties.mode").unwrap();
        let owner_trigger = cx
            .debug_bounds("transfer-properties-owner-picker")
            .expect("owner combobox chevron must render");
        let symbolic = cx
            .debug_bounds("transfer-properties-mode-symbolic")
            .expect("symbolic mode preview must render inside mode input");

        // All three inputs align on both edges, and the chevron sits inside the input frame.
        assert_eq!(owner_box.left(), mode_box.left());
        assert_eq!(owner_box.right(), mode_box.right());
        assert_eq!(group_box.right(), mode_box.right());
        assert!(owner_trigger.left() > owner_box.center().x);
        assert!(owner_trigger.right() <= owner_box.right());
        assert!(owner_trigger.top() >= owner_box.top());
        assert!(owner_trigger.bottom() <= owner_box.bottom());
        assert!(symbolic.right() <= mode_box.right());

        // Clicking the chevron opens the dropdown with ALL candidates visible even when
        // the field is pre-filled with "root".
        cx.simulate_click(owner_trigger.center(), Default::default());
        draw(&mut cx);
        let menu = cx
            .debug_bounds("transfer-properties-owner-menu")
            .expect("owner identity menu must open");
        assert_eq!(menu.left(), owner_box.left());
        assert!(
            cx.debug_bounds("transfer-properties-identity-owner-0")
                .is_some()
        );
        assert!(
            cx.debug_bounds("transfer-properties-identity-owner-1")
                .is_some()
        );
        assert!(
            cx.debug_bounds("transfer-properties-identity-owner-1000")
                .is_some()
        );

        // Clicking the chevron a second time must toggle it closed cleanly.
        let owner_trigger = cx.debug_bounds("transfer-properties-owner-picker").unwrap();
        cx.simulate_click(owner_trigger.center(), Default::default());
        draw(&mut cx);
        assert!(cx.debug_bounds("transfer-properties-owner-menu").is_none());

        // Re-open, filter by typing in the focused field, and select a candidate.
        let owner_trigger = cx.debug_bounds("transfer-properties-owner-picker").unwrap();
        cx.simulate_click(owner_trigger.center(), Default::default());
        draw(&mut cx);
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.apply_transfer_properties_input("owner", "ubu".into(), cx);
            });
        });
        draw(&mut cx);
        assert!(
            cx.debug_bounds("transfer-properties-identity-owner-0")
                .is_none()
        );
        let ubuntu_row = cx
            .debug_bounds("transfer-properties-identity-owner-1000")
            .expect("matching identity row must remain visible");
        cx.simulate_click(ubuntu_row.center(), Default::default());
        draw(&mut cx);

        assert!(cx.debug_bounds("transfer-properties-owner-menu").is_none());
        cx.update(|_, cx| {
            assert_eq!(
                app.read(cx)
                    .transfer
                    .properties_dialog()
                    .unwrap()
                    .owner_value,
                "ubuntu"
            );
        });
    }

    #[test]
    fn properties_dialog_and_dropdown_keep_content_clear_of_scrollbars() {
        let root = TestConfigDir::new("nyaterm-properties-scrollbar-clearance");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        cx.update(|cx| {
            init_components(cx);
            cx.set_reduce_motion(true);
        });
        let app = app_with_visible_ssh_session(&mut cx, root.path(), "ssh-props");
        app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
        let host = cx.new(|cx| Host {
            focus: cx.focus_handle(),
        });
        let (_, mut cx) = cx.add_window_view(move |window, cx| nya_root(host, window, cx));
        // Force the dialog body to overflow vertically in a short window.
        cx.simulate_resize(size(px(640.), px(420.)));

        let candidates = (0..16)
            .map(|id| SftpRemoteIdentity {
                id,
                name: format!("user-{id}"),
            })
            .collect::<Vec<_>>();
        open_populated_properties_dialog(&app, candidates, &mut cx);

        let dialog = cx.debug_bounds("dialog-0").unwrap();
        let content = cx
            .debug_bounds("transfer-properties-dialog-content")
            .unwrap();
        let owner_box = cx.debug_bounds("transfer.properties.owner").unwrap();
        let mode_box = cx.debug_bounds("transfer.properties.mode").unwrap();
        // Scrollbar thumb occupies [dialog.right() - 12px, dialog.right() - 4px].
        let scrollbar_left_edge = dialog.right() - px(12.);
        assert!(
            content.right() <= scrollbar_left_edge,
            "dialog content ({content:?}) overlapped scrollbar zone starting at {scrollbar_left_edge:?} in {dialog:?}"
        );
        assert!(owner_box.right() <= scrollbar_left_edge);
        assert!(mode_box.right() <= scrollbar_left_edge);

        // Also check the identity dropdown's own scrollbar clearance when >8 rows overflow.
        cx.simulate_resize(size(px(1024.), px(860.)));
        draw(&mut cx);
        let owner_trigger = cx.debug_bounds("transfer-properties-owner-picker").unwrap();
        cx.simulate_click(owner_trigger.center(), Default::default());
        draw(&mut cx);
        let menu = cx.debug_bounds("transfer-properties-owner-menu").unwrap();
        let row = cx
            .debug_bounds("transfer-properties-identity-owner-0")
            .unwrap();
        assert!(
            row.right() <= menu.right() - px(12.),
            "dropdown row ({row:?}) overlapped dropdown scrollbar zone in {menu:?}"
        );
    }
}
