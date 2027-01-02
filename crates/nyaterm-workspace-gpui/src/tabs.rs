use gpui::{
    ClipboardItem, Context, FontWeight, Render, RenderOnce, SharedString, Window, div, prelude::*,
    px, rgb, rgba, svg,
};
use nyaterm_core::truncate_preview;
use nyaterm_i18n::t;
use nyaterm_ui::{
    NyaIconButton, ThemePalette,
    icons::mono_icon,
    notification::{NyaNotificationKind, NyaNotificationWindowExt as _},
};
pub struct TabPreview {
    pub order_index: usize,

    pub display_name: String,
    pub kind_icon: &'static str,
    pub preview_background: u32,
    pub preview_border: u32,
    pub preview_text: u32,
    pub preview_text_muted: u32,
    pub preview_accent: u32,
}
pub struct SessionTabDragPreview {
    payload: TabPreview,
    width: f32,
    icon: Option<Box<dyn Fn() -> gpui::AnyElement>>,
}

impl SessionTabDragPreview {
    pub fn new(payload: impl Into<TabPreview>, _position: gpui::Point<gpui::Pixels>) -> Self {
        Self {
            payload: payload.into(),
            width: 188.,
            icon: None,
        }
    }

    pub fn with_width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    pub fn with_icon(mut self, icon: impl Fn() -> gpui::AnyElement + 'static) -> Self {
        self.icon = Some(Box::new(icon));
        self
    }
}

impl Render for SessionTabDragPreview {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // GPUI already subtracts the actual grab offset from the pointer.
        div()
            .w(px(self.width))
            .h(px(36.))
            .pl_3()
            .pr_2()
            .flex()
            .items_center()
            .gap_2()
            .border_r_1()
            .border_color(rgb(self.payload.preview_border))
            .bg(rgb(self.payload.preview_background))
            .shadow_lg()
            .relative()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(2.))
                    .bg(rgb(self.payload.preview_accent)),
            )
            .child(
                div()
                    .size(px(14.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(self.icon.as_ref().map_or_else(
                        || {
                            svg()
                                .size(px(14.))
                                .path(self.payload.kind_icon)
                                .text_color(rgb(self.payload.preview_accent))
                                .into_any_element()
                        },
                        |icon| icon(),
                    )),
            )
            .child(
                div()
                    .min_w(px(12.))
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(self.payload.preview_text_muted))
                    .child(format!("{}", self.payload.order_index + 1)),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .font_weight(FontWeight(600.))
                    .text_color(rgb(self.payload.preview_text))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(truncate_preview(&self.payload.display_name, 28)),
            )
            .child(
                svg()
                    .size(px(13.))
                    .path("icons/window/close.svg")
                    .text_color(rgb(self.payload.preview_text_muted)),
            )
    }
}

/// Interactive connection summary shown when hovering a live session tab.
#[derive(IntoElement)]
pub struct SessionTabHoverCard {
    pub session_id: String,
    pub group: String,
    pub ip: Option<String>,
    pub ssh_command: Option<String>,
    pub palette: ThemePalette,
}

impl RenderOnce for SessionTabHoverCard {
    fn render(self, _window: &mut Window, _cx: &mut gpui::App) -> impl IntoElement {
        let palette = self.palette;
        // Match Tauri's 260px tooltip content cap. The HoverCard appearance adds
        // its own horizontal padding outside this content width.
        let mut body = div().w(px(260.)).flex().flex_col().gap_2();

        body = body.child(session_tab_hover_card_row(
            palette,
            t!("tabCtx.connectionGroup").to_string(),
            self.group,
            None,
        ));
        if let Some(ip) = self.ip {
            body = body.child(session_tab_hover_card_row(
                palette,
                t!("tabCtx.ipAddress").to_string(),
                ip.clone(),
                Some((
                    format!("session-tab-card-copy-ip-{}", self.session_id),
                    t!("tabCtx.copyIp").to_string(),
                    ip,
                )),
            ));
        }
        if let Some(ssh_command) = self.ssh_command {
            body = body.child(session_tab_hover_card_row(
                palette,
                t!("tabCtx.sshCommand").to_string(),
                ssh_command.clone(),
                Some((
                    format!("session-tab-card-copy-ssh-{}", self.session_id),
                    t!("tabCtx.copySshAddress").to_string(),
                    ssh_command,
                )),
            ));
        }
        body
    }
}

fn session_tab_hover_card_row(
    palette: ThemePalette,
    label: String,
    value: String,
    copy: Option<(String, String, String)>,
) -> impl IntoElement {
    div()
        .min_w_0()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .w(px(76.))
                .flex_none()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text_muted))
                .child(label),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .text_color(rgb(palette.text))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(value),
        )
        .when_some(copy, |this, (id, tooltip, value)| {
            this.child(
                NyaIconButton::new(id, "icons/copy.svg")
                    .icon_size(px(13.))
                    .tooltip(tooltip)
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        cx.write_clipboard(
                            gpui::ClipboardKind::Standard,
                            ClipboardItem::new_string(value.clone()),
                        );
                        window.notify_operation(
                            "copy-tab-detail",
                            NyaNotificationKind::Success,
                            t!("common.copied").to_string(),
                            cx,
                        );
                    }),
            )
        })
}

/// Hover tooltip for session tabs (Tauri TabBar host / SSH address).
pub struct SessionTabTooltip {
    pub title: String,
    pub lines: Vec<String>,
    pub palette: ThemePalette,
}

impl SessionTabTooltip {
    pub fn new(title: String, lines: Vec<String>, palette: ThemePalette) -> Self {
        Self {
            title,
            lines,
            palette,
        }
    }
}

impl Render for SessionTabTooltip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.palette;
        let mut body = div().flex().flex_col().gap_1().child(
            div()
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(palette.text))
                .child(self.title.clone()),
        );
        for line in &self.lines {
            let copyable = line_looks_copyable(line);
            let copy_value = line.clone();
            let row = div()
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                        .text_color(rgb(palette.text_muted))
                        .overflow_hidden()
                        .child(line.clone()),
                )
                .when(copyable, |this| {
                    this.child(
                        div()
                            .id(SharedString::from(format!(
                                "tab-tooltip-copy-{}",
                                copy_value.chars().take(24).collect::<String>()
                            )))
                            .size(px(18.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(nyaterm_ui::tokens::RADIUS_CHIP))
                            .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                            .text_color(rgb(palette.text_muted))
                            .hover(move |style| {
                                style.bg(rgb(palette.hover)).text_color(rgb(palette.text))
                            })
                            .cursor_pointer()
                            .child(mono_icon(
                                "icons/copy.svg",
                                rgb(palette.text_muted).into(),
                                11.,
                            ))
                            .on_click(cx.listener(move |_, _, window, cx| {
                                cx.stop_propagation();
                                cx.write_clipboard(
                                    gpui::ClipboardKind::Standard,
                                    ClipboardItem::new_string(copy_value.clone()),
                                );
                                window.notify_operation(
                                    "copy-tab-detail",
                                    NyaNotificationKind::Success,
                                    t!("common.copied").to_string(),
                                    cx,
                                );
                            })),
                    )
                });
            body = body.child(row);
        }
        div()
            .px_3()
            .py_2()
            .max_w(px(280.))
            .rounded(px(nyaterm_ui::tokens::RADIUS_POPOVER))
            .border_1()
            .border_color(rgba(palette.modern_rim_border_rgba()))
            .bg(rgb(palette.surface_elevated))
            .shadow_lg()
            .child(body)
    }
}

fn line_looks_copyable(line: &str) -> bool {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.starts_with("cwd ") || trimmed.starts_with("Disconnected") {
        return false;
    }
    // host, endpoint labels, ssh -p user@host
    true
}

pub const SESSION_TAB_MIN_WIDTH: f32 = 118.;
pub const SESSION_TAB_MAX_WIDTH: f32 = 236.;
pub const SESSION_TAB_ACTION_SIZE: f32 = 36.;
pub const SESSION_TAB_END_DROP_TARGET_MIN_WIDTH: f32 = 28.;
const TAB_STRIP_OVERFLOW_TOLERANCE: f32 = 2.;

pub fn tab_drop_insert_after(source_index: usize, target_index: usize) -> Option<bool> {
    match target_index.cmp(&source_index) {
        std::cmp::Ordering::Less => Some(false),
        std::cmp::Ordering::Equal => None,
        std::cmp::Ordering::Greater => Some(true),
    }
}

pub fn tab_scroll_x(current_x: f32, max_x: f32, delta_x: f32, delta_y: f32) -> f32 {
    let dominant = if delta_x.abs() > delta_y.abs() {
        delta_x
    } else {
        delta_y
    };
    (current_x + dominant).clamp(-max_x.max(0.), 0.)
}

pub fn tab_strip_overflows(
    max_offset: f32,
    overflow_control_is_rendered: bool,
    end_drop_target_is_rendered: bool,
) -> bool {
    let occupied_control_width = if overflow_control_is_rendered {
        SESSION_TAB_ACTION_SIZE
    } else {
        0.
    };
    let end_drop_target_width = if end_drop_target_is_rendered {
        SESSION_TAB_END_DROP_TARGET_MIN_WIDTH
    } else {
        0.
    };
    max_offset > occupied_control_width + end_drop_target_width + TAB_STRIP_OVERFLOW_TOLERANCE
}

#[cfg(test)]
mod tests {
    use super::{tab_drop_insert_after, tab_scroll_x, tab_strip_overflows};
    #[test]
    fn tab_drop_uses_source_and_target_order_for_insertion_side() {
        assert_eq!(tab_drop_insert_after(2, 1), Some(false));
        assert_eq!(tab_drop_insert_after(1, 1), None);
        assert_eq!(tab_drop_insert_after(1, 2), Some(true));
    }

    #[test]
    fn tab_wheel_uses_dominant_axis_and_clamps_range() {
        assert_eq!(tab_scroll_x(-40., 120., 2., -30.), -70.);
        assert_eq!(tab_scroll_x(-40., 120., -50., 2.), -90.);
        assert_eq!(tab_scroll_x(-110., 120., 0., -40.), -120.);
        assert_eq!(tab_scroll_x(-10., 120., 0., 40.), 0.);
        assert_eq!(tab_scroll_x(-10., 0., 0., -40.), 0.);
    }

    #[test]
    fn overflow_detection_ignores_tolerance_and_the_rendered_control_width() {
        assert!(!tab_strip_overflows(2., false, false));
        assert!(tab_strip_overflows(2.1, false, false));

        assert!(!tab_strip_overflows(38., true, false));
        assert!(tab_strip_overflows(38.1, true, false));

        assert!(!tab_strip_overflows(66., true, true));
        assert!(tab_strip_overflows(66.1, true, true));
    }
}

use nyaterm_ui::{NyaHoverCard, NyaPopoverAlign, NyaPopoverPlacement};
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum TabIndicator {
    #[default]
    None,
    Activity,
    Bell,
}

pub struct SessionTab {
    pub session_id: String,
    pub tab_number: usize,
    pub tab_title: String,
    pub is_active: bool,
    pub is_disconnected: bool,
    pub is_locked: bool,
    pub custom: bool,
    pub accent: gpui::Rgba,
    pub indicator: TabIndicator,
    pub hover_card: SessionTabHoverCard,
    pub suspended: bool,
    pub modern: bool,
    pub icon: gpui::AnyElement,
    pub sync: Option<gpui::AnyElement>,
}
impl SessionTab {
    pub fn decorate(
        self,
        tab: gpui::Stateful<gpui::Div>,
        palette: ThemePalette,
        on_close: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        let Self {
            session_id,
            tab_number,
            tab_title,
            is_active,
            is_disconnected,
            is_locked,
            custom,
            accent,
            indicator,
            hover_card,
            suspended,
            modern,
            icon,
            sync,
        } = self;
        let tab_group_name = SharedString::from(format!("session-tab-group-{session_id}"));
        let hover_card_id = format!("session-tab-hover-card-{session_id}");
        let float_close = modern && !is_active && !is_locked;
        tab.when(custom, move |this| {
            this.child(
                div()
                    .absolute()
                    .when(modern, |this| {
                        this.top(px(5.)).bottom(px(5.)).left(px(2.)).rounded_full()
                    })
                    .when(!modern, |this| this.top_0().bottom_0().left_0())
                    .w(px(3.))
                    .bg(accent),
            )
        })
        // Tauri tab: top accent when active; Modern mode uses clean surface
        // continuity unless a custom tab color is set.
        .when(is_active, |this| {
            this.child(
                div()
                    .debug_selector(|| format!("session-tab-active-{session_id}"))
                    .absolute()
                    .top_0()
                    .when(modern, |this| {
                        this.left(px(8.)).right(px(8.)).rounded_full()
                    })
                    .when(!modern, |this| this.left_0().right_0())
                    .h(px(2.))
                    .bg(if modern && !custom {
                        rgba(0x00000000)
                    } else {
                        accent
                    }),
            )
        })
        .child(
            div()
                .size(px(14.))
                .flex()
                .items_center()
                .justify_center()
                .child(icon),
        )
        .child(
            div()
                .min_w(px(12.))
                .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(palette.text_dimmed))
                .child(format!("{tab_number}")),
        )
        .child(
            NyaHoverCard::new(
                hover_card_id,
                div()
                    .h_full()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .flex_1()
                    .max_w(px(160.))
                    .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                    .font_weight(if modern && is_active {
                        FontWeight::MEDIUM
                    } else {
                        FontWeight::NORMAL
                    })
                    .text_color(if is_disconnected {
                        rgb(palette.text_dimmed)
                    } else if is_active {
                        rgb(palette.text)
                    } else {
                        rgb(palette.text_muted)
                    })
                    .overflow_hidden()
                    // Without this the title wraps inside the tab and the
                    // strip shows whichever line happens to land on the
                    // one row of height it has — "ste", out of "System32".
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(tab_title.clone()),
                hover_card,
            )
            .placement(NyaPopoverPlacement::Bottom)
            .align(NyaPopoverAlign::Start)
            .flexible_trigger()
            .suspended(suspended),
        )
        .children(sync)
        .when(indicator == TabIndicator::Bell, |this| {
            this.child(
                svg()
                    .path("icons/bell.svg")
                    .flex_none()
                    .size(px(14.))
                    .text_color(rgb(palette.warning)),
            )
        })
        .when(indicator == TabIndicator::Activity, |this| {
            this.child(
                div()
                    .size(px(6.))
                    .flex_none()
                    .rounded_full()
                    .bg(rgb(palette.primary)),
            )
        })
        .child(
            div()
                .id(SharedString::from(format!(
                    "session-tab-close-{session_id}"
                )))
                .tooltip(move |window, cx| {
                    let label = if is_locked {
                        t!("tabCtx.lockedCloseBlocked")
                    } else {
                        t!("common.close")
                    };
                    nyaterm_ui::NyaTooltip::new(label.to_string()).build(window, cx)
                })
                .size(px(18.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(nyaterm_ui::tokens::RADIUS_CHIP))
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.text_muted))
                .when(float_close, |this| {
                    this.absolute()
                        .right(px(6.))
                        .bg(rgb(palette.hover))
                        .opacity(0.)
                        .group_hover(tab_group_name.clone(), |style| style.opacity(1.))
                })
                .when(!float_close && !is_active && !is_locked, |this| {
                    this.opacity(0.)
                        .group_hover(tab_group_name.clone(), |style| style.opacity(1.))
                })
                .hover(|this| {
                    this.bg(rgb(palette.border)).text_color(if is_locked {
                        rgb(palette.warning)
                    } else {
                        rgb(palette.danger)
                    })
                })
                .child(
                    svg()
                        .size(px(13.))
                        .path(if is_locked {
                            "icons/lock.svg"
                        } else {
                            "icons/window/close.svg"
                        })
                        .text_color(rgb(palette.text_muted)),
                )
                .on_click(on_close),
        )
    }
}
