use super::browser_accelerators::BrowserBindings;
use gpui::{App, Global, KeyBinding, KeyContext, Keystroke};
use nyaterm_workspace_gpui::shortcuts::{
    ResolvedKeymap, ShortcutInvocation, gpui_bindings, resolve_invocation,
};
use std::collections::HashMap;

pub(crate) fn keymap_revision(cx: &App) -> u64 {
    cx.try_global::<ShortcutKeymapGlobal>()
        .map_or(0, |keymap| keymap.revision)
}

struct ShortcutKeymapGlobal {
    baseline: Vec<KeyBinding>,
    revision: u64,
    browser: BrowserBindings,
    resolved: ResolvedKeymap,
}

impl Global for ShortcutKeymapGlobal {}

pub(crate) fn init(cx: &mut App) {
    ensure_global(cx);
}

fn ensure_global(cx: &mut App) {
    if cx.has_global::<ShortcutKeymapGlobal>() {
        return;
    }
    let baseline = cx.key_bindings().borrow().bindings().cloned().collect();
    cx.set_global(ShortcutKeymapGlobal {
        baseline,
        resolved: ResolvedKeymap::default(),
        revision: 0,
        browser: BrowserBindings::default(),
    });
}

pub(crate) fn rebuild_keymap(overrides: &HashMap<String, String>, cx: &mut App) {
    ensure_global(cx);
    let resolved = ResolvedKeymap::resolve(overrides);
    let bindings = gpui_bindings(&resolved, cx);
    cx.clear_key_bindings();
    let baseline = cx.global::<ShortcutKeymapGlobal>().baseline.clone();
    cx.bind_keys(baseline);
    cx.bind_keys(bindings);
    crate::features::init_protection_key_bindings(cx);
    let revision = keymap_revision(cx).wrapping_add(1);
    let browser = BrowserBindings::new(&resolved);
    let keymap = cx.global_mut::<ShortcutKeymapGlobal>();
    keymap.resolved = resolved;
    keymap.browser = browser;
    keymap.revision = revision;
    crate::app_shell::native_menu::keymap_changed(cx);
}

pub(crate) fn resolve_shortcut_invocation(
    keystroke: &Keystroke,
    context_stack: &[KeyContext],
    cx: &App,
) -> Option<ShortcutInvocation> {
    let keymap = cx.try_global::<ShortcutKeymapGlobal>()?;
    resolve_invocation(&keymap.resolved, keystroke, context_stack)
}

pub(super) fn browser_bindings(cx: &App) -> Option<&BrowserBindings> {
    cx.try_global::<ShortcutKeymapGlobal>()
        .map(|keymap| &keymap.browser)
}
