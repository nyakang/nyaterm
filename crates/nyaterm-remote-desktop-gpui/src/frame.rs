use gpui::{Bounds, DynamicTexture, Pixels, Point, Size, canvas, prelude::*, px};
use nyaterm_remote_desktop::{
    CursorPosition, CursorShape, DisplayScaleMode, DisplayTransform, LogicalPoint, LogicalRect,
    LogicalSize, VncScaleMode,
};
pub struct Frame {
    pub texture: DynamicTexture,
    pub remote_size: (u32, u32),
    pub scale_mode: VncScaleMode,
    pub cursor_shape: Option<CursorShape>,
    pub cursor_position: CursorPosition,
    pub cursor_texture: Option<DynamicTexture>,
    pub cursor_visible: bool,
}
impl Frame {
    pub fn render(
        self,
        on_viewport: impl FnOnce(Bounds<Pixels>, f32, &mut gpui::App) + 'static,
    ) -> impl IntoElement {
        let Self {
            texture,
            remote_size,
            scale_mode,
            cursor_shape,
            cursor_position,
            cursor_texture,
            cursor_visible,
        } = self;
        let prepare = move |bounds, window: &mut gpui::Window, cx: &mut gpui::App| {
            let scale = window.scale_factor();
            window.defer(cx, move |_, cx| on_viewport(bounds, scale, cx));
            remote_desktop_image_bounds(bounds, remote_size.0, remote_size.1, scale_mode)
        };
        canvas(prepare, move |_bounds, image_bounds, window, _cx| {
            let _ = window.paint_dynamic_texture(image_bounds, texture);
            if let (Some(cursor), Some(cursor_texture)) = (&cursor_shape, cursor_texture)
                && cursor_visible
                && remote_size.0 > 0
                && remote_size.1 > 0
            {
                let scale_x = f32::from(image_bounds.size.width) / remote_size.0 as f32;
                let scale_y = f32::from(image_bounds.size.height) / remote_size.1 as f32;
                let cursor_bounds = Bounds::new(
                    Point::new(
                        image_bounds.origin.x
                            + px((cursor_position.x as f32 - cursor.hotspot.x as f32) * scale_x),
                        image_bounds.origin.y
                            + px((cursor_position.y as f32 - cursor.hotspot.y as f32) * scale_y),
                    ),
                    Size::new(
                        px(cursor.width as f32 * scale_x),
                        px(cursor.height as f32 * scale_y),
                    ),
                );
                let _ = window.paint_dynamic_texture(cursor_bounds, cursor_texture);
            }
        })
        .size_full()
    }
}
fn remote_desktop_image_bounds(
    viewport: Bounds<Pixels>,
    remote_width: u32,
    remote_height: u32,
    scale_mode: VncScaleMode,
) -> Bounds<Pixels> {
    let mode = match scale_mode {
        VncScaleMode::Fit => DisplayScaleMode::Fit,
        VncScaleMode::Stretch => DisplayScaleMode::Stretch,
        VncScaleMode::Actual => DisplayScaleMode::Actual,
    };
    let transform = DisplayTransform::new(
        LogicalRect {
            origin: LogicalPoint {
                x: f32::from(viewport.origin.x),
                y: f32::from(viewport.origin.y),
            },
            size: LogicalSize {
                width: f32::from(viewport.size.width),
                height: f32::from(viewport.size.height),
            },
        },
        remote_width,
        remote_height,
        mode,
    );
    transform.map_or(viewport, |transform| {
        let image = transform.image_bounds();
        Bounds::new(
            Point::new(px(image.origin.x), px(image.origin.y)),
            Size::new(px(image.size.width), px(image.size.height)),
        )
    })
}

pub fn remote_cursor_hides_native(visible: bool, shape: Option<&CursorShape>) -> bool {
    !visible
        || shape
            .is_some_and(|shape| shape.width > 0 && shape.height > 0 && !shape.pixels.is_empty())
}

#[cfg(test)]
mod tests {
    use nyaterm_remote_desktop::{CursorShape, RemotePoint};

    use super::{remote_cursor_hides_native, remote_desktop_image_bounds};
    use gpui::{Bounds, point, px, size};
    use nyaterm_remote_desktop::VncScaleMode;
    #[test]
    fn scaling_centers_the_image_in_the_measured_pane() {
        let bounds = |x, y, w, h| Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
        let pane = bounds(12., 24., 800., 600.);
        assert_eq!(
            remote_desktop_image_bounds(pane, 400, 200, VncScaleMode::Fit),
            bounds(12., 124., 800., 400.)
        );
        assert_eq!(
            remote_desktop_image_bounds(pane, 400, 200, VncScaleMode::Stretch),
            pane
        );
        assert_eq!(
            remote_desktop_image_bounds(pane, 400, 200, VncScaleMode::Actual),
            bounds(212., 224., 400., 200.)
        );
        assert_eq!(
            remote_desktop_image_bounds(pane, 0, 200, VncScaleMode::Fit),
            pane
        );
    }

    fn shape(width: u32, height: u32) -> CursorShape {
        CursorShape {
            shape_id: 1,
            width,
            height,
            hotspot: RemotePoint { x: 0, y: 0 },
            pixels: vec![0; width.saturating_mul(height).saturating_mul(4) as usize].into(),
        }
    }

    #[test]
    fn native_cursor_tracks_remote_default_bitmap_and_hidden_states() {
        assert!(!remote_cursor_hides_native(true, None));
        assert!(!remote_cursor_hides_native(true, Some(&shape(0, 0))));
        assert!(remote_cursor_hides_native(true, Some(&shape(2, 2))));
        assert!(remote_cursor_hides_native(false, None));
        assert!(remote_cursor_hides_native(false, Some(&shape(2, 2))));
    }
}
