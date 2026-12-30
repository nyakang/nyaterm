use crate::features::FontCatalogLoadState;
use crate::features::normalize_font_family;
use gpui::AnyElement;
use gpui::AppContext as _;
use gpui::Context;
use gpui::Entity;
use gpui::InteractiveElement as _;
use gpui::IntoElement;
use gpui::ParentElement as _;
use gpui::SharedString;
use gpui::Styled as _;
use gpui::div;
use gpui::prelude::*;
use gpui::px;
use gpui::rgb;
use nyaterm_ui::NyaInputShell;
use nyaterm_ui::NyaSelect;
use nyaterm_ui::NyaSelectOption;
use nyaterm_ui::NyaSelectState;
use nyaterm_ui::presentation::number_input_box_from_state_with_metrics;
use std::collections::HashMap;
use std::sync::Arc;

use super::SettingsPanel;

pub(super) struct FontSelectOptionCache {
    state: Option<FontCatalogLoadState>,
    generation: Option<u64>,
    options: Arc<[NyaSelectOption]>,
    normalized_options: Arc<HashMap<String, String>>,
}

impl FontSelectOptionCache {
    pub(super) fn empty() -> Self {
        Self {
            state: None,
            generation: None,
            options: Arc::from(Vec::<NyaSelectOption>::new()),
            normalized_options: Arc::new(HashMap::new()),
        }
    }

    pub(super) fn update(
        &mut self,
        state: FontCatalogLoadState,
        generation: u64,
        source: &[String],
    ) {
        // Settings snapshots can change for unrelated fields while the system font catalog stays
        // the same. Reuse the descriptors across those renders instead of rebuilding them per
        // configured fallback row.
        if self.state == Some(state) && self.generation == Some(generation) {
            return;
        }

        let options: Arc<[NyaSelectOption]> = source
            .iter()
            .map(|option| {
                NyaSelectOption::new(option.clone(), option.clone()).font_family(option.clone())
            })
            .collect::<Vec<_>>()
            .into();
        let normalized_options = source
            .iter()
            .map(|option| (normalize_font_family(option), option.clone()))
            .collect();

        self.state = Some(state);
        self.generation = Some(generation);
        self.options = options;
        self.normalized_options = Arc::new(normalized_options);
    }
}

impl SettingsPanel {
    pub(in crate::features::pages::settings) fn form_select_control<I>(
        &mut self,
        id: I,
        options: Vec<NyaSelectOption>,
        selected_value: Option<String>,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<I>
    where
        I: Into<SharedString>,
    {
        let id = id.into();
        let select = self.select_entity(id.clone(), options, selected_value, disabled, cx);

        div()
            .id(id)
            .w_full()
            .h(px(self.ui_metrics().form_control_height()))
            .child(NyaSelect::new(&select).metrics(self.ui_metrics()))
    }

    pub(in crate::features::pages::settings) fn font_select_option_catalog(
        &mut self,
        terminal: bool,
    ) -> (Arc<[NyaSelectOption]>, Arc<HashMap<String, String>>) {
        let source = if terminal {
            self.settings.font_catalog.terminal_options()
        } else {
            self.settings.font_catalog.ui_options()
        };
        let state = self.settings.font_catalog.state();
        let generation = self.settings.font_catalog.generation();
        let cache = if terminal {
            &mut self.terminal_font_select_options
        } else {
            &mut self.ui_font_select_options
        };
        cache.update(state, generation, source);
        (
            Arc::clone(&cache.options),
            Arc::clone(&cache.normalized_options),
        )
    }

    pub(in crate::features::pages::settings) fn select_control<I>(
        &mut self,
        id: I,
        options: Vec<NyaSelectOption>,
        selected_value: Option<String>,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<I>
    where
        I: Into<SharedString>,
    {
        let id = id.into();
        let select = self.select_entity(id.clone(), options, selected_value, disabled, cx);

        div()
            .id(id)
            .w_full()
            .h(px(self.ui_metrics().form_control_height()))
            .child(NyaSelect::new(&select).metrics(self.ui_metrics()))
    }

    pub(in crate::features::pages::settings) fn font_select_control<I>(
        &mut self,
        id: I,
        options: Arc<[NyaSelectOption]>,
        selected_value: Option<String>,
        placeholder_content: Option<AnyElement>,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<I>
    where
        I: Into<SharedString>,
    {
        let id = id.into();
        let placeholder = selected_value.clone().unwrap_or_default();
        let select = self.select_entity_shared(id.clone(), options, selected_value, disabled, cx);
        select.update(cx, |state, cx| state.set_placeholder(placeholder, cx));
        let mut select_element = NyaSelect::new(&select)
            .metrics(self.ui_metrics())
            .appearance(true);
        if let Some(content) = placeholder_content {
            select_element = select_element.placeholder_content(content);
        }
        div()
            .id(id)
            .w_full()
            .h(px(self.ui_metrics().form_control_height()))
            .child(select_element)
    }

    pub(in crate::features::pages::settings) fn settings_choice_control(
        &mut self,
        id: &'static str,
        options: Vec<NyaSelectOption>,
        selected: &str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let selected_index = options.iter().position(|option| option.value() == selected);
        let items = options
            .iter()
            .map(|option| nyaterm_ui::NyaTabItem::new(option.label().clone()))
            .collect::<Vec<_>>();
        let select = self.select_entity(
            id.into(),
            options.clone(),
            Some(selected.to_owned()),
            false,
            cx,
        );
        let available = (self.content_width
            - 2. * nyaterm_ui::presentation::forms::SETTINGS_PREFERENCE_GROUP_INSET_PX)
            .clamp(0., 260.);
        div()
            .w_full()
            .h(px(self.ui_metrics().form_control_height()))
            .debug_selector(move || format!("{id}-choice"))
            .child(
                nyaterm_ui::NyaTabs::new(id)
                    .items(items)
                    .selected_index_if_visible(selected_index)
                    .fallback_when_labels_overflow(
                        px(available),
                        div()
                            .w_full()
                            .debug_selector(move || format!("{id}-select-fallback"))
                            .child(NyaSelect::new(&select).metrics(self.ui_metrics())),
                    )
                    .on_select(cx.listener(move |panel, index: &usize, _, cx| {
                        if let Some(option) = options.get(*index) {
                            panel.with_app(cx, |app, cx| {
                                app.on_select_changed(id, Some(option.value()), cx)
                            });
                        }
                    })),
            )
    }

    pub(in crate::features::pages::settings) fn settings_select_control<I, S>(
        &mut self,
        id: I,
        options: Vec<NyaSelectOption>,
        selected_value: S,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<I, S>
    where
        I: Into<SharedString>,
        S: Into<String>,
    {
        super::super::settings_input_control(self.form_select_control(
            id,
            options,
            Some(selected_value.into()),
            disabled,
            cx,
        ))
    }

    pub(in crate::features::pages::settings) fn settings_select_field<I, L, S>(
        &mut self,
        id: I,
        label: L,
        desc: Option<SharedString>,
        select: (Vec<NyaSelectOption>, S, bool),
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<I, L, S>
    where
        I: Into<SharedString>,
        L: Into<SharedString>,
        S: Into<String>,
    {
        let (options, selected_value, disabled) = select;
        let palette = self.theme_palette();
        super::super::settings_preference_row(
            palette,
            self.content_width,
            label,
            desc,
            self.form_select_control(id, options, Some(selected_value.into()), disabled, cx),
        )
    }

    /// An existing field, without creating one.
    ///
    /// The panel only ever looks inputs up: the entities are owned by `NyaTermApp`'s
    /// registry and arrive here through the snapshot, so the boundary that reveals a
    /// field is the boundary that builds it.
    pub(in crate::features) fn existing_text_input(
        &self,
        id: impl AsRef<str>,
    ) -> Option<Entity<nyaterm_ui::NyaInputState>> {
        self.text_inputs.get(id.as_ref()).cloned()
    }

    /// The text input for `id`, which an activation boundary must already have built.
    ///
    /// Renders nothing if it is missing rather than creating one. That would be a bug
    /// -- an input a tab or a revealed row draws but its ensure list forgot -- so it
    /// trips a debug assertion, and the
    /// `every_settings_surface_draws_only_inputs_it_built` test drives every tab and
    /// every reveal boundary to catch it before a release build ever sees a gap.
    pub(in crate::features) fn existing_text_input_box(
        &self,
        id: impl Into<SharedString>,
        multi_line: bool,
    ) -> AnyElement {
        let id = id.into();
        match self.existing_text_input(&id) {
            Some(field) => {
                let shell = NyaInputShell::new(id, &field).metrics(self.ui_metrics());
                if multi_line {
                    shell.multi_line().into_any_element()
                } else {
                    shell.into_any_element()
                }
            }
            None => {
                debug_assert!(false, "settings text input {id} was never built");
                div().into_any_element()
            }
        }
    }

    /// The text input for `id`, with the shell configured by the caller.
    pub(in crate::features) fn existing_text_input_box_with(
        &self,
        id: impl Into<SharedString>,
        multi_line: bool,
        configure: impl FnOnce(NyaInputShell) -> NyaInputShell,
    ) -> AnyElement {
        let id = id.into();
        match self.existing_text_input(&id) {
            Some(field) => {
                let shell = configure(NyaInputShell::new(id, &field).metrics(self.ui_metrics()));
                if multi_line {
                    shell.multi_line().into_any_element()
                } else {
                    shell.into_any_element()
                }
            }
            None => {
                debug_assert!(false, "settings text input {id} was never built");
                div().into_any_element()
            }
        }
    }

    /// A caption above the input for `id`, looked up rather than built.
    pub(in crate::features) fn existing_text_input_field(
        &self,
        id: impl Into<SharedString>,
        caption: impl Into<SharedString>,
        multi_line: bool,
    ) -> AnyElement {
        let palette = self.theme_palette();
        let caption = caption.into();
        let input = self.existing_text_input_box(id, multi_line);
        div()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_1()
            .when(!caption.is_empty(), |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(rgb(palette.text_muted))
                        .child(caption),
                )
            })
            .child(input)
            .into_any_element()
    }

    /// The number input for `id`, looked up rather than built.
    ///
    /// Its range and disabled flag were frozen when the ensure boundary created it:
    /// `NyaTermApp::number_input` returns early for an id it already has.
    pub(in crate::features) fn existing_number_input_box(
        &self,
        id: impl Into<SharedString>,
    ) -> AnyElement {
        let id = id.into();
        let palette = self.theme_palette();
        match self.number_inputs.get(id.as_ref()).cloned() {
            Some(field) => {
                number_input_box_from_state_with_metrics(id, palette, field, self.ui_metrics())
                    .into_any_element()
            }
            None => {
                debug_assert!(false, "settings number input {id} was never built");
                div().into_any_element()
            }
        }
    }

    pub(in crate::features::pages::settings) fn select_entity(
        &mut self,
        id: SharedString,
        options: Vec<NyaSelectOption>,
        selected_value: Option<String>,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> Entity<NyaSelectState> {
        let select = if let Some(select) = self.selects.field(&id) {
            select
        } else {
            self.create_select_entity(
                id.clone(),
                options.clone(),
                selected_value.clone(),
                disabled,
                cx,
            )
        };

        select.update(cx, |select, cx| {
            select.set_options(options, cx);
            select.set_selected_value(selected_value, cx);
            select.set_disabled(disabled, cx);
        });
        select
    }

    fn select_entity_shared(
        &mut self,
        id: SharedString,
        options: Arc<[NyaSelectOption]>,
        selected_value: Option<String>,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> Entity<NyaSelectState> {
        let select = if let Some(select) = self.selects.field(&id) {
            select
        } else {
            self.create_select_entity_shared(
                id.clone(),
                Arc::clone(&options),
                selected_value.clone(),
                disabled,
                cx,
            )
        };

        select.update(cx, |select, cx| {
            select.set_options_shared(options, cx);
            select.set_selected_value(selected_value, cx);
            select.set_disabled(disabled, cx);
        });
        select
    }

    fn create_select_entity(
        &mut self,
        id: SharedString,
        options: Vec<NyaSelectOption>,
        selected_value: Option<String>,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> Entity<NyaSelectState> {
        let select =
            cx.new(|cx| NyaSelectState::new(cx, options, selected_value).disabled(disabled));
        self.register_select_entity(id, select, cx)
    }

    fn create_select_entity_shared(
        &mut self,
        id: SharedString,
        options: Arc<[NyaSelectOption]>,
        selected_value: Option<String>,
        disabled: bool,
        cx: &mut Context<Self>,
    ) -> Entity<NyaSelectState> {
        let select =
            cx.new(|cx| NyaSelectState::new_shared(cx, options, selected_value).disabled(disabled));
        self.register_select_entity(id, select, cx)
    }

    fn register_select_entity(
        &mut self,
        id: SharedString,
        select: Entity<NyaSelectState>,
        cx: &mut Context<Self>,
    ) -> Entity<NyaSelectState> {
        let subscription_id = id.clone();
        let subscription =
            cx.subscribe(
                &select,
                move |panel: &mut SettingsPanel, _, event, cx| match event {
                    nyaterm_ui::NyaSelectEvent::Changed(value) => {
                        panel.with_app(cx, |app, cx| {
                            app.on_select_changed(&subscription_id, value.as_deref(), cx);
                        });
                    }
                },
            );
        self.selects.insert_field(id, select.clone());
        self.select_subscriptions.push(subscription);
        select
    }
}

pub(in crate::features::pages::settings) struct DesktopSettingsHost<'a, 'b> {
    panel: &'a mut SettingsPanel,
    cx: &'a mut Context<'b, SettingsPanel>,
}

impl<'a, 'b> DesktopSettingsHost<'a, 'b> {
    pub(in crate::features::pages::settings) fn new(
        panel: &'a mut SettingsPanel,
        cx: &'a mut Context<'b, SettingsPanel>,
    ) -> Self {
        Self { panel, cx }
    }
}

impl nyaterm_settings_gpui::SettingsControlHost for DesktopSettingsHost<'_, '_> {
    fn text_input_box(&mut self, id: &str, multiline: bool) -> AnyElement {
        self.panel.existing_text_input_box(id.to_owned(), multiline)
    }

    fn number_input_box(&mut self, id: &str) -> AnyElement {
        self.panel
            .existing_number_input_box(id.to_owned())
            .into_any_element()
    }

    fn form_select_control(
        &mut self,
        id: &str,
        options: Vec<NyaSelectOption>,
        selected: &str,
        disabled: bool,
    ) -> AnyElement {
        self.panel
            .form_select_control(
                id.to_owned(),
                options,
                Some(selected.to_owned()),
                disabled,
                self.cx,
            )
            .into_any_element()
    }

    fn wrap_search_item(&self, key: &'static str, content: AnyElement) -> AnyElement {
        crate::features::pages::settings::global_search::item_with_panel(
            key,
            content,
            self.cx.weak_entity(),
        )
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::FontSelectOptionCache;
    use crate::features::FontCatalogLoadState;

    #[test]
    fn font_select_option_cache_rebuilds_after_catalog_load() {
        let mut cache = FontSelectOptionCache::empty();
        cache.update(FontCatalogLoadState::Loading, 1, &["Inter".to_string()]);
        cache.update(
            FontCatalogLoadState::Loaded,
            1,
            &["JetBrains Mono".to_string()],
        );

        assert_eq!(cache.options[0].value(), "JetBrains Mono");
    }
}
