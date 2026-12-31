//! File and directory permissions and symbolic link fields.
use crate::transfer_view::properties::symlink_input_row;
use gpui::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, div,
    px, rgb,
};
use nyaterm_files::file_browser::creation::{Draft, Kind};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaCheckbox, ThemePalette, presentation::gpui_code_font_family};

pub enum Action {
    TogglePermission(u32),
    ToggleOpen,
}

pub fn form(
    palette: ThemePalette,
    draft: &Draft,
    invalid: bool,
    name: AnyElement,
    target: Option<AnyElement>,
    action: impl Fn(Action, &mut App) + Clone + 'static,
) -> AnyElement {
    let column = div().flex().flex_col().gap_4();
    let (label, id, option) = match draft.kind {
        Kind::File => (
            t!("fileExplorer.newFileName"),
            "transfer-new-file-open-after",
            t!("fileExplorer.openAfterCreateFile"),
        ),
        Kind::Folder => (
            t!("fileExplorer.newFolderName"),
            "transfer-new-folder-open-after",
            t!("fileExplorer.openAfterCreateFolder"),
        ),
        Kind::Symlink => {
            return column
                .child(symlink_input_row(
                    palette,
                    t!("fileExplorer.symlinkName"),
                    invalid,
                    name,
                ))
                .child(symlink_input_row(
                    palette,
                    t!("fileExplorer.symlinkTarget"),
                    false,
                    target.expect("symlink target input"),
                ))
                .into_any_element();
        }
    };
    column
        .child(create_name_row(palette, label, invalid, name))
        .child(permissions(palette, draft.mode, action.clone()))
        .child(
            create_option_section(palette).child(
                NyaCheckbox::new(id)
                    .checked(draft.open_after_create)
                    .label(option)
                    .on_click(move |_, _, cx| action(Action::ToggleOpen, cx)),
            ),
        )
        .into_any_element()
}

fn create_name_row(
    palette: ThemePalette,
    label: impl IntoElement,
    invalid: bool,
    input: impl IntoElement,
) -> impl IntoElement {
    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .text_sm()
                .text_color(rgb(if invalid {
                    palette.danger
                } else {
                    palette.text_muted
                }))
                .child(label),
        )
        .child(div().w_full().min_w_0().child(input))
}

fn create_option_section(palette: ThemePalette) -> gpui::Div {
    div()
        .w_full()
        .pt_4()
        .border_t_1()
        .border_color(rgb(palette.border))
}

fn permissions(
    palette: ThemePalette,
    mode: u32,
    action: impl Fn(Action, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let toggle = move |id: &str, label: String, mask: u32| {
        let action = action.clone();
        let checkbox = NyaCheckbox::new(id.to_string())
            .checked(mode & mask != 0)
            .on_click(move |_, _, cx| action(Action::TogglePermission(mask), cx));
        if label.is_empty() {
            checkbox
        } else {
            checkbox.label(label)
        }
    };
    let label_cell = |label| {
        div()
            .w(px(64.))
            .flex_none()
            .text_sm()
            .text_color(rgb(palette.text_muted))
            .child(label)
    };
    let permission_cell = || div().flex_1().min_w_0().flex().justify_center();
    let header = div()
        .flex()
        .items_center()
        .gap_2()
        .text_xs()
        .text_color(rgb(palette.text_muted))
        .child(label_cell(String::new()))
        .children(
            [
                t!("fileExplorer.permRead").to_string(),
                t!("fileExplorer.permWrite").to_string(),
                t!("fileExplorer.permExecute").to_string(),
            ]
            .map(|label| permission_cell().child(label)),
        );
    let rows = [
        ("user", t!("fileExplorer.permUser"), [0o400, 0o200, 0o100]),
        ("group", t!("fileExplorer.permGroup"), [0o040, 0o020, 0o010]),
        ("other", t!("fileExplorer.permOther"), [0o004, 0o002, 0o001]),
    ]
    .map(|(owner, label, masks)| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(label_cell(label.to_string()))
            .children(
                ["r", "w", "x"]
                    .into_iter()
                    .zip(masks)
                    .map(|(access, mask)| {
                        let id = format!("transfer-create-perm-{owner}-{access}");
                        permission_cell()
                            .debug_selector({
                                let id = id.clone();
                                move || id.clone()
                            })
                            .child(toggle(&id, String::new(), mask))
                    }),
            )
    });

    div()
        .w_full()
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(palette.text))
                        .child(t!("fileExplorer.permissions")),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(t!("fileExplorer.octal"))
                        .child(
                            div()
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .bg(rgb(palette.surface_elevated))
                                .font_family(gpui_code_font_family())
                                .text_color(rgb(palette.text))
                                .debug_selector(|| "transfer-create-permissions-octal".into())
                                .child(format!("{:04o}", mode & 0o7777)),
                        ),
                ),
        )
        .child(div().flex().flex_col().gap_3().child(header).children(rows))
        .child(
            create_option_section(palette)
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(palette.text))
                        .child(t!("fileExplorer.specialPermissions")),
                )
                .child(
                    div().flex().flex_wrap().gap_4().children(
                        [
                            ("setuid", "Setuid", 0o4000),
                            ("setgid", "Setgid", 0o2000),
                            ("sticky", "Sticky", 0o1000),
                        ]
                        .map(|(id, label, mask)| {
                            let id = format!("transfer-create-perm-{id}");
                            div()
                                .debug_selector({
                                    let id = id.clone();
                                    move || id.clone()
                                })
                                .child(toggle(&id, label.to_string(), mask))
                        }),
                    ),
                ),
        )
}
