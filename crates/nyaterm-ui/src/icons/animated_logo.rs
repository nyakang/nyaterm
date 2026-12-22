use std::rc::Rc;
use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, App, ClickEvent, ElementId, FillOptions, FillRule, Hsla,
    InteractiveElement as _, IntoElement, LineCap, LineJoin, ParentElement as _, Path, PathBuilder,
    PathStyle, Pixels, Point, RenderOnce, SharedString, StatefulInteractiveElement as _,
    StrokeOptions, Styled as _, Window, canvas, div, linear_color_stop, linear_gradient, point, px,
    rgb,
};
use nyaterm_core::themes::appearance::AppIconColor;

use crate::theme::ThemePalette;

/// Total duration of the About dialog entrance choreography (`0–1170 ms`).
pub const ABOUT_ENTRANCE_DURATION: Duration = Duration::from_millis(1170);

/// Time within the entrance choreography when the cat logo reaches its static pose (`960 ms`).
pub const ABOUT_LOGO_SETTLE_DURATION: Duration = Duration::from_millis(960);

/// Duration of the one-shot click-to-blink easter egg (`300 ms`).
pub const ABOUT_BLINK_DURATION: Duration = Duration::from_millis(300);

const ENTRANCE_TOTAL_MS: f32 = 1170.0;
const STROKE_END_MS: f32 = 720.0;
const STROKE_FADE_IN_END_MS: f32 = 60.0;
const STROKE_FADE_OUT_START_MS: f32 = 540.0;
const FILL_START_MS: f32 = 280.0;
const FILL_END_MS: f32 = 760.0;
const SCALE_END_MS: f32 = 960.0;
const EYE_START_MS: f32 = 650.0;
const EYE_END_MS: f32 = 950.0;
const BRAND_TITLE_START_MS: f32 = 730.0;
const BRAND_TITLE_END_MS: f32 = 1100.0;
const BRAND_META_START_MS: f32 = 790.0;
const BRAND_META_END_MS: f32 = 1170.0;

pub(in crate::icons::animated_logo) const VIEWBOX_SIZE: f32 = 1024.0;
pub(in crate::icons::animated_logo) const CAT_PIVOT_X: f32 = 512.0;
pub(in crate::icons::animated_logo) const CAT_PIVOT_Y: f32 = 518.0;
pub(in crate::icons::animated_logo) const LEFT_EYE_CX: f32 = 420.0;
pub(in crate::icons::animated_logo) const RIGHT_EYE_CX: f32 = 604.0;
pub(in crate::icons::animated_logo) const EYE_CY: f32 = 558.0;
pub(in crate::icons::animated_logo) const EYE_RADIUS: f32 = 44.0;
const STROKE_WIDTH_VIEWBOX: f32 = 28.0;
pub(in crate::icons::animated_logo) const ELLIPSE_KAPPA: f32 = 0.552_284_8;

mod mascot;
pub use mascot::{
    CatEarPose, CatEyePose, CatMascotAnimation, CatMascotAnimationKind, CatMascotDeck,
    CatMascotPlayback, CatMascotPose, NyaAnimatedLogoMark, build_mascot_fill_path,
};

/// Playback mode for [`NyaAnimatedAppIcon`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AboutLogoPlayback {
    /// Plays the `0–960 ms` logo portion of the `1170 ms` About entrance once, then holds static.
    Entrance,
    /// Plays a `300 ms` gentle blink keyed by generation, then holds static.
    Blink(u64),
    /// Renders the static settled logo immediately without scheduling animation frames.
    Static,
}

/// Deterministic geometric pose of the `logo.svg` cat mark at a single instant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AboutLogoPose {
    /// Symmetric contour draw progress (`0.0..=1.0`).
    pub stroke_progress: f32,
    /// Opacity multiplier for the contour stroke (`0.0` at rest so the silhouette stays exact).
    pub stroke_opacity: f32,
    /// Opacity multiplier for the filled cat silhouette (`1.0` at rest).
    pub fill_opacity: f32,
    /// Uniform scale factor around `(512, 518)` (`1.0` at rest).
    pub scale: f32,
    /// Vertical offset in `1024` viewBox units (`0.0` at rest).
    pub offset_y: f32,
    /// Horizontal semi-axis of each eye cutout in `1024` viewBox units (`44.0` at rest).
    pub eye_rx: f32,
    /// Vertical semi-axis of each eye cutout in `1024` viewBox units (`0.0` closed, `44.0` at rest).
    pub eye_ry: f32,
}

impl AboutLogoPose {
    /// The resting pose, matching `crates/nyaterm-app/assets/icons/logo.svg`.
    pub const fn settled() -> Self {
        Self {
            stroke_progress: 1.0,
            stroke_opacity: 0.0,
            fill_opacity: 1.0,
            scale: 1.0,
            offset_y: 0.0,
            eye_rx: EYE_RADIUS,
            eye_ry: EYE_RADIUS,
        }
    }

    /// Evaluates the entrance choreography from normalized progress over [`ABOUT_ENTRANCE_DURATION`].
    pub fn entrance(progress: f32) -> Self {
        Self::entrance_at_ms(progress.clamp(0.0, 1.0) * ENTRANCE_TOTAL_MS)
    }

    /// Evaluates the entrance choreography at an explicit elapsed millisecond timestamp.
    pub fn entrance_at_ms(elapsed_ms: f32) -> Self {
        let ms = elapsed_ms.clamp(0.0, ENTRANCE_TOTAL_MS);
        if ms >= SCALE_END_MS {
            return Self::settled();
        }

        let stroke_u = window_progress(ms, 0.0, STROKE_END_MS);
        let stroke_progress = 0.25 * stroke_u + 0.75 * smoothstep_unit(stroke_u);
        let stroke_fade_in = smoothstep(0.0, STROKE_FADE_IN_END_MS, ms);
        let stroke_fade_out = 1.0 - smoothstep(STROKE_FADE_OUT_START_MS, FILL_END_MS, ms);
        let stroke_opacity = (stroke_fade_in * stroke_fade_out).clamp(0.0, 1.0);

        let fill_opacity = ease_out_cubic(window_progress(ms, FILL_START_MS, FILL_END_MS));

        // C1-smooth rise to a restrained 1.032 peak at ~672 ms, settling to 1.000 by 960 ms.
        let scale_u = window_progress(ms, 0.0, SCALE_END_MS);
        let (scale, offset_y) = if scale_u <= 0.70 {
            let t = ease_out_cubic(scale_u / 0.70);
            (lerp(0.88, 1.032, t), lerp(18.0, -5.0, t))
        } else {
            let t = smoothstep_unit((scale_u - 0.70) / 0.30);
            (lerp(1.032, 1.0, t), lerp(-5.0, 0.0, t))
        };

        let (eye_rx, eye_ry) = if ms <= EYE_START_MS {
            (38.0, 0.0)
        } else if ms >= EYE_END_MS {
            (EYE_RADIUS, EYE_RADIUS)
        } else {
            let eye_u = window_progress(ms, EYE_START_MS, EYE_END_MS);
            let rx = lerp(38.0, EYE_RADIUS, ease_out_cubic(eye_u));
            let open = if eye_u <= 0.72 {
                lerp(0.0, 1.045, ease_out_cubic(eye_u / 0.72))
            } else {
                lerp(1.045, 1.0, smoothstep_unit((eye_u - 0.72) / 0.28))
            };
            (rx, EYE_RADIUS * open)
        };

        Self {
            stroke_progress,
            stroke_opacity,
            fill_opacity,
            scale,
            offset_y,
            eye_rx,
            eye_ry,
        }
    }

    /// Evaluates the `300 ms` gentle cat blink from normalized progress (`0.0..=1.0`).
    pub fn blink(progress: f32) -> Self {
        let u = progress.clamp(0.0, 1.0);
        if u <= 0.0 || u >= 1.0 {
            return Self::settled();
        }

        let open = if u < 0.36 {
            1.0 - smoothstep_unit(u / 0.36)
        } else if u < 0.46 {
            0.0
        } else {
            ease_out_cubic((u - 0.46) / 0.54)
        };

        let closed = 1.0 - open;
        Self {
            stroke_progress: 1.0,
            stroke_opacity: 0.0,
            fill_opacity: 1.0,
            scale: 1.0 - 0.012 * closed,
            offset_y: 3.0 * closed,
            eye_rx: EYE_RADIUS * (0.94 + 0.06 * open),
            eye_ry: EYE_RADIUS * open,
        }
    }
}

/// Opacity and non-reflowing vertical offset for the About brand text (`730–1170 ms`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AboutBrandReveal {
    pub title_opacity: f32,
    pub title_offset_y_px: f32,
    pub meta_opacity: f32,
    pub meta_offset_y_px: f32,
}

impl AboutBrandReveal {
    pub const fn settled() -> Self {
        Self {
            title_opacity: 1.0,
            title_offset_y_px: 0.0,
            meta_opacity: 1.0,
            meta_offset_y_px: 0.0,
        }
    }

    pub fn entrance(progress: f32) -> Self {
        Self::entrance_at_ms(progress.clamp(0.0, 1.0) * ENTRANCE_TOTAL_MS)
    }

    pub fn entrance_at_ms(elapsed_ms: f32) -> Self {
        let ms = elapsed_ms.clamp(0.0, ENTRANCE_TOTAL_MS);
        if ms >= BRAND_META_END_MS {
            return Self::settled();
        }
        let title_t = ease_out_cubic(window_progress(
            ms,
            BRAND_TITLE_START_MS,
            BRAND_TITLE_END_MS,
        ));
        let meta_t = ease_out_cubic(window_progress(ms, BRAND_META_START_MS, BRAND_META_END_MS));
        Self {
            title_opacity: title_t,
            title_offset_y_px: (1.0 - title_t) * 5.0,
            meta_opacity: meta_t,
            meta_offset_y_px: (1.0 - meta_t) * 5.0,
        }
    }
}

#[derive(Clone, Copy)]
enum ContourSegment {
    Cubic([f32; 2], [f32; 2], [f32; 2]),
    Line([f32; 2]),
}

/// Exact right-half silhouette from `crates/nyaterm-app/assets/icons/logo.svg`,
/// running from bottom chin `(512, 826)` up the right cheek and ear to forehead `(512, 299)`.
/// The left half is the exact mirror `x' = 1024 - x`.
const RIGHT_HALF_CONTOUR_START: [f32; 2] = [512.0, 826.0];
const RIGHT_HALF_CONTOUR: [ContourSegment; 8] = [
    ContourSegment::Cubic([662.0, 826.0], [786.0, 724.0], [808.0, 590.0]),
    ContourSegment::Cubic([816.0, 541.0], [809.0, 491.0], [788.0, 448.0]),
    ContourSegment::Cubic([773.0, 417.0], [765.0, 385.0], [765.0, 350.0]),
    ContourSegment::Cubic([765.0, 307.0], [767.0, 267.0], [753.0, 226.0]),
    ContourSegment::Cubic([745.0, 202.0], [727.0, 187.0], [704.0, 183.0]),
    ContourSegment::Cubic([676.0, 178.0], [649.0, 193.0], [620.0, 220.0]),
    ContourSegment::Line([560.0, 278.0]),
    ContourSegment::Cubic([546.0, 292.0], [529.0, 299.0], [512.0, 299.0]),
];

/// Closed left-half continuation from forehead `(512, 299)` back down to chin `(512, 826)`,
/// matching lines 12–20 of `logo.svg` verbatim.
const LEFT_HALF_CONTINUATION: [ContourSegment; 8] = [
    ContourSegment::Cubic([495.0, 299.0], [478.0, 292.0], [464.0, 278.0]),
    ContourSegment::Line([404.0, 220.0]),
    ContourSegment::Cubic([375.0, 193.0], [348.0, 178.0], [320.0, 183.0]),
    ContourSegment::Cubic([297.0, 187.0], [279.0, 202.0], [271.0, 226.0]),
    ContourSegment::Cubic([257.0, 267.0], [259.0, 307.0], [259.0, 350.0]),
    ContourSegment::Cubic([259.0, 385.0], [251.0, 417.0], [236.0, 448.0]),
    ContourSegment::Cubic([215.0, 491.0], [208.0, 541.0], [216.0, 590.0]),
    ContourSegment::Cubic([238.0, 724.0], [362.0, 826.0], [512.0, 826.0]),
];

fn half_contour_length_viewbox() -> f32 {
    static LENGTH: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *LENGTH.get_or_init(|| {
        let mut total = 0.0_f32;
        let mut p0 = RIGHT_HALF_CONTOUR_START;
        for segment in RIGHT_HALF_CONTOUR {
            match segment {
                ContourSegment::Line(p1) => {
                    total += (p1[0] - p0[0]).hypot(p1[1] - p0[1]);
                    p0 = p1;
                }
                ContourSegment::Cubic(c1, c2, p3) => {
                    const STEPS: usize = 64;
                    let mut prev = p0;
                    for step in 1..=STEPS {
                        let t = step as f32 / STEPS as f32;
                        let next = eval_cubic(p0, c1, c2, p3, t);
                        total += (next[0] - prev[0]).hypot(next[1] - prev[1]);
                        prev = next;
                    }
                    p0 = p3;
                }
            }
        }
        total
    })
}

fn eval_cubic(p0: [f32; 2], c1: [f32; 2], c2: [f32; 2], p3: [f32; 2], t: f32) -> [f32; 2] {
    let mt = 1.0 - t;
    let b0 = mt * mt * mt;
    let b1 = 3.0 * mt * mt * t;
    let b2 = 3.0 * mt * t * t;
    let b3 = t * t * t;
    [
        b0 * p0[0] + b1 * c1[0] + b2 * c2[0] + b3 * p3[0],
        b0 * p0[1] + b1 * c1[1] + b2 * c2[1] + b3 * p3[1],
    ]
}

struct LogoMapper {
    origin: Point<Pixels>,
    unit: f32,
    scale: f32,
    offset_y: f32,
}

impl LogoMapper {
    fn new(origin: Point<Pixels>, side_px: f32, pose: AboutLogoPose) -> Self {
        Self {
            origin,
            unit: side_px / VIEWBOX_SIZE,
            scale: pose.scale,
            offset_y: pose.offset_y,
        }
    }

    #[inline]
    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        let vx = CAT_PIVOT_X + (x - CAT_PIVOT_X) * self.scale;
        let vy = CAT_PIVOT_Y + (y - CAT_PIVOT_Y) * self.scale + self.offset_y;
        point(
            self.origin.x + px(vx * self.unit),
            self.origin.y + px(vy * self.unit),
        )
    }

    #[inline]
    fn scaled_len(&self, viewbox_len: f32) -> f32 {
        viewbox_len * self.unit * self.scale
    }
}

#[inline]
fn push_svg_cubic(
    builder: &mut PathBuilder,
    mapper: &LogoMapper,
    c1: [f32; 2],
    c2: [f32; 2],
    to: [f32; 2],
) {
    // GPUI's `cubic_bezier_to` takes `(to, control_a, control_b)`.
    builder.cubic_bezier_to(
        mapper.at(to[0], to[1]),
        mapper.at(c1[0], c1[1]),
        mapper.at(c2[0], c2[1]),
    );
}

fn append_closed_outer_silhouette(builder: &mut PathBuilder, mapper: &LogoMapper) {
    builder.move_to(mapper.at(RIGHT_HALF_CONTOUR_START[0], RIGHT_HALF_CONTOUR_START[1]));
    for segment in RIGHT_HALF_CONTOUR {
        match segment {
            ContourSegment::Cubic(c1, c2, to) => push_svg_cubic(builder, mapper, c1, c2, to),
            ContourSegment::Line(to) => builder.line_to(mapper.at(to[0], to[1])),
        }
    }
    for segment in LEFT_HALF_CONTINUATION {
        match segment {
            ContourSegment::Cubic(c1, c2, to) => push_svg_cubic(builder, mapper, c1, c2, to),
            ContourSegment::Line(to) => builder.line_to(mapper.at(to[0], to[1])),
        }
    }
    builder.close();
}

fn append_eye_ellipse(
    builder: &mut PathBuilder,
    mapper: &LogoMapper,
    cx: f32,
    cy: f32,
    rx: f32,
    ry: f32,
) {
    let kx = rx * ELLIPSE_KAPPA;
    let ky = ry * ELLIPSE_KAPPA;
    builder.move_to(mapper.at(cx, cy - ry));
    push_svg_cubic(
        builder,
        mapper,
        [cx + kx, cy - ry],
        [cx + rx, cy - ky],
        [cx + rx, cy],
    );
    push_svg_cubic(
        builder,
        mapper,
        [cx + rx, cy + ky],
        [cx + kx, cy + ry],
        [cx, cy + ry],
    );
    push_svg_cubic(
        builder,
        mapper,
        [cx - kx, cy + ry],
        [cx - rx, cy + ky],
        [cx - rx, cy],
    );
    push_svg_cubic(
        builder,
        mapper,
        [cx - rx, cy - ky],
        [cx - kx, cy - ry],
        [cx, cy - ry],
    );
    builder.close();
}

/// Builds the even-odd filled cat silhouette (with animated eye cutouts when open) if visible.
pub fn build_cat_fill_path(
    origin: Point<Pixels>,
    side_px: f32,
    pose: AboutLogoPose,
) -> Option<Path> {
    if side_px <= 0.0 || pose.fill_opacity <= 0.001 {
        return None;
    }
    let mapper = LogoMapper::new(origin, side_px, pose);
    let mut builder = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
        fill_rule: FillRule::EvenOdd,
    }));
    append_closed_outer_silhouette(&mut builder, &mapper);

    if pose.eye_ry >= 1.0 && pose.eye_rx >= 1.0 {
        for eye_cx in [LEFT_EYE_CX, RIGHT_EYE_CX] {
            append_eye_ellipse(
                &mut builder,
                &mapper,
                eye_cx,
                EYE_CY,
                pose.eye_rx,
                pose.eye_ry,
            );
        }
    }
    builder.build().ok()
}

/// Builds the bilateral progressive contour stroke (`0–720 ms`) if visible.
///
/// Both symmetric halves are emitted into a single `NonZero`-filled stroke outline so
/// their meeting caps at chin `(512, 826)` and forehead `(512, 299)` never double-blend alpha.
pub fn build_cat_stroke_path(
    origin: Point<Pixels>,
    side_px: f32,
    pose: AboutLogoPose,
) -> Option<Path> {
    if side_px <= 0.0 || pose.stroke_opacity <= 0.001 || pose.stroke_progress <= 0.001 {
        return None;
    }
    let mapper = LogoMapper::new(origin, side_px, pose);
    let line_width = mapper.scaled_len(STROKE_WIDTH_VIEWBOX).max(1.0);
    let mut builder =
        PathBuilder::stroke(px(line_width)).with_style(PathStyle::Stroke(StrokeOptions {
            line_width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            miter_limit: 4.0,
        }));

    if pose.stroke_progress >= 0.998 {
        append_closed_outer_silhouette(&mut builder, &mapper);
        return builder.build().ok();
    }

    // Emit right and left halves from chin `(512, 826)` to forehead `(512, 299)`.
    for mirror in [false, true] {
        let mx = |x: f32| if mirror { VIEWBOX_SIZE - x } else { x };
        builder.move_to(mapper.at(mx(RIGHT_HALF_CONTOUR_START[0]), RIGHT_HALF_CONTOUR_START[1]));
        for segment in RIGHT_HALF_CONTOUR {
            match segment {
                ContourSegment::Cubic(c1, c2, to) => push_svg_cubic(
                    &mut builder,
                    &mapper,
                    [mx(c1[0]), c1[1]],
                    [mx(c2[0]), c2[1]],
                    [mx(to[0]), to[1]],
                ),
                ContourSegment::Line(to) => builder.line_to(mapper.at(mx(to[0]), to[1])),
            }
        }
    }

    let half_len_px = mapper.scaled_len(half_contour_length_viewbox());
    let drawn_px = (pose.stroke_progress * half_len_px).max(0.5);
    let gap_px = (half_len_px * 1.5).max(1.0);
    builder = builder.dash_array(&[px(drawn_px), px(gap_px)]);
    builder.build().ok()
}

fn paint_cat_mark(
    bounds: gpui::Bounds<Pixels>,
    mark_color: Hsla,
    pose: AboutLogoPose,
    window: &mut Window,
) {
    let side_px = f32::from(bounds.size.width.min(bounds.size.height));
    if let Some(fill_path) = build_cat_fill_path(bounds.origin, side_px, pose) {
        window.paint_path(fill_path, mark_color.opacity(pose.fill_opacity));
    }
    if let Some(stroke_path) = build_cat_stroke_path(bounds.origin, side_px, pose) {
        window.paint_path(stroke_path, mark_color.opacity(pose.stroke_opacity));
    }
}

pub(in crate::icons::animated_logo) type LogoClickHandler =
    Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Animated NyaTerm brand icon using the real `icons/logo.svg` silhouette and
/// matching [`super::nyaterm_app_icon`]'s gradient tile and mark tint.
#[derive(IntoElement)]
pub struct NyaAnimatedAppIcon {
    id: ElementId,
    palette: ThemePalette,
    color: AppIconColor,
    size_px: f32,
    playback: AboutLogoPlayback,
    debug_selector: Option<SharedString>,
    on_click: Option<LogoClickHandler>,
}

impl NyaAnimatedAppIcon {
    pub fn new(
        id: impl Into<ElementId>,
        palette: ThemePalette,
        color: AppIconColor,
        size_px: f32,
        playback: AboutLogoPlayback,
    ) -> Self {
        Self {
            id: id.into(),
            palette,
            color,
            size_px,
            playback,
            debug_selector: None,
            on_click: None,
        }
    }

    pub fn debug_selector(mut self, selector: impl Into<SharedString>) -> Self {
        self.debug_selector = Some(selector.into());
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for NyaAnimatedAppIcon {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = self
            .color
            .colors([self.palette.primary, self.palette.primary_hover]);
        let [start, end] = colors.gradient;
        let mark_color: Hsla = rgb(colors.mark).into();
        let size_px = self.size_px;
        let playback = if cx.reduce_motion() {
            AboutLogoPlayback::Static
        } else {
            self.playback
        };

        let mark = match playback {
            AboutLogoPlayback::Static => canvas(
                |_, _, _| {},
                move |bounds, (), window, _| {
                    paint_cat_mark(bounds, mark_color, AboutLogoPose::settled(), window);
                },
            )
            .size_full()
            .into_any_element(),
            AboutLogoPlayback::Entrance => div()
                .size_full()
                .with_animation(
                    "about-logo-entrance",
                    Animation::new(ABOUT_ENTRANCE_DURATION),
                    move |shell, progress| {
                        let pose = AboutLogoPose::entrance(progress);
                        shell.child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, (), window, _| {
                                    paint_cat_mark(bounds, mark_color, pose, window);
                                },
                            )
                            .size_full(),
                        )
                    },
                )
                .into_any_element(),
            AboutLogoPlayback::Blink(generation) => div()
                .size_full()
                .with_animation(
                    ("about-logo-blink", generation),
                    Animation::new(ABOUT_BLINK_DURATION),
                    move |shell, progress| {
                        let pose = AboutLogoPose::blink(progress);
                        shell.child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, (), window, _| {
                                    paint_cat_mark(bounds, mark_color, pose, window);
                                },
                            )
                            .size_full(),
                        )
                    },
                )
                .into_any_element(),
        };

        let mut container = div()
            .id(self.id)
            .size(px(size_px))
            .flex_none()
            .overflow_hidden()
            .rounded(px(size_px * 0.1875))
            .flex()
            .items_center()
            .justify_center()
            .bg(linear_gradient(
                135.,
                linear_color_stop(rgb(start), 0.),
                linear_color_stop(rgb(end), 1.),
            ))
            .child(mark);

        if let Some(selector) = self.debug_selector {
            container = container.debug_selector(move || selector.to_string());
        }
        if let Some(on_click) = self.on_click {
            container = container
                .cursor_pointer()
                .on_click(move |event, window, cx| on_click(event, window, cx));
        }

        container
    }
}

#[inline]
pub(in crate::icons::animated_logo) fn window_progress(ms: f32, start_ms: f32, end_ms: f32) -> f32 {
    if ms <= start_ms {
        0.0
    } else if ms >= end_ms {
        1.0
    } else {
        (ms - start_ms) / (end_ms - start_ms)
    }
}

#[inline]
pub(in crate::icons::animated_logo) fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[inline]
pub(in crate::icons::animated_logo) fn smoothstep_unit(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[inline]
pub(in crate::icons::animated_logo) fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    smoothstep_unit(window_progress(x, edge0, edge1))
}

#[inline]
pub(in crate::icons::animated_logo) fn ease_out_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use gpui::{
        AppContext as _, Context, HeadlessAppContext, NoopTextSystem, Render, Window, font, point,
        px, size,
    };
    use nyaterm_core::themes::appearance::AppIconColor;

    use crate::icons::animated_logo::{
        ABOUT_BLINK_DURATION, ABOUT_ENTRANCE_DURATION, AboutBrandReveal, AboutLogoPlayback,
        AboutLogoPose, NyaAnimatedAppIcon, build_cat_fill_path, build_cat_stroke_path,
    };
    use crate::{apply_component_theme, theme_palette};

    #[test]
    fn entrance_timeline_follows_contour_fill_eye_scale_and_brand_stages() {
        let at_start = AboutLogoPose::entrance_at_ms(0.0);
        assert_eq!(at_start.stroke_progress, 0.0);
        assert_eq!(at_start.fill_opacity, 0.0);
        assert_eq!(at_start.eye_ry, 0.0);
        assert!(at_start.scale < 1.0);

        // 200 ms: contour is actively drawing, body has not started filling, eyes remain closed.
        let contour_only = AboutLogoPose::entrance_at_ms(200.0);
        assert!(contour_only.stroke_progress > 0.05 && contour_only.stroke_progress < 0.5);
        assert!(contour_only.stroke_opacity > 0.9);
        assert_eq!(contour_only.fill_opacity, 0.0);
        assert_eq!(contour_only.eye_ry, 0.0);

        // 500 ms: contour and solid fill overlap while eyes are still closed.
        let forming = AboutLogoPose::entrance_at_ms(500.0);
        assert!(forming.stroke_progress > 0.65);
        assert!(forming.stroke_opacity > 0.5);
        assert!(forming.fill_opacity > 0.5 && forming.fill_opacity < 1.0);
        assert_eq!(forming.eye_ry, 0.0);

        // 720 ms: contour finishes, elastic scale overshoots slightly, eyes are opening.
        let waking = AboutLogoPose::entrance_at_ms(720.0);
        assert!((waking.stroke_progress - 1.0).abs() < 1e-4);
        assert!(waking.fill_opacity > 0.95);
        assert!(
            waking.scale > 1.0,
            "expected subtle elastic overshoot around 720ms"
        );
        assert!(waking.eye_ry > 10.0 && waking.eye_ry < 44.0);

        // 760 ms: fill is complete and contour stroke has completely faded out so silhouette is exact.
        let filled = AboutLogoPose::entrance_at_ms(760.0);
        assert_eq!(filled.fill_opacity, 1.0);
        assert_eq!(filled.stroke_opacity, 0.0);

        // 960 ms+: logo is completely settled at the exact static SVG geometry.
        assert_eq!(
            AboutLogoPose::entrance_at_ms(960.0),
            AboutLogoPose::settled()
        );
        assert_eq!(AboutLogoPose::entrance(1.0), AboutLogoPose::settled());

        // Brand text reveal spans 730–1170 ms.
        let before_brand = AboutBrandReveal::entrance_at_ms(725.0);
        assert_eq!(before_brand.title_opacity, 0.0);
        assert_eq!(before_brand.meta_opacity, 0.0);
        assert!(before_brand.title_offset_y_px > 0.0);

        let mid_brand = AboutBrandReveal::entrance_at_ms(920.0);
        assert!(mid_brand.title_opacity > mid_brand.meta_opacity);
        assert!(mid_brand.meta_opacity > 0.0 && mid_brand.meta_opacity < 1.0);

        assert_eq!(
            AboutBrandReveal::entrance_at_ms(1170.0),
            AboutBrandReveal::settled()
        );
    }

    #[test]
    fn blink_closes_eyes_at_midpoint_and_restores_exact_settled_pose() {
        assert_eq!(AboutLogoPose::blink(0.0), AboutLogoPose::settled());
        assert_eq!(AboutLogoPose::blink(1.0), AboutLogoPose::settled());

        let closing = AboutLogoPose::blink(0.20);
        assert!(closing.eye_ry > 0.0 && closing.eye_ry < 44.0);
        assert_eq!(closing.stroke_opacity, 0.0);
        assert_eq!(closing.fill_opacity, 1.0);

        let closed = AboutLogoPose::blink(0.40);
        assert_eq!(closed.eye_ry, 0.0);

        let reopening = AboutLogoPose::blink(0.75);
        assert!(reopening.eye_ry > 20.0 && reopening.eye_ry < 44.0);
    }

    #[test]
    fn cat_paths_build_symmetrically_across_all_animation_stages() {
        let origin = point(px(0.), px(0.));

        assert!(build_cat_stroke_path(origin, 96.0, AboutLogoPose::entrance_at_ms(0.0)).is_none());
        assert!(build_cat_fill_path(origin, 96.0, AboutLogoPose::entrance_at_ms(0.0)).is_none());

        for ms in [60.0, 240.0, 480.0, 719.0] {
            let pose = AboutLogoPose::entrance_at_ms(ms);
            let stroke = build_cat_stroke_path(origin, 96.0, pose).expect("visible stroke path");
            let bounds = stroke.bounds();
            let center_x = f32::from(bounds.origin.x + bounds.right()) * 0.5;
            assert!(
                (center_x - 48.0).abs() < 0.5,
                "bilateral contour stroke should stay centered at {ms}ms, got {center_x}"
            );
        }

        let settled = build_cat_fill_path(origin, 96.0, AboutLogoPose::settled())
            .expect("settled cat silhouette path");
        let bounds = settled.bounds();
        let center_x = f32::from(bounds.origin.x + bounds.right()) * 0.5;
        assert!((center_x - 48.0).abs() < 0.25);
        assert!(bounds.size.width > px(50.) && bounds.size.width < px(65.));
        assert!(bounds.size.height > px(55.) && bounds.size.height < px(68.));
        assert!(build_cat_stroke_path(origin, 96.0, AboutLogoPose::settled()).is_none());
    }

    struct LogoFixture {
        playback: AboutLogoPlayback,
    }

    impl Render for LogoFixture {
        fn render(
            &mut self,
            _window: &mut Window,
            _cx: &mut Context<Self>,
        ) -> impl gpui::IntoElement {
            NyaAnimatedAppIcon::new(
                "about-logo",
                theme_palette("github-dark"),
                AppIconColor::Theme,
                96.0,
                self.playback,
            )
        }
    }

    #[test]
    fn animated_icon_draws_across_entrance_blink_and_reduced_motion() {
        for reduce_motion in [false, true] {
            let mut cx = HeadlessAppContext::new(Arc::new(NoopTextSystem::new()));
            cx.update(|cx| {
                gpui_kit::init(cx);
                apply_component_theme(theme_palette("github-dark"), font("Arial"), px(12.), cx);
                cx.set_reduce_motion(reduce_motion);
            });
            let view = cx.new(|_| LogoFixture {
                playback: AboutLogoPlayback::Entrance,
            });
            let window = cx
                .open_window(size(px(120.), px(120.)), |_, _| view.clone())
                .unwrap();

            for step in [0, 300, 500, 400] {
                if step > 0 {
                    cx.background_executor()
                        .advance_clock(Duration::from_millis(step));
                }
                cx.update_window(window.into(), |_, window, cx| {
                    window.draw(cx).clear(cx);
                })
                .unwrap();
            }

            assert_eq!(ABOUT_ENTRANCE_DURATION, Duration::from_millis(1170));
            cx.update(|cx| {
                view.update(cx, |fixture, cx| {
                    fixture.playback = AboutLogoPlayback::Blink(1);
                    cx.notify();
                });
            });
            for step in [0, 120, 200] {
                if step > 0 {
                    cx.background_executor()
                        .advance_clock(Duration::from_millis(step));
                }
                cx.update_window(window.into(), |_, window, cx| {
                    window.draw(cx).clear(cx);
                })
                .unwrap();
            }
            assert_eq!(ABOUT_BLINK_DURATION, Duration::from_millis(300));
        }
    }
}
