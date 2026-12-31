use crate::features::NyaTermApp;
use gpui::{App, Context, Entity, IntoElement, RenderOnce, Window, div, prelude::*, px, rgb};
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaIconButton, NyaSlider, NyaSliderState, NyaSliderValue};
use std::time::Duration;

#[derive(IntoElement)]
struct Timeline {
    slider: Entity<NyaSliderState>,
    value: Option<f32>,
    dragging: bool,
}

impl RenderOnce for Timeline {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        if let Some(value) = self.value
            && !self.dragging
            && self.slider.read(cx).value() != NyaSliderValue::Single(value)
        {
            self.slider
                .update(cx, |slider, cx| slider.set_value(value, window, cx));
        }
        NyaSlider::new(&self.slider)
            .disabled(self.value.is_none())
            .w_full()
    }
}

fn timestamp(at: Duration) -> String {
    let s = at.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

const SPEEDS: [f64; 6] = [0.25, 0.5, 1., 2., 4., 8.];

impl NyaTermApp {
    pub(in crate::features) fn playback_key(
        &mut self,
        id: &str,
        key: &str,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(p) = self.recording.playbacks.get(id) else {
            return;
        };
        match key {
            "space" | " " if p.finished => self.restart_recording_playback(id, cx),
            "space" | " " => {
                self.recording.toggle_playback_pause(id);
            }
            "left" | "right" => {
                let by = Duration::from_secs(if shift { 30 } else { 5 });
                let pos = if key == "left" {
                    p.position.saturating_sub(by)
                } else {
                    p.position.saturating_add(by)
                };
                self.seek_playback(id, pos, false, cx);
            }
            "home" => self.restart_recording_playback(id, cx),
            "[" | "]" | "speed" => {
                let index = SPEEDS.iter().position(|&v| v == p.speed).unwrap_or(2);
                let next = match key {
                    "[" => index.saturating_sub(1),
                    "]" => (index + 1).min(SPEEDS.len() - 1),
                    _ => (index + 1) % SPEEDS.len(),
                };
                self.recording.set_playback_speed(id, SPEEDS[next]);
            }
            "s" | "skip" => self.recording.skip_idle(id),
            "m" | "marker" => {
                if let Some(next) = p
                    .metadata
                    .as_ref()
                    .and_then(|m| m.markers.iter().find(|at| **at > p.position))
                {
                    self.seek_playback(id, *next, false, cx);
                }
            }
            "f" => window.toggle_fullscreen(),
            "fit" | "0" | "+" | "=" | "-" => {
                let (w, h) = self.terminal_cell_size();
                let scale = self.playback_scale(id, w, h);
                if let Some(p) = self.recording.playbacks.get_mut(id) {
                    p.zoom = match key {
                        "+" | "=" => Some((scale * 1.25).min(2.)),
                        "-" => Some((scale / 1.25).max(0.05)),
                        "0" => None,
                        _ if p.zoom.is_some() => None,
                        _ => Some(1.),
                    };
                }
                self.sync_terminal_surface_paint(id, cx);
            }
            _ => return,
        }
        cx.notify();
    }

    pub(in crate::features) fn playback_scale(&self, id: &str, cell_w: f32, cell_h: f32) -> f32 {
        let Some(p) = self.recording.playbacks.get(id) else {
            return 1.;
        };
        if let Some(zoom) = p.zoom {
            return zoom;
        }
        let Some(bounds) = self.recorded_terminal_surface_bounds_for_session(Some(id)) else {
            return 1.;
        };
        let Some((cols, rows)) = self.terminal.session_grid_size(id) else {
            return 1.;
        };
        let gutter = self.terminal_gutter_width_px_for_session(Some(id))
            + self.terminal_wrap_marker_width_px();
        let width = (f32::from(bounds.size.width) - gutter).max(1.);
        let height = f32::from(bounds.size.height);
        if width <= 0. || height <= 0. {
            return 1.;
        }
        (width / (cols.max(1) as f32 * cell_w))
            .min(height / (rows.max(1) as f32 * cell_h))
            .clamp(0.05, 1.)
    }

    pub(in crate::features) fn playback_scroll_size(&self, id: &str) -> Option<(f32, f32)> {
        let zoom = self.recording.playbacks.get(id)?.zoom?;
        let (cols, rows) = self.terminal.session_grid_size(id)?;
        let (w, h) = self.terminal_cell_size();
        let gutter = self.terminal_gutter_width_px_for_session(Some(id))
            + self.terminal_wrap_marker_width_px();
        Some((
            ((cols as f32 * w + gutter) * zoom).ceil() + 12.,
            (rows as f32 * h * zoom).ceil(),
        ))
    }

    pub(in crate::features) fn playback_bar(
        &self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(p) = self.recording.playbacks.get(id) else {
            return div().into_any_element();
        };
        let palette = self.theme_palette();
        let duration = p.metadata.as_ref().map(|m| m.duration);
        let width = self
            .recorded_terminal_surface_bounds_for_session(Some(id))
            .map_or(650., |b| f32::from(b.size.width));
        let value = duration.filter(|d| !d.is_zero()).map(|d| {
            (10000. * p.position.as_secs_f64() / d.as_secs_f64()).clamp(0., 10000.) as f32
        });
        let timeline = Timeline {
            slider: p.slider.clone(),
            value,
            dragging: p.dragging,
        };
        let position = if p.dragging
            && let Some(d) = duration
            && let NyaSliderValue::Single(v) = p.slider.read(cx).value()
        {
            d.mul_f64(f64::from(v) / 10000.)
        } else {
            p.position
        };
        let action = |key: &'static str| {
            let id = id.to_string();
            cx.listener(move |app, _: &gpui::ClickEvent, window, cx| {
                cx.stop_propagation();
                app.playback_key(&id, key, false, window, cx);
                app.focus_terminal_input(window, cx);
            })
        };
        let icon = |key: &'static str, path: &'static str, label: String| {
            NyaIconButton::new(format!("cast-{id}-{key}"), path)
                .size(px(26.))
                .icon_size(px(15.))
                .tooltip(label)
                .on_click(action(key))
        };
        let play = if p.finished {
            "icons/fe/refresh.svg"
        } else if p.paused {
            "icons/play.svg"
        } else {
            "icons/transfer/pause.svg"
        };
        let title = if p.finished {
            t!("recording.restartPlayback")
        } else {
            t!("recording.pauseResume")
        };
        let time = format!(
            "{} / {}",
            timestamp(position),
            duration.map(timestamp).unwrap_or_else(|| "--:--".into())
        );
        div()
            .debug_selector(|| "recording-playback-controls".into())
            .w_full()
            .min_w_0()
            .flex_none()
            .flex()
            .flex_col()
            .px_2()
            .py_1()
            .border_t_1()
            .border_color(rgb(palette.border))
            .bg(rgb(palette.surface))
            .text_color(rgb(palette.text))
            .text_xs()
            .when_some(p.error, |el, line| {
                el.child(div().text_color(rgb(palette.warning)).child(if line == 0 {
                    t!("recording.playbackOpenFailed")
                } else {
                    t!("recording.damaged", line = line)
                }))
            })
            .child(timeline)
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .flex_wrap()
                    .child(icon("space", play, format!("{title} · Space")))
                    .when(width > 400., |el| {
                        el.child(
                            NyaButton::new(format!("cast-{id}-back"), "−5s")
                                .compact()
                                .on_click(action("left")),
                        )
                        .child(
                            NyaButton::new(format!("cast-{id}-next"), "+5s")
                                .compact()
                                .on_click(action("right")),
                        )
                    })
                    .child(div().flex_none().child(time))
                    .child(div().flex_1().min_w_0())
                    .when(
                        width > 620. && p.metadata.as_ref().is_some_and(|m| m.input_bytes > 0),
                        |el| {
                            el.child(
                                div()
                                    .text_color(rgb(palette.warning))
                                    .child(t!("recording.inputPresent")),
                            )
                        },
                    )
                    .when(
                        width > 480.
                            && p.metadata
                                .as_ref()
                                .is_some_and(|m| m.markers.iter().any(|at| *at > p.position)),
                        |el| {
                            el.child(
                                NyaButton::new(
                                    format!("cast-{id}-marker"),
                                    t!("recording.nextMarker"),
                                )
                                .compact()
                                .on_click(action("marker")),
                            )
                        },
                    )
                    .when(width > 350., |el| {
                        el.child(
                            icon(
                                "skip",
                                "icons/fe/forward.svg",
                                format!("{} · S", t!("recording.skipIdle")),
                            )
                            .disabled(p.finished),
                        )
                    })
                    .child(
                        NyaButton::new(format!("cast-{id}-speed"), format!("{}×", p.speed))
                            .compact()
                            .on_click(action("speed")),
                    )
                    .when(width > 320., |el| {
                        el.child(
                            icon(
                                "fit",
                                "icons/menu/fit.svg",
                                format!("{} · − / + / 0", t!("recording.fit")),
                            )
                            .selected(p.zoom.is_none()),
                        )
                    })
                    .when(width > 260., |el| {
                        el.child(icon(
                            "f",
                            "icons/session/fullscreen.svg",
                            format!("{} · F", t!("recording.fullscreen")),
                        ))
                    }),
            )
            .into_any_element()
    }
}
