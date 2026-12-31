use nyaterm_ui::icons::quick_command_icon;

use gpui::{IntoElement, SharedString, div, prelude::*, px, rgb, svg};
use nyaterm_core::{
    QuickCommand, QuickCommandCategory, quick_command_list::ordered_quick_command_categories,
};

pub struct QuickCommandCategoryOption {
    pub id: String,
    pub label: String,
    pub count: usize,
    pub manageable: bool,
    pub depth: usize,
}

pub fn quick_command_category_options(
    commands: &[QuickCommand],
    categories: &[QuickCommandCategory],
    all_label: impl Into<SharedString>,
    uncategorized_label: impl Into<SharedString>,
) -> Vec<QuickCommandCategoryOption> {
    let all_label: SharedString = all_label.into();
    let uncategorized_label: SharedString = uncategorized_label.into();
    let mut options = vec![QuickCommandCategoryOption {
        id: "all".to_string(),
        label: all_label.to_string(),
        count: commands.len(),
        manageable: false,
        depth: 0,
    }];

    let mut counts = std::collections::HashMap::new();
    let mut uncategorized = 0;
    for command in commands {
        match command.category_id.as_deref() {
            None | Some("") => uncategorized += 1,
            Some(id) => *counts.entry(id).or_insert(0usize) += 1,
        }
    }
    for (category, depth) in ordered_quick_command_categories(categories) {
        let count = counts
            .get(category.id.as_str())
            .copied()
            .unwrap_or_default();
        options.push(QuickCommandCategoryOption {
            id: category.id.clone(),
            label: category.name.clone(),
            count,
            manageable: true,
            depth,
        });
    }

    options.push(QuickCommandCategoryOption {
        id: "uncategorized".to_string(),
        label: uncategorized_label.to_string(),
        count: uncategorized,
        manageable: false,
        depth: 0,
    });
    options
}

/// The command's icon, or a colored dot when it has none.
///
/// `icon_size_px` tracks the view mode, as Tauri's `renderCommandIcon` className
/// does (12px tile, 12.8px compact, 14.4px list). The dot stays 10px everywhere,
/// matching Tauri's fixed `h-2.5 w-2.5`.
pub fn quick_command_icon_mark(
    palette: nyaterm_ui::ThemePalette,
    icon_tag: Option<&str>,
    color_tag: Option<&str>,
    icon_size_px: f32,
) -> impl IntoElement {
    match icon_tag.and_then(quick_command_icon) {
        Some(def) => nyaterm_ui::icons::mono_icon(
            def.path,
            rgb(def.tint(palette).unwrap_or(palette.text)).into(),
            icon_size_px,
        )
        .into_any_element(),
        // No icon chosen: the command still gets its color, as a plain dot.
        None => div()
            .size(px(10.))
            .flex_none()
            .rounded_full()
            .bg(quick_command_color(palette, color_tag))
            .into_any_element(),
    }
}

/// The pin marker, sized with its row.
///
/// Tauri's `MdPushPin` inherits the row's text color at `opacity-60`, so a pinned
/// command reads as a quiet marker rather than a warning.
pub fn quick_command_pin_mark(palette: nyaterm_ui::ThemePalette, size_px: f32) -> impl IntoElement {
    svg()
        .size(px(size_px))
        .flex_none()
        .opacity(0.6)
        .text_color(rgb(palette.text_muted))
        .path("icons/pin.svg")
}

/// One-line preview of a possibly multi-line command.
///
/// CSS `white-space: nowrap` collapses newlines, so Tauri's `truncate` rows show a
/// multi-line script as one line. GPUI cannot: `shape_text` always splits on a
/// newline regardless of `white_space`, so the text has to be flattened before
/// it reaches a `.truncate()` row or it renders as several clipped lines.
pub fn quick_command_single_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn quick_command_color(
    palette: nyaterm_ui::ThemePalette,
    color_tag: Option<&str>,
) -> gpui::Rgba {
    match color_tag.unwrap_or_default() {
        "red" => rgb(palette.danger),
        "green" => rgb(palette.success),
        "blue" => rgb(palette.link),
        "yellow" => rgb(palette.warning),
        // Not a palette token: `link` is already blue, so routing purple there
        // makes the two tags indistinguishable. Tauri's `bg-purple-500`.
        "purple" => rgb(0xa855f7),
        _ => rgb(palette.text_muted),
    }
}

#[cfg(test)]
mod tests {
    use super::quick_command_single_line;

    #[test]
    fn single_line_collapses_a_multi_line_script_the_way_css_nowrap_does() {
        assert_eq!(
            quick_command_single_line("# depth arg\nsh -c 'find \"$dir\"'"),
            "# depth arg sh -c 'find \"$dir\"'"
        );
    }

    #[test]
    fn single_line_collapses_tabs_and_runs_of_spaces() {
        assert_eq!(
            quick_command_single_line("iostat\t-dxm   1\r\n"),
            "iostat -dxm 1"
        );
    }

    #[test]
    fn single_line_leaves_an_already_flat_command_alone() {
        assert_eq!(quick_command_single_line("stty cols"), "stty cols");
    }

    #[test]
    fn single_line_of_blank_input_is_empty() {
        assert_eq!(quick_command_single_line("  \n\t "), "");
    }
}
