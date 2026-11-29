//! A retained replacement for the entire window, including component overlays.

use std::rc::Rc;

use gpui::{
    AnyElement, AnyView, App, Context, Entity, IntoElement, Render, Subscription, Window, div,
};
use gpui_base::{Root, RootPlugin};

/// Application policy stays with the caller. The root only chooses which tree
/// to mount; the original view and its editing state remain owned by the root.
pub trait RootReplacement: Render {
    fn active(&self, cx: &App) -> bool;
    fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>);
}

type Active = Rc<dyn Fn(&App) -> bool>;
type Prepare = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Default)]
struct ReplacementPlugin {
    view: Option<AnyView>,
    displaying: bool,
    active: Option<Active>,
    prepare: Option<Prepare>,
    subscription: Option<Subscription>,
}

pub(super) fn register(cx: &mut App) {
    // Registered after the component plugin, so no dialog, notification,
    // selection layer or exit animation can decorate the replacement.
    Root::register_plugin::<ReplacementPlugin>(cx, |_, _| ReplacementPlugin::default());
}

pub fn install<V: RootReplacement>(root: &Root, view: Entity<V>, cx: &mut App) {
    let plugin = root
        .plugin::<ReplacementPlugin>()
        .expect("NyaRoot replacement plugin");
    plugin.update(cx, |plugin, cx| {
        plugin.displaying = view.read(cx).active(cx);
        plugin.subscription = Some(cx.observe(&view, |_, _, cx| cx.notify()));
        let active = view.clone();
        plugin.active = Some(Rc::new(move |cx| active.read(cx).active(cx)));
        let prepare = view.clone();
        plugin.prepare = Some(Rc::new(move |window, cx| {
            prepare.update(cx, |view, cx| view.prepare(window, cx));
        }));
        plugin.view = Some(view.into());
        cx.notify();
    });
}

/// The current root presentation, safe to query while the caller's application
/// entity is borrowed (for example while opening a dialog).
pub fn active(window: &Window, cx: &App) -> bool {
    window
        .root::<Root>()
        .flatten()
        .and_then(|root| root.read(cx).plugin::<ReplacementPlugin>())
        .is_some_and(|plugin| plugin.read(cx).displaying)
}

pub fn installed(window: &Window, cx: &App) -> bool {
    window
        .root::<Root>()
        .flatten()
        .and_then(|root| root.read(cx).plugin::<ReplacementPlugin>())
        .is_some_and(|plugin| plugin.read(cx).view.is_some())
}

impl RootPlugin for ReplacementPlugin {
    fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.displaying = self.active.as_ref().is_some_and(|active| active(cx));
        if let Some(prepare) = &self.prepare {
            prepare(window, cx);
        }
    }

    fn decorate(
        &self,
        surface: AnyElement,
        _: &Root,
        _: &mut Window,
        _cx: &mut App,
    ) -> impl IntoElement {
        if self.displaying {
            self.view
                .clone()
                .expect("replacement view")
                .into_any_element()
        } else {
            surface
        }
    }
}

impl Render for ReplacementPlugin {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[cfg(test)]
mod tests;
