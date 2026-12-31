use nyaterm_i18n::t;

use gpui::{
    Context, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, div, px, rgb,
};
use nyaterm_ui::NyaCheckbox;

use super::{format_permissions_octal, parse_transfer_mode};
use crate::features::NyaTermApp;
use crate::theme::ThemePalette;

pub(in crate::features) mod create;
pub(in crate::features) mod move_prompt;

use crate::features::session::SessionFeatureState;
use nyaterm_files::file_browser::FileBrowserBackendKind;

/// A dialog can outlive its original session, even when a reconnect keeps the same ID.
struct BrowserOrigin {
    session: Option<String>,
    instance: Option<u64>,
    backend: FileBrowserBackendKind,
}

impl BrowserOrigin {
    fn capture(sessions: &SessionFeatureState) -> Self {
        Self {
            session: sessions.active_id_owned(),
            instance: sessions
                .active_id()
                .and_then(|id| sessions.input_instance(id)),
            backend: sessions
                .active_file_browser_backend()
                .unwrap_or(FileBrowserBackendKind::Remote),
        }
    }

    fn current(&self, sessions: &SessionFeatureState) -> bool {
        self.session.as_deref() == sessions.active_id()
            && self.instance
                == self
                    .session
                    .as_deref()
                    .and_then(|id| sessions.input_instance(id))
            && self.backend
                == sessions
                    .active_file_browser_backend()
                    .unwrap_or(FileBrowserBackendKind::Remote)
    }
}

#[cfg(test)]
mod tests;

impl NyaTermApp {
    pub(in crate::features) fn transfer_permission_grid(
        &self,
        palette: ThemePalette,
        mode: u32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let app = cx.weak_entity();
        let toggle = move |id: &str, label: &str, mask: u32| {
            let app = app.clone();
            let selector = id.to_string();
            let checkbox = NyaCheckbox::new(id.to_string())
                .checked(mode & mask != 0)
                .on_click(move |_, _, cx| {
                    let _ = app.update(cx, |app, cx| {
                        app.toggle_transfer_permission_bit(mask, cx);
                    });
                });
            if label.is_empty() {
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .justify_center()
                    .debug_selector(move || selector.clone())
                    .child(checkbox)
            } else {
                div()
                    .w(px(112.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .debug_selector(move || selector.clone())
                    .child(checkbox.label(label.to_string()))
            }
        };

        div()
            .flex()
            .flex_col()
            .gap_2p5()
            .child(permission_header(palette, t!("fileExplorer.special")))
            .child(permission_row(
                palette,
                t!("fileExplorer.permUser"),
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(toggle("transfer-perm-user-r", "", 0o400))
                    .child(toggle("transfer-perm-user-w", "", 0o200))
                    .child(toggle("transfer-perm-user-x", "", 0o100))
                    .child(toggle("transfer-perm-user-special", "UID", 0o4000)),
            ))
            .child(permission_row(
                palette,
                t!("fileExplorer.permGroup"),
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(toggle("transfer-perm-group-r", "", 0o040))
                    .child(toggle("transfer-perm-group-w", "", 0o020))
                    .child(toggle("transfer-perm-group-x", "", 0o010))
                    .child(toggle("transfer-perm-group-special", "GID", 0o2000)),
            ))
            .child(permission_row(
                palette,
                t!("fileExplorer.permOther"),
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(toggle("transfer-perm-other-r", "", 0o004))
                    .child(toggle("transfer-perm-other-w", "", 0o002))
                    .child(toggle("transfer-perm-other-x", "", 0o001))
                    .child(toggle(
                        "transfer-perm-other-special",
                        &t!("fileExplorer.permSticky"),
                        0o1000,
                    )),
            ))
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

fn permission_header(palette: ThemePalette, special: impl IntoElement) -> impl IntoElement {
    div()
        .flex()
        .items_center()
        .gap_3()
        .text_xs()
        .text_color(rgb(palette.text_dimmed))
        .child(div().w(px(88.)).flex_none())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w_0().text_center().child("R"))
                .child(div().flex_1().min_w_0().text_center().child("W"))
                .child(div().flex_1().min_w_0().text_center().child("X"))
                .child(div().w(px(112.)).flex_none().child(special)),
        )
}

fn permission_row(
    palette: ThemePalette,
    label: impl IntoElement,
    controls: impl IntoElement,
) -> gpui::Div {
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
        .child(controls)
}
