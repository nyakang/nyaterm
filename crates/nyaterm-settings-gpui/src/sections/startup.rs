//! Startup preferences, target labels and row layout.
use crate::forms::{
    settings_button, settings_form_row, settings_preference_section, settings_switch,
};
use gpui::{AnyElement, App, ClickEvent, IntoElement, Window, div, prelude::*, px, rgb, rgba};
use nyaterm_core::AppSettingsSummary;
use nyaterm_core::connection_tree::NodeKind;
use nyaterm_core::models::sessions::{Group, SavedConnection};
use nyaterm_core::models::startup::{StartupMode, StartupTarget, supports_automatic_start};
use nyaterm_i18n::t;
use nyaterm_ui::visual::radius;
use nyaterm_ui::{NyaRadioGroup, NyaScrollable, NyaSelectOption, ThemePalette};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

/// Only projected labels and identities survive the catalog read.
#[derive(PartialEq, Eq)]
pub struct StartupOptions {
    revisions: (u64, u64),
    locale: String,
    options: Arc<[NyaSelectOption]>,
    values: HashSet<String>,
}

impl StartupOptions {
    pub fn project(
        previous: Option<&Arc<Self>>,
        revisions: (u64, u64),
        groups: &[Group],
        connections: &[SavedConnection],
    ) -> Arc<Self> {
        let locale = nyaterm_i18n::active_locale();
        if let Some(previous) = previous
            && previous.revisions == revisions
            && previous.locale == *locale
        {
            return previous.clone();
        }
        let group_label = t!("settings.startupGroup");
        let connection_label = t!("settings.startupConnection");
        let unsupported = t!("settings.startupUnsupported");
        let mut paths = HashMap::new();
        let index = nyaterm_core::assets::build_group_index(groups);
        let options: Arc<[NyaSelectOption]> = groups
            .iter()
            .map(|group| {
                (
                    "group",
                    group.id.as_str(),
                    group.name.as_str(),
                    group.parent_id.as_deref(),
                    false,
                )
            })
            .chain(connections.iter().map(|connection| {
                (
                    "connection",
                    connection.id.as_str(),
                    connection.name.as_str(),
                    connection.group_id.as_deref(),
                    !supports_automatic_start(&connection.config),
                )
            }))
            .map(|(kind, id, name, parent, disabled)| {
                let label = if kind == "group" {
                    &group_label
                } else {
                    &connection_label
                };
                let path = paths.entry(parent).or_insert_with(|| {
                    nyaterm_core::assets::build_group_path_with_index(&index, parent)
                        .into_iter()
                        .filter(|segment| segment.id.is_some())
                        .map(|segment| segment.name)
                        .collect::<Vec<_>>()
                        .join(" / ")
                });
                let title = if path.is_empty() {
                    format!("{label} · {name}")
                } else {
                    format!("{label} · {path} / {name}")
                };
                let subtitle = if disabled {
                    unsupported.to_string()
                } else {
                    path.clone()
                };
                NyaSelectOption::new(format!("{kind}:{id}"), title.clone())
                    .search_text(format!("{title} {path}"))
                    .subtitle(subtitle)
                    .disabled(disabled)
            })
            .collect();
        let values = options
            .iter()
            .map(|option| option.value().to_owned())
            .collect();
        Arc::new(Self {
            revisions,
            locale: locale.to_string(),
            options,
            values,
        })
    }

    pub fn choices(
        &self,
        index: usize,
        target: Option<&StartupTarget>,
    ) -> (Arc<[NyaSelectOption]>, Option<String>) {
        let Some(target) = target else {
            return (self.options.clone(), None);
        };
        let value = target
            .reference()
            .map(|(kind, id)| match kind {
                NodeKind::Group => format!("group:{id}"),
                NodeKind::Connection => format!("connection:{id}"),
            })
            .unwrap_or_else(|| format!("unavailable:{index}"));
        let choices = if self.values.contains(&value) {
            self.options.clone()
        } else {
            // Only the affected row may expose its disabled fallback.
            self.options
                .iter()
                .cloned()
                .chain(std::iter::once(
                    NyaSelectOption::new(value.clone(), t!("settings.startupMissing"))
                        .disabled(true),
                ))
                .collect()
        };
        (choices, Some(value))
    }
}

#[derive(Clone)]
pub enum StartupAction {
    SetMode(StartupMode),
    ToggleLayout,
    Move(usize, usize),
    Remove(usize),
}

type StartupHandler = Rc<dyn Fn(StartupAction, &mut App)>;

pub fn render(
    palette: ThemePalette,
    summary: &AppSettingsSummary,
    mut select: impl FnMut(usize, Option<&StartupTarget>) -> AnyElement,
    wrap: impl Fn(&'static str, AnyElement) -> AnyElement,
    dispatch: StartupHandler,
) -> AnyElement {
    let mode = &summary.startup_mode;
    let click = |action: StartupAction| {
        let dispatch = dispatch.clone();
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| dispatch(action.clone(), cx)
    };
    let selected = match *mode {
        StartupMode::None => Some(0),
        StartupMode::LastSession => Some(1),
        StartupMode::Specified => Some(2),
        StartupMode::Unknown(_) => None,
    };
    let radio_dispatch = dispatch.clone();
    let radio = NyaRadioGroup::new("settings.startup.mode")
        .items([
            t!("settings.startupNone"),
            t!("settings.startupLast"),
            t!("settings.startupSpecified"),
        ])
        .selected_index(selected)
        .on_select(move |index, _, cx| {
            let mode = match index {
                1 => StartupMode::LastSession,
                2 => StartupMode::Specified,
                _ => StartupMode::None,
            };
            radio_dispatch(StartupAction::SetMode(mode), cx);
        });
    let mut content = div().flex().flex_col().gap_3().child(radio);
    if *mode == StartupMode::LastSession {
        content = content.child(wrap(
            "settings.startupRestoreWindowLayout",
            settings_form_row(
                palette,
                t!("settings.startupRestoreWindowLayout"),
                None,
                settings_switch(
                    palette,
                    "general-startup-restore-window-layout",
                    summary.startup_restore_window_layout,
                    click(StartupAction::ToggleLayout),
                ),
            )
            .into_any_element(),
        ));
    } else if *mode == StartupMode::Specified {
        let targets = &summary.startup_targets;
        let mut rows = div().flex().flex_col().gap_2().max_h(px(280.));
        for (index, target) in targets.iter().enumerate() {
            let selector = select(index, Some(target));
            let mut row = div()
                .flex()
                .items_center()
                .flex_shrink_0()
                .gap_2()
                .child(div().flex_1().min_w_0().child(selector));
            if index > 0 {
                row = row.child(settings_button(
                    format!("startup-up-{index}"),
                    t!("settings.startupMoveUp"),
                    click(StartupAction::Move(index, index - 1)),
                ));
            }
            if index + 1 < targets.len() {
                row = row.child(settings_button(
                    format!("startup-down-{index}"),
                    t!("settings.startupMoveDown"),
                    click(StartupAction::Move(index, index + 1)),
                ));
            }
            rows = rows.child(row.child(settings_button(
                format!("startup-remove-{index}"),
                t!("common.delete"),
                click(StartupAction::Remove(index)),
            )));
        }
        if targets.is_empty() {
            content = content.child(t!("settings.startupEmpty").to_string());
        }
        content = content
            .child(
                div()
                    .min_w_0()
                    .rounded(radius::CONTROL)
                    .border_1()
                    .border_color(rgba((palette.border << 8) | 0x80))
                    .p_3()
                    .child(rows.overflow_y_scrollbar()),
            )
            .child(wrap(
                "settings.startupAdd",
                settings_form_row(
                    palette,
                    t!("settings.startupAdd"),
                    None,
                    select(targets.len(), None),
                )
                .into_any_element(),
            ))
            .child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(t!("settings.startupTargetsHint").to_string()),
            );
    } else if matches!(mode, StartupMode::Unknown(_)) {
        content = content.child(t!("settings.startupUnknown").to_string());
    }
    wrap(
        "settings.startupTitle",
        settings_preference_section(
            palette,
            Some(t!("settings.startupTitle")),
            Some(t!("settings.startupHint")),
            content,
        )
        .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use super::StartupOptions;
    use nyaterm_core::Group;
    use nyaterm_core::models::startup::StartupTarget;
    use std::sync::Arc;

    #[test]
    fn valid_targets_share_the_add_catalog_and_missing_choices_stay_local() {
        let groups = [
            Group {
                id: "root".into(),
                name: "Region".into(),
                ..Default::default()
            },
            Group {
                id: "lab:1".into(),
                name: "Lab".into(),
                parent_id: Some("root".into()),
                ..Default::default()
            },
        ];
        let catalog = StartupOptions::project(None, (1, 2), &groups, &[]);
        let (options, selected) = catalog.choices(1, None);
        assert!(selected.is_none());
        let (row, selected) = catalog.choices(0, Some(&StartupTarget::group("lab:1")));
        assert!(Arc::ptr_eq(&options, &row));
        assert_eq!(selected.as_deref(), Some("group:lab:1"));
        assert!(row[1].label().ends_with("Region / Lab"));
        let (missing, selected) = catalog.choices(1, Some(&StartupTarget::connection("lab:1")));
        assert_eq!(selected.as_deref(), Some("connection:lab:1"));
        assert_eq!(missing.len(), 3);
        assert_eq!(options.len(), 2);
        assert_eq!(missing.last().unwrap().value(), "connection:lab:1");
        let changed = StartupOptions::project(Some(&catalog), (2, 2), &groups, &[]);
        assert!(!Arc::ptr_eq(&catalog, &changed));
    }
}
