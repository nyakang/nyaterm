use gpui::{
    App, Bounds, MouseButton, NavigationDirection, Pixels, Point, ScrollDelta, Window, prelude::*,
};
use nyaterm_remote_desktop::RdpPointerButton;
pub enum PointerAction {
    Button {
        position: Point<Pixels>,
        button: RdpPointerButton,
        pressed: bool,
    },
    Wheel {
        position: Point<Pixels>,
        x: f32,
        y: f32,
    },
}
pub fn bind(
    mut surface: gpui::Stateful<gpui::Div>,
    local_overlay: Option<Bounds<Pixels>>,
    handler: impl Fn(PointerAction, &mut Window, &mut App) -> bool + 'static,
) -> gpui::Stateful<gpui::Div> {
    let handler = std::rc::Rc::new(handler);
    for (local, button) in [
        (MouseButton::Left, RdpPointerButton::Left),
        (MouseButton::Right, RdpPointerButton::Right),
        (MouseButton::Middle, RdpPointerButton::Middle),
        (
            MouseButton::Navigate(NavigationDirection::Back),
            RdpPointerButton::X1,
        ),
        (
            MouseButton::Navigate(NavigationDirection::Forward),
            RdpPointerButton::X2,
        ),
    ] {
        let primary = !matches!(local, MouseButton::Navigate(_));
        let down = handler.clone();
        let up = handler.clone();
        surface = surface
            .on_mouse_down(local, move |event, w, cx| {
                if down(
                    PointerAction::Button {
                        position: event.position,
                        button,
                        pressed: true,
                    },
                    w,
                    cx,
                ) || primary
                {
                    cx.stop_propagation();
                }
            })
            .on_mouse_up(local, move |event, w, cx| {
                if up(
                    PointerAction::Button {
                        position: event.position,
                        button,
                        pressed: false,
                    },
                    w,
                    cx,
                ) || primary
                {
                    cx.stop_propagation();
                }
            });
        if primary {
            let out = handler.clone();
            surface = surface.on_mouse_up_out(local, move |event, w, cx| {
                // Capture runs before toolbar buttons. The host releases held buttons on entry.
                if !local_overlay.is_some_and(|bounds| bounds.contains(&event.position)) {
                    out(
                        PointerAction::Button {
                            position: event.position,
                            button,
                            pressed: false,
                        },
                        w,
                        cx,
                    );
                }
            });
        }
    }
    surface.on_scroll(move |event, window, cx| {
        let (delta_x, delta_y) = wheel_lines(event.delta, window.line_height());
        if (delta_x != 0. || delta_y != 0.)
            && handler(
                PointerAction::Wheel {
                    position: event.position,
                    x: delta_x,
                    y: delta_y,
                },
                window,
                cx,
            )
        {
            cx.stop_propagation();
        }
    })
}

fn wheel_lines(delta: ScrollDelta, line_height: Pixels) -> (f32, f32) {
    let line_height = f32::from(line_height).max(1.0);
    match delta {
        ScrollDelta::Pixels(delta) => (
            f32::from(delta.x) / line_height,
            f32::from(delta.y) / line_height,
        ),
        ScrollDelta::Lines(delta) => (delta.x, delta.y),
        ScrollDelta::Pages(delta) => (delta.x, delta.y),
    }
}
#[cfg(test)]
mod tests {
    use super::wheel_lines;
    use gpui::{ScrollDelta, point, px};
    #[test]
    fn wheel_preserves_fractional_motion_and_only_scales_pixel_deltas() {
        let delta = ScrollDelta::Pixels(point(px(-6.), px(24.)));
        assert_eq!(wheel_lines(delta, px(12.)), (-0.5, 2.));
        assert_eq!(wheel_lines(delta, px(0.)), (-6., 24.));
        assert_eq!(
            wheel_lines(ScrollDelta::Lines(point(-0.5, 2.)), px(12.)),
            (-0.5, 2.)
        );
    }
}
