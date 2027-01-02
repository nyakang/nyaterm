use super::catalog::{DEFINITIONS, SettingsItemId, build_index, find};
use crate::models::SettingsTab;

#[test]
fn search_matches_names_in_chinese_and_english_and_requires_every_word() {
    nyaterm_i18n::preload().expect("catalog");
    let settings = nyaterm_core::AppSettingsSummary::default();
    let entries = build_index("fr", &settings);
    for query in ["字体", "FONT", "proxy", "代理"] {
        assert!(!find(&entries, query).is_empty(), "{query}");
    }
    assert!(find(&entries, "font impossible_keyword").is_empty());
    assert!(find(&entries, " \t ").is_empty());
    let results = find(&entries, "  language  ");
    assert_eq!(
        entries[results[0]].id,
        SettingsItemId::new(SettingsTab::General, "settings.language")
    );
}

#[test]
fn terminal_settings_remain_searchable_by_examples_omitted_from_captions() {
    nyaterm_i18n::preload().expect("catalog");
    let entries = build_index("zh-CN", &nyaterm_core::AppSettingsSummary::default());
    for (query, key) in [
        ("HH:mm:ss", "settings.timestampFormat"),
        ("host:port", "settings.actionLinks"),
        ("docker ps", "settings.lineRoleHighlighting"),
    ] {
        assert!(
            find(&entries, query)
                .into_iter()
                .any(|index| entries[index].id.key == key),
            "{query} should find {key}"
        );
    }
}

#[test]
fn font_rendering_search_entries_are_only_available_on_macos() {
    nyaterm_i18n::preload().expect("catalog");
    let entries = build_index("en", &nyaterm_core::AppSettingsSummary::default());
    for key in ["settings.fontRendering", "settings.fontSmoothing"] {
        assert_eq!(
            entries.iter().any(|entry| entry.id.key == key),
            cfg!(target_os = "macos"),
            "{key}"
        );
    }
}

#[test]
fn catalog_ids_are_unique_and_fallbacks_exist_in_the_same_category() {
    let mut ids = std::collections::HashSet::new();
    for def in DEFINITIONS {
        assert!(
            ids.insert(SettingsItemId::new(def.tab, def.key)),
            "duplicate {}",
            def.key
        );
        assert!(
            def.parent == "__page__"
                || DEFINITIONS
                    .iter()
                    .any(|parent| parent.tab == def.tab && parent.key == def.parent),
            "missing parent for {}",
            def.key
        );
    }
}

use crate::features::NyaTermApp;
use crate::features::pages::settings::panel::SettingsPanel;
use crate::models::NavItem;
use crate::test_support::{TestAppCleanup, TestConfigDir};
use gpui::{
    Context, Entity, IntoElement, Render, TestAppContext, VisualTestContext, Window, div,
    prelude::*, px,
};

struct SearchHost {
    panel: Entity<SettingsPanel>,
    width: f32,
}
impl Render for SearchHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(self.width))
            .h(px(720.))
            .flex()
            .child(self.panel.clone())
    }
}

fn draw(cx: &mut VisualTestContext) {
    for _ in 0..6 {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.run_next_frame_callbacks(cx);
            window.refresh();
            let _ = window.draw(cx);
        });
    }
    cx.run_until_parked();
}

fn setup(
    cx: &mut TestAppContext,
    dir: &TestConfigDir,
) -> (Entity<NyaTermApp>, Entity<SearchHost>, VisualTestContext) {
    let app = crate::features::test_support::app_with_visible_local_session(
        cx,
        dir.path(),
        "search-test",
    );
    app.update(cx, |app, cx| {
        app.sync_component_theme(cx);
        app.open_page(NavItem::Settings, cx);
        app.flush_settings_panel_snapshots(cx);
    });
    let panel = app.read_with(cx, |app, _| app.settings_panel.clone());
    let (host, mut cx) = cx.add_window_view(|_, _| SearchHost {
        panel,
        width: 1280.,
    });
    cx.simulate_resize(gpui::size(px(1280.), px(900.)));
    draw(&mut cx);
    (app, host, cx)
}

fn enter_query(panel: &Entity<SettingsPanel>, query: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.focus_global_search(window, cx);
        })
    });
    draw(cx);
    cx.simulate_input(query);
    draw(cx);
}

fn choose(panel: &Entity<SettingsPanel>, id: SettingsItemId, cx: &mut VisualTestContext) {
    panel.update(cx, |panel, cx| {
        panel.search.selected = panel
            .search
            .results
            .iter()
            .position(|index| panel.search.entries[*index].id == id)
            .expect("search result");
        cx.notify();
    });
    cx.simulate_keystrokes("enter");
    draw(cx);
}

#[gpui::test]
fn skill_search_reveals_management_and_auto_match_in_ai_rules(cx: &mut TestAppContext) {
    let dir = TestConfigDir::new("nyaterm-skill-settings-search");
    let _cleanup = TestAppCleanup::new(cx);
    let (app, host, ref mut cx) = setup(cx, &dir);
    let panel = host.read_with(cx, |host, _| host.panel.clone());
    enter_query(&panel, "管理技能", cx);
    let id = SettingsItemId::new(SettingsTab::AiRules, "skills.local");
    choose(&panel, id, cx);
    panel.read_with(cx, |panel, _| {
        assert_eq!(panel.search.highlighted, Some(id))
    });
    let toggle = cx
        .debug_bounds("settings-anchor-AiRules-skills.autoMatch")
        .unwrap();
    let manager = cx
        .debug_bounds("settings-anchor-AiRules-skills.local")
        .unwrap();
    assert!(toggle.bottom() <= manager.top());
    assert_eq!(
        app.read_with(cx, |app, _| app.shell.settings_active_tab()),
        SettingsTab::AiRules
    );
}

#[test]
fn docker_relay_search_opens_the_terminal_proxy_field() {
    let dir = TestConfigDir::new("nyaterm-settings-relay-search");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, host, ref mut cx) = setup(&mut cx, &dir);
    let panel = host.read_with(cx, |host, _| host.panel.clone());
    enter_query(&panel, "docker proxy", cx);
    let id = SettingsItemId::new(SettingsTab::TerminalGeneral, "settings.dockerRelayProxy");
    choose(&panel, id, cx);
    app.read_with(cx, |app, _| {
        assert_eq!(
            app.shell.settings_active_tab(),
            SettingsTab::TerminalGeneral
        );
        assert!(
            app.existing_text_input("settings.docker-relay.proxy")
                .is_some()
        );
    });
    panel.read_with(cx, |panel, _| {
        assert_eq!(panel.search.highlighted, Some(id))
    });
}

#[test]
fn global_search_reveals_deep_font_setting_without_modifying_the_draft() {
    let dir = TestConfigDir::new("nyaterm-settings-global-search-jump");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, host, ref mut cx) = setup(&mut cx, &dir);
    let panel = host.read_with(cx, |host, _| host.panel.clone());
    let before = app.read_with(cx, |app, _| app.settings_draft_dirty());
    enter_query(&panel, "font", cx);
    cx.simulate_keystrokes("down");
    draw(cx);
    panel.read_with(cx, |panel, _| assert_eq!(panel.search.selected, 1));
    cx.simulate_keystrokes("up");
    draw(cx);
    panel.read_with(cx, |panel, _| assert_eq!(panel.search.selected, 0));
    let id = SettingsItemId::new(SettingsTab::Appearance, "settings.terminalFontFamily");
    choose(&panel, id, cx);
    panel.read_with(cx, |panel, cx| {
        assert!(!panel.search.active());
        assert_eq!(panel.search.input.read(cx).value(cx), "");
        assert_eq!(panel.search.highlighted, Some(id));
        assert!(panel.search.page_scroll.offset().y < px(0.));
        assert!(panel.search.notice.is_none());
    });
    let bounds = cx
        .debug_bounds("settings-anchor-Appearance-settings.terminalFontFamily")
        .expect("font setting is rendered");
    panel.read_with(cx, |panel, _| {
        let viewport = panel.search.page_scroll.bounds();
        assert!(bounds.top() >= viewport.top());
        assert!(bounds.top() < viewport.bottom());
    });
    app.read_with(cx, |app, _| {
        assert_eq!(app.shell.settings_active_tab(), SettingsTab::Appearance);
        assert_eq!(app.settings_draft_dirty(), before);
    });
}

#[test]
fn global_search_hidden_field_reveals_its_switch_and_preserves_the_preference() {
    let dir = TestConfigDir::new("nyaterm-settings-global-search-hidden");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, host, ref mut cx) = setup(&mut cx, &dir);
    let panel = host.read_with(cx, |host, _| host.panel.clone());
    assert!(!app.read_with(cx, |app, _| app.settings.summary().enable_idle_lock));
    enter_query(&panel, "idle", cx);
    choose(
        &panel,
        SettingsItemId::new(SettingsTab::Security, "settings.idleLockMinutes"),
        cx,
    );
    panel.read_with(cx, |panel, _| {
        assert_eq!(
            panel.search.highlighted,
            Some(SettingsItemId::new(
                SettingsTab::Security,
                "settings.enableIdleLock"
            ))
        );
        assert!(panel.search.notice.is_some());
    });
    assert!(!app.read_with(cx, |app, _| app.settings.summary().enable_idle_lock));
    enter_query(&panel, "font", cx);
    panel.read_with(cx, |panel, _| {
        assert!(panel.search.pending.is_none());
        assert!(panel.search.highlighted.is_none());
    });
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(!panel.read_with(cx, |panel, _| panel.search.active()));
    assert!(app.read_with(cx, |app, _| app.settings_tab_is_open()));
}

#[test]
fn global_search_keeps_query_and_focus_when_the_settings_pane_resizes() {
    let dir = TestConfigDir::new("nyaterm-settings-global-search-responsive");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, host, ref mut cx) = setup(&mut cx, &dir);
    let panel = host.read_with(cx, |host, _| host.panel.clone());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let key = if cfg!(target_os = "macos") {
                "cmd-f"
            } else {
                "ctrl-f"
            };
            let event = gpui::KeyDownEvent {
                keystroke: gpui::Keystroke::parse(key).unwrap(),
                is_held: false,
                prefer_character_input: false,
            };
            assert!(app.try_focus_settings_search(&event, window, cx));
        })
    });
    enter_query(&panel, "font", cx);
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel
                .search
                .input
                .update(cx, |input, cx| input.focus_with_cursor_at_end(window, cx));
        })
    });
    let before = cx.debug_bounds("settings-global-search-control").unwrap();
    host.update(cx, |host, cx| {
        host.width = 395.;
        cx.notify();
    });
    draw(cx);
    let after = cx.debug_bounds("settings-global-search-control").unwrap();
    assert!(after.left() > before.left());
    assert!(after.right() <= px(395.));
    panel.read_with(cx, |panel, _| assert!(panel.search.active()));
    cx.simulate_input(" size");
    draw(cx);
    panel.read_with(cx, |panel, cx| {
        assert_eq!(panel.search.input.read(cx).value(cx), "font size")
    });
    cx.simulate_keystrokes("escape");
    draw(cx);
    app.read_with(cx, |app, _| assert!(!app.settings_draft_dirty()));
}

#[test]
fn global_search_catalog_covers_every_category_and_uses_existing_translations() {
    nyaterm_i18n::preload().unwrap();
    let settings = nyaterm_core::AppSettingsSummary::default();
    let entries = build_index("en", &settings);
    for tab in super::catalog::TABS {
        assert!(entries.iter().any(|entry| entry.id.tab == *tab), "{tab:?}");
    }
    for entry in entries {
        assert_ne!(
            entry.label, entry.id.key,
            "missing translation for {:?}",
            entry.id
        );
        assert!(!entry.path.contains("settings."));
    }
}

#[test]
fn global_search_indexes_effective_shortcuts_without_indexing_user_values() {
    nyaterm_i18n::preload().unwrap();
    let mut settings = nyaterm_core::AppSettingsSummary::default();
    settings.keybindings.insert(
        crate::shortcuts::ShortcutId::TerminalFind.as_str().into(),
        "ctrl+alt+9".into(),
    );
    settings.ui_font_family = "PRIVATE_VALUE_NEVER_INDEXED".into();
    let entries = build_index("en", &settings);
    let hits = find(&entries, "ctrl+alt+9");
    assert_eq!(hits.len(), 1);
    assert_eq!(entries[hits[0]].id.tab, SettingsTab::Keybindings);
    assert!(find(&entries, "PRIVATE_VALUE_NEVER_INDEXED").is_empty());
}

#[test]
fn global_search_does_not_prevent_cancel_from_restoring_the_draft_and_clears_on_reopen() {
    let dir = TestConfigDir::new("nyaterm-settings-global-search-cancel");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let (app, host, ref mut cx) = setup(&mut cx, &dir);
    let panel = host.read_with(cx, |host, _| host.panel.clone());
    let before = app.read_with(cx, |app, _| app.settings.summary().confirm_on_close);
    app.update(cx, |app, cx| app.toggle_confirm_on_close(cx));
    enter_query(&panel, "font", cx);
    assert!(app.read_with(cx, |app, _| app.settings_draft_dirty()));
    app.update(cx, |app, cx| app.activate_workspace_tab("search-test", cx));
    draw(cx);
    app.update(cx, |app, cx| {
        app.activate_workspace_tab(&crate::models::WorkspaceTabId::settings_key(), cx)
    });
    draw(cx);
    panel.read_with(cx, |panel, _| assert_eq!(panel.search.query, "font"));
    app.update(cx, |app, cx| app.cancel_settings(cx));
    draw(cx);
    assert_eq!(
        app.read_with(cx, |app, _| app.settings.summary().confirm_on_close),
        before
    );
    app.update(cx, |app, cx| {
        app.open_page(NavItem::Settings, cx);
        app.flush_settings_panel_snapshots(cx);
    });
    draw(cx);
    panel.read_with(cx, |panel, cx| {
        assert!(!panel.search.active());
        assert!(panel.search.input.read(cx).value(cx).is_empty());
        assert!(panel.search.pending.is_none());
    });
}

#[gpui::test]
fn action_layout_deep_links_expand_and_reveal_the_requested_editor(cx: &mut TestAppContext) {
    use nyaterm_core::models::settings::action_layout::ActionSurface;
    let dir = TestConfigDir::new("nyaterm-action-layout-settings-navigation");
    let _cleanup = TestAppCleanup::new(cx);
    let (app, host, ref mut cx) = setup(cx, &dir);
    for surface in ActionSurface::ALL {
        app.update(cx, |app, cx| app.open_action_layout_settings(surface, cx));
        draw(cx);
        host.read_with(cx, |host, cx| {
            let panel = host.panel.read(cx);
            assert_eq!(panel.action_layout_expanded, Some(surface));
        });
        let selector = format!("{}-row-{}", surface.id(), surface.catalog()[0]);
        let selector: &'static str = Box::leak(selector.into_boxed_str());
        let bounds = cx.debug_bounds(selector).expect("expanded editor row");
        assert!(
            bounds.top() >= px(0.) && bounds.bottom() <= px(720.),
            "deep link scrolls the editor into view: {bounds:?}"
        );
    }
}

#[gpui::test]
fn action_layout_rows_toggle_from_the_description_and_show_only_one_editor(
    cx: &mut TestAppContext,
) {
    let dir = TestConfigDir::new("nyaterm-action-layout-disclosures");
    let _cleanup = TestAppCleanup::new(cx);
    let (app, _, ref mut cx) = setup(cx, &dir);
    app.update(cx, |app, cx| {
        app.focus_settings_tab(SettingsTab::Interaction, cx);
        app.flush_settings_panel_snapshots(cx);
    });
    draw(cx);

    let click_description = |cx: &mut VisualTestContext, selector| {
        let bounds = cx.debug_bounds(selector).unwrap();
        let point = gpui::point(bounds.left() + px(24.), bounds.bottom() - px(16.));
        cx.simulate_click(point, gpui::Modifiers::default());
        draw(cx);
    };
    assert!(cx.debug_bounds("connections_toolbar-reset").is_none());
    click_description(cx, "connections_toolbar-disclosure");
    assert!(cx.debug_bounds("connections_toolbar-reset").is_some());
    click_description(cx, "file_browser_toolbar-disclosure");
    assert!(cx.debug_bounds("connections_toolbar-reset").is_none());
    assert!(cx.debug_bounds("file_browser_toolbar-reset").is_some());
    click_description(cx, "file_browser_toolbar-disclosure");
    assert!(cx.debug_bounds("file_browser_toolbar-reset").is_none());
    assert!(!app.read_with(cx, |app, _| app.settings_draft_dirty()));
}
