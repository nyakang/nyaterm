use gpui::{MouseButton, div, prelude::*, px, rgb, svg};
use nyaterm_ui::visual::radius;
use nyaterm_ui::{
    ThemePalette,
    icons::{IconDef, connection_type_icon},
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderStatusMode {
    Session,
    Resources,
    Host,
    Gpu,
    Npu,
    DateTime,
}

impl HeaderStatusMode {
    pub const ALL: [Self; 6] = [
        Self::Session,
        Self::Resources,
        Self::Host,
        Self::DateTime,
        Self::Gpu,
        Self::Npu,
    ];

    pub fn from_setting(value: &str) -> Self {
        match value.trim() {
            "resources" => Self::Resources,
            "host" => Self::Host,
            "gpu" => Self::Gpu,
            "npu" => Self::Npu,
            "datetime" => Self::DateTime,
            _ => Self::Session,
        }
    }

    pub const fn persistence_id(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Resources => "resources",
            Self::Host => "host",
            Self::Gpu => "gpu",
            Self::Npu => "npu",
            Self::DateTime => "datetime",
        }
    }

    pub const fn i18n_key(self) -> &'static str {
        match self {
            Self::Session => "headerStatus.session",
            Self::Resources => "headerStatus.resources",
            Self::Host => "headerStatus.host",
            Self::Gpu => "headerStatus.gpu",
            Self::Npu => "headerStatus.npu",
            Self::DateTime => "headerStatus.datetime",
        }
    }
}
pub struct HeaderStatusContent {
    pub icon: Option<IconDef>,
    pub label: String,
    pub parts: Vec<HeaderStatusPart>,
    pub hardware: Option<HeaderHardwareStatus>,
}

pub struct HeaderStatusPart {
    pub icon: IconDef,
    pub text: String,
    pub text_color: Option<u32>,
}

pub struct HeaderHardwareStatus {
    pub mode: HeaderStatusMode,
    pub cards: Vec<HeaderHardwareCard>,
    pub hidden_count: usize,
    pub page_count: usize,
}

pub struct HeaderHardwareCard {
    pub index: String,
    pub utilization_percent: Option<f64>,
    pub memory_percent: Option<f64>,
    pub memory_text: String,
}

impl HeaderStatusContent {
    pub fn simple(icon: IconDef, label: String) -> Self {
        Self {
            icon: Some(icon),
            label,
            parts: Vec::new(),
            hardware: None,
        }
    }

    pub fn parts(label: String, parts: Vec<HeaderStatusPart>) -> Self {
        Self {
            icon: None,
            label,
            parts,
            hardware: None,
        }
    }

    pub fn hardware(
        icon: IconDef,
        label: String,
        mode: HeaderStatusMode,
        cards: Vec<HeaderHardwareCard>,
        hidden_count: usize,
        page_count: usize,
    ) -> Self {
        Self {
            icon: Some(icon),
            label,
            parts: Vec::new(),
            hardware: Some(HeaderHardwareStatus {
                mode,
                cards,
                hidden_count,
                page_count,
            }),
        }
    }
}

pub fn header_status_body(
    palette: ThemePalette,
    content: HeaderStatusContent,
    cycle: impl Fn(&(HeaderStatusMode, i32), &mut gpui::Window, &mut gpui::App) + 'static,
) -> gpui::AnyElement {
    if let Some(hardware) = content.hardware {
        let mut cards = div().min_w_0().flex().items_center().gap_2();
        for card in hardware.cards {
            let utilization = format_optional_percent(card.utilization_percent);
            let utilization_color =
                pressure_color(palette, card.utilization_percent).unwrap_or(palette.text_muted);
            let memory_color =
                pressure_color(palette, card.memory_percent).unwrap_or(palette.text_muted);
            cards = cards.child(
                div()
                    .min_w(px(92.))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .font_family("monospace")
                    .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(div().w(px(14.)).text_right().child(card.index.clone()))
                            .child(header_mini_progress(card.utilization_percent, palette))
                            .child(div().text_color(rgb(utilization_color)).child(utilization)),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(div().w(px(14.)))
                            .child(header_mini_progress(card.memory_percent, palette))
                            .child(div().text_color(rgb(memory_color)).child(card.memory_text)),
                    ),
            );
        }
        if hardware.page_count > 1 {
            let previous = std::rc::Rc::new(cycle);
            let next = previous.clone();
            let previous_mode = hardware.mode;
            let next_mode = hardware.mode;
            let hidden = hardware.hidden_count;
            cards = cards.child(
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .rounded(radius::SMALL)
                    .border_1()
                    .border_color(rgb(palette.border))
                    .child(
                        div()
                            .id(format!(
                                "header-hardware-prev-{}",
                                hardware.mode.persistence_id()
                            ))
                            .size(px(14.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|this| this.bg(rgb(palette.hover)))
                            .child(svg().size(px(10.)).path("icons/chevron-up.svg"))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(move |_, window, cx| {
                                previous(&(previous_mode, -1), window, cx)
                            }),
                    )
                    .child(
                        div()
                            .id(format!(
                                "header-hardware-next-{}-{hidden}",
                                hardware.mode.persistence_id()
                            ))
                            .size(px(14.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .border_t_1()
                            .border_color(rgb(palette.border))
                            .hover(|this| this.bg(rgb(palette.hover)))
                            .child(svg().size(px(10.)).path("icons/chevron-down.svg"))
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(move |_, window, cx| next(&(next_mode, 1), window, cx)),
                    ),
            );
        }
        return div()
            .min_w_0()
            .flex()
            .items_center()
            .gap_1()
            .child(connection_type_icon(
                palette,
                content.icon.expect("hardware status icon"),
                false,
                14.,
            ))
            .child(
                div()
                    .flex_none()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(match hardware.mode {
                        HeaderStatusMode::Gpu => "GPU",
                        HeaderStatusMode::Npu => "NPU",
                        _ => "",
                    }),
            )
            .child(cards)
            .into_any_element();
    }

    if !content.parts.is_empty() {
        let mut row = div()
            .min_w_0()
            .flex()
            .items_center()
            .gap_1()
            .whitespace_nowrap();
        for (index, part) in content.parts.into_iter().enumerate() {
            if index > 0 {
                row = row.child(
                    div()
                        .flex_none()
                        .px(px(2.))
                        .text_color(rgb(palette.text_dimmed))
                        .child("·"),
                );
            }
            row = row.child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .whitespace_nowrap()
                    .child(connection_type_icon(palette, part.icon, false, 13.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(part.text_color.unwrap_or(palette.text_muted)))
                            .child(part.text),
                    ),
            );
        }
        return row.into_any_element();
    }

    div()
        .min_w_0()
        .flex()
        .items_center()
        .gap_2()
        .when_some(content.icon, |this, icon| {
            this.child(connection_type_icon(palette, icon, false, 14.))
        })
        .whitespace_nowrap()
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_color(rgb(palette.text))
                .font_weight(nyaterm_ui::typography::UI_WEIGHT_ACTIVE)
                .child(content.label),
        )
        .into_any_element()
}

pub fn pressure_color(palette: ThemePalette, value: Option<f64>) -> Option<u32> {
    match value {
        Some(value) if value >= 90. => Some(palette.status_on(
            nyaterm_ui::visual::StatusTone::Danger,
            palette.modern_status_pill_surface(),
        )),
        Some(value) if value >= 75. => Some(palette.status_on(
            nyaterm_ui::visual::StatusTone::Warning,
            palette.modern_status_pill_surface(),
        )),
        _ => None,
    }
}

pub fn percent_from_parts(used: u64, total: u64) -> Option<f64> {
    (total > 0).then(|| (used as f64 / total as f64 * 100.).clamp(0., 100.))
}

pub fn format_optional_percent(value: Option<f64>) -> String {
    value.map_or_else(
        || "--".to_string(),
        |value| format!("{:.0}%", value.clamp(0., 100.)),
    )
}

pub fn format_binary_bytes(bytes: u64) -> String {
    const UNITS: [&str; 7] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"];

    if bytes == 0 {
        return "0 B".to_string();
    }

    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024. && unit < UNITS.len() - 1 {
        value /= 1024.;
        unit += 1;
    }

    if unit == 0 {
        format!("{bytes} B")
    } else if value < 100. {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.0} {}", UNITS[unit])
    }
}

pub fn format_memory_mb_value(value: u64) -> String {
    if value >= 1024 {
        let gib = value as f64 / 1024.;
        if gib < 10. && gib.fract() >= 0.05 {
            format!("{gib:.1}GiB")
        } else {
            format!("{gib:.0}GiB")
        }
    } else {
        format!("{value}MiB")
    }
}

pub fn format_memory_mb_compact(used: u64, total: u64) -> String {
    if total == 0 {
        "-".to_string()
    } else {
        format!(
            "{}/{}",
            format_memory_mb_value(used),
            format_memory_mb_value(total)
        )
    }
}

pub fn hardware_card_limit(width: f32, cards: &[HeaderHardwareCard]) -> usize {
    let viewport_limit = if width >= 1180. {
        4
    } else if width >= 920. {
        3
    } else if width >= 700. {
        2
    } else {
        1
    };

    // Card labels use 10px monospace text. Reserve a conservative 7px
    // per character, plus the index, progress bar, and their gaps.
    // Use the longest label across *all* cards to keep page sizes stable.
    let longest_label = cards
        .iter()
        .map(|card| card.memory_text.chars().count())
        .max()
        .unwrap_or(0);
    let card_width = (52. + longest_label as f32 * 7.).max(92.);

    // The center status is capped at 680px and shares the title bar with
    // menus and window controls. Leave room for those and the card pager.
    let outer_reserve = if width < 1024. { 340. } else { 600. };
    let available = (width - outer_reserve).clamp(0., 680.);
    let card_budget = (available - 64.).max(0.);
    let fitting = ((card_budget + 8.) / (card_width + 8.)).floor() as usize;
    fitting.clamp(1, viewport_limit)
}

fn header_mini_progress(value: Option<f64>, palette: ThemePalette) -> impl IntoElement {
    let width = value.unwrap_or(0.).clamp(0., 100.) * 0.3;
    let color = pressure_color(palette, value).unwrap_or(palette.primary);
    div()
        .w(px(30.))
        .h(px(4.))
        .flex_none()
        .overflow_hidden()
        .rounded_full()
        .bg(rgb(palette.border))
        .child(
            div()
                .w(px(width as f32))
                .h_full()
                .rounded_full()
                .bg(rgb(color)),
        )
}
