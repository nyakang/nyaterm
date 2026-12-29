use super::super::super::list::{
    EditorCalloutTone, editor_callout, editor_row_list, editor_section_group, editor_stepper_field,
    editor_toggle_row, required,
};
use super::{ConnectionEditorSectionContext, editor_field};
use crate::features::NyaTermApp;
use crate::features::android::labels::device_status_label;
use crate::models::{ConnectionEditorField, ConnectionEditorSection};
use gpui::{Context, div, prelude::*, px, rgb, rgba};
use rust_i18n::t;

pub(super) fn section(
    app: &mut NyaTermApp,
    section: ConnectionEditorSectionContext<'_>,
    snapshot: nyaterm_android::devices::DeviceSnapshot,
    cx: &mut Context<NyaTermApp>,
) -> gpui::Div {
    let ConnectionEditorSectionContext {
        palette,
        editor,
        fields,
        narrow,
        ..
    } = section;
    if editor.section == ConnectionEditorSection::AndroidScreen && editor.android_mtp {
        return div().child(editor_callout(
            palette,
            EditorCalloutTone::Info,
            t!("android.mtpFilesOnly"),
        ));
    }
    if editor.section == ConnectionEditorSection::AndroidScreen {
        let (quality, orientation) = app.android_screen_select_controls(
            "connection-editor-android",
            Some(editor.android_screen),
            editor.android_screen,
            cx,
        );
        let screen_group = editor_section_group(
            palette,
            Some(t!("android.screenSettings").into()),
            None,
            None,
            div()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .grid()
                        .grid_cols(if narrow { 1 } else { 2 })
                        .gap_3()
                        .child(quality)
                        .child(orientation),
                )
                .child(
                    div()
                        .pt_1()
                        .border_t_1()
                        .border_color(rgba(palette.divider_border_rgba()))
                        .child(editor_toggle_row(
                            palette,
                            "android-power-on",
                            t!("android.powerOn"),
                            None,
                            None,
                            editor.android_screen.power_on,
                            true,
                            cx.listener({
                                let settings = editor.android_screen;
                                move |app, value: &bool, _, cx| {
                                    let mut settings = settings;
                                    settings.power_on = *value;
                                    app.connection_state.set_android_screen_settings(settings);
                                    cx.notify();
                                }
                            }),
                        )),
                ),
        );
        let bitrate_group = editor_section_group(
            palette,
            Some(t!("dialog.sectionResolutionBitrate").into()),
            None,
            None,
            div()
                .grid()
                .grid_cols(if narrow { 1 } else { 3 })
                .gap_3()
                .child(editor_stepper_field(
                    palette,
                    t!("android.maxSize"),
                    ConnectionEditorField::AndroidMaxSize,
                    fields,
                    cx,
                ))
                .child(editor_stepper_field(
                    palette,
                    t!("android.maxFps"),
                    ConnectionEditorField::AndroidFps,
                    fields,
                    cx,
                ))
                .child(editor_stepper_field(
                    palette,
                    t!("android.bitRate"),
                    ConnectionEditorField::AndroidBitRate,
                    fields,
                    cx,
                )),
        );
        return div()
            .flex()
            .flex_col()
            .gap_4()
            .child(screen_group)
            .child(bitrate_group);
    }
    if editor.section != ConnectionEditorSection::Basic {
        return div();
    }
    let mtp = editor.android_mtp;
    let mtp_row = editor_toggle_row(
        palette,
        "android-mtp",
        t!("android.mtpMode"),
        None,
        None,
        mtp,
        true,
        cx.listener(move |app, _, _, cx| {
            app.connection_state.set_android_editor_mtp(!mtp);
            app.connection_state.sync_editor_fields_from_draft(cx);
            app.sync_android_discovery();
            if !mtp {
                app.discover_mtp_devices(cx);
            } else {
                app.prepare_android_tracker(cx);
            }
            cx.notify();
        }),
    );
    if mtp {
        let mut device_list = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("android.mtpInstructions")),
            )
            .child(crate::widgets::small_button(
                palette,
                "mtp-refresh",
                t!("android.mtpRefresh"),
                cx.listener(|app, _, _, cx| app.discover_mtp_devices(cx)),
            ));
        if app.android.mtp.loading {
            device_list = device_list.child(
                div()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("android.mtpDiscovering")),
            );
        }
        if let Some(error) = app.android.mtp.error.clone() {
            device_list = device_list.child(editor_callout(
                palette,
                EditorCalloutTone::Warning,
                error,
            ));
        }
        for (index, device) in app.android.mtp.devices.clone().into_iter().enumerate() {
            let id = device.id;
            let selected = editor.host == id;
            let label = if selected {
                format!("✓ {}", device.name)
            } else {
                device.name
            };
            device_list = device_list.child(crate::widgets::small_button(
                palette,
                format!("mtp-device-{index}"),
                label,
                cx.listener(move |app, _, _, cx| {
                    app.apply_connection_editor_field_text(
                        ConnectionEditorField::Host,
                        id.clone(),
                        cx,
                    );
                    app.connection_state.sync_editor_fields_from_draft(cx);
                    cx.notify();
                }),
            ));
        }
        if app.android.mtp.devices.is_empty() && !app.android.mtp.loading {
            device_list = device_list.child(
                div()
                    .text_xs()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("android.mtpNoDevices")),
            );
        }
        return div()
            .flex()
            .flex_col()
            .gap_4()
            .child(editor_section_group(
                palette,
                Some(t!("dialog.sectionDeviceMode").into()),
                None,
                None,
                editor_row_list(palette).child(mtp_row),
            ))
            .child(editor_section_group(palette, None, None, None, device_list));
    }
    let editor_usb = editor.android_usb;
    // An empty list while adb is still starting is not "no devices".
    let discovering = app.android.devices_are_starting();
    let discovery_error = snapshot.error.clone();
    let mode_rows = editor_row_list(palette)
        .child(mtp_row)
        .child(editor_toggle_row(
            palette,
            "android-usb",
            t!("android.usbDevice"),
            None,
            None,
            editor_usb,
            true,
            cx.listener(move |app, _, _, cx| {
                app.connection_state.set_android_editor_usb(!editor_usb);
                app.connection_state.sync_editor_fields_from_draft(cx);
                cx.notify();
            }),
        ));
    let mut content = div()
        .flex()
        .flex_col()
        .gap_3()
        .child(editor_section_group(
            palette,
            Some(t!("dialog.sectionDeviceMode").into()),
            None,
            None,
            mode_rows,
        ))
        .child(
            div()
                .flex()
                .when(narrow, |this| this.flex_col())
                .gap_3()
                .child(div().min_w_0().flex_1().child(editor_field(
                    palette,
                    required(if editor_usb {
                        t!("android.deviceSerial")
                    } else {
                        t!("dialog.host")
                    }),
                    ConnectionEditorField::Host,
                    fields,
                    cx,
                )))
                .when(!editor_usb, |this| {
                    this.child(
                        div()
                            .when(!narrow, |this| this.w(px(150.)).flex_none())
                            .when(narrow, |this| this.w_full())
                            .child(editor_stepper_field(
                                palette,
                                required(t!("dialog.port")),
                                ConnectionEditorField::Port,
                                fields,
                                cx,
                            )),
                    )
                }),
        );
    content = content.child(crate::widgets::small_button(
        palette,
        "adb-refresh",
        t!("android.mtpRefresh"),
        cx.listener(|app, _, _, cx| app.prepare_android_tracker(cx)),
    ));
    for device in snapshot.devices {
        let serial = device.serial.clone();
        let label = format!(
            "{} · {}",
            device.model.as_deref().unwrap_or(&device.serial),
            device_status_label(device.status)
        );
        content = content.child(crate::widgets::small_button(
            palette,
            format!("android-device-{}", device.serial),
            label,
            cx.listener(move |app, _, _, cx| {
                if let Some((host, port)) = serial.rsplit_once(':')
                    && port.parse::<u16>().is_ok()
                {
                    app.connection_state.set_android_editor_usb(false);
                    app.apply_connection_editor_field_text(
                        ConnectionEditorField::Host,
                        host.trim_matches(['[', ']']).into(),
                        cx,
                    );
                    app.apply_connection_editor_field_text(
                        ConnectionEditorField::Port,
                        port.into(),
                        cx,
                    );
                } else {
                    app.connection_state.set_android_editor_usb(true);
                    app.apply_connection_editor_field_text(
                        ConnectionEditorField::Host,
                        serial.clone(),
                        cx,
                    );
                }
                app.connection_state.sync_editor_fields_from_draft(cx);
                cx.notify();
            }),
        ));
    }
    if let Some(error) = discovery_error {
        content = content.child(
            div()
                .text_xs()
                .text_color(rgb(palette.text_muted))
                .child(error),
        );
    }
    if discovering {
        content = content.child(
            div()
                .text_xs()
                .text_color(rgb(palette.text_muted))
                .child(t!("android.discoveringDevices")),
        );
    }
    content
        .child(editor_field(
            palette,
            t!("android.directory"),
            ConnectionEditorField::WorkingDir,
            fields,
            cx,
        ))
        .child(
            div()
                .text_xs()
                .text_color(rgb(palette.text_muted))
                .child(t!("android.authorizationHint")),
        )
}
