//! Native, synthetic renderer probe. See docs/terminal-rendering.md.
//! `ime-transparent` and `ime-wallpaper` exercise composition exclusions over
//! cell graphics, shade tiles, text and opaque ANSI backgrounds. Supply a PNG
//! path to assert on native GPU readback as well as capture the result.
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::profiler::{FrameEvent, FrameTimingCollector, set_trace_enabled};
use gpui::{
    App, AppContext, Bounds, Context, Element, ElementId, GlobalElementId, InspectorElementId,
    IntoElement, LayoutId, ParentElement, Pixels, Render, Styled, Window, WindowBounds,
    WindowOptions, div, point, prelude::FluentBuilder, px, rgb, rgba, size,
};
use nyaterm_terminal::{TerminalScreen, TerminalSnapshot};
use nyaterm_terminal_gpui::{NyaTerminalElement, NyaTerminalLayoutCache, TerminalLineDecorations};
use serde_json::json;

const COLS: u16 = 120;
const ROWS: u16 = 40;
const CELL_W: f32 = 8.;
const CELL_H: f32 = 16.;
const WARMUP: usize = 60;
const SAMPLES: usize = 240;

#[derive(Default)]
struct Measurements {
    recording: bool,
    element: Vec<(u64, u64)>,
}

struct MeasuredTerminal {
    inner: NyaTerminalElement,
    measurements: Rc<RefCell<Measurements>>,
    prepaint_us: u64,
}

impl Element for MeasuredTerminal {
    type RequestLayoutState = <NyaTerminalElement as Element>::RequestLayoutState;
    type PrepaintState = <NyaTerminalElement as Element>::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.inner.request_layout(id, inspector, window, cx)
    }
    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let started = Instant::now();
        let plan = self
            .inner
            .prepaint(id, inspector, bounds, layout, window, cx);
        self.prepaint_us = started.elapsed().as_micros() as u64;
        plan
    }
    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        plan: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let started = Instant::now();
        self.inner
            .paint(id, inspector, bounds, layout, plan, window, cx);
        let paint_us = started.elapsed().as_micros() as u64;
        let mut measurements = self.measurements.borrow_mut();
        if measurements.recording {
            measurements.element.push((self.prepaint_us, paint_us));
        }
    }
}

struct Probe {
    snapshot: Arc<TerminalSnapshot>,
    warmup_pages: Vec<Arc<TerminalSnapshot>>,
    decorations: Arc<[TerminalLineDecorations]>,
    cache: Arc<Mutex<NyaTerminalLayoutCache>>,
    measurements: Rc<RefCell<Measurements>>,
    running: Rc<Cell<bool>>,
    cell_graphics: bool,
    minimum_contrast_ratio: f32,
    cold: bool,
    scale: Option<f32>,
    ime_wallpaper: Option<bool>,
}

impl Render for Probe {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        if let Some(scale) = self.scale {
            window.set_scale_factor(scale);
        }
        if self.running.get() {
            window.request_animation_frame();
        }
        if self.cold {
            self.cache.lock().unwrap().clear();
        }
        if let Some(page) = self.warmup_pages.pop() {
            self.snapshot = page;
        }
        let palette = nyaterm_ui::theme_palette("github-dark");
        let mut inner = NyaTerminalElement::new(
            Arc::clone(&self.snapshot),
            Arc::new(Vec::new()),
            Arc::clone(&self.decorations),
            false,
            "block",
            CELL_W,
            CELL_H,
            palette,
            "Consolas".into(),
            12.,
            400.,
            700.,
        )
        .with_minimum_contrast_ratio(self.minimum_contrast_ratio)
        .with_layout_cache(Arc::clone(&self.cache))
        .with_cell_glyph_rendering(self.cell_graphics);
        if self.ime_wallpaper.is_some() {
            inner = inner.with_paint_exclusion(Rc::new(Cell::new(Some(Bounds::new(
                point(px(40.), px(16.)),
                size(px(96.), px(CELL_H)),
            )))));
        }
        div()
            .size_full()
            .relative()
            .bg(match self.ime_wallpaper {
                Some(true) => rgb(0x964e22),
                Some(false) => rgba(0),
                None => rgb(palette.terminal_bg),
            })
            .child(
                div()
                    .size_full()
                    .bg(match self.ime_wallpaper {
                        Some(wallpaper) => {
                            let mut color = rgba((palette.terminal_bg << 8) | 209);
                            if wallpaper {
                                // Match the opaque-window wallpaper shading.
                                color.a += (1. - color.a) * color.a;
                            }
                            color
                        }
                        None => rgba(0),
                    })
                    .child(MeasuredTerminal {
                        inner,
                        measurements: Rc::clone(&self.measurements),
                        prepaint_us: 0,
                    }),
            )
            .when(self.ime_wallpaper.is_some(), |this| {
                this.child(
                    div()
                        .absolute()
                        .left(px(40.))
                        .top(px(16.))
                        .font_family("Consolas")
                        .text_size(px(12.))
                        .text_color(rgb(palette.terminal_fg))
                        .child("中文"),
                )
            })
    }
}

fn fixture(kind: &str, cell_graphics: bool) -> Arc<TerminalSnapshot> {
    let mut screen = TerminalScreen::new(COLS, ROWS);
    for row in 0..ROWS {
        screen.advance(format!("\x1b[{};1H", row + 1).as_bytes());
        let text = match kind {
            "shade" => "▓".repeat(usize::from(COLS)),
            "columns" => format!("{row:04}    {:<28}{:<28}{:>20}         OK", "worker", "running", row * 11),
            "blocks" => "█▀▄─".repeat(usize::from(COLS) / 4),
            "ime-transparent" | "ime-wallpaper" => format!("\x1b[48;2;255;0;255m█░▒▓█░▒▓{}\x1b[0m", "M".repeat(12)),
            "text" => format!(
                "row {row:02}  user@nyaterm  0123456789  CPU 25%  memory 512 MiB  /synthetic/path"
            ),
            "mixed" => {
                format!("│ row {row:02}  CPU ▓▓▓▓░░░░  █▀▄  ───────  user@nyaterm  512 MiB │")
            }
            "contrast" => match row % 6 {
                0 => "ANSI16  \x1b[36;42m resources/ \x1b[0m",
                1 => "ANSI256 \x1b[38;5;51;48;5;46m resources/ \x1b[0m",
                2 => "RGB     \x1b[38;2;40;220;220;48;2;65;210;85m resources/ \x1b[0m",
                3 => "REVERSE \x1b[7;36;42m resources/ \x1b[0m",
                4 => "GRAPHIC \x1b[38;2;40;220;220;48;2;65;210;85m text ── █▀▄ ░▒▓ \u{e0b0} text \x1b[0m",
                _ => "HIDDEN  \x1b[8;36;42m concealed \x1b[0m visible",
            }.into(),
            "decorations" => match row % 4 {
                0 => "TEXT\x1b[4;31m        \x1b[0m",
                1 => "\x1b[9;31m█▀──\x1b[0m",
                2 => "█\u{301}▀\u{fe0f} 中X",
                _ => "╔═╦═╗ ░▒▓ █▀▄",
            }
            .into(),
            _ => panic!("fixture must be text, mixed, blocks, shade, decorations, contrast, ime-transparent, or ime-wallpaper"),
        };
        screen.advance(text.as_bytes());
    }
    let snapshot = screen.snapshot();
    if kind == "decorations" {
        assert!(
            snapshot.cell(0, 4).unwrap().style.underline,
            "fixture must retain underlined cells"
        );
        if cell_graphics {
            assert!(
                snapshot
                    .row(0)
                    .unwrap()
                    .styled_spans
                    .iter()
                    .any(|span| span.style.underline),
                "current Snapshot must retain styled tails; rebuild with isolated target directories"
            );
        }
    }
    Arc::new(snapshot)
}

fn distribution(values: impl Iterator<Item = u64>) -> serde_json::Value {
    let mut values: Vec<_> = values.collect();
    values.sort_unstable();
    if values.is_empty() {
        return json!(null);
    }
    let percentile =
        |percent: usize| values[(values.len() * percent).div_ceil(100).saturating_sub(1)];
    json!({"count": values.len(), "p50_us": percentile(50), "p95_us": percentile(95), "max_us": values[values.len() - 1]})
}

fn verify_decoration_scene(window: &Window) {
    let scale = window.scale_factor();
    // Equal draw orders are resolved by primitive kind. Replay GPUI's batch
    // ordering for the two kinds checked here, including that tie-break.
    let mut scene = gpui::Scene::default();
    scene.quads = window.painted_quads();
    scene.underlines = window.painted_underlines();
    let quads = &scene.quads;
    let strikes = &scene.underlines;
    assert_eq!(strikes.len(), usize::from(ROWS) / 4);
    for row in (0..ROWS).step_by(4) {
        // GPUI snaps half-pixel edges toward zero (all probe coordinates are positive).
        let underline_y = (((f32::from(row) * CELL_H + CELL_H - 2.) * scale) - 0.5).ceil();
        assert!(
            quads.iter().any(|quad| {
                quad.bounds.origin.x.0 == 4. * CELL_W * scale
                    && quad.bounds.origin.y.0 == underline_y
                    && quad.bounds.size.width.0 == 8. * CELL_W * scale
            }),
            "trailing underline missing on row {row}, scale={scale}, quads={:?}",
            quads
                .iter()
                .filter(|quad| quad.bounds.size.height.0 <= 3. && quad.bounds.size.width.0 > 20.)
                .map(|quad| quad.bounds)
                .collect::<Vec<_>>()
        );
        let top = f32::from(row + 1) * CELL_H * scale;
        let glyph = quads
            .iter()
            .position(|quad| {
                quad.bounds.origin.x.0 == 0.
                    && quad.bounds.origin.y.0 == top
                    && quad.bounds.size.width.0 == CELL_W * scale
                    && quad.bounds.size.height.0 == CELL_H * scale
            })
            .expect("full-block glyph quad");
        let strike = strikes
            .iter()
            .position(|strike| {
                strike.bounds.origin.y.0 >= top && strike.bounds.origin.y.0 < top + CELL_H * scale
            })
            .expect("strikethrough above full-block glyph");
        let glyph_batch = scene.batches()
            .position(|batch| matches!(batch, gpui::PrimitiveBatch::Quads(range) if range.contains(&glyph)))
            .expect("glyph batch");
        let strike_batch = scene.batches()
            .position(|batch| matches!(batch, gpui::PrimitiveBatch::Underlines(range) if range.contains(&strike)))
            .expect("strike batch");
        assert!(
            strike_batch > glyph_batch,
            "strike must paint after the overlapping glyph"
        );
    }
}

fn main() {
    // Separate processes avoid sharing the text/sprite atlas between A and B.
    let args: Vec<String> = std::env::args().skip(1).collect();
    assert!(
        (2..=6).contains(&args.len()),
        "usage: renderer_probe <cell|font> <fixture> [hot|cold] [native|scale] [screenshot.png] [minimum-contrast]"
    );
    assert!(matches!(args[0].as_str(), "cell" | "font"));
    let cell_graphics = args[0] == "cell";
    let kind = args[1].clone();
    let ime_wallpaper = match kind.as_str() {
        "ime-transparent" => Some(false),
        "ime-wallpaper" => Some(true),
        _ => None,
    };
    let cold = match args.get(2).map(String::as_str).unwrap_or("hot") {
        "hot" => false,
        "cold" => true,
        _ => panic!("cache must be hot or cold"),
    };
    let scale: Option<f32> = args
        .get(3)
        .filter(|scale| scale.as_str() != "native")
        .map(|scale| scale.parse().expect("numeric scale"));
    assert!(scale.is_none_or(|scale| scale.is_finite() && (1.0..=2.0).contains(&scale)));
    let screenshot_path = args.get(4).filter(|path| !path.is_empty()).cloned();
    let minimum_contrast_ratio: f32 = args
        .get(5)
        .map_or(1.0, |ratio| ratio.parse().expect("numeric contrast"));
    assert!(minimum_contrast_ratio.is_finite() && (1.0..=21.0).contains(&minimum_contrast_ratio));
    // Populate the LRU with distinct revisions before measuring a stationary viewport.
    let mut warmup_pages = Vec::new();
    let mut decorations = Vec::new();
    let snapshot = if kind == "history" || kind == "occurrences" {
        let mut screen = TerminalScreen::new(COLS, ROWS);
        for page in 0..120 {
            for row in 0..ROWS {
                screen.advance(format!("\x1b[{};1Hpage {page:03} row {row:02}  user@nyaterm  CPU 25%  user@nyaterm", row + 1).as_bytes());
            }
            warmup_pages.push(Arc::new(screen.snapshot()));
        }
        if kind == "occurrences" {
            decorations.resize(
                usize::from(ROWS),
                TerminalLineDecorations {
                    selected_occurrence_ranges: vec![(17, 29), (40, 52)],
                    search_ranges: vec![(31, 34)],
                    ..Default::default()
                },
            );
        }
        warmup_pages.reverse();
        warmup_pages.pop().unwrap()
    } else {
        fixture(&kind, cell_graphics)
    };
    let warmup = WARMUP + warmup_pages.len();
    let decorations = Arc::from(decorations);
    let cache = Arc::new(Mutex::new(NyaTerminalLayoutCache::default()));
    let measurements = Rc::new(RefCell::new(Measurements::default()));
    let running = Rc::new(Cell::new(true));
    set_trace_enabled(true);
    gpui_platform::application().run(move |cx: &mut App| {
        let window = cx.open_window_sync(WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(f32::from(COLS) * CELL_W), px(f32::from(ROWS) * CELL_H)), cx))),
            show: true, focus: false, inactive_frame_interval: None,
            window_background: if ime_wallpaper == Some(false) { gpui::WindowBackgroundAppearance::Transparent } else { gpui::WindowBackgroundAppearance::Opaque },
            ..Default::default()
        }, |window, cx| {
            if let Some(scale) = scale {
                let ratio = scale / window.scale_factor();
                window.resize(size(px(f32::from(COLS) * CELL_W * ratio), px(f32::from(ROWS) * CELL_H * ratio)));
            }
            cx.new(|_| Probe { snapshot, warmup_pages, decorations, cache: Arc::clone(&cache), measurements: Rc::clone(&measurements), running: Rc::clone(&running), cell_graphics, minimum_contrast_ratio, cold, scale, ime_wallpaper })
        }).expect("native GPU window");
        cx.spawn(async move |cx| {
            let mut collector = FrameTimingCollector::new();
            let mut warmup_draws = 0;
            let mut draws = Vec::new();
            let mut presents = Vec::new();
            let mut dirty_to_present = Vec::new();
            let mut last_dirty = None;
            let deadline = Instant::now() + Duration::from_secs(30);
            while warmup_draws < warmup {
                cx.background_executor().timer(Duration::from_millis(10)).await;
                assert!(Instant::now() < deadline, "native warmup timed out");
                warmup_draws += collector.collect_unseen().iter().filter(|event| matches!(event, FrameEvent::Draw(_))).count();
            }
            if !cold && warmup > WARMUP {
                assert!(cache.lock().unwrap().stats().shape_calls >= 4096);
            }
            measurements.borrow_mut().recording = true;
            while draws.len() < SAMPLES || measurements.borrow().element.len() < SAMPLES {
                cx.background_executor().timer(Duration::from_millis(10)).await;
                assert!(Instant::now() < deadline, "native frame loop timed out");
                for event in collector.collect_unseen() {
                    match event {
                        FrameEvent::Draw(timing) => {
                            draws.push(timing.draw_duration().as_micros() as u64);
                            last_dirty = timing.dirty_at;
                        }
                        FrameEvent::Present(timing) => {
                            presents.push(timing.present_duration().as_micros() as u64);
                            if let Some(dirty) = last_dirty.take() {
                                dirty_to_present.push(timing.present_end.duration_since(dirty).as_micros() as u64);
                            }
                        }
                    }
                }
            }
            running.set(false);
            measurements.borrow_mut().recording = false;
            // Native readback is outside measured frames. Encode/write on a
            // background thread, never inside the renderer or GPUI callback.
            let (image, actual_scale, gpu) = window.update(cx, |_, window, _| {
                (screenshot_path.as_ref().map(|_| window.render_to_image().expect("native GPU readback")), window.scale_factor(), window.gpu_specs())
            }).unwrap();
            if let Some(image) = image {
                let size = image.size();
                let mut pixels = image.into_bytes();
                for pixel in pixels.as_chunks_mut::<4>().0 {
                    pixel.swap(0, 2);
                }
                let image = image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, pixels).expect("tightly packed readback");
                if ime_wallpaper.is_some() {
                    let sample = |x: f32, y: f32| image.get_pixel((x * actual_scale) as u32, (y * actual_scale) as u32);
                    // Beyond the two composed glyphs, the replaced area must
                    // match untouched terminal material, including alpha.
                    for y in 16..32 {
                        for x in 88..128 {
                            assert_eq!(sample(x as f32, y as f32), sample(200., y as f32), "IME replacement must preserve the native material at ({x}, {y})");
                        }
                    }
                    assert_ne!(sample(140., 20.), sample(200., 20.), "adjacent application cells must remain visible");
                }
                let path = screenshot_path.unwrap();
                let required_width = (f32::from(COLS) * CELL_W * actual_scale).round() as u32;
                let required_height = (f32::from(ROWS) * CELL_H * actual_scale).round() as u32;
                assert!(image.width() >= required_width && image.height() >= required_height, "capture clipped the fixture: {}x{}, expected at least {required_width}x{required_height}", image.width(), image.height());
                cx.background_executor().spawn(async move { image.save(path).expect("save probe screenshot"); }).await;
            }
            if cell_graphics && kind == "decorations" {
                window.update(cx, |_, window, _| verify_decoration_scene(window)).unwrap();
            }
            let measurements = measurements.borrow();
            let cached_glyphs = cache.lock().unwrap().cached_glyph_count();
            println!("{}", json!({
                "mode": if cell_graphics { "cell" } else { "font-control" }, "fixture": kind,
                "cache": if cold { "cold" } else { "hot" }, "cols": COLS, "rows": ROWS,
                "minimum_contrast_ratio": minimum_contrast_ratio,
                "font": "Consolas", "font_size": 12, "cell_width": CELL_W, "cell_height": CELL_H,
                "scale": actual_scale, "forced_scale": scale, "gpu": gpu,
                "prepaint": distribution(measurements.element.iter().take(SAMPLES).map(|sample| sample.0)),
                "paint": distribution(measurements.element.iter().take(SAMPLES).map(|sample| sample.1)),
                "draw": distribution(draws.into_iter().take(SAMPLES)),
                "platform_submit_cpu": distribution(presents.into_iter().take(SAMPLES)),
                "dirty_to_present": distribution(dirty_to_present.into_iter().take(SAMPLES)),
                "layout_cache": format!("{:?}", cache.lock().unwrap().stats()),
                "cached_glyphs": cached_glyphs,
                "note": "synthetic native window; submission is CPU time, not GPU execution or display latency; font-control is not a historical build"
            }));
            cx.update(|cx| cx.quit());
        }).detach();
    });
}
