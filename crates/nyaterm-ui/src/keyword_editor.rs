use crate::{NyaColorPickerEvent, NyaColorPickerState};
use gpui::{AppContext as _, Context, Entity, Hsla, Subscription, Window, rgba};
use nyaterm_core::{KeywordHighlightRule, keyword_editor::KeywordHighlightEditorField};
use std::collections::HashMap;
#[derive(Default)]
pub struct KeywordColorPickerControls {
    fields: HashMap<String, (Entity<NyaColorPickerState>, Subscription, String)>,
}

impl KeywordColorPickerControls {
    const FIELDS: [KeywordHighlightEditorField; 4] = [
        KeywordHighlightEditorField::ColorDark,
        KeywordHighlightEditorField::BgDark,
        KeywordHighlightEditorField::ColorLight,
        KeywordHighlightEditorField::BgLight,
    ];

    fn control_key(rule_id: &str, field: KeywordHighlightEditorField) -> String {
        format!("{}:{}", rule_id, field.input_key())
    }

    pub fn color_of(rule: &KeywordHighlightRule, field: KeywordHighlightEditorField) -> &str {
        match field {
            KeywordHighlightEditorField::ColorDark => &rule.color_dark,
            KeywordHighlightEditorField::BgDark => &rule.bg_color_dark,
            KeywordHighlightEditorField::ColorLight => &rule.color_light,
            KeywordHighlightEditorField::BgLight => &rule.bg_color_light,
            _ => "",
        }
    }

    pub fn featured_colors(is_dark: bool) -> Vec<Hsla> {
        nyaterm_core::keyword_highlight_color_palette(is_dark)
            .iter()
            .filter_map(|value| nyaterm_core::themes::parse_color(value))
            .map(|bytes| gpui::Hsla::from(rgba(u32::from_be_bytes(bytes))))
            .collect()
    }

    /// Create/update/discard picker states for the supplied rules.
    pub fn sync<T: 'static>(
        &mut self,
        rules: &[KeywordHighlightRule],
        on_change: fn(&mut T, &str, KeywordHighlightEditorField, String, &mut Context<T>),
        window: &mut Window,
        cx: &mut Context<T>,
    ) {
        let mut live = std::collections::HashSet::new();
        for rule in rules {
            for field in Self::FIELDS {
                let key = Self::control_key(&rule.id, field);
                live.insert(key.clone());
                let value = Self::color_of(rule, field).to_string();
                if let Some((picker, _, previous)) = self.fields.get_mut(&key) {
                    if *previous != value {
                        Self::apply_value(picker, &value, window, cx);
                        *previous = value;
                    }
                    continue;
                }
                let picker = cx.new(|cx| {
                    let mut state = NyaColorPickerState::new(window, cx);
                    if let Some(bytes) = nyaterm_core::themes::parse_color(&value) {
                        state = state.default_value(rgba(u32::from_be_bytes(bytes)));
                    }
                    state
                });
                let rule_id = rule.id.clone();
                let subscription = cx.subscribe(&picker, move |this, _, event, cx| {
                    let NyaColorPickerEvent::Change(color) = event;
                    let value = match color {
                        Some(color) => {
                            let c = gpui::Rgba::from(*color);
                            let channel = |v: f32| (v * 255.).round().clamp(0., 255.) as u8;
                            format!(
                                "#{:02x}{:02x}{:02x}",
                                channel(c.r),
                                channel(c.g),
                                channel(c.b)
                            )
                        }
                        None => String::new(),
                    };
                    on_change(this, &rule_id, field, value, cx);
                });
                self.fields.insert(key, (picker, subscription, value));
            }
        }
        let stale: Vec<String> = self
            .fields
            .keys()
            .filter(|key| !live.contains(*key))
            .cloned()
            .collect();
        for key in stale {
            self.fields.remove(&key);
        }
    }

    fn apply_value<T: 'static>(
        picker: &Entity<NyaColorPickerState>,
        value: &str,
        window: &mut Window,
        cx: &mut Context<T>,
    ) {
        picker.update(cx, |picker, cx| {
            if let Some(bytes) = nyaterm_core::themes::parse_color(value) {
                picker.set_value(rgba(u32::from_be_bytes(bytes)), window, cx);
            } else {
                picker.clear_value(window, cx);
            }
        });
    }

    pub fn get(
        &self,
        rule_id: &str,
        field: KeywordHighlightEditorField,
    ) -> Option<&Entity<NyaColorPickerState>> {
        self.fields
            .get(&Self::control_key(rule_id, field))
            .map(|(picker, _, _)| picker)
    }

    pub fn set_cached_value(
        &mut self,
        rule_id: &str,
        field: KeywordHighlightEditorField,
        value: &str,
    ) {
        if let Some((_, _, previous)) = self.fields.get_mut(&Self::control_key(rule_id, field)) {
            *previous = value.to_string();
        }
    }
}
