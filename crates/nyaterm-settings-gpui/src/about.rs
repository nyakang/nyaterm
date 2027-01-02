//! Independent About dialog. Desktop handles platform status and link policy.
use gpui::{
    Animation, AnimationExt as _, Context, EventEmitter, FontWeight, Instant, IntoElement, Render,
    Window, div, prelude::*, px, rgb,
};
use nyaterm_core::packaging;
use nyaterm_core::runtime::RuntimeMode;
use nyaterm_core::themes::appearance::AppIconColor;
use nyaterm_i18n::t;
use nyaterm_ui::icons::{
    ABOUT_BLINK_DURATION, ABOUT_ENTRANCE_DURATION, ABOUT_LOGO_SETTLE_DURATION, AboutBrandReveal,
    AboutLogoPlayback, NyaAnimatedAppIcon,
};
use nyaterm_ui::visual::radius;
use nyaterm_ui::{NyaButton, NyaButtonVariant};
use nyaterm_ui::{ThemePalette, presentation::gpui_code_font_family};

pub enum AboutLink {
    Website,
    Issues,
}

pub struct AboutDialog {
    palette: ThemePalette,
    icon: AppIconColor,
    runtime: RuntimeMode,
    locale: String,
    #[cfg(windows)]
    conpty: String,
    first_drawn_at: Option<Instant>,
    blink_generation: u64,
    blink_started_at: Option<Instant>,
}

impl EventEmitter<AboutLink> for AboutDialog {}

impl AboutDialog {
    pub fn new(palette: ThemePalette, icon: AppIconColor, runtime: RuntimeMode) -> Self {
        Self {
            palette,
            icon,
            runtime,
            locale: nyaterm_i18n::current_locale(),
            #[cfg(windows)]
            conpty: String::new(),
            first_drawn_at: None,
            blink_generation: 0,
            blink_started_at: None,
        }
    }

    pub fn sync_appearance(
        &mut self,
        palette: ThemePalette,
        icon: &AppIconColor,
        cx: &mut Context<Self>,
    ) {
        let locale = nyaterm_i18n::current_locale();
        if self.palette != palette || &self.icon != icon || self.locale != locale {
            self.palette = palette;
            self.icon.clone_from(icon);
            self.locale = locale;
            cx.notify();
        }
    }

    #[cfg(windows)]
    pub fn sync_conpty(&mut self, display: String, cx: &mut Context<Self>) {
        if self.conpty != display {
            self.conpty = display;
            cx.notify();
        }
    }

    fn logo_playback(&self, reduce_motion: bool) -> AboutLogoPlayback {
        if reduce_motion {
            AboutLogoPlayback::Static
        } else if self.blink_generation == 0 {
            AboutLogoPlayback::Entrance
        } else {
            AboutLogoPlayback::Blink(self.blink_generation)
        }
    }

    fn trigger_logo_blink(&mut self, cx: &mut Context<Self>) {
        if cx.reduce_motion() {
            return;
        }
        let now = cx.background_executor().now();
        if self
            .first_drawn_at
            .is_none_or(|opened| now.saturating_duration_since(opened) < ABOUT_LOGO_SETTLE_DURATION)
        {
            return;
        }
        if self
            .blink_started_at
            .is_some_and(|started| now.saturating_duration_since(started) < ABOUT_BLINK_DURATION)
        {
            return;
        }
        self.blink_generation += 1;
        self.blink_started_at = Some(now);
        cx.notify();
    }
}

impl Render for AboutDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let reduce_motion = cx.reduce_motion();
        if !reduce_motion && self.first_drawn_at.is_none() {
            self.first_drawn_at = Some(cx.background_executor().now());
        }

        let palette = self.palette;
        let runtime_mode = self.runtime;
        let (support_info, support_rows) = {
            let mut support_info = format!(
                "NyaTerm {}\nOS: {}\nArchitecture: {}\nMode: {:?}",
                env!("CARGO_PKG_VERSION"),
                std::env::consts::OS,
                std::env::consts::ARCH,
                runtime_mode
            );
            let runtime_label = match runtime_mode {
                RuntimeMode::Portable => t!("about.portable"),
                RuntimeMode::Installed => t!("about.installed"),
            };
            let mut support_rows = vec![
                (t!("about.version"), env!("CARGO_PKG_VERSION").to_string()),
                (
                    t!("about.operatingSystem"),
                    std::env::consts::OS.to_string(),
                ),
                (t!("about.architecture"), std::env::consts::ARCH.to_string()),
                (t!("about.runtime"), runtime_label.to_string()),
            ];
            if let Some(package_manager) = packaging::external_package_manager() {
                support_info.push_str(&format!("\nPackageManager: {package_manager}"));
                support_rows.push((t!("about.packageManager"), package_manager.to_string()));
            }
            #[cfg(windows)]
            {
                let display = self.conpty.clone();
                support_info.push_str(&format!("\nLocal Terminal ConPTY: {display}"));
                support_rows.push((t!("about.conpty"), display));
            }
            (support_info, support_rows)
        };

        let brand_name = nyaterm_core::app_identity::AppFlavor::current().display_name();
        let version_label = format!("v{}", env!("CARGO_PKG_VERSION"));
        let brand_header = if reduce_motion {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_size(nyaterm_ui::typography::UI_PAGE_TITLE_REMS)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(palette.text))
                        .child(brand_name),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(version_label),
                )
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap_2()
                .with_animation(
                    "about-brand-reveal",
                    Animation::new(ABOUT_ENTRANCE_DURATION),
                    move |container, progress| {
                        let reveal = AboutBrandReveal::entrance(progress);
                        container
                            .child(
                                div()
                                    .relative()
                                    .top(px(reveal.title_offset_y_px))
                                    .opacity(reveal.title_opacity)
                                    .text_size(nyaterm_ui::typography::UI_PAGE_TITLE_REMS)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(palette.text))
                                    .child(brand_name),
                            )
                            .child(
                                div()
                                    .relative()
                                    .top(px(reveal.meta_offset_y_px))
                                    .opacity(reveal.meta_opacity)
                                    .text_xs()
                                    .text_color(rgb(palette.text_muted))
                                    .child(version_label.clone()),
                            )
                    },
                )
                .into_any_element()
        };

        div()
            .id("about-dialog-content")
            .debug_selector(|| "about-dialog-content".to_string())
            .w_full()
            .p_2()
            .flex()
            .flex_col()
            .items_center()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(
                        NyaAnimatedAppIcon::new(
                            "about-logo",
                            palette,
                            self.icon.clone(),
                            96.,
                            self.logo_playback(reduce_motion),
                        )
                        .debug_selector("about-logo")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.trigger_logo_blink(cx);
                        })),
                    )
                    .child(brand_header),
            )
            .child(
                div()
                    .px_3()
                    .text_xs()
                    .line_height(nyaterm_ui::typography::UI_CAPTION_LINE)
                    .text_center()
                    .text_color(rgb(palette.text_muted))
                    .child(t!("about.description")),
            )
            .child(
                div()
                    .w_full()
                    .p_3()
                    .rounded(radius::CONTROL)
                    .border_1()
                    .border_color(rgb(palette.border))
                    .bg(rgb(palette.surface))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight(500.))
                                    .text_color(rgb(palette.text))
                                    .child(t!("about.supportInfo")),
                            )
                            .child(
                                NyaButton::new("about-copy-support", t!("about.copySupportInfo"))
                                    .icon("icons/copy.svg")
                                    .small()
                                    .variant(NyaButtonVariant::Ghost)
                                    .tooltip(t!("about.copySupportInfo"))
                                    .on_click(cx.listener(move |_, _, window, cx| {
                                        use nyaterm_ui::notification::{
                                            NyaNotificationKind, NyaNotificationWindowExt as _,
                                        };
                                        cx.write_clipboard(
                                            gpui::ClipboardKind::Standard,
                                            gpui::ClipboardItem::new_string(support_info.clone()),
                                        );
                                        window.notify_operation(
                                            "support-info-copied",
                                            NyaNotificationKind::Success,
                                            t!("about.supportInfoCopied"),
                                            cx,
                                        );
                                    })),
                            ),
                    )
                    .child(div().flex().flex_col().gap_1p5().children(
                        support_rows.into_iter().map(|(label, value)| {
                            div()
                                .w_full()
                                .flex()
                                .items_start()
                                .gap_4()
                                .text_xs()
                                .line_height(nyaterm_ui::typography::UI_CAPTION_LINE)
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_color(rgb(palette.text_muted))
                                        .child(label),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_right()
                                        .font_family(gpui_code_font_family())
                                        .text_color(rgb(palette.text))
                                        .child(value),
                                )
                        }),
                    )),
            )
            .child(
                div()
                    .pt_2()
                    .w_full()
                    .flex()
                    .gap_3()
                    .child(
                        div().flex_1().min_w_0().child(
                            NyaButton::new("about-website", t!("about.website"))
                                .small()
                                .full_width()
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(AboutLink::Website);
                                })),
                        ),
                    )
                    .child(
                        div().flex_1().min_w_0().child(
                            NyaButton::new("about-issues", t!("about.issues"))
                                .small()
                                .full_width()
                                .on_click(cx.listener(move |_, _, _, cx| {
                                    cx.emit(AboutLink::Issues);
                                })),
                        ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::AboutDialog;
    use gpui::{AppContext as _, TestAppContext};
    use nyaterm_core::runtime::RuntimeMode;
    use nyaterm_ui::icons::{ABOUT_BLINK_DURATION, ABOUT_LOGO_SETTLE_DURATION, AboutLogoPlayback};

    #[gpui::test]
    fn about_dialog_state_guards_blink_during_entrance_in_flight_blink_and_reduced_motion(
        cx: &mut TestAppContext,
    ) {
        let dialog = cx.new(|_| {
            AboutDialog::new(
                nyaterm_ui::theme_palette("dark"),
                Default::default(),
                RuntimeMode::Installed,
            )
        });

        dialog.update(cx, |dialog, cx| {
            assert_eq!(dialog.logo_playback(false), AboutLogoPlayback::Entrance);
            assert_eq!(dialog.logo_playback(true), AboutLogoPlayback::Static);

            dialog.first_drawn_at = Some(cx.background_executor().now());
            dialog.trigger_logo_blink(cx);
            assert_eq!(
                dialog.blink_generation, 0,
                "must not blink before entrance settles"
            );
        });

        cx.advance_clock(ABOUT_LOGO_SETTLE_DURATION);
        dialog.update(cx, |dialog, cx| {
            dialog.trigger_logo_blink(cx);
            assert_eq!(dialog.blink_generation, 1);
            assert_eq!(dialog.logo_playback(false), AboutLogoPlayback::Blink(1));

            // Mid-blink click is ignored so the eyelid motion never snaps.
            dialog.trigger_logo_blink(cx);
            assert_eq!(dialog.blink_generation, 1);
        });

        cx.advance_clock(ABOUT_BLINK_DURATION);
        dialog.update(cx, |dialog, cx| {
            dialog.trigger_logo_blink(cx);
            assert_eq!(dialog.blink_generation, 2);
            assert_eq!(dialog.logo_playback(false), AboutLogoPlayback::Blink(2));
        });

        // Reduced motion mode always stays static and ignores click-to-blink triggers.
        cx.update(|cx| cx.set_reduce_motion(true));
        cx.advance_clock(ABOUT_BLINK_DURATION);
        dialog.update(cx, |dialog, cx| {
            assert_eq!(
                dialog.logo_playback(cx.reduce_motion()),
                AboutLogoPlayback::Static
            );
            dialog.trigger_logo_blink(cx);
            assert_eq!(dialog.blink_generation, 2);
        });
    }
}
