use gpui::{
    AnyElement, App, ClickEvent, FocusHandle, FontWeight, Global, Hsla, InteractiveElement as _,
    IntoElement, KeyBinding, ParentElement as _, Pixels, RenderOnce, SharedString, Styled as _,
    Window, div, prelude::FluentBuilder as _,
};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, Icon, Selectable, Sizable};

use crate::sizing::{UiDensity, UiMetrics, form_control_size};

type NyaButtonClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

struct ButtonKeybindings;
impl Global for ButtonKeybindings {}

pub(crate) fn init(cx: &mut App) {
    if !cx.has_global::<ButtonKeybindings>() {
        cx.set_global(ButtonKeybindings);
        // Let GPUI's paired keydown/keyup synthesize the button click instead
        // of letting an enclosing dialog's Enter binding submit the form.
        cx.bind_keys([KeyBinding::new("enter", gpui::NoAction, Some("NyaButton"))]);
    }
}

pub(crate) fn keyboard_button(button: Button) -> Button {
    button
        .key_context("NyaButton")
        .on_key_down(|event, _, cx| {
            if !event.keystroke.modifiers.modified()
                && matches!(event.keystroke.key.as_str(), "enter" | "space")
            {
                // The native click listener records this press before this
                // handler. Parent overlays must not also submit on keydown.
                cx.stop_propagation();
            }
        })
        .on_key_up(|event, _, cx| {
            if !event.keystroke.modifiers.modified()
                && matches!(event.keystroke.key.as_str(), "enter" | "space")
            {
                cx.stop_propagation();
            }
        })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NyaButtonVariant {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

#[derive(IntoElement)]
pub struct NyaButton {
    metrics: Option<UiMetrics>,
    id: SharedString,
    label: SharedString,
    rich_label: Option<AnyElement>,
    icon_path: Option<SharedString>,
    content: Option<AnyElement>,
    variant: NyaButtonVariant,
    height: Option<Pixels>,
    width: Option<Pixels>,
    radius: Option<Pixels>,
    text_color: Option<Hsla>,
    text_size: Option<gpui::AbsoluteLength>,
    font_family: Option<SharedString>,
    font_weight: Option<FontWeight>,
    small: bool,
    compact: bool,
    form_control: bool,
    input_surface: bool,
    full_width: bool,
    cursor_pointer: bool,
    label_left: bool,
    selected: bool,
    selected_colors: Option<(Hsla, Hsla)>,
    disabled: bool,
    loading: bool,
    tab_stop: bool,
    autofocus: bool,
    focus_handle: Option<FocusHandle>,
    accessibility_label: Option<SharedString>,
    tooltip: Option<SharedString>,
    on_click: Option<NyaButtonClickHandler>,
}

impl NyaButton {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            metrics: None,
            id: id.into(),
            label: label.into(),
            rich_label: None,
            icon_path: None,
            content: None,
            variant: NyaButtonVariant::Secondary,
            height: None,
            width: None,
            radius: None,
            text_color: None,
            text_size: None,
            font_family: None,
            font_weight: None,
            small: false,
            compact: false,
            form_control: false,
            input_surface: false,
            full_width: false,
            cursor_pointer: false,
            label_left: false,
            selected: false,
            selected_colors: None,
            disabled: false,
            loading: false,
            tab_stop: true,
            autofocus: false,
            focus_handle: None,
            accessibility_label: None,
            tooltip: None,
            on_click: None,
        }
    }

    pub fn content(mut self, content: impl IntoElement) -> Self {
        self.content = Some(content.into_any_element());
        self
    }

    /// Replace the visible label with composed content, e.g. several styled
    /// text runs. Unlike `content()` this is still the label's single flex
    /// child, so it never adds a trailing gap, and the plain `label` stays the
    /// accessible fallback.
    pub fn rich_label(mut self, content: impl IntoElement) -> Self {
        self.rich_label = Some(content.into_any_element());
        self
    }

    pub fn icon(mut self, icon_path: impl Into<SharedString>) -> Self {
        self.icon_path = Some(icon_path.into());
        self
    }

    pub fn variant(mut self, variant: NyaButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn height(mut self, height: Pixels) -> Self {
        self.height = Some(height);
        self
    }

    pub fn metrics(mut self, metrics: UiMetrics) -> Self {
        self.metrics = Some(metrics);
        self
    }

    /// Pin the button to an exact width so rows with different label lengths
    /// still share one hit target and one hover surface.
    pub fn width(mut self, width: Pixels) -> Self {
        self.width = Some(width);
        self
    }

    pub fn radius(mut self, radius: Pixels) -> Self {
        self.radius = Some(radius);
        self
    }

    pub fn text_color(mut self, color: impl Into<Hsla>) -> Self {
        self.text_color = Some(color.into());
        self
    }

    pub fn text_size(mut self, size: impl Into<gpui::AbsoluteLength>) -> Self {
        self.text_size = Some(size.into());
        self
    }

    /// Render the label in a caller-chosen font, e.g. monospace for addresses.
    pub fn font_family(mut self, family: impl Into<SharedString>) -> Self {
        self.font_family = Some(family.into());
        self
    }

    pub fn font_weight(mut self, weight: FontWeight) -> Self {
        self.font_weight = Some(weight);
        self
    }

    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }

    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    /// Matches ordinary single-line inputs, with room for a readable action label.
    pub fn form_control(mut self) -> Self {
        self.form_control = true;
        self
    }

    /// Paint the button on the input/select surface so custom triggers match `NyaSelect`.
    pub fn input_surface(mut self) -> Self {
        self.input_surface = true;
        self
    }

    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }

    /// Show the hand cursor over this button. Kit buttons default to the arrow
    /// cursor except for link variants, so actionable ghost buttons opt in.
    pub fn cursor_pointer(mut self) -> Self {
        self.cursor_pointer = true;
        self
    }

    /// Align the single button label to the start of the available content width.
    pub fn label_left(mut self) -> Self {
        self.label_left = true;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Override only this button's selected fill and border, preserving normal hover/focus styles.
    pub fn selected_colors(mut self, background: impl Into<Hsla>, border: impl Into<Hsla>) -> Self {
        self.selected_colors = Some((background.into(), border.into()));
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn loading(mut self, loading: bool) -> Self {
        self.loading = loading;
        self
    }

    /// Let a composite control own keyboard navigation for its button rows.
    pub fn tab_stop(mut self, tab_stop: bool) -> Self {
        self.tab_stop = tab_stop;
        self
    }

    /// Focus this button when it first appears, without stealing focus on redraw.
    pub fn autofocus(mut self) -> Self {
        self.autofocus = true;
        self
    }

    /// Use the caller's handle for keyboard activation and focus restoration.
    pub fn track_focus(mut self, focus_handle: &FocusHandle) -> Self {
        self.focus_handle = Some(focus_handle.clone());
        self
    }

    pub fn accessibility_label(mut self, label: impl Into<SharedString>) -> Self {
        self.accessibility_label = Some(label.into());
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    // In debug builds the fluent builder has a large stack frame. Finish it
    // before rendering the kit button so those frames do not accumulate inside
    // deeply nested surfaces such as workspace Markdown previews.
    #[inline(never)]
    fn build(self, window: &mut Window, cx: &mut App) -> Button {
        let owns_activation = self.on_click.is_some() || self.disabled || self.loading;
        let metrics = self
            .metrics
            .unwrap_or_else(|| crate::sizing::window_ui_metrics(window, cx));
        let icon_only = self.label.is_empty()
            && self.rich_label.is_none()
            && self.icon_path.is_some()
            && self.content.is_none();
        if self.autofocus && !self.disabled && !self.loading {
            // Initialize the same keyed focus state used by gpui-kit's Button.
            // Render it in this scope below so its focus ring and keyboard clicks
            // use this handle too. Keyed state expires when the button disappears.
            window.use_keyed_state(self.id.clone(), cx, |window, cx| {
                let focus = self
                    .focus_handle
                    .clone()
                    .unwrap_or_else(|| cx.focus_handle());
                window.focus(&focus, cx);
                focus
            });
        }
        let mut button = Button::new(self.id).loading(self.loading);
        if let Some(focus) = self.focus_handle {
            button = button.track_focus(&focus);
        }
        if icon_only {
            // An empty label would create a second content slot and offset the icon.
            if let Some(label) = self.accessibility_label.as_ref().or(self.tooltip.as_ref()) {
                button = button.accessibility_label(label.clone());
            }
        } else if self.text_color.is_some()
            || self.text_size.is_some()
            || self.font_family.is_some()
            || self.font_weight.is_some()
            || self.label_left
            || self.rich_label.is_some()
        {
            // Kit's label container sets its own size. Style the label itself,
            // retaining one visible label and its accessible name. A rich label
            // replaces only the text runs, never the flex slot they live in.
            let label_view = div()
                .min_w_0()
                .whitespace_nowrap()
                .text_ellipsis()
                .when(self.label_left, |this| this.flex_1().text_left())
                .when_some(self.text_color, |this, color| this.text_color(color))
                .when_some(self.text_size, |this, size| this.text_size(size))
                .when_some(self.font_family, |this, family| this.font_family(family))
                .when_some(self.font_weight, |this, weight| this.font_weight(weight));
            let label_view = match self.rich_label {
                Some(content) => label_view.child(content),
                None => label_view.child(self.label.clone()),
            };
            button = button
                .accessibility_label(
                    self.accessibility_label
                        .unwrap_or_else(|| self.label.clone()),
                )
                .child(label_view);
        } else {
            if let Some(label) = self.accessibility_label {
                button = button.accessibility_label(label);
            }
            button = button.label(self.label);
        }
        if let Some(icon_path) = self.icon_path {
            button = button.icon(Icon::default().path(icon_path));
        }
        if let Some(content) = self.content {
            button = button.child(content);
        }
        if self.small {
            button = button.small();
        }
        if self.compact {
            button = button.compact();
        }
        if !self.small
            && !self.compact
            && (metrics.density == UiDensity::Compact || metrics.form_control_height() > 32.)
        {
            button = button.h(gpui::px(metrics.form_control_height()));
        }
        if self.form_control {
            let rem = window.rem_size();
            let height = gpui::px(self.text_size.map_or_else(
                || metrics.form_control_height(),
                |size| metrics.form_control_height_for_line(f32::from(size.to_pixels(rem)) * 1.5),
            ));
            button = button
                .with_size(form_control_size())
                .h(height)
                .min_w(height)
                .px(gpui::px(metrics.panel_padding()))
                .flex_none()
                .when(icon_only, |this| this.w(height).px_0());
        }
        if self.full_width {
            button = button.w_full();
        }
        if self.cursor_pointer {
            button = button.cursor_pointer();
        }
        if self.selected {
            button = button.selected(true);
        }
        button = match self.variant {
            NyaButtonVariant::Primary => button.primary(),
            NyaButtonVariant::Secondary => button,
            NyaButtonVariant::Ghost => button.ghost(),
            NyaButtonVariant::Danger => button.danger(),
        };
        if let Some(tooltip) = self.tooltip {
            button = button.tooltip(tooltip);
        }
        if let Some(on_click) = self.on_click {
            button = button.on_click(on_click);
        }
        if let Some(height) = self.height {
            button = button.h(height);
        }
        if let Some(width) = self.width {
            button = button.w(width);
        }
        if self.input_surface {
            button = button.bg(crate::theme_bridge::input_surface_color(cx));
        }
        if let Some(color) = self.text_color {
            button = button.text_color(color);
        }
        if let Some(radius) = self.radius {
            button = button.rounded(radius);
        }
        if self.selected
            && let Some((background, border)) = self.selected_colors
        {
            button = button.bg(background).border_color(border);
        }
        let button = button.disabled(self.disabled).tab_stop(self.tab_stop);
        if owns_activation {
            keyboard_button(button)
        } else {
            // Trigger-only buttons may delegate activation to a menu/popover.
            button
        }
    }
}

impl RenderOnce for NyaButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Keep the kit render in this element scope for keyed focus state.
        self.build(window, cx).render(window, cx)
    }
}

#[derive(IntoElement)]
pub struct NyaIconButton {
    metrics: Option<UiMetrics>,
    form_control: bool,
    id: SharedString,
    icon_path: SharedString,
    icon_size: Option<Pixels>,
    size: Option<Pixels>,
    color: Option<Hsla>,
    disabled: bool,
    tooltip: Option<SharedString>,
    tab_stop: bool,
    on_click: Option<NyaButtonClickHandler>,
    content: Option<AnyElement>,
    radius: Option<Pixels>,
    selected: bool,
    selected_colors: Option<(Hsla, Hsla)>,
    toggled: Option<bool>,
}

impl NyaIconButton {
    pub fn new(id: impl Into<SharedString>, icon_path: impl Into<SharedString>) -> Self {
        Self {
            metrics: None,
            form_control: false,
            id: id.into(),
            icon_path: icon_path.into(),
            icon_size: None,
            size: None,
            color: None,
            disabled: false,
            tooltip: None,
            tab_stop: true,
            on_click: None,
            content: None,
            radius: None,
            selected: false,
            selected_colors: None,
            toggled: None,
        }
    }

    pub fn icon_size(mut self, size: Pixels) -> Self {
        self.icon_size = Some(size);
        self
    }

    pub fn metrics(mut self, metrics: UiMetrics) -> Self {
        self.metrics = Some(metrics);
        self
    }

    /// A composed icon, for example a glyph with independent status marks.
    pub fn content(mut self, content: impl IntoElement) -> Self {
        self.content = Some(content.into_any_element());
        self
    }

    pub fn radius(mut self, radius: Pixels) -> Self {
        self.radius = Some(radius);
        self
    }

    /// Paint the button in its selected visual state.
    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Override only this button's selected fill and border, preserving normal hover/focus styles.
    pub fn selected_colors(mut self, background: impl Into<Hsla>, border: impl Into<Hsla>) -> Self {
        self.selected_colors = Some((background.into(), border.into()));
        self
    }

    /// Expose a toggle's state to assistive technology without a selected fill.
    pub fn toggled(mut self, toggled: bool) -> Self {
        self.toggled = Some(toggled);
        self
    }

    /// Recolors the icon in its idle state; hover/active keep their own theme fg.
    pub fn color(mut self, color: impl Into<Hsla>) -> Self {
        self.color = Some(color.into());
        self
    }

    pub fn size(mut self, size: Pixels) -> Self {
        self.size = Some(size);
        self
    }

    /// Gives a trailing input action the same height and a square hit target.
    pub fn form_control(mut self) -> Self {
        self.form_control = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// Removes the button from Tab traversal while keeping it clickable.
    pub fn tab_stop(mut self, tab_stop: bool) -> Self {
        self.tab_stop = tab_stop;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for NyaIconButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let owns_activation = self.on_click.is_some() || self.disabled;
        let metrics = self
            .metrics
            .unwrap_or_else(|| crate::sizing::window_ui_metrics(window, cx));
        let icon = Icon::default()
            .path(self.icon_path)
            .when_some(self.icon_size, |icon, size| icon.with_size(size));
        let mut button = Button::new(self.id).ghost().small();
        button = if let Some(content) = self.content {
            button.p_0().child(content)
        } else {
            button.icon(icon)
        };
        if let Some(radius) = self.radius {
            button = button.rounded(radius);
        }
        if self.selected {
            button = button.selected(true);
        }
        if let Some(toggled) = self.toggled {
            button = button.toggled(toggled);
        }
        let size = self.size.or_else(|| {
            if self.form_control {
                Some(gpui::px(metrics.form_control_height()))
            } else {
                (self.metrics.is_some() || metrics.density == UiDensity::Compact)
                    .then(|| gpui::px(metrics.panel_action_size()))
            }
        });
        if let Some(size) = size {
            button = button.size(size).flex_none();
        }
        if let Some(color) = self.color.filter(|_| !self.disabled) {
            button = button.text_color(color);
        }
        if self.selected
            && !self.disabled
            && let Some((background, border)) = self.selected_colors
        {
            button = button.bg(background).border_1().border_color(border);
        }
        if let Some(tooltip) = self.tooltip {
            button = button.accessibility_label(tooltip.clone()).tooltip(tooltip);
        }
        if let Some(on_click) = self.on_click {
            button = button.on_click(on_click);
        }
        let button = button.disabled(self.disabled).tab_stop(self.tab_stop);
        if owns_activation {
            keyboard_button(button)
        } else {
            button
        }
    }
}

#[cfg(test)]
mod tests {
    use gpui::{
        Context, FocusHandle, InteractiveElement as _, IntoElement, KeyDownEvent, KeyUpEvent,
        Keystroke, ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext,
        Window, div, px,
    };

    use super::{NyaButton, NyaIconButton};

    struct AutofocusHost {
        show_button: bool,
        other_focus: FocusHandle,
        clicks: usize,
    }

    struct RichLabelHost {
        form_control: bool,
        clicks: usize,
    }

    impl Render for RichLabelHost {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let mut button = NyaButton::new("rich-label-button", "")
                .icon("icons/copy.svg")
                .rich_label(
                    div()
                        .w(px(96.))
                        .h(px(16.))
                        .debug_selector(|| "rich-label-content".into())
                        .child("Copy address"),
                )
                .accessibility_label("Copy address")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.clicks += 1;
                    cx.notify();
                }));
            if self.form_control {
                button = button.form_control();
            }
            div().size_full().child(
                div().flex().child(
                    div()
                        .debug_selector(|| "rich-label-button-bounds".into())
                        .child(button),
                ),
            )
        }
    }

    #[gpui::test]
    fn icon_with_rich_label_renders_and_clicks_without_a_plain_label(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (host, ref mut cx) = cx.add_window_view(|_, _| RichLabelHost {
            form_control: false,
            clicks: 0,
        });
        for (index, form_control) in [false, true].into_iter().enumerate() {
            host.update(cx, |host, cx| {
                host.form_control = form_control;
                cx.notify();
            });
            cx.update(|window, cx| {
                let _ = window.draw(cx);
            });
            let label = cx
                .debug_bounds("rich-label-content")
                .expect("rich label must render even when the plain label is empty");
            let button = cx.debug_bounds("rich-label-button-bounds").unwrap();
            assert_eq!(label.size.width, px(96.));
            assert!(label.origin.x >= button.origin.x);
            assert!(label.right() <= button.right());
            assert!(button.size.width > label.size.width);
            cx.simulate_click(label.center(), gpui::Modifiers::default());
            assert_eq!(host.read_with(cx, |host, _| host.clicks), index + 1);
        }
    }

    fn press_enter(cx: &mut VisualTestContext) {
        let keystroke = Keystroke::parse("enter").unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(KeyUpEvent { keystroke });
    }

    impl Render for AutofocusHost {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let mut root = div()
                .size_full()
                .child(div().track_focus(&self.other_focus));
            if self.show_button {
                root = root.child(NyaButton::new("paste", "Paste").autofocus().on_click(
                    cx.listener(|this, _, _, cx| {
                        this.clicks += 1;
                        cx.notify();
                    }),
                ));
            }
            root
        }
    }

    #[gpui::test]
    fn autofocus_supports_enter_without_stealing_focus_on_redraw(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (host, ref mut cx) = cx.add_window_view(|_, cx| AutofocusHost {
            show_button: true,
            other_focus: cx.focus_handle(),
            clicks: 0,
        });
        cx.update(|window, cx| {
            let _ = window.draw(cx);
            assert!(window.focused(cx).is_some());
        });
        press_enter(cx);
        assert_eq!(host.read_with(cx, |host, _| host.clicks), 1);

        cx.update(|window, cx| {
            let other_focus = host.read(cx).other_focus.clone();
            window.focus(&other_focus, cx);
            host.update(cx, |_, cx| cx.notify());
            let _ = window.draw(cx);
            assert!(host.read(cx).other_focus.is_focused(window));
        });
        press_enter(cx);
        assert_eq!(host.read_with(cx, |host, _| host.clicks), 1);

        cx.update(|window, cx| {
            host.update(cx, |host, cx| {
                host.show_button = false;
                cx.notify();
            });
            let _ = window.draw(cx);
        });
        cx.update(|window, cx| {
            host.update(cx, |host, cx| {
                host.show_button = true;
                cx.notify();
            });
            let _ = window.draw(cx);
        });
        press_enter(cx);
        assert_eq!(host.read_with(cx, |host, _| host.clicks), 2);
    }

    #[test]
    fn ordinary_buttons_keep_content_width_and_no_icon_by_default() {
        let button = NyaButton::new("action", "Action");

        assert!(!button.full_width);
        assert!(button.icon_path.is_none());
    }

    #[test]
    fn full_width_is_opt_in_for_equal_width_dialog_actions() {
        let button = NyaButton::new("website", "Website").small().full_width();

        assert!(button.full_width);
        assert!(button.small);
        assert_eq!(button.label.as_ref(), "Website");
    }

    #[test]
    fn adding_an_icon_preserves_the_accessible_button_label() {
        let button = NyaButton::new("copy", "Copy all").icon("icons/copy.svg");

        assert_eq!(button.icon_path.as_deref(), Some("icons/copy.svg"));
        assert_eq!(button.label.as_ref(), "Copy all");
    }

    #[gpui::test]
    fn icon_button_selected_colors_keep_square_bounds_and_toggle_on_click(cx: &mut TestAppContext) {
        struct ToggleHost {
            active: bool,
        }

        impl Render for ToggleHost {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let active = self.active;
                div().size_full().child(
                    div().flex().child(
                        div().debug_selector(|| "toggle-icon-button".into()).child(
                            NyaIconButton::new("toggle-case", "icons/case-sensitive.svg")
                                .size(px(22.))
                                .icon_size(px(14.))
                                .radius(px(4.))
                                .toggled(active)
                                .selected(active)
                                .selected_colors(gpui::rgb(0x182c4d), gpui::rgb(0x3b82f6))
                                .color(gpui::rgb(if active { 0x58a6ff } else { 0x8b949e }))
                                .tooltip("Case sensitive")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.active = !this.active;
                                    cx.notify();
                                })),
                        ),
                    ),
                )
            }
        }

        cx.update(gpui_kit::init);
        let (host, ref mut cx) = cx.add_window_view(|_, _| ToggleHost { active: false });
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        let inactive_bounds = cx
            .debug_bounds("toggle-icon-button")
            .expect("inactive icon button must render");
        assert_eq!(inactive_bounds.size.width, px(22.));
        assert_eq!(inactive_bounds.size.height, px(22.));

        cx.simulate_click(inactive_bounds.center(), gpui::Modifiers::default());
        assert!(host.read_with(cx, |host, _| host.active));
        cx.update(|window, cx| {
            let _ = window.draw(cx);
        });
        let active_bounds = cx
            .debug_bounds("toggle-icon-button")
            .expect("active icon button must render");
        assert_eq!(active_bounds, inactive_bounds);
    }
}
