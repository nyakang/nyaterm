use crate::formatting::format_sftp_modified;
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

#[cfg(test)]
mod tests {
    use super::format_permissions_symbolic;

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
