use super::{
    format_permissions_octal, format_permissions_symbolic, parse_transfer_mode, remote_parent_path,
};
use crate::features::{NyaTermApp, shell::gpui_code_font_family};
use crate::models::TransferPropertiesField;
use crate::theme::ThemePalette;
use gpui::{AnyElement, Context, IntoElement, div, prelude::*, rgb};
use nyaterm_file_browser_gpui::transfer_view::properties::{identity, permissions};
use nyaterm_files::sftp::SftpFileType;
use nyaterm_ui::NyaInputShell;
use nyaterm_ui::visual::radius;

impl NyaTermApp {
    pub(super) fn transfer_properties_dialog_content(&self, cx: &mut Context<Self>) -> AnyElement {
        let palette = self.theme_palette();
        let Some(state) = self.transfer.properties_dialog() else {
            return div().into_any_element();
        };
        let entry = &state.entry;
        let input = |field: TransferPropertiesField| {
            let id = field.input_id();
            let control = self
                .transfer
                .properties_input(id)
                .expect("property form was mounted before rendering");
            NyaInputShell::new(id, &control).metrics(self.effective_ui_metrics())
        };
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
        let symlink = state
            .properties
            .as_ref()
            .is_some_and(|properties| properties.file_type == SftpFileType::Symlink);
        let owner_input = self.transfer_identity_picker(
            TransferPropertiesField::Owner,
            input(TransferPropertiesField::Owner),
            &state.owner_value,
            palette,
            cx,
        );
        let group_input = self.transfer_identity_picker(
            TransferPropertiesField::Group,
            input(TransferPropertiesField::Group),
            &state.group_value,
            palette,
            cx,
        );
        let symbolic_mode = format_permissions_symbolic(property_mode);
        let mode_input = input(TransferPropertiesField::Mode)
            .trailing(
                div()
                    .flex_none()
                    .px_1p5()
                    .py_0p5()
                    .rounded(radius::SMALL)
                    .bg(rgb(palette.surface_elevated))
                    .font_family(gpui_code_font_family())
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .debug_selector(|| "transfer-properties-mode-symbolic".into())
                    .child(symbolic_mode),
            )
            .into_any_element();
        let link_input = input(TransferPropertiesField::SymlinkTarget).into_any_element();
        let app = cx.weak_entity();

        use nyaterm_file_browser_gpui::transfer_view::properties::{
            PropertiesPresentation, PropertyControls, dialog_content,
        };
        let permissions =
            if state.properties.is_some() && !symlink && (!manager_properties || editable) {
                let toggle = app.clone();
                permissions::grid(palette, property_mode, move |mask, cx| {
                    let _ =
                        toggle.update(cx, |app, cx| app.toggle_transfer_permission_bit(mask, cx));
                })
                .into_any_element()
            } else {
                div().into_any_element()
            };
        dialog_content(
            palette,
            PropertiesPresentation {
                entry: &state.entry,
                symlink_target_value: &state.symlink_target_value,
                recursive: state.recursive,
                saving: state.saving,
                error: state.error.as_deref(),
                properties: state.properties.as_ref(),
                location,
                editable,
                manager_properties,
                symlink,
            },
            PropertyControls {
                owner_input,
                group_input,
                mode_input,
                link_input,
                permissions,
            },
            move |_, _, cx| {
                let _ = app.update(cx, |app, cx| {
                    app.transfer.toggle_properties_recursive();
                    cx.notify();
                });
            },
        )
    }

    fn transfer_identity_picker(
        &self,
        field: TransferPropertiesField,
        input: NyaInputShell,
        value: &str,
        palette: ThemePalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(state) = self.transfer.properties_dialog() else {
            return input.into_any_element();
        };
        let (kind, open, filtering, loading, candidates) = match field {
            TransferPropertiesField::Owner => (
                identity::Field::Owner,
                state.owner_picker_open,
                state.owner_picker_filtering,
                state.owner_catalog_loading,
                &state.owner_candidates,
            ),
            TransferPropertiesField::Group => (
                identity::Field::Group,
                state.group_picker_open,
                state.group_picker_filtering,
                state.group_catalog_loading,
                &state.group_candidates,
            ),
            _ => return input.into_any_element(),
        };
        let saving = state.saving;

        let toggle = cx.weak_entity();
        let owner = cx.weak_entity();
        identity::Picker {
            field: kind,
            open,
            filtering,
            loading,
            saving,
            value,
            candidates,
        }
        .render(
            input,
            palette,
            self.effective_ui_metrics().menu_row_height(),
            move |window, cx| {
                let _ = toggle.update(cx, |app, cx| {
                    app.toggle_transfer_properties_identity_picker(field, window, cx)
                });
            },
            move |action, cx| {
                let _ = owner.update(cx, |app, cx| match action {
                    identity::Action::Select(value) => {
                        app.select_transfer_properties_identity(field, value, cx)
                    }
                    identity::Action::Dismiss => {
                        if app.transfer.set_properties_picker_open(field, false) {
                            cx.notify();
                        }
                    }
                });
            },
        )
    }

    fn toggle_transfer_permission_bit(&mut self, bit: u32, cx: &mut Context<Self>) {
        if let Some(state) = self.transfer.properties_dialog() {
            let current = parse_transfer_mode(&state.mode_value)
                .or(state.entry.permissions)
                .unwrap_or(0o644);
            self.transfer
                .set_properties_mode_value(format_permissions_octal(current ^ bit));
        }
        self.sync_transfer_properties_inputs(cx);
        cx.notify();
    }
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
            selected_uid: None,
            selected_gid: None,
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
                app.transfer
                    .open_properties_dialog(sample_properties_state("ssh-props", owner_candidates));
                app.open_transfer_properties_component_dialog(window, cx);
            });
        });
        draw(cx);
    }

    #[test]
    fn reopening_the_same_path_rejects_the_original_load_save_and_failure() {
        use nyaterm_ui::NyaDialogWindowExt as _;

        let root = TestConfigDir::new("nyaterm-properties-reopen");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        cx.update(init_components);
        let app = app_with_visible_ssh_session(&mut cx, root.path(), "ssh-props");
        app.update(&mut cx, |app, cx| app.sync_component_theme(cx));
        let host = cx.new(|cx| Host {
            focus: cx.focus_handle(),
        });
        let (_, mut cx) = cx.add_window_view(move |window, cx| nya_root(host, window, cx));
        open_populated_properties_dialog(&app, Vec::new(), &mut cx);
        let previous = cx.update(|window, cx| {
            let previous = app.update(cx, |app, _| {
                app.transfer.track_properties_job("original");
                app.transfer
                    .properties_input("transfer.properties.mode")
                    .unwrap()
            });
            window.close_nya_dialog(cx);
            previous
        });
        draw(&mut cx);
        open_populated_properties_dialog(&app, Vec::new(), &mut cx);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let transfer = &mut app.transfer;
                let session = Some("ssh-props");
                let mut loaded = sample_properties_state("ssh-props", Vec::new())
                    .properties
                    .unwrap();
                let path = loaded.path.clone();
                loaded.owner = "fresh".into();
                assert_ne!(
                    previous,
                    transfer
                        .properties_input("transfer.properties.mode")
                        .unwrap()
                );
                transfer.track_properties_job("replacement");
                assert!(!transfer.complete_properties_load(
                    "original",
                    session,
                    &path,
                    loaded.clone()
                ));
                assert!(!transfer.fail_properties_operation(
                    "original",
                    session,
                    &path,
                    "late".into()
                ));
                assert!(!transfer.complete_properties_update("original", session, &path));
                assert!(
                    transfer
                        .sidebar_properties_handle()
                        .unwrap()
                        .is_top(window, cx)
                );
                let current = transfer.properties_dialog().unwrap();
                assert!(current.error.is_none());
                assert_eq!(current.owner_value, "root");
                assert!(transfer.complete_properties_load(
                    "replacement",
                    session,
                    &path,
                    loaded.clone()
                ));
                assert_eq!(transfer.properties_dialog().unwrap().owner_value, "fresh");
                assert!(!transfer.complete_properties_load("replacement", session, &path, loaded));
            })
        });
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
            let input = app
                .read(cx)
                .transfer
                .properties_input("transfer.properties.owner")
                .unwrap();
            input.update(cx, |_, cx| {
                cx.emit(nyaterm_ui::NyaInputEvent::Changed("ubu".into()))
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

        let original = cx.read(|cx| {
            app.read(cx)
                .transfer
                .properties_input("transfer.properties.mode")
                .unwrap()
        });
        draw(&mut cx);
        cx.read(|cx| {
            assert_eq!(
                original,
                app.read(cx)
                    .transfer
                    .properties_input("transfer.properties.mode")
                    .unwrap()
            )
        });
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
