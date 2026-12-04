use gpui::{
    AnyElement, App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId,
    Pixels, Window, point, px,
};

fn font_row_pitch(height: Pixels) -> Pixels {
    // SettingsPreferenceRows puts a one-pixel separator between equal-height font rows.
    height + px(1.)
}

#[derive(Clone, Copy)]
pub(super) struct FontStackLayout {
    pub(super) bounds: Bounds<Pixels>,
    pitch: Pixels,
}

impl FontStackLayout {
    pub(super) fn new(bounds: Bounds<Pixels>, rows: usize) -> Self {
        let height = (bounds.size.height - px((rows - 1) as f32)) / rows as f32;
        Self {
            bounds,
            pitch: font_row_pitch(height),
        }
    }

    pub(super) fn center(&self, index: usize) -> Pixels {
        self.bounds.top() + (self.pitch - px(1.)) / 2. + self.pitch * index as f32
    }

    pub(super) fn position(&self, y: Pixels) -> f32 {
        f32::from(y - self.center(0)) / f32::from(self.pitch)
    }
}

pub(super) struct FontRowMotion {
    pub child: AnyElement,
    pub offset_in_rows: f32,
}

impl Element for FontRowMotion {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        // Move the controls visually while keeping their slot's drag bounds fixed.
        let dy = font_row_pitch(bounds.size.height) * self.offset_in_rows;
        window.with_element_offset(point(px(0.), dy), |window| self.child.prepaint(window, cx));
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}
