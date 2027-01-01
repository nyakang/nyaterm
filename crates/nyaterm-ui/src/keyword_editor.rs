use crate::{NyaColorPickerEvent, NyaColorPickerState};
use gpui::{AppContext as _, Context, Entity, Hsla, Subscription, Window, rgba};
use nyaterm_core::{KeywordHighlightRule, keyword_editor::KeywordHighlightEditorField};

struct Picker {
    state: Entity<NyaColorPickerState>,
    _subscription: Subscription,
    value: String,
}

#[derive(Default)]
pub struct KeywordColorPickerControls {
    active: Option<(String, [Picker; 4])>,
}

impl KeywordColorPickerControls {
    const FIELDS: [KeywordHighlightEditorField; 4] = [
        KeywordHighlightEditorField::ColorDark,
        KeywordHighlightEditorField::BgDark,
        KeywordHighlightEditorField::ColorLight,
        KeywordHighlightEditorField::BgLight,
    ];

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

    /// Only the current detail view owns pickers. Changing the selection
    /// drops the old subscriptions even if the picker popup is still closing.
    pub fn sync<T: 'static>(
        &mut self,
        rule: Option<&KeywordHighlightRule>,
        on_change: fn(&mut T, &str, KeywordHighlightEditorField, String, &mut Context<T>),
        window: &mut Window,
        cx: &mut Context<T>,
    ) {
        let Some(rule) = rule else {
            self.active = None;
            return;
        };
        if let Some((id, fields)) = &mut self.active
            && *id == rule.id
        {
            for (field, picker) in Self::FIELDS.into_iter().zip(fields) {
                let value = Self::color_of(rule, field);
                if picker.value != value {
                    Self::apply_value(&picker.state, value, window, cx);
                    value.clone_into(&mut picker.value);
                }
            }
            return;
        }
        let fields = Self::FIELDS.map(|field| {
            let value = Self::color_of(rule, field);
            let picker = cx.new(|cx| {
                let mut state = NyaColorPickerState::new(window, cx);
                if let Some(bytes) = nyaterm_core::themes::parse_color(value) {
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
            Picker {
                state: picker,
                _subscription: subscription,
                value: value.to_owned(),
            }
        });
        self.active = Some((rule.id.clone(), fields));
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
        let (id, fields) = self.active.as_ref()?;
        if id != rule_id {
            return None;
        }
        let index = Self::FIELDS.iter().position(|f| *f == field)?;
        Some(&fields[index].state)
    }

    pub fn set_cached_value(
        &mut self,
        rule_id: &str,
        field: KeywordHighlightEditorField,
        value: &str,
    ) {
        if let Some((id, fields)) = &mut self.active
            && id == rule_id
            && let Some(index) = Self::FIELDS.iter().position(|f| *f == field)
        {
            value.clone_into(&mut fields[index].value);
        }
    }
}
