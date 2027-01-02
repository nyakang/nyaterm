use std::{
    collections::HashMap,
    rc::{Rc, Weak},
};

use gpui::{
    App, ClickEvent, Global, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce,
    SharedString, Styled as _, Window, WindowId, div, px,
};
use gpui_kit::component::{
    DialogHandle, Disableable as _, WindowExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
    dialog::{Confirm, Dialog, DialogButtonProps, DialogClose, DialogFooter},
};

#[derive(Clone, Copy)]
pub enum Backdrop {
    Standard,
    Editor,
    Sensitive,
}
impl Backdrop {
    pub fn alpha(self, dark: bool) -> f32 {
        match (self, dark) {
            (Self::Standard, true) => 0.38,
            (Self::Standard, false) => 0.22,
            (Self::Editor, true) => 0.42,
            (Self::Editor, false) => 0.25,
            (Self::Sensitive, true) => 0.48,
            (Self::Sensitive, false) => 0.30,
        }
    }
    pub fn color(self, palette: crate::ThemePalette) -> gpui::Hsla {
        gpui::hsla(0., 0., 0., self.alpha(palette.is_dark()))
    }
}

/// Shell for custom prompts which must retain their own focus and dismissal policy.
pub fn prompt_shell<E: gpui::Styled>(element: E, palette: crate::ThemePalette) -> E {
    let surface = palette.surface_colors(crate::visual::SurfaceRole::Floating);
    element
        .rounded(crate::visual::radius::DIALOG)
        .border_1()
        .border_color(gpui::rgb(palette.control_border_rgb()))
        .bg(gpui::rgb(surface.background))
        .text_color(gpui::rgb(surface.text))
        .shadow_lg()
        .p(px(crate::visual::space::DIALOG))
        .flex()
        .flex_col()
        .gap(px(crate::visual::space::FIELD))
}

pub mod async_form;
pub mod confirmation;

#[cfg(test)]
mod tests;

pub struct NyaDialog {
    inner: Dialog,
}

/// A weak identity whose logical lifetime ends when the component closes it.
#[derive(Clone)]
pub struct NyaDialogHandle {
    window: WindowId,
    marker: Weak<()>,
    lifecycle: DialogHandle,
}

#[derive(Default)]
struct DialogIdentities(HashMap<WindowId, Vec<(Weak<()>, DialogHandle)>>);

impl Global for DialogIdentities {}

impl NyaDialogHandle {
    pub fn is_active(&self) -> bool {
        self.lifecycle.is_active() && self.marker.strong_count() > 0
    }

    pub fn is_top(&self, window: &Window, cx: &mut App) -> bool {
        if self.window != window.window_handle().window_id() {
            return false;
        }
        let identities = cx.default_global::<DialogIdentities>();
        identities.0.retain(|_, stack| {
            stack.retain(|(marker, lifecycle)| lifecycle.is_active() && marker.strong_count() > 0);
            !stack.is_empty()
        });
        identities
            .0
            .get(&self.window)
            .and_then(|stack| stack.last())
            .is_some_and(|(marker, _)| marker.ptr_eq(&self.marker))
    }
}

impl NyaDialog {
    fn from_component(inner: Dialog, cx: &App) -> Self {
        let colors = crate::visual::FloatingColors::current(cx);
        Self {
            inner: inner
                .rounded(crate::visual::radius::DIALOG)
                .p(px(crate::visual::space::DIALOG))
                .bg(gpui::rgb(colors.surface.background))
                .text_color(gpui::rgb(colors.surface.text)),
        }
    }

    pub fn title(mut self, title: impl IntoElement + 'static) -> Self {
        self.inner = self.inner.title(title);
        self
    }

    pub fn content(mut self, content: impl IntoElement) -> Self {
        // The component's scrollable body clips at its vertical edges. Its
        // horizontal padding already protects focus rings; reserve the same
        // 3px outside band above the first control and below the last one.
        self.inner = self
            .inner
            .child(div().w_full().min_w_0().py(px(3.)).child(content));
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.inner = self.inner.width(px(width));
        self
    }

    pub fn padding(mut self, padding: f32) -> Self {
        self.inner = self.inner.p(px(padding));
        self
    }

    pub fn max_width(mut self, max_width: f32) -> Self {
        self.inner = self.inner.max_w(px(max_width));
        self
    }

    pub fn overlay_closable(mut self, overlay_closable: bool) -> Self {
        self.inner = self.inner.overlay_closable(overlay_closable);
        self
    }

    pub fn close_button(mut self, close_button: bool) -> Self {
        self.inner = self.inner.close_button(close_button);
        self
    }

    pub fn keyboard(mut self, keyboard: bool) -> Self {
        self.inner = self.inner.keyboard(keyboard);
        self
    }

    /// Custom actions remain outside the dialog's scrolling body.
    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.inner = self.inner.footer(footer);
        self
    }

    pub fn confirm(mut self, footer: NyaDialogFooter) -> Self {
        self.inner = self
            .inner
            .button_props(footer.button_props())
            .footer(footer);
        self
    }

    /// Uses the standard dialog actions while allowing a reactive footer
    /// element to render their current disabled/loading state.
    pub fn confirm_with_footer(
        mut self,
        footer: NyaDialogFooter,
        footer_element: impl IntoElement,
    ) -> Self {
        self.inner = self
            .inner
            .button_props(footer.button_props())
            .footer(footer_element);
        self
    }

    pub fn alert(mut self, action_label: impl Into<SharedString>) -> Self {
        let action_label = action_label.into();
        self.inner = self
            .inner
            .button_props(DialogButtonProps::default().ok_text(action_label.clone()))
            .footer(nya_dialog_action_footer(
                action_label,
                ButtonVariant::Primary,
            ));
        self
    }

    pub fn on_ok(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.inner = self.inner.on_ok(handler);
        self
    }

    pub fn on_cancel(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.inner = self.inner.on_cancel(handler);
        self
    }

    pub fn on_close(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.inner = self.inner.on_close(handler);
        self
    }

    fn into_component(self) -> Dialog {
        self.inner
    }
}

pub struct NyaConfirmDialog {
    dialog: NyaDialog,
}

impl NyaConfirmDialog {
    pub fn new(dialog: NyaDialog, footer: NyaDialogFooter) -> Self {
        Self {
            dialog: dialog.confirm(footer),
        }
    }

    pub fn content(mut self, content: impl IntoElement) -> Self {
        self.dialog = self.dialog.content(content);
        self
    }

    pub fn on_confirm(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.dialog = self.dialog.on_ok(handler);
        self
    }

    pub fn on_cancel(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.dialog = self.dialog.on_cancel(handler);
        self
    }

    pub fn into_dialog(self) -> NyaDialog {
        self.dialog
    }
}

#[derive(IntoElement)]
pub struct NyaDialogFooter {
    cancel_label: SharedString,
    action_label: SharedString,
    leading_actions: Vec<gpui::AnyElement>,
    show_cancel: bool,
    danger: bool,
    disabled: bool,
    action_disabled: bool,
    loading: bool,
    focus_action: bool,
}

impl NyaDialogFooter {
    pub fn new(
        cancel_label: impl Into<SharedString>,
        action_label: impl Into<SharedString>,
    ) -> Self {
        Self {
            cancel_label: cancel_label.into(),
            action_label: action_label.into(),
            leading_actions: Vec::new(),
            show_cancel: true,
            danger: false,
            disabled: false,
            action_disabled: false,
            loading: false,
            focus_action: false,
        }
    }

    pub fn show_cancel(mut self, show: bool) -> Self {
        self.show_cancel = show;
        self
    }

    pub fn leading_action(mut self, action: impl IntoElement + 'static) -> Self {
        self.leading_actions.push(action.into_any_element());
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// Focus the primary action once when this footer mounts. Forms normally
    /// leave initial focus to their first input; destructive prompts to Cancel.
    pub fn focus_action(mut self) -> Self {
        self.focus_action = true;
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

    /// Keep cancellation available while an asynchronous action is running.
    pub fn action_disabled(mut self, disabled: bool) -> Self {
        self.action_disabled = disabled;
        self
    }

    fn button_props(&self) -> DialogButtonProps {
        DialogButtonProps::default()
            .cancel_text(self.cancel_label.clone())
            .ok_text(self.action_label.clone())
            .show_cancel(self.show_cancel)
            .ok_variant(if self.danger {
                ButtonVariant::Danger
            } else {
                ButtonVariant::Primary
            })
    }
}

impl RenderOnce for NyaDialogFooter {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let action_variant = if self.danger {
            ButtonVariant::Danger
        } else {
            ButtonVariant::Primary
        };

        let action = DialogActionButton {
            label: self.action_label,
            variant: action_variant,
            disabled: self.disabled || self.action_disabled,
            loading: self.loading,
            autofocus: self.focus_action,
        };

        // Keep keyed button state mounted during saves. Each action retains its
        // intrinsic width rather than inheriting the close primitive's width.
        let mut footer = DialogFooter::new();
        for leading in self.leading_actions {
            footer = footer.child(div().flex_none().child(leading));
        }
        if self.show_cancel {
            // Let the close primitive own activation on the button itself so
            // native keyboard clicks cancel as well as pointer clicks do.
            let cancel = DialogClose::new().trigger(|button| {
                crate::button::keyboard_button(
                    button
                        .outline()
                        .min_w(px(80.))
                        .h(px(34.))
                        .label(self.cancel_label)
                        .disabled(self.disabled)
                        .debug_selector(|| "nya-dialog-cancel-button".to_string()),
                )
            });
            footer = footer.child(div().flex_none().child(cancel));
        }
        footer.child(div().flex_none().child(action))
    }
}

#[derive(IntoElement)]
struct DialogActionButton {
    label: SharedString,
    variant: ButtonVariant,
    disabled: bool,
    loading: bool,
    autofocus: bool,
}

impl RenderOnce for DialogActionButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let focus = window
            .use_keyed_state("nya-dialog-action-focus", cx, |window, cx| {
                let focus = cx.focus_handle();
                if self.autofocus && !self.disabled && !self.loading {
                    window.focus(&focus, cx);
                }
                focus
            })
            .read(cx)
            .clone();
        crate::button::keyboard_button(
            Button::new("nya-dialog-action")
                .min_w(px(80.))
                .h(px(34.))
                .label(self.label)
                .with_variant(self.variant)
                .track_focus(&focus)
                .disabled(self.disabled)
                .loading(self.loading)
                .debug_selector(|| "nya-dialog-action-button".to_string())
                .on_click(move |_, window, cx| {
                    // Dispatch from this button even if a native child surface
                    // has taken keyboard focus away from the dialog.
                    focus.dispatch_action(&Confirm { secondary: false }, window, cx);
                }),
        )
    }
}

fn nya_dialog_action_footer(
    action_label: SharedString,
    action_variant: ButtonVariant,
) -> DialogFooter {
    DialogFooter::new().child(DialogActionButton {
        label: action_label,
        variant: action_variant,
        disabled: false,
        loading: false,
        autofocus: false,
    })
}

pub trait NyaDialogWindowExt {
    fn open_nya_dialog<F>(&mut self, cx: &mut App, build: F)
    where
        F: Fn(NyaDialog, &mut Window, &mut App) -> NyaDialog + 'static;

    fn open_tracked_nya_dialog<F>(&mut self, cx: &mut App, build: F) -> NyaDialogHandle
    where
        F: Fn(NyaDialog, &mut Window, &mut App) -> NyaDialog + 'static;

    fn has_active_nya_dialog(&mut self, cx: &mut App) -> bool;
    fn close_nya_dialog(&mut self, cx: &mut App);
    fn close_all_nya_dialogs(&mut self, cx: &mut App);
}

impl NyaDialogWindowExt for Window {
    fn open_nya_dialog<F>(&mut self, cx: &mut App, build: F)
    where
        F: Fn(NyaDialog, &mut Window, &mut App) -> NyaDialog + 'static,
    {
        self.open_tracked_nya_dialog(cx, build);
    }

    fn open_tracked_nya_dialog<F>(&mut self, cx: &mut App, build: F) -> NyaDialogHandle
    where
        F: Fn(NyaDialog, &mut Window, &mut App) -> NyaDialog + 'static,
    {
        let marker = Rc::new(());
        let weak = Rc::downgrade(&marker);
        let lifecycle = self.open_tracked_dialog(cx, move |dialog, window, cx| {
            let _lifetime = &marker;
            build(NyaDialog::from_component(dialog, cx), window, cx)
                .into_component()
                .font(crate::theme_bridge::component_typography(cx).font)
                .shadow(gpui_base::Theme::global(cx).tokens.shadow.lg)
        });
        let handle = NyaDialogHandle {
            window: self.window_handle().window_id(),
            marker: weak,
            lifecycle,
        };
        let identities = cx.default_global::<DialogIdentities>();
        identities.0.retain(|_, stack| {
            stack.retain(|(marker, lifecycle)| lifecycle.is_active() && marker.strong_count() > 0);
            !stack.is_empty()
        });
        identities
            .0
            .entry(handle.window)
            .or_default()
            .push((handle.marker.clone(), handle.lifecycle.clone()));
        handle
    }

    fn has_active_nya_dialog(&mut self, cx: &mut App) -> bool {
        // `gpui-kit` reads its `Root` with an `expect`, so asking a window
        // that was not built with `nya_root` panics rather than answering. A
        // window with no component root has no dialog, which is the answer every
        // caller wants.
        if self.root::<crate::root::NyaRoot>().flatten().is_none() {
            return false;
        }
        self.has_active_dialog(cx)
    }

    fn close_nya_dialog(&mut self, cx: &mut App) {
        self.close_dialog(cx);
    }

    fn close_all_nya_dialogs(&mut self, cx: &mut App) {
        self.close_all_dialogs(cx);
    }
}
