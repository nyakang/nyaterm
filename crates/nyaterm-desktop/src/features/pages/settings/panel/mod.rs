//! Settings panel entity; immutable snapshots, controls and rendering stay separate.
mod actions;
mod controls;
#[cfg(test)]
mod native_probe;
mod snapshot;
#[cfg(test)]
mod tests;
mod view;

use crate::features::NyaTermApp;
use crate::features::selects::SelectRegistry;
use crate::features::settings::spacing::TerminalSpacing;
use crate::features::translation::state::settings::TranslationSettingsView;
use crate::theme::ThemePalette;
pub(in crate::features::pages::settings) use controls::DesktopSettingsHost;
use controls::FontSelectOptionCache;
use gpui::AppContext as _;
use gpui::Context;
use gpui::Entity;
use gpui::FocusHandle;
use gpui::Focusable;
use gpui::SharedString;
use gpui::Subscription;
use gpui::WeakEntity;
use nyaterm_ui::NyaNumberInputState;
use nyaterm_ui::NyaSliderState;
use nyaterm_ui::NyaSliderValue;
pub(in crate::features) use snapshot::{
    AiSettingsPresentation, CloudSyncPresentation, MasterPasswordPresentation, SettingsChrome,
    SettingsPresentation, SettingsSectionPresentation, SettingsSnapshot,
    TransferSettingsPresentation,
};
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;

pub(in crate::features) struct SettingsPanel {
    focus: FocusHandle,
    pub(in crate::features) quake_focus: FocusHandle,
    pub(in crate::features::pages::settings) search: super::global_search::SettingsSearchState,
    content_scroll_handles: HashMap<String, gpui::ScrollHandle>,
    pub(in crate::features::pages::settings) agent_disclosure_focus:
        HashMap<(String, &'static str), FocusHandle>,
    pub(in crate::features::pages::settings) pane_width: f32,
    pub(in crate::features::pages::settings) pane_height: f32,
    pub(in crate::features::pages::settings) content_width: f32,
    /// Staged V4 conflict selections and candidate choices. They survive
    /// presentation refreshes and are reset whenever the conflict summary
    /// changes (a new preview or an applied batch).
    pub(in crate::features::pages::settings) cloud_sync_conflict_selection: BTreeSet<usize>,
    pub(in crate::features::pages::settings) cloud_sync_conflict_choices: BTreeMap<usize, usize>,
    pub(in crate::features::pages::settings) cloud_sync_conflict_signature: u64,
    /// Whether the per-field conflict rows are expanded below the group cards.
    /// Off by default: the grouped cards are the primary surface.
    pub(in crate::features::pages::settings) sync_advanced_open: bool,
    pub(in crate::features::pages::settings) sync_preview_generation: u64,
    pub(in crate::features::pages::settings) cloud_sync_conflict_rows_visible: bool,
    app: WeakEntity<NyaTermApp>,
    snapshot: Option<SettingsSnapshot>,
    pub(in crate::features) settings: SettingsPresentation,
    pub(in crate::features) ai: AiSettingsPresentation,
    pub(in crate::features) cloud_sync: CloudSyncPresentation,
    pub(in crate::features) translation: TranslationSettingsView,
    pub(super) ai_rule_focus: super::ai::rules::AiRuleFocus,
    pub(super) translation_focus: super::translation::TranslationPanelFocus,
    pub(in crate::features) transfer: TransferSettingsPresentation,
    text_inputs: HashMap<SharedString, Entity<nyaterm_ui::NyaInputState>>,
    number_inputs: HashMap<SharedString, Entity<NyaNumberInputState>>,
    pub(in crate::features::pages::settings) image_opacity_slider: Entity<NyaSliderState>,
    pub(in crate::features::pages::settings) content_opacity_slider: Entity<NyaSliderState>,
    pub(in crate::features::pages::settings) window_opacity_slider: Entity<NyaSliderState>,
    pub(in crate::features::pages::settings) data_directory_generation: u64,
    pub(in crate::features::pages::settings) data_directory_checking: bool,
    /// Validated but not yet queued data-directory change shown inline.
    pub(in crate::features::pages::settings) data_directory_choice:
        Option<nyaterm_core::data_directory::PreparedSwitch>,
    pub(in crate::features::pages::settings) image_opacity_focus: gpui::FocusHandle,
    pub(in crate::features::pages::settings) content_opacity_focus: gpui::FocusHandle,
    pub(in crate::features::pages::settings) window_opacity_focus: gpui::FocusHandle,
    last_image_opacity: u8,
    last_content_opacity: u8,
    last_window_opacity: u8,
    pub(in crate::features::pages::settings) spacing_sliders: [Entity<NyaSliderState>; 2],
    slider_subscriptions: Vec<Subscription>,
    pub(in crate::features::pages::settings) theme_picker_controls:
        super::workspace::theme_designer::ThemePickerControls,
    pub(in crate::features::pages::settings) keyword_color_pickers:
        super::terminal::keywords::KeywordColorPickerControls,
    /// Presentation only: retained for this window across category and tab changes.
    pub(in crate::features::pages::settings) connection_types_collapsed: bool,
    pub(in crate::features::pages::settings) action_layout_expanded:
        Option<nyaterm_core::models::settings::action_layout::ActionSurface>,
    pub(in crate::features::pages::settings) connection_type_drop_target:
        Option<super::workspace::connection_types::ConnectionTypeDropTarget>,
    pub(in crate::features::pages::settings) connection_type_drop_clock_armed: bool,
    pub(in crate::features::pages::settings) appearance_font_drag:
        Option<super::workspace::appearance::AppearanceFontReorderPreview>,
    selects: SelectRegistry,
    select_subscriptions: Vec<Subscription>,
    ui_font_select_options: FontSelectOptionCache,
    terminal_font_select_options: FontSelectOptionCache,
    #[cfg(test)]
    paint_count: usize,
    #[cfg(test)]
    rebuild_count: usize,
}

impl SettingsPanel {
    pub(in crate::features) fn new(app: WeakEntity<NyaTermApp>, cx: &mut Context<Self>) -> Self {
        let mut spacing_subscriptions = Vec::new();
        let spacing_sliders = TerminalSpacing::ALL.map(|field| {
            let options = field.options();
            let slider = cx.new(|_| {
                NyaSliderState::new()
                    .min(options.min as f32)
                    .max(options.max as f32)
                    .step(options.step as f32)
                    .default_value(field.default_value() as f32)
            });
            spacing_subscriptions.push(cx.subscribe(&slider, move |this, _, event, cx| {
                if let nyaterm_ui::NyaSliderEvent::Change(NyaSliderValue::Single(value)) = event {
                    this.change_terminal_spacing(field, f64::from(*value), cx);
                }
            }));
            slider
        });
        let image_opacity_slider = cx.new(|_| NyaSliderState::new().default_value(100.));
        let content_opacity_slider = cx.new(|_| NyaSliderState::new().default_value(82.));
        let window_opacity_slider = cx.new(|_| NyaSliderState::new().default_value(20.));
        let window_subscription = cx.observe(&window_opacity_slider, |this, slider, cx| {
            let NyaSliderValue::Single(value) = slider.read(cx).value() else {
                return;
            };
            let value = value.round().clamp(0., 100.) as u8;
            if value != this.last_window_opacity {
                this.last_window_opacity = value;
                this.set_window_background_opacity(value, cx);
            }
        });
        let image_subscription = cx.observe(&image_opacity_slider, |this, slider, cx| {
            let NyaSliderValue::Single(value) = slider.read(cx).value() else {
                return;
            };
            let value = value.round().clamp(0., 100.) as u8;
            if value != this.last_image_opacity {
                this.last_image_opacity = value;
                this.set_background_image_opacity(value, cx);
            }
        });
        let content_subscription = cx.observe(&content_opacity_slider, |this, slider, cx| {
            let NyaSliderValue::Single(value) = slider.read(cx).value() else {
                return;
            };
            let value = value.round().clamp(0., 100.) as u8;
            if value != this.last_content_opacity {
                this.last_content_opacity = value;
                this.set_background_content_opacity(value, cx);
            }
        });
        Self {
            search: super::global_search::SettingsSearchState::new(cx),
            content_scroll_handles: HashMap::new(),
            pane_width: 0.,
            pane_height: 0.,
            content_width: 0.,
            cloud_sync_conflict_selection: BTreeSet::new(),
            cloud_sync_conflict_choices: BTreeMap::new(),
            cloud_sync_conflict_signature: 0,
            sync_advanced_open: false,
            sync_preview_generation: 0,
            cloud_sync_conflict_rows_visible: false,
            app,
            focus: cx.focus_handle(),
            quake_focus: cx.focus_handle(),
            agent_disclosure_focus: HashMap::new(),
            snapshot: None,
            settings: SettingsPresentation::empty(cx),
            ai: AiSettingsPresentation::empty(cx),
            cloud_sync: CloudSyncPresentation::default(),
            translation: TranslationSettingsView::default(),
            ai_rule_focus: Default::default(),
            translation_focus: super::translation::TranslationPanelFocus::default(),
            transfer: TransferSettingsPresentation::default(),
            text_inputs: HashMap::new(),
            number_inputs: HashMap::new(),
            image_opacity_slider,
            content_opacity_slider,
            window_opacity_slider,
            data_directory_generation: 0,
            data_directory_checking: false,
            data_directory_choice: None,
            image_opacity_focus: cx.focus_handle(),
            content_opacity_focus: cx.focus_handle(),
            window_opacity_focus: cx.focus_handle(),
            last_image_opacity: 100,
            last_content_opacity: 82,
            last_window_opacity: 20,
            spacing_sliders,
            slider_subscriptions: [
                image_subscription,
                content_subscription,
                window_subscription,
            ]
            .into_iter()
            .chain(spacing_subscriptions)
            .collect(),
            theme_picker_controls: Default::default(),
            keyword_color_pickers: Default::default(),
            connection_types_collapsed: false,
            action_layout_expanded: None,
            connection_type_drop_target: None,
            connection_type_drop_clock_armed: false,
            appearance_font_drag: None,
            selects: SelectRegistry::default(),
            select_subscriptions: Vec::new(),
            ui_font_select_options: FontSelectOptionCache::empty(),
            terminal_font_select_options: FontSelectOptionCache::empty(),
            #[cfg(test)]
            paint_count: 0,
            #[cfg(test)]
            rebuild_count: 0,
        }
    }

    #[cfg(test)]
    pub(in crate::features) fn snapshot(&self) -> Option<&SettingsSnapshot> {
        self.snapshot.as_ref()
    }

    #[cfg(test)]
    pub(in crate::features) fn paint_count(&self) -> usize {
        self.paint_count
    }

    pub(in crate::features) fn set_snapshot(
        &mut self,
        snapshot: SettingsSnapshot,
        cx: &mut Context<Self>,
    ) {
        self.search.refresh(snapshot.settings.summary(), cx);
        if self.snapshot.as_ref() == Some(&snapshot) {
            return;
        }
        if self
            .snapshot
            .as_ref()
            .is_some_and(|previous| previous.active_tab != snapshot.active_tab)
            && !self.search.expects_tab(snapshot.active_tab)
        {
            self.clear_global_search(cx);
        }
        if !snapshot.draft_open {
            self.clear_global_search(cx);
        }
        let image_opacity = snapshot.settings.summary.background_image_opacity;
        self.last_image_opacity = image_opacity;
        if self.image_opacity_slider.read(cx).value()
            != NyaSliderValue::Single(f32::from(image_opacity))
        {
            self.image_opacity_slider =
                cx.new(|_| NyaSliderState::new().default_value(f32::from(image_opacity)));
            self.slider_subscriptions[0] =
                cx.observe(&self.image_opacity_slider, |this, slider, cx| {
                    let NyaSliderValue::Single(value) = slider.read(cx).value() else {
                        return;
                    };
                    let value = value.round().clamp(0., 100.) as u8;
                    if value != this.last_image_opacity {
                        this.last_image_opacity = value;
                        this.set_background_image_opacity(value, cx);
                    }
                });
        }
        let content_opacity = snapshot.settings.summary.background_content_opacity;
        self.last_content_opacity = content_opacity;
        if self.content_opacity_slider.read(cx).value()
            != NyaSliderValue::Single(f32::from(content_opacity))
        {
            self.content_opacity_slider =
                cx.new(|_| NyaSliderState::new().default_value(f32::from(content_opacity)));
            self.slider_subscriptions[1] =
                cx.observe(&self.content_opacity_slider, |this, slider, cx| {
                    let NyaSliderValue::Single(value) = slider.read(cx).value() else {
                        return;
                    };
                    let value = value.round().clamp(0., 100.) as u8;
                    if value != this.last_content_opacity {
                        this.last_content_opacity = value;
                        this.set_background_content_opacity(value, cx);
                    }
                });
        }
        let window_opacity = snapshot.settings.summary.window_background_opacity;
        self.last_window_opacity = window_opacity;
        if self.window_opacity_slider.read(cx).value()
            != NyaSliderValue::Single(f32::from(window_opacity))
        {
            self.window_opacity_slider =
                cx.new(|_| NyaSliderState::new().default_value(f32::from(window_opacity)));
            self.slider_subscriptions[2] =
                cx.observe(&self.window_opacity_slider, |this, slider, cx| {
                    let NyaSliderValue::Single(value) = slider.read(cx).value() else {
                        return;
                    };
                    let value = value.round().clamp(0., 100.) as u8;
                    if value != this.last_window_opacity {
                        this.last_window_opacity = value;
                        this.set_window_background_opacity(value, cx);
                    }
                });
        }
        self.settings = snapshot.settings.clone();
        self.ai = snapshot.ai.clone();
        self.cloud_sync = snapshot.cloud_sync.clone();
        self.translation = snapshot.translation.clone();
        self.transfer = snapshot.transfer.clone();
        self.text_inputs = snapshot.text_inputs.clone();
        self.number_inputs = snapshot.number_inputs.clone();
        self.snapshot = Some(snapshot);
        cx.spawn(async move |this, cx| {
            let _ = this.update_in(cx, |panel, window, cx| {
                for (field, slider) in TerminalSpacing::ALL.into_iter().zip(&panel.spacing_sliders)
                {
                    let value = field.value(panel.settings.summary()) as f32;
                    if slider.read(cx).value() != NyaSliderValue::Single(value) {
                        slider.update(cx, |slider, cx| slider.set_value(value, window, cx));
                    }
                }
                panel.sync_theme_picker_controls(window, cx);
                let config = panel.settings.keyword_config();
                let expanded = panel
                    .settings
                    .keyword_highlight_presentation
                    .expanded_id
                    .as_deref();
                let rule = expanded
                    .filter(|_| {
                        config.enabled
                            && panel.snapshot.as_ref().is_some_and(|snapshot| {
                                snapshot.draft_open
                                    && snapshot.active_tab
                                        == crate::models::SettingsTab::TerminalGeneral
                            })
                    })
                    .and_then(|id| config.rules.iter().find(|rule| rule.id == id));
                panel.keyword_color_pickers.sync(
                    rule,
                    |panel, rule_id, field, value, cx| {
                        panel.with_app(cx, |app, cx| {
                            app.set_keyword_highlight_rule_color_field(
                                rule_id.to_owned(),
                                field,
                                &value,
                                cx,
                            )
                        });
                    },
                    window,
                    cx,
                );
            });
        })
        .detach();
        #[cfg(test)]
        {
            self.rebuild_count += 1;
        }
        cx.notify();
    }

    pub(in crate::features::pages::settings) fn change_terminal_spacing(
        &self,
        field: TerminalSpacing,
        value: f64,
        cx: &mut Context<Self>,
    ) {
        self.with_app(cx, |app, cx| {
            app.set_terminal_spacing(field, value, cx);
            app.sync_terminal_spacing_input(field, cx);
        });
    }

    pub(in crate::features::pages::settings) fn with_app<R: Default>(
        &self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut NyaTermApp, &mut Context<NyaTermApp>) -> R,
    ) -> R {
        let Some(app) = self.app.upgrade() else {
            return R::default();
        };
        app.update(cx, |app, cx| {
            let result = f(app, cx);
            app.request_settings_panel_refresh(cx);
            result
        })
    }

    pub(in crate::features::pages::settings) fn app_runtime(
        &self,
        cx: &Context<Self>,
    ) -> Option<nyaterm_core::runtime::AppRuntime> {
        self.app.upgrade().map(|app| app.read(cx).runtime.clone())
    }

    /// Background of the live terminal theme.
    ///
    /// The keyword preview paints its sample text over the terminal, so it
    /// needs the same background the rule editor uses.
    pub(in crate::features::pages::settings) fn terminal_background(
        &self,
        cx: &gpui::App,
    ) -> Option<u32> {
        self.app
            .upgrade()
            .map(|app| app.read(cx).terminal_theme_palette().terminal_bg)
    }

    pub(in crate::features::pages::settings) fn http_mcp_view(
        &self,
        cx: &gpui::App,
    ) -> crate::app_shell::HttpMcpView {
        self.app
            .upgrade()
            .map(|app| app.read(cx).http_mcp_view(cx))
            .unwrap_or_default()
    }

    pub(in crate::features::pages::settings) fn mcp_host_status(
        &self,
        cx: &Context<Self>,
    ) -> crate::features::mcp::McpHostStatus {
        self.app
            .upgrade()
            .map(|app| app.read(cx).mcp_host_status())
            .unwrap_or(crate::features::mcp::McpHostStatus::Unavailable)
    }

    pub(in crate::features) fn ui_metrics(&self) -> nyaterm_ui::sizing::UiMetrics {
        self.settings_chrome().metrics
    }

    pub(in crate::features) fn theme_palette(&self) -> ThemePalette {
        self.settings_chrome().palette
    }

    pub(in crate::features::pages::settings) fn settings_chrome(&self) -> SettingsChrome {
        self.snapshot
            .as_ref()
            .map(|snapshot| snapshot.chrome)
            .expect("settings panel render requires a snapshot")
    }
}
impl Focusable for SettingsPanel {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}
