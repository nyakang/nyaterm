#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ProcessDisplayMode {
    Compact,
    Narrow,
    Medium,
    Wide,
}

pub(crate) fn process_display_mode(
    panel_width: f32,
    metrics: nyaterm_ui::sizing::UiMetrics,
) -> ProcessDisplayMode {
    let panel_width = panel_width / metrics.scale_px(1.).max(1.);
    // Width is the outer panel width, including its content padding.
    if panel_width > 0. && panel_width < 280. {
        ProcessDisplayMode::Compact
    } else if panel_width > 0. && panel_width < 430. {
        ProcessDisplayMode::Narrow
    } else if panel_width > 0. && panel_width < 600. {
        ProcessDisplayMode::Medium
    } else {
        ProcessDisplayMode::Wide
    }
}

pub(crate) fn process_row_height_px(
    mode: ProcessDisplayMode,
    metrics: nyaterm_ui::sizing::UiMetrics,
) -> f32 {
    metrics.process_row_height(match mode {
        ProcessDisplayMode::Compact => 78.,
        ProcessDisplayMode::Narrow => 60.,
        _ => 40.,
    })
}
