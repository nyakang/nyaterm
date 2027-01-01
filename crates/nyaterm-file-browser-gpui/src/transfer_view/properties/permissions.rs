use gpui::{
    App, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, div, px, rgb,
};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaCheckbox, ThemePalette};

pub fn grid(
    palette: ThemePalette,
    mode: u32,
    action: impl Fn(u32, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let toggle = move |id: &str, label: &str, mask: u32| {
        let action = action.clone();
        let selector = id.to_string();
        let checkbox = NyaCheckbox::new(id.to_string())
            .checked(mode & mask != 0)
            .on_click(move |_, _, cx| {
                action(mask, cx);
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
