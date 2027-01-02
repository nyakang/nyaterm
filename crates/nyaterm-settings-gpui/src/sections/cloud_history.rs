use gpui::{App, ClickEvent, FontWeight, IntoElement, Window, div, prelude::*, px, rgb, svg};
use nyaterm_core::CloudSyncHistoryEntry;
use nyaterm_i18n::t;
use nyaterm_ui::{NyaButton, NyaButtonVariant};

use nyaterm_ui::ThemePalette;
use std::{collections::HashMap, sync::OnceLock};
pub fn format_cloud_provider(provider: &str) -> String {
    match provider.trim() {
        "" => "Unknown".to_string(),
        "local_directory" => "Local directory".to_string(),
        "webdav" => "WebDAV".to_string(),
        "s3" => "S3".to_string(),
        "gitee_snippet" => "Gitee snippet".to_string(),
        "github_gist" => "GitHub gist".to_string(),
        "aliyun_drive" => "Aliyun Drive".to_string(),
        "google_drive" => "Google Drive".to_string(),
        "onedrive" => "OneDrive".to_string(),
        other => other.to_string(),
    }
}

fn format_duration_ms(duration_ms: Option<u64>) -> Option<String> {
    let value = duration_ms?;
    if value < 1000 {
        Some(format!("{value} ms"))
    } else if value < 60_000 {
        Some(format!("{:.1} s", value as f64 / 1000.0))
    } else {
        let minutes = value / 60_000;
        let seconds = (value % 60_000) as f64 / 1000.0;
        Some(format!("{minutes}m {seconds:.0}s"))
    }
}

pub fn cloud_sync_status_dot_color(palette: ThemePalette, status: &str) -> gpui::Rgba {
    match status {
        "running" => rgb(palette.link),
        "success" => rgb(palette.success),
        "failed" => rgb(palette.danger),
        "partial" | "conflict" => rgb(palette.warning),
        "disabled" => rgb(palette.text_dimmed),
        _ => rgb(palette.text_muted),
    }
}

fn cloud_sync_history_trigger(trigger: &str) -> String {
    t!(match trigger {
        "manual_restore" => "settings.syncRestore",
        "manual_sync" => "settings.syncNow",
        "manual_push" | "manual_provider_push" => "settings.syncHistory.push",
        "manual_pull" | "manual_provider_pull" => "settings.syncHistory.pull",
        "manual_force_push" | "manual_provider_force_push" => "settings.syncHistory.forcePush",
        "manual_force_pull" | "manual_provider_force_pull" => "settings.syncHistory.forcePull",
        "recover_current_remote" => "settings.syncHistory.recover",
        "auto_startup" => "settings.syncHistory.startup",
        "auto_periodic" => "settings.syncHistory.periodic",
        "auto_focus" => "settings.syncHistory.focus",
        "auto_settings" => "settings.syncHistory.settings",
        "auto_change" => "settings.syncHistory.change",
        "auto_deferred_pull" => "settings.syncHistory.deferredPull",
        "auto_retry" => "settings.syncHistory.retry",
        _ => "settings.syncHistory.other",
    })
    .to_string()
}

fn cloud_sync_history_summary(entry: &CloudSyncHistoryEntry) -> String {
    // Stored messages can be technical, long, or in a previous UI language.
    // Preserve them verbatim in details and use stable semantic summaries here.
    if entry.kind == "sync" && entry.status == "success" {
        // A successful push may be UpToDate. The trigger alone cannot prove
        // that bytes were uploaded or downloaded. Recognize only exact outcome
        // messages emitted by supported UI languages, otherwise stay neutral.
        // The shipped catalog is immutable. Index translations once, keeping
        // the original key priority when two locales share an outcome label.
        static OUTCOMES: OnceLock<HashMap<String, &'static str>> = OnceLock::new();
        let keys = OUTCOMES.get_or_init(|| {
            let mut keys = HashMap::new();
            let locales = nyaterm_i18n::available_locales();
            for key in [
                "settings.syncRestoreDone",
                "settings.syncUpToDate",
                "settings.syncPushSuccess",
                "settings.syncPullSuccess",
                "settings.syncRecoverCurrentSuccess",
            ] {
                for locale in &locales {
                    keys.entry(t!(key, locale = locale.as_ref()).to_string())
                        .or_insert(key);
                }
            }
            keys
        });
        if let Some(&key) = keys.get(entry.message.trim()) {
            return t!(key).to_string();
        }
    }
    t!(match entry.status.as_str() {
        "partial" => "settings.syncPartial",
        "conflict" => "settings.syncHistory.conflict",
        "failed" => "settings.syncHistory.failed",
        "cancelled" | "canceled" => "settings.syncHistory.cancelled",
        "running" => "settings.syncState.running",
        "success" if entry.kind == "backup" => "settings.syncHistory.backup",
        "success" => "settings.syncHistory.completed",
        _ => "settings.syncHistory.recorded",
    })
    .to_string()
}

pub fn cloud_sync_history_row(
    palette: ThemePalette,
    entry: &CloudSyncHistoryEntry,
    clock: String,
    expanded_timestamp: Option<String>,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    on_copy: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::AnyElement {
    let expanded = expanded_timestamp.is_some();
    let summary = cloud_sync_history_summary(entry);
    let trigger = cloud_sync_history_trigger(&entry.trigger);
    let duration = format_duration_ms(entry.duration_ms);
    let metadata = duration.as_ref().map_or_else(
        || trigger.clone(),
        |duration| format!("{trigger} · {duration}"),
    );
    let icon = match entry.status.as_str() {
        "success" => "icons/check.svg",
        "partial" | "conflict" => "icons/warning.svg",
        "failed" => "icons/close.svg",
        _ => "icons/clock.svg",
    };
    let actions = div()
        .flex()
        .flex_wrap()
        .gap_1()
        .child(
            NyaButton::new(
                format!("sync-history-toggle-{}", entry.id),
                if expanded {
                    t!("settings.historyHideDetails")
                } else {
                    t!("settings.historyViewDetails")
                },
            )
            .variant(NyaButtonVariant::Ghost)
            .compact()
            .small()
            .on_click(on_toggle),
        )
        .when(expanded, |this| {
            this.child(
                NyaButton::new(
                    format!("sync-history-copy-{}", entry.id),
                    t!("settings.syncHistory.copyDetails"),
                )
                .variant(NyaButtonVariant::Ghost)
                .compact()
                .small()
                .on_click(on_copy),
            )
        });
    let heading = div()
        .flex()
        .items_start()
        .gap_2()
        .child(
            div()
                .min_w_0()
                .flex_1()
                .text_size(nyaterm_ui::typography::UI_COMPACT_REMS)
                .font_weight(FontWeight(600.))
                .text_color(rgb(palette.text))
                .child(summary),
        )
        .child(
            div()
                .flex_none()
                .font_family(nyaterm_ui::presentation::gpui_code_font_family())
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.text_dimmed))
                .child(clock),
        );
    let content = div()
        .min_w_0()
        .flex_1()
        .flex()
        .flex_col()
        .gap_1()
        .child(heading)
        .child(
            div()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.text_muted))
                .child(metadata),
        )
        .when(entry.status == "conflict", |this| {
            this.child(
                div()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_muted))
                    .child(t!("settings.syncHistory.conflictHint")),
            )
        })
        .child(actions)
        .when_some(expanded_timestamp, |this, timestamp| {
            let details = div()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_2()
                .py_2()
                .text_size(nyaterm_ui::typography::UI_MICRO_REMS)
                .text_color(rgb(palette.text_muted))
                .child(detail_field(t!("settings.syncHistory.time"), timestamp))
                .child(detail_field(
                    t!("settings.syncHistory.provider"),
                    entry
                        .provider
                        .as_deref()
                        .map(format_cloud_provider)
                        .unwrap_or_else(|| "—".to_string()),
                ))
                .child(detail_field(t!("settings.syncHistory.trigger"), trigger))
                .when_some(duration, |this, duration| {
                    this.child(detail_field(t!("settings.syncHistory.duration"), duration))
                })
                .when_some(entry.revision.clone(), |this, revision| {
                    this.child(detail_field(t!("settings.historyRevision"), revision))
                })
                .child(detail_field(
                    t!("settings.syncHistory.event"),
                    format!("{} · {} · {}", entry.kind, entry.status, entry.trigger),
                ))
                .when(!entry.message.trim().is_empty(), |this| {
                    this.child(detail_field(
                        t!("settings.syncHistory.diagnostics"),
                        entry.message.clone(),
                    ))
                });
            this.child(details)
        });
    div()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(rgb(palette.surface_elevated))
        .child(
            div()
                .flex()
                .items_start()
                .gap_2()
                .child(
                    svg()
                        .path(icon)
                        .size(px(14.))
                        .mt(px(2.))
                        .flex_none()
                        .text_color(cloud_sync_status_dot_color(palette, &entry.status)),
                )
                .child(content),
        )
        .into_any_element()
}

fn detail_field(label: impl Into<gpui::SharedString>, value: String) -> impl IntoElement {
    div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(div().child(label.into()))
        .child(
            div()
                .whitespace_normal()
                .font_family(nyaterm_ui::presentation::gpui_code_font_family())
                .child(value),
        )
}

#[cfg(test)]
mod tests {
    use super::{cloud_sync_history_summary, format_duration_ms};
    use nyaterm_core::CloudSyncHistoryEntry;
    #[test]
    fn successful_push_does_not_imply_an_upload_and_old_language_outcomes_are_localized() {
        let mut entry = CloudSyncHistoryEntry::sync(
            "success",
            "manual_provider_push",
            None,
            None,
            nyaterm_i18n::t!("settings.syncUpToDate", locale = "en").to_string(),
        );
        assert_eq!(
            cloud_sync_history_summary(&entry),
            nyaterm_i18n::t!("settings.syncUpToDate")
        );
        entry.message = "unknown technical result".to_string();
        assert_eq!(
            cloud_sync_history_summary(&entry),
            nyaterm_i18n::t!("settings.syncHistory.completed")
        );
        entry.status = "conflict".to_string();
        assert_eq!(
            cloud_sync_history_summary(&entry),
            nyaterm_i18n::t!("settings.syncHistory.conflict")
        );
    }

    #[test]
    fn success_messages_from_other_locales_use_the_current_language() {
        let mut entry = CloudSyncHistoryEntry::sync("success", "manual_sync", None, None, "");
        for locale in nyaterm_i18n::available_locales() {
            let key = "settings.syncPullSuccess";
            entry.message = format!(" {} ", nyaterm_i18n::t!(key, locale = locale.as_ref()));
            assert_eq!(cloud_sync_history_summary(&entry), nyaterm_i18n::t!(key));
        }
        assert_eq!(format_duration_ms(None), None);
        assert_eq!(format_duration_ms(Some(980)).as_deref(), Some("980 ms"));
        assert_eq!(format_duration_ms(Some(1500)).as_deref(), Some("1.5 s"));
        assert_eq!(format_duration_ms(Some(63000)).as_deref(), Some("1m 3s"));
    }
}
