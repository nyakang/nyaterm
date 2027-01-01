pub mod identity;
pub mod permissions;
use crate::formatting::format_sftp_modified;
use gpui::InteractiveElement as _;
use gpui::{
    AnyElement, FontWeight, IntoElement, ParentElement as _, SharedString, Styled as _, div,
    prelude::FluentBuilder as _, px, rgb,
};
use nyaterm_core::truncate_preview;
use nyaterm_files::sftp::SftpFileEntry;
use nyaterm_files::sftp::{SftpFileProperties, SftpFileType};
use nyaterm_i18n::t;
use nyaterm_ui::{ThemePalette, presentation::format_file_size};

pub fn symlink_input_row(
    palette: ThemePalette,
    label: impl Into<SharedString>,
    invalid: bool,
    input: AnyElement,
) -> impl IntoElement {
    let label: SharedString = label.into();
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .w(px(80.))
                .flex_none()
                .text_xs()
                .text_color(rgb(palette.text_muted))
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                // The box draws its own border; a bad name reddens it from here.
                .when(invalid, |this| {
                    this.rounded_sm()
                        .border_1()
                        .border_color(rgb(palette.danger))
                })
                .child(input),
        )
}

pub fn property_row(
    palette: ThemePalette,
    label: impl Into<SharedString>,
    value: impl Into<SharedString>,
) -> impl IntoElement {
    let label: SharedString = label.into();
    div()
        .flex()
        .items_start()
        .gap_3()
        .text_xs()
        .child(
            div()
                .w(px(88.))
                .text_color(rgb(palette.text_muted))
                .child(format!("{label}:")),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .font_family(nyaterm_ui::presentation::gpui_code_font_family())
                .text_color(rgb(palette.text))
                .child(value.into()),
        )
}

pub fn property_section_heading(
    palette: ThemePalette,
    label: impl Into<SharedString>,
) -> impl IntoElement {
    let label: SharedString = label.into();
    div()
        .mb_3()
        .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
        .font_weight(FontWeight(800.))
        .text_color(rgb(palette.text_muted))
        .child(label.to_ascii_uppercase())
}

pub fn format_owner_group(name: &str, id: Option<u32>) -> String {
    match (name.trim().is_empty(), id) {
        (true, Some(id)) => id.to_string(),
        (true, None) => "-".to_string(),
        (false, Some(id)) if name.trim() == id.to_string() => id.to_string(),
        (false, Some(id)) => format!("{} [{}]", name.trim(), id),
        (false, None) => name.trim().to_string(),
    }
}

pub fn format_permissions_symbolic(mode: u32) -> String {
    let mut output = String::with_capacity(9);
    for (read, write, exec, special, set_exec, set_no_exec) in [
        (0o400, 0o200, 0o100, 0o4000, 's', 'S'),
        (0o040, 0o020, 0o010, 0o2000, 's', 'S'),
        (0o004, 0o002, 0o001, 0o1000, 't', 'T'),
    ] {
        output.push(if mode & read != 0 { 'r' } else { '-' });
        output.push(if mode & write != 0 { 'w' } else { '-' });
        output.push(match (mode & special != 0, mode & exec != 0) {
            (true, true) => set_exec,
            (true, false) => set_no_exec,
            (false, true) => 'x',
            (false, false) => '-',
        });
    }
    output
}

pub fn properties_summary(
    palette: ThemePalette,
    entry: &SftpFileEntry,
    properties: &SftpFileProperties,
    location: String,
) -> impl IntoElement {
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

pub fn property_input(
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

use gpui::Hsla;
use nyaterm_ui::NyaCheckbox;
pub struct PropertiesPresentation<'a> {
    pub entry: &'a SftpFileEntry,
    pub symlink_target_value: &'a str,
    pub recursive: bool,
    pub saving: bool,
    pub error: Option<&'a str>,
    pub properties: Option<&'a SftpFileProperties>,
    pub location: String,
    pub editable: bool,
    pub manager_properties: bool,
    pub symlink: bool,
}
pub struct PropertyControls {
    pub link_input: AnyElement,
    pub owner_input: AnyElement,
    pub group_input: AnyElement,
    pub mode_input: AnyElement,
    pub permissions: AnyElement,
}
pub fn dialog_content(
    palette: ThemePalette,
    state: PropertiesPresentation<'_>,
    controls: PropertyControls,
    on_recursive: impl Fn(&bool, &mut gpui::Window, &mut gpui::App) + 'static,
) -> AnyElement {
    let PropertyControls {
        link_input,
        owner_input,
        group_input,
        mode_input,
        permissions,
    } = controls;
    let properties = state.properties;
    let loading = properties.is_none();
    let location = state.location;
    let symlink = state.symlink;
    let editable = state.editable;
    let manager_properties = state.manager_properties;
    // Let `NyaDialog`'s own padded scroll body manage overflow so the
    // dialog scrollbar stays inside the outer 16px gutter instead of
    // painting over trailing controls and values.
    div()
        .id("transfer-properties-dialog-content")
        .debug_selector(|| "transfer-properties-dialog-content".into())
        .w_full()
        .min_w_0()
        .when_some(properties, |this, properties| {
            this.child(properties_summary(
                palette,
                state.entry,
                properties,
                location,
            ))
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
                    state.symlink_target_value.to_owned(),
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
                    .child(permissions)
                    .child(property_input(
                        palette,
                        t!("fileExplorer.octal"),
                        mode_input,
                    ))
                    .when(state.entry.is_directory(), |this| {
                        this.child(
                            NyaCheckbox::new("transfer-properties-recursive")
                                .checked(state.recursive)
                                .label(t!("fileExplorer.applyRecursively"))
                                .disabled(state.saving)
                                .on_click(on_recursive),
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
                    .child(error.to_owned()),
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

#[cfg(test)]
mod tests {
    use super::{format_owner_group, format_permissions_symbolic};

    #[test]
    fn ownership_summary_shows_numeric_fallback_only_once() {
        assert_eq!(format_owner_group("1001", Some(1001)), "1001");
        assert_eq!(format_owner_group("", Some(1001)), "1001");
        assert_eq!(format_owner_group("www", Some(1001)), "www [1001]");
        assert_eq!(format_owner_group("1002", Some(1001)), "1002 [1001]");
    }

    #[test]
    fn symbolic_permissions_render_standard_and_special_mode_bits() {
        assert_eq!(format_permissions_symbolic(0o0600), "rw-------");
        assert_eq!(format_permissions_symbolic(0o0755), "rwxr-xr-x");
        assert_eq!(format_permissions_symbolic(0o4755), "rwsr-xr-x");
        assert_eq!(format_permissions_symbolic(0o2640), "rw-r-S---");
        assert_eq!(format_permissions_symbolic(0o1777), "rwxrwxrwt");
        assert_eq!(format_permissions_symbolic(0o1666), "rw-rw-rwT");
    }
}
