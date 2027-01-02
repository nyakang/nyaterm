use std::hash::{Hash as _, Hasher as _};

use gpui::{
    AnyElement, App, Bounds, Div, Element, ElementId, GlobalElementId, InspectorElementId,
    InteractiveElement as _, LayoutId, ParentElement as _, Pixels, SharedString, Stateful,
    Styled as _, Window, div, px,
};

use super::NyaSelectItem;
use crate::tooltip::NyaTooltip;

/// Attach hover behavior after layout, when the available width is known. The
/// text system caches shaping and handles proportional fonts and Unicode alike.
pub(super) struct OptionTooltip {
    child: Stateful<Div>,
    label: SharedString,
    subtitle: Option<SharedString>,
    font_family: Option<SharedString>,
    explicit_tooltip: Option<SharedString>,
    menu: bool,
}

impl OptionTooltip {
    pub(super) fn new(item: &NyaSelectItem, content: AnyElement, menu: bool) -> Self {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        item.value.hash(&mut hasher);
        item.label.hash(&mut hasher);
        item.subtitle.hash(&mut hasher);
        item.tooltip.hash(&mut hasher);
        Self {
            child: div()
                .id(ElementId::NamedInteger(
                    "nya-select-item-tooltip".into(),
                    hasher.finish(),
                ))
                .debug_selector(move || {
                    if menu {
                        "nya-select-menu-tooltip-target".into()
                    } else {
                        "nya-select-current-tooltip-target".into()
                    }
                })
                .w_full()
                .min_w_0()
                .child(content),
            label: item.label.clone(),
            subtitle: item.subtitle.clone(),
            font_family: item.font_family.clone(),
            explicit_tooltip: item.tooltip.clone(),
            menu,
        }
    }

    fn required_width(&self, window: &Window) -> Pixels {
        if self.explicit_tooltip.is_some() {
            return px(0.);
        }
        let style = window.text_style();
        let font_size = style.font_size.to_pixels(window.rem_size());
        let mut run = style.to_run(self.label.len());
        if self.menu
            && let Some(family) = &self.font_family
        {
            run.font.family = family.clone();
        }
        let mut width = window
            .text_system()
            .shape_line(self.label.clone(), font_size, &[run], None)
            .width;
        if let Some(subtitle) = &self.subtitle {
            let run = style.to_run(subtitle.len());
            width += window
                .text_system()
                .shape_line(subtitle.clone(), font_size, &[run], None)
                .width;
            // Match gap_3 in the menu and gap_2 in the closed selector.
            width += window.rem_size() * if self.menu { 0.75 } else { 0.5 };
        }
        width
    }

    fn tooltip(&self) -> SharedString {
        if let Some(tooltip) = &self.explicit_tooltip {
            return tooltip.clone();
        }
        match self.subtitle.as_deref().filter(|text| !text.is_empty()) {
            Some(subtitle) => format!("{} · {subtitle}", self.label).into(),
            None => self.label.clone(),
        }
    }
}

impl Element for OptionTooltip {
    type RequestLayoutState = (<Stateful<Div> as Element>::RequestLayoutState, Pixels);
    type PrepaintState = <Stateful<Div> as Element>::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        Element::id(&self.child)
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.child.source_location()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let width = self.required_width(window);
        let (layout, state) = self.child.request_layout(id, inspector, window, cx);
        (layout, (state, width))
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        if self.explicit_tooltip.is_some() || state.1 > bounds.size.width {
            let text = self.tooltip();
            self.child
                .interactivity()
                .tooltip(move |window, cx| NyaTooltip::new(text.clone()).build(window, cx));
        }
        self.child
            .prepaint(id, inspector, bounds, &mut state.0, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child
            .paint(id, inspector, bounds, &mut state.0, prepaint, window, cx);
    }
}

#[cfg(test)]
mod tests;
