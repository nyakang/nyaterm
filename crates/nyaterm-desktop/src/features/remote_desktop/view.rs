use nyaterm_i18n::t;

use std::borrow::Cow;

use gpui::{
    Bounds, ClipboardItem, Context, CursorStyle, FontWeight, HoverListenerMode, IntoElement,
    KeyDownEvent, KeyUpEvent, ModifiersChangedEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, NavigationDirection, Pixels, Point, ScrollDelta, ScrollEvent, SharedString, Size,
    canvas, div, prelude::*, px, rgb,
};
use nyaterm_remote_desktop::{
    CertificatePromptReason, CursorShape, DisplayScaleMode, DisplayTransform, LogicalPoint,
    LogicalRect, LogicalSize, RdpCertificateResponse, RdpPointerButton, RemoteDesktopViewState,
    VncScaleMode,
};
use nyaterm_ui::NyaSelectableText;

use crate::features::NyaTermApp;
use crate::widgets::small_button;

use super::runtime::errors::rdp_error_standard_security_selected;
use super::runtime::lifecycle::RemoteDesktopRecovery;
use super::runtime::{
    format_remote_desktop_error, rdp_error_is_logon_failure, rdp_error_requires_nla,
};
use super::state::RdpCertificatePrompt;
use super::{REMOTE_DESKTOP_KEY_CONTEXT, RemoteDesktopShiftTab, RemoteDesktopTab};
use nyaterm_ui::chat::NyaDisclosure;

#[cfg(test)]
mod keyboard_tests;

impl NyaTermApp {
    pub(in crate::features) fn remote_desktop_view(
        &mut self,
        session_id: String,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let app = cx.weak_entity();
        self.remote_desktop
            .surfaces
            .entry(session_id.clone())
            .or_insert_with(|| {
                cx.new(|cx| super::surface::RemoteDesktopSurface::new(app, session_id, cx))
            })
            .clone()
            .into_any_element()
    }

    pub(super) fn remote_desktop_view_content(
        &mut self,
        session_id: String,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        self.remote_desktop_view_content_with_local_overlay(session_id, None, cx)
    }

    pub(super) fn remote_desktop_view_content_with_local_overlay(
        &mut self,
        session_id: String,
        local_overlay: Option<Bounds<Pixels>>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let palette = self.theme_palette();
        let temporary_spice = self.session.metadata(&session_id).is_some_and(|metadata| matches!(
            &metadata.launch_config, crate::models::SessionLaunchConfig::Spice(config)
                if config.session.credential_lifetime == nyaterm_remote_desktop::spice::protocol::SpiceCredentialLifetime::Temporary
        ));
        let Some(session) = self.remote_desktop.sessions.get(&session_id) else {
            return self
                .rdp_status_view(
                    "Remote Desktop",
                    "The remote desktop runtime is no longer available for this tab.",
                )
                .into_any_element();
        };
        if let Some((request, previous)) = session.vnc_key_request.clone() {
            let reject = request.clone();
            let once = request.clone();
            let remember = request.clone();
            let changed = previous.is_some();
            let detail = format!(
                "{}:{}\nRSA {} bits\n{}\n{}",
                request.host,
                request.port,
                request.key_bits,
                request.sha256_fingerprint,
                previous
                    .map(|key| format!("{}: {key}", t!("remoteDesktop.previousFingerprint")))
                    .unwrap_or_default()
            );
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .px_6()
                .bg(rgb(palette.surface))
                .child(div().text_color(rgb(palette.warning)).child(if changed {
                    t!("remoteDesktop.certificateChangedWarning")
                } else {
                    t!("remoteDesktop.vncServerKeyVerify")
                }))
                .child(
                    div()
                        .max_w(px(620.))
                        .text_color(rgb(palette.text_dimmed))
                        .child(detail),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(small_button(
                            palette,
                            format!("vnc-key-reject-{session_id}"),
                            t!("remoteDesktop.reject"),
                            cx.listener(move |this, _, _, cx| {
                                this.resolve_vnc_key_request(&reject, false, false, cx)
                            }),
                        ))
                        .when(!changed, |row| {
                            row.child(small_button(
                                palette,
                                format!("vnc-key-once-{session_id}"),
                                t!("remoteDesktop.trustOnce"),
                                cx.listener(move |this, _, _, cx| {
                                    this.resolve_vnc_key_request(&once, true, false, cx)
                                }),
                            ))
                        })
                        .child(small_button(
                            palette,
                            format!("vnc-key-remember-{session_id}"),
                            t!("remoteDesktop.vncTrustAndRemember"),
                            cx.listener(move |this, _, _, cx| {
                                this.resolve_vnc_key_request(&remember, true, true, cx)
                            }),
                        )),
                )
                .into_any_element();
        }
        if let Some(request) = session.certificate_request.clone() {
            return self
                .rdp_certificate_view(session_id, request, cx)
                .into_any_element();
        }
        if let Some(error) = session.error.clone()
            && matches!(session.state, RemoteDesktopViewState::Failed)
        {
            let builtin_id = session_id.clone();
            let metadata = self.session.metadata(&session_id);
            let native_backend = metadata.is_some_and(|metadata| {
                matches!(&metadata.launch_config, crate::models::SessionLaunchConfig::Rdp(config)
                    if config.session.backend == nyaterm_remote_desktop::RdpBackend::Windows)
            });
            let source_connection_id =
                metadata.and_then(|metadata| metadata.source_connection_id.clone());
            let rdp = metadata.is_some_and(|metadata| {
                matches!(
                    metadata.launch_config,
                    crate::models::SessionLaunchConfig::Rdp(_)
                )
            });
            let auth_disabled =
                rdp && !native_backend && self.rdp_session_auth_disabled(&session_id);
            let nla_required = rdp && rdp_error_requires_nla(&error.message);
            let logon_failed = rdp && rdp_error_is_logon_failure(&error.message);
            let no_auth_nla = nla_required && auth_disabled && !native_backend;
            let offer_native_backend = !native_backend
                && rdp
                && (no_auth_nla || rdp_error_standard_security_selected(&error.message));
            let edit_auth = auth_disabled && (nla_required || logon_failed) && !native_backend;
            let reenter_password = logon_failed && !auth_disabled && !native_backend;
            let details_open = session.error_details_open;
            let details_id = session_id.clone();
            let (summary, technical_detail) =
                format_remote_desktop_error(&error, auth_disabled, native_backend);
            // Copy both the actionable guidance and the raw protocol reason in one
            // click. Users repeatedly asked for a copyable error (#1451); the
            // selectable technical detail alone was too hidden to discover.
            let copy_text = format!("{summary}\n\n{technical_detail}");
            let retry_id = session_id.clone();
            let close_id = session_id.clone();
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .bg(rgb(0x000000))
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_BODY_REMS)
                        .font_weight(FontWeight(600.))
                        .text_color(rgb(palette.danger))
                        .child(t!("remoteDesktop.connectionFailed")),
                )
                .child(
                    div()
                        .max_w(px(520.))
                        .px_6()
                        .text_center()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_dimmed))
                        .child(summary),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_1()
                        .child(
                            NyaDisclosure::new(
                                format!("rdp-error-details-{session_id}"),
                                t!("remoteDesktop.rdpTechnicalDetails"),
                                details_open,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Some(session) =
                                        this.remote_desktop.sessions.get_mut(&details_id)
                                    {
                                        session.error_details_open = !session.error_details_open;
                                    }
                                    cx.notify();
                                },
                            )),
                        )
                        .when(details_open, |details| {
                            details.child(
                                div()
                                    .max_w(px(520.))
                                    .px_6()
                                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                                    .text_color(rgb(palette.text_dimmed))
                                    // Selectable, because the protocol reason is exactly what
                                    // gets pasted into a bug report; the window root turns
                                    // Ctrl+C into a copy of the selection when there is none.
                                    .child(NyaSelectableText::new(
                                        format!("rdp-error-{session_id}"),
                                        technical_detail,
                                    )),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        // One-click copy of the guidance plus the raw protocol reason,
                        // so users can paste a complete bug report without expanding
                        // and selecting the technical detail manually (#1451).
                        .child(
                            div()
                                .debug_selector(|| format!("rdp-copy-error-{session_id}"))
                                .child(small_button(
                                    palette,
                                    format!("rdp-copy-error-{session_id}"),
                                    t!("remoteDesktop.rdpCopyError"),
                                    cx.listener(move |_, _, _, cx| {
                                        cx.write_clipboard(
                                            gpui::ClipboardKind::Standard,
                                            ClipboardItem::new_string(copy_text.clone()),
                                        );
                                        cx.notify();
                                    }),
                                )),
                        )
                        // A no-auth session cannot satisfy a server that demands NLA;
                        // retrying just replays the same rejected negotiation.
                        .when(!edit_auth, |row| {
                            row.child(
                                div()
                                    .debug_selector(|| format!("rdp-retry-{session_id}"))
                                    .child(small_button(
                                        palette,
                                        format!("rdp-retry-{session_id}"),
                                        if temporary_spice {
                                            t!("spice.openFile")
                                        } else if reenter_password {
                                            t!("remoteDesktop.rdpReenterPassword")
                                        } else {
                                            t!("remoteDesktop.retry")
                                        },
                                        cx.listener(move |this, _, _, cx| {
                                            if temporary_spice {
                                                this.prompt_spice_connection_file(cx);
                                            } else {
                                                this.recover_remote_desktop(
                                                    &retry_id,
                                                    if reenter_password {
                                                        RemoteDesktopRecovery::RdpPassword
                                                    } else {
                                                        RemoteDesktopRecovery::Retry
                                                    },
                                                    cx,
                                                );
                                            }
                                            cx.notify();
                                        }),
                                    )),
                            )
                        })
                        .when(edit_auth && source_connection_id.is_some(), |row| {
                            let connection_id =
                                source_connection_id.clone().expect("checked above");
                            row.child(small_button(
                                palette,
                                format!("rdp-edit-{session_id}"),
                                t!("remoteDesktop.rdpSwitchToPasswordAuth"),
                                cx.listener(move |this, _, window, cx| {
                                    this.open_connection_editor(
                                        Some(connection_id.clone()),
                                        None,
                                        false,
                                        window,
                                        cx,
                                    );
                                    cx.notify();
                                }),
                            ))
                        })
                        .when(offer_native_backend && cfg!(windows), |row| {
                            let native_id = session_id.clone();
                            row.child(
                                div()
                                    .debug_selector(|| format!("rdp-native-{session_id}"))
                                    .child(small_button(
                                        palette,
                                        format!("rdp-native-{session_id}"),
                                        t!("remoteDesktop.rdpSwitchToNativeBackend"),
                                        cx.listener(move |this, _, _, cx| {
                                            this.recover_remote_desktop(
                                                &native_id,
                                                RemoteDesktopRecovery::RdpBackend(
                                                    nyaterm_remote_desktop::RdpBackend::Windows,
                                                ),
                                                cx,
                                            );
                                            cx.notify();
                                        }),
                                    )),
                            )
                        })
                        .when(native_backend, |row| {
                            row.child(
                                div()
                                    .debug_selector(|| format!("rdp-builtin-{session_id}"))
                                    .child(small_button(
                                        palette,
                                        format!("rdp-builtin-{session_id}"),
                                        t!("remoteDesktop.rdpSwitchToBuiltinBackend"),
                                        cx.listener(move |this, _, _, cx| {
                                            this.recover_remote_desktop(
                                                &builtin_id,
                                                RemoteDesktopRecovery::RdpBackend(
                                                    nyaterm_remote_desktop::RdpBackend::Builtin,
                                                ),
                                                cx,
                                            );
                                            cx.notify();
                                        }),
                                    )),
                            )
                        })
                        .child(
                            div()
                                .debug_selector(|| format!("rdp-close-{session_id}"))
                                .child(small_button(
                                    palette,
                                    format!("rdp-close-{session_id}"),
                                    t!("remoteDesktop.close"),
                                    cx.listener(move |this, _, _, cx| {
                                        this.close_session(close_id.clone(), cx);
                                    }),
                                )),
                        ),
                )
                .into_any_element();
        }
        if matches!(session.state, RemoteDesktopViewState::Disconnected) {
            let retry_id = session_id.clone();
            let close_id = session_id.clone();
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .bg(rgb(0x000000))
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_BODY_REMS)
                        .font_weight(FontWeight(600.))
                        .text_color(rgb(palette.text))
                        .child(t!("remoteDesktop.disconnected")),
                )
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(small_button(
                            palette,
                            format!("rdp-disconnected-retry-{session_id}"),
                            if temporary_spice {
                                t!("spice.openFile")
                            } else {
                                t!("remoteDesktop.retry")
                            },
                            cx.listener(move |this, _, _, cx| {
                                if temporary_spice {
                                    this.prompt_spice_connection_file(cx);
                                } else {
                                    this.retry_rdp_runtime(&retry_id, cx);
                                }
                                cx.notify();
                            }),
                        ))
                        .child(small_button(
                            palette,
                            format!("rdp-disconnected-close-{session_id}"),
                            t!("remoteDesktop.close"),
                            cx.listener(move |this, _, _, cx| {
                                this.close_session(close_id.clone(), cx);
                            }),
                        )),
                )
                .into_any_element();
        }
        // The failure and disconnected views above use the same retry/close
        // actions for both runtimes; only a session that is still connecting or
        // connected belongs to the native popup.
        #[cfg(windows)]
        if session.native_rdp_config.is_some() || session.native_rdp.is_some() {
            return self.native_rdp_view(session_id, cx);
        }
        let (Some(framebuffer), Some(texture)) = (session.framebuffer.as_ref(), session.texture)
        else {
            let detail = match session.state {
                RemoteDesktopViewState::Connecting => t!("remoteDesktop.connecting"),
                RemoteDesktopViewState::Disconnecting => {
                    Cow::Borrowed("Disconnecting Remote Desktop session…")
                }
                RemoteDesktopViewState::Disconnected => {
                    Cow::Borrowed("Remote Desktop session is disconnected.")
                }
                _ => t!("remoteDesktop.waitingFrame"),
            };
            return rdp_viewport_probe(
                session_id,
                self.rdp_status_view("Remote Desktop", detail),
                cx.entity(),
            )
            .into_any_element();
        };
        let remote_size = (framebuffer.width(), framebuffer.height());
        let scale_mode = self
            .session
            .metadata(&session_id)
            .and_then(|metadata| match &metadata.launch_config {
                crate::models::SessionLaunchConfig::Spice(config) => {
                    Some(if config.session.settings.fit_window {
                        VncScaleMode::Fit
                    } else {
                        VncScaleMode::Actual
                    })
                }
                crate::models::SessionLaunchConfig::Vnc(config) => Some(config.display.scale_mode),
                _ => None,
            })
            .unwrap_or(VncScaleMode::Fit);
        let cursor_shape = session.cursor_shape.clone();
        let cursor_position = session.cursor_position;
        let cursor_visible = session.cursor_visible;
        let cursor_texture = session.cursor_texture;
        let app = cx.entity();
        let surface_focus = self.remote_desktop.focus().clone();
        let is_vnc = self.session.metadata(&session_id).is_some_and(|metadata| {
            matches!(
                metadata.launch_config,
                crate::models::SessionLaunchConfig::Vnc(_)
            )
        });
        let input = is_vnc.then(|| {
            self.remote_desktop
                .inputs
                .entry(session_id.clone())
                .or_insert_with(|| {
                    cx.new(|_| {
                        super::input::RemoteDesktopInput::new(
                            app.downgrade(),
                            session_id.clone(),
                            surface_focus.clone(),
                        )
                    })
                })
                .clone()
        });
        let input_up = input.clone();

        let relative_mouse_released = self
            .remote_desktop
            .sessions
            .get(&session_id)
            .and_then(|session| session.spice.as_ref())
            .is_some_and(|spice| {
                spice.capabilities.mouse_mode
                    == nyaterm_remote_desktop::spice::protocol::SpiceMouseMode::Relative
            })
            && !self.spice_pointer_owned(&session_id);
        let hide_native_cursor = !relative_mouse_released
            && remote_cursor_hides_native(cursor_visible, cursor_shape.as_ref());
        let remote_cursor_texture_visible = cursor_visible
            && cursor_texture.is_some()
            && cursor_shape.as_ref().is_some_and(|shape| {
                shape.width > 0 && shape.height > 0 && !shape.pixels.is_empty()
            });
        let viewport_session_id = session_id.clone();
        let canvas =
            canvas(
                move |bounds, window, cx| {
                    let app = app.clone();
                    let session_id = viewport_session_id.clone();
                    let scale_factor = window.scale_factor();
                    window.defer(cx, move |_, cx| {
                        app.update(cx, |this, cx| {
                            this.update_rdp_viewport(&session_id, bounds, scale_factor, cx);
                        });
                    });
                    remote_desktop_image_bounds(bounds, remote_size.0, remote_size.1, scale_mode)
                },
                move |_bounds, image_bounds, window, _cx| {
                    let _ = window.paint_dynamic_texture(image_bounds, texture);
                    if let (Some(cursor), Some(cursor_texture)) = (&cursor_shape, cursor_texture)
                        && cursor_visible
                        && remote_size.0 > 0
                        && remote_size.1 > 0
                    {
                        let scale_x = f32::from(image_bounds.size.width) / remote_size.0 as f32;
                        let scale_y = f32::from(image_bounds.size.height) / remote_size.1 as f32;
                        let cursor_bounds = Bounds::new(
                            Point::new(
                                image_bounds.origin.x
                                    + px((cursor_position.x as f32 - cursor.hotspot.x as f32)
                                        * scale_x),
                                image_bounds.origin.y
                                    + px((cursor_position.y as f32 - cursor.hotspot.y as f32)
                                        * scale_y),
                            ),
                            Size::new(
                                px(cursor.width as f32 * scale_x),
                                px(cursor.height as f32 * scale_y),
                            ),
                        );
                        let _ = window.paint_dynamic_texture(cursor_bounds, cursor_texture);
                    }
                },
            )
            .size_full();

        let move_id = session_id.clone();
        let left_down_id = session_id.clone();
        let right_down_id = session_id.clone();
        let middle_down_id = session_id.clone();
        let left_up_id = session_id.clone();
        let right_up_id = session_id.clone();
        let middle_up_id = session_id.clone();
        let left_up_out_id = session_id.clone();
        let right_up_out_id = session_id.clone();
        let middle_up_out_id = session_id.clone();
        let back_down_id = session_id.clone();
        let forward_down_id = session_id.clone();
        let back_up_id = session_id.clone();
        let forward_up_id = session_id.clone();
        let scroll_id = session_id.clone();
        let key_down_id = session_id.clone();
        let tab_id = session_id.clone();
        let shift_tab_id = session_id.clone();
        let key_up_id = session_id.clone();
        let modifiers_id = session_id.clone();
        let hover_id = session_id.clone();
        let focus = surface_focus;
        let release_keyboard_on_exit = self.session.metadata(&session_id).is_some_and(|metadata| {
            matches!(
                metadata.launch_config,
                crate::models::SessionLaunchConfig::Rdp(_)
                    | crate::models::SessionLaunchConfig::Spice(_)
            )
        });
        let spice_toolbar = self.spice_toolbar(&session_id, cx);
        let surface = div()
            .id(format!("rdp-surface-{session_id}"))
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(rgb(0x000000))
            .cursor(if hide_native_cursor {
                CursorStyle::Hidden
            } else {
                CursorStyle::Arrow
            })
            .track_focus(&focus)
            .key_context(REMOTE_DESKTOP_KEY_CONTEXT)
            .on_action(cx.listener(move |this, _: &RemoteDesktopTab, window, cx| {
                this.handle_remote_desktop_tab(&tab_id, false, window, cx);
            }))
            .on_action(
                cx.listener(move |this, _: &RemoteDesktopShiftTab, window, cx| {
                    this.handle_remote_desktop_tab(&shift_tab_id, true, window, cx);
                }),
            )
            .hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            .on_hover(cx.listener(move |this, hovered: &bool, window, _cx| {
                if release_keyboard_on_exit
                    && !hovered
                    && !this.spice_pointer_owned(&hover_id)
                    && this.remote_desktop.focus.is_focused(window)
                {
                    super::keyboard_capture::set_keyboard_capture(
                        this.remote_desktop.manager.clone(),
                        this.remote_desktop.vnc_manager.clone(),
                        this.remote_desktop.spice_manager.clone(),
                        None,
                    );
                    this.release_remote_keys(&hover_id);
                    // Leaving the viewport releases system shortcut capture;
                    // keep the existing pressed-key cleanup without blurring
                    // ordinary keyboard focus. The hook may release all inputs.
                }
            }))
            .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if this.release_spice_pointer_shortcut(&event.keystroke, window, cx) {
                    return;
                }
                this.handle_remote_desktop_key_down(&key_down_id, event, cx);
            }))
            .on_modifiers_changed(
                cx.listener(move |this, event: &ModifiersChangedEvent, _, cx| {
                    if this.send_remote_modifier_state(
                        &modifiers_id,
                        event.modifiers,
                        Some(event.capslock.on),
                    ) {
                        cx.stop_propagation();
                    }
                }),
            )
            .on_key_up(cx.listener(move |this, event: &KeyUpEvent, _, cx| {
                if input_up.as_ref().is_some_and(|input| {
                    input.update(cx, |input, _| input.consumes_key_up(&event.keystroke.key))
                }) {
                    return;
                }

                if this.send_rdp_key_up(&key_up_id, &event.keystroke.key) {
                    cx.stop_propagation();
                }
            }))
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                if this.send_rdp_pointer(&move_id, event.position, None, false, cx) {
                    cx.stop_propagation();

                    if remote_cursor_texture_visible {
                        this.request_remote_cursor_repaint(&move_id, cx);
                    }
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    window.focus(this.remote_desktop.focus(), cx);
                    this.activate_workspace_pane(left_down_id.clone(), cx);
                    this.capture_spice_pointer(&left_down_id, window, cx);
                    this.send_rdp_pointer(
                        &left_down_id,
                        event.position,
                        Some(RdpPointerButton::Left),
                        true,
                        cx,
                    );
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    window.focus(this.remote_desktop.focus(), cx);
                    this.activate_workspace_pane(right_down_id.clone(), cx);
                    this.capture_spice_pointer(&right_down_id, window, cx);
                    this.send_rdp_pointer(
                        &right_down_id,
                        event.position,
                        Some(RdpPointerButton::Right),
                        true,
                        cx,
                    );
                    cx.stop_propagation();
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    window.focus(this.remote_desktop.focus(), cx);
                    this.activate_workspace_pane(middle_down_id.clone(), cx);
                    this.capture_spice_pointer(&middle_down_id, window, cx);
                    this.send_rdp_pointer(
                        &middle_down_id,
                        event.position,
                        Some(RdpPointerButton::Middle),
                        true,
                        cx,
                    );
                    cx.stop_propagation();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseUpEvent, _, cx| {
                    this.send_rdp_pointer(
                        &left_up_id,
                        event.position,
                        Some(RdpPointerButton::Left),
                        false,
                        cx,
                    );
                    cx.stop_propagation();
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseUpEvent, _, cx| {
                    this.send_rdp_pointer(
                        &right_up_id,
                        event.position,
                        Some(RdpPointerButton::Right),
                        false,
                        cx,
                    );
                    cx.stop_propagation();
                }),
            )
            .on_mouse_up(
                MouseButton::Middle,
                cx.listener(move |this, event: &MouseUpEvent, _, cx| {
                    this.send_rdp_pointer(
                        &middle_up_id,
                        event.position,
                        Some(RdpPointerButton::Middle),
                        false,
                        cx,
                    );
                    cx.stop_propagation();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseUpEvent, _, cx| {
                    // Outside-release handlers run in capture, before overlay
                    // buttons. The fullscreen owner releases held inputs when
                    // entering its toolbar; local clicks must not reach RDP.
                    if local_overlay.is_some_and(|bounds| bounds.contains(&event.position)) {
                        return;
                    }
                    this.send_rdp_pointer(
                        &left_up_out_id,
                        event.position,
                        Some(RdpPointerButton::Left),
                        false,
                        cx,
                    );
                }),
            )
            .on_mouse_up_out(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseUpEvent, _, cx| {
                    if local_overlay.is_some_and(|bounds| bounds.contains(&event.position)) {
                        return;
                    }
                    this.send_rdp_pointer(
                        &right_up_out_id,
                        event.position,
                        Some(RdpPointerButton::Right),
                        false,
                        cx,
                    );
                }),
            )
            .on_mouse_up_out(
                MouseButton::Middle,
                cx.listener(move |this, event: &MouseUpEvent, _, cx| {
                    if local_overlay.is_some_and(|bounds| bounds.contains(&event.position)) {
                        return;
                    }
                    this.send_rdp_pointer(
                        &middle_up_out_id,
                        event.position,
                        Some(RdpPointerButton::Middle),
                        false,
                        cx,
                    );
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    if this.send_rdp_pointer(
                        &back_down_id,
                        event.position,
                        Some(RdpPointerButton::X1),
                        true,
                        cx,
                    ) {
                        cx.stop_propagation();
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    if this.send_rdp_pointer(
                        &forward_down_id,
                        event.position,
                        Some(RdpPointerButton::X2),
                        true,
                        cx,
                    ) {
                        cx.stop_propagation();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(move |this, event: &MouseUpEvent, _, cx| {
                    if this.send_rdp_pointer(
                        &back_up_id,
                        event.position,
                        Some(RdpPointerButton::X1),
                        false,
                        cx,
                    ) {
                        cx.stop_propagation();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(move |this, event: &MouseUpEvent, _, cx| {
                    if this.send_rdp_pointer(
                        &forward_up_id,
                        event.position,
                        Some(RdpPointerButton::X2),
                        false,
                        cx,
                    ) {
                        cx.stop_propagation();
                    }
                }),
            )
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, window, cx| {
                let line_height = f32::from(window.line_height()).max(1.0);
                let (delta_x, delta_y) = match event.delta {
                    ScrollDelta::Pixels(delta) => (
                        f32::from(delta.x) / line_height,
                        f32::from(delta.y) / line_height,
                    ),
                    ScrollDelta::Lines(delta) => (delta.x, delta.y),
                    ScrollDelta::Pages(delta) => (delta.x, delta.y),
                };
                if (delta_x != 0.0 || delta_y != 0.0)
                    && this.send_remote_wheel(&scroll_id, event.position, delta_x, delta_y)
                {
                    cx.stop_propagation();
                }
            }))
            .child(canvas)
            .when_some(input, |this, input| this.child(input));
        if let Some(toolbar) = spice_toolbar {
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(toolbar)
                .child(div().flex_1().min_h_0().relative().child(surface))
                .into_any_element()
        } else {
            surface.into_any_element()
        }
    }

    fn rdp_certificate_view(
        &mut self,
        session_id: String,
        prompt: RdpCertificatePrompt,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme_palette();
        let reject_id = session_id.clone();
        let once_id = session_id.clone();
        let remember_id = session_id.clone();
        let changed = matches!(prompt.reason, CertificatePromptReason::Changed { .. });
        let title = if changed {
            t!("remoteDesktop.certificateChangedTitle")
        } else {
            t!("remoteDesktop.certificateTitle")
        };
        let remember_label = if changed {
            t!("remoteDesktop.replaceCertificate")
        } else {
            t!("remoteDesktop.trustAndRemember")
        };
        let risk_detail = match &prompt.reason {
            CertificatePromptReason::FirstUse => String::new(),
            CertificatePromptReason::Changed {
                previous_fingerprint,
                presented_fingerprint,
            } => format!(
                "{}\n{}: {}\n{}: {}",
                t!("remoteDesktop.certificateChangedWarning"),
                t!("remoteDesktop.previousFingerprint"),
                previous_fingerprint,
                t!("remoteDesktop.presentedFingerprint"),
                presented_fingerprint,
            ),
        };
        let request = prompt.request;
        let reject_request = request.request_id.clone();
        let once_request = request.request_id.clone();
        let remember_request = request.request_id.clone();
        let certificate_detail = format!(
            "{}:{}\nSHA-256 {}\nSubject: {}\nIssuer: {}\nValid: {} to {}",
            request.host,
            request.port,
            request.sha256_fingerprint,
            request.subject.as_deref().unwrap_or("unknown"),
            request.issuer.as_deref().unwrap_or("unknown"),
            request.valid_from.as_deref().unwrap_or("unknown"),
            request.valid_to.as_deref().unwrap_or("unknown")
        );
        let detail = if risk_detail.is_empty() {
            certificate_detail
        } else {
            format!("{risk_detail}\n\n{certificate_detail}")
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .px_6()
            .bg(rgb(0x000000))
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_SUBTITLE_REMS)
                    .font_weight(FontWeight(600.))
                    .text_color(rgb(palette.warning))
                    .child(title),
            )
            .child(
                div()
                    .max_w(px(620.))
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_dimmed))
                    .child(detail),
            )
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(small_button(
                        palette,
                        format!("rdp-cert-reject-{session_id}"),
                        t!("remoteDesktop.reject"),
                        cx.listener(move |this, _, _, cx| {
                            this.resolve_rdp_certificate(
                                &reject_id,
                                &reject_request,
                                RdpCertificateResponse::Reject,
                                cx,
                            );
                            cx.notify();
                        }),
                    ))
                    .when(!changed, |this| {
                        this.child(small_button(
                            palette,
                            format!("rdp-cert-once-{session_id}"),
                            t!("remoteDesktop.trustOnce"),
                            cx.listener(move |this, _, _, cx| {
                                this.resolve_rdp_certificate(
                                    &once_id,
                                    &once_request,
                                    RdpCertificateResponse::TrustOnce,
                                    cx,
                                );
                                cx.notify();
                            }),
                        ))
                    })
                    .child(small_button(
                        palette,
                        format!("rdp-cert-remember-{session_id}"),
                        remember_label,
                        cx.listener(move |this, _, _, cx| {
                            this.resolve_rdp_certificate(
                                &remember_id,
                                &remember_request,
                                RdpCertificateResponse::TrustAndRemember,
                                cx,
                            );
                            cx.notify();
                        }),
                    )),
            )
    }

    fn rdp_status_view(
        &self,
        title: &'static str,
        detail: impl Into<SharedString>,
    ) -> impl IntoElement {
        let detail: SharedString = detail.into();
        let palette = self.theme_palette();
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .bg(rgb(0x000000))
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_BODY_REMS)
                    .font_weight(FontWeight(600.))
                    .text_color(rgb(palette.text))
                    .child(title),
            )
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_dimmed))
                    .child(detail),
            )
    }
}

/// Records the size of the panel a session is drawn in, over a placeholder view.
///
/// The framebuffer canvas only exists once a frame has arrived, so a session
/// that is still connecting would have nothing to size itself against and would
/// negotiate its desktop twice. This probe paints nothing.
fn rdp_viewport_probe(
    session_id: String,
    content: impl IntoElement,
    app: gpui::Entity<NyaTermApp>,
) -> impl IntoElement {
    div()
        .size_full()
        .relative()
        .child(
            canvas(
                move |bounds, window, cx| {
                    let app = app.clone();
                    let session_id = session_id.clone();
                    let scale_factor = window.scale_factor();
                    window.defer(cx, move |_, cx| {
                        app.update(cx, |this, cx| {
                            this.update_rdp_viewport(&session_id, bounds, scale_factor, cx);
                        });
                    });
                },
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .child(content)
}

fn remote_desktop_image_bounds(
    viewport: Bounds<Pixels>,
    remote_width: u32,
    remote_height: u32,
    scale_mode: VncScaleMode,
) -> Bounds<Pixels> {
    let mode = match scale_mode {
        VncScaleMode::Fit => DisplayScaleMode::Fit,
        VncScaleMode::Stretch => DisplayScaleMode::Stretch,
        VncScaleMode::Actual => DisplayScaleMode::Actual,
    };
    let transform = DisplayTransform::new(
        LogicalRect {
            origin: LogicalPoint {
                x: f32::from(viewport.origin.x),
                y: f32::from(viewport.origin.y),
            },
            size: LogicalSize {
                width: f32::from(viewport.size.width),
                height: f32::from(viewport.size.height),
            },
        },
        remote_width,
        remote_height,
        mode,
    );
    transform.map_or(viewport, |transform| {
        let image = transform.image_bounds();
        Bounds::new(
            Point::new(px(image.origin.x), px(image.origin.y)),
            Size::new(px(image.size.width), px(image.size.height)),
        )
    })
}

fn remote_cursor_hides_native(visible: bool, shape: Option<&CursorShape>) -> bool {
    !visible
        || shape
            .is_some_and(|shape| shape.width > 0 && shape.height > 0 && !shape.pixels.is_empty())
}

#[cfg(test)]
mod tests {
    use nyaterm_remote_desktop::{CursorShape, RemotePoint};

    use super::remote_cursor_hides_native;

    fn shape(width: u32, height: u32) -> CursorShape {
        CursorShape {
            shape_id: 1,
            width,
            height,
            hotspot: RemotePoint { x: 0, y: 0 },
            pixels: vec![0; width.saturating_mul(height).saturating_mul(4) as usize].into(),
        }
    }

    #[test]
    fn native_cursor_tracks_remote_default_bitmap_and_hidden_states() {
        assert!(!remote_cursor_hides_native(true, None));
        assert!(!remote_cursor_hides_native(true, Some(&shape(0, 0))));
        assert!(remote_cursor_hides_native(true, Some(&shape(2, 2))));
        assert!(remote_cursor_hides_native(false, None));
        assert!(remote_cursor_hides_native(false, Some(&shape(2, 2))));
    }
}
