use gpui::{IntoElement, RenderOnce};

use crate::text::{NyaCodeHighlights, NyaTextState, NyaTextStyle};

/// Selectable code whose syntax has already been parsed by a background job.
#[derive(IntoElement)]
pub struct NyaSelectableCode {
    state: NyaTextState,
    style: NyaTextStyle,
    highlights: NyaCodeHighlights,
    max_lines: Option<usize>,
}

impl NyaSelectableCode {
    pub fn from_state(
        state: &NyaTextState,
        style: NyaTextStyle,
        highlights: NyaCodeHighlights,
    ) -> Self {
        Self {
            state: state.clone(),
            style,
            highlights,
            max_lines: None,
        }
    }

    /// Limit the painted preview by wrapped visual lines, retaining the full source.
    pub fn max_lines(mut self, max_lines: usize) -> Self {
        self.max_lines = Some(max_lines);
        self
    }
}

impl RenderOnce for NyaSelectableCode {
    fn render(self, window: &mut gpui::Window, cx: &mut gpui::App) -> impl IntoElement {
        let style = self.style.raw_code(window);
        self.state.set_code_highlights(self.highlights);
        let mut view = style.apply(self.state.view());
        if let Some(max_lines) = self.max_lines {
            view = view.max_lines(max_lines);
        }
        self.state.present(view, style, window, cx)
    }
}
