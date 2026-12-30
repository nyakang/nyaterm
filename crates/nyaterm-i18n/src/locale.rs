//! Locale aliases and language-picker presentation.

use std::borrow::Cow;

use crate::catalog::CANONICAL_LOCALES;

/// The catalog id every unrecognised language falls back to. Matches the
/// `fallback` passed to `rust_i18n::i18n!` in the crate root.
const FALLBACK_LOCALE: &str = "en";

/// The single simplified-Chinese catalog. Several legacy ids map onto it.
const SIMPLIFIED_CHINESE_LOCALE: &str = "zh-CN";

/// The single traditional-Chinese catalog. Region/script variants fold here.
const TRADITIONAL_CHINESE_LOCALE: &str = "zh-TW";

/// The single Portuguese catalog. Region variants fold here.
const BRAZILIAN_PORTUGUESE_LOCALE: &str = "pt-BR";

/// Map a stored UI language onto a catalog id rust-i18n can resolve.
///
/// rust-i18n only de-specialises by stripping subtags, so `zh-Hans` would walk to
/// `zh` and then to English because no `zh` catalog exists. NyaTerm has persisted
/// `zh`, `zh_CN`, and `zh-Hans` since the Tauri builds, and now ships several more
/// languages, so region and script aliases have to be folded onto their canonical
/// catalog here or existing installs silently switch to English.
///
/// The folding rules are:
/// * `zh-Hans` / `zh-CN` / `zh-SG` / bare `zh` -> `zh-CN`
/// * `zh-Hant` / `zh-TW` / `zh-HK` / `zh-MO` -> `zh-TW`
/// * `pt` / `pt-*` -> `pt-BR` (only Brazilian Portuguese ships a catalog)
/// * `en-*` -> `en`, `ja-*` -> `ja`, `ko-*` -> `ko`, `fr-*` -> `fr`, `ru-*` -> `ru`
/// * anything else -> `en`
pub fn normalize_locale(language: &str) -> Cow<'static, str> {
    canonical_locale(language).unwrap_or(Cow::Borrowed(FALLBACK_LOCALE))
}

/// Resolve a language tag to a shipped catalog, or `None` when the tag is
/// unknown. Unlike [`normalize_locale`], this lets first-launch detection skip
/// an unsupported first preference and inspect the next one.
fn canonical_locale(language: &str) -> Option<Cow<'static, str>> {
    let normalized_input = language.trim().replace('_', "-");
    // sys-locale returns BCP 47 tags, but stored settings may contain POSIX
    // forms such as `zh_CN.UTF-8` or `sr_RS@latin`. The encoding/modifier is not
    // part of the catalog id.
    let requested = normalized_input
        .split(['.', '@'])
        .next()
        .unwrap_or(&normalized_input);
    let lower = requested.to_ascii_lowercase();

    // These are explicit untranslated-message preferences, not unsupported
    // languages to skip when walking a LANGUAGE preference list.
    if matches!(lower.as_str(), "c" | "posix") {
        return Some(Cow::Borrowed(FALLBACK_LOCALE));
    }
    if is_simplified_chinese(&lower) {
        return Some(Cow::Borrowed(SIMPLIFIED_CHINESE_LOCALE));
    }
    if is_traditional_chinese(&lower) {
        return Some(Cow::Borrowed(TRADITIONAL_CHINESE_LOCALE));
    }
    if is_portuguese(&lower) {
        return Some(Cow::Borrowed(BRAZILIAN_PORTUGUESE_LOCALE));
    }

    // Match the exact canonical id first, then the primary language subtag, so
    // `fr-FR` and `ja-JP` resolve to their base catalog rather than English.
    let primary = lower.split('-').next().unwrap_or(&lower);
    CANONICAL_LOCALES
        .iter()
        .copied()
        .find(|canonical| {
            canonical.eq_ignore_ascii_case(requested) || canonical.eq_ignore_ascii_case(primary)
        })
        .map(Cow::Borrowed)
}

/// Detect the operating system's preferred locale and map it to a shipped catalog.
///
/// Returns `en` when the platform does not expose a locale or the locale is not
/// one NyaTerm ships. Callers should only use this when the user has never
/// chosen a language, so an explicit `en` setting is not overwritten.
pub fn detect_system_locale() -> String {
    #[cfg(target_os = "linux")]
    {
        detect_linux_locale()
    }
    #[cfg(not(target_os = "linux"))]
    {
        detect_locale_from_list(sys_locale::get_locales())
    }
}

#[cfg(target_os = "linux")]
fn detect_linux_locale() -> String {
    // These variables override each other; they are not a preference list.
    // sys-locale flattens them together with LANGUAGE, losing that distinction.
    let message_locale = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.trim().is_empty());
    if matches!(
        message_locale.as_deref().map(str::trim),
        Some("C" | "POSIX")
    ) {
        return FALLBACK_LOCALE.to_string();
    }

    // LANGUAGE takes precedence for translated messages, including C.UTF-8.
    // Only the exact C/POSIX locales above disable translation altogether.
    let languages = std::env::var("LANGUAGE").unwrap_or_default();
    detect_locale_from_list(languages.split(':').chain(message_locale.as_deref()))
}

pub(crate) fn detect_locale_from_list<S: AsRef<str>>(
    locales: impl IntoIterator<Item = S>,
) -> String {
    locales
        .into_iter()
        .find_map(|locale| canonical_locale(locale.as_ref()).map(Cow::into_owned))
        .unwrap_or_else(|| FALLBACK_LOCALE.to_string())
}

/// Point rust-i18n's process-wide locale at the stored UI language.
///
/// The persisted setting stays authoritative; this is a write-through projection of
/// it, so it must be called from every writer of that setting. `rust_i18n`'s locale
/// is a single global shared by every crate in the graph, which is what makes
/// `gpui-kit`'s own widget strings follow the same language.
pub fn apply_locale(language: &str) {
    rust_i18n::set_locale(&normalize_locale(language));
}

/// Return the currently active process-wide locale id.
pub fn current_locale() -> String {
    rust_i18n::locale().to_string()
}

/// The locales NyaTerm ships a catalog for, in a stable, authoritative order.
///
/// Order is fixed by the shared catalog registry rather than by
/// `rust_i18n::available_locales!()`, whose ordering is unspecified. Only ids
/// that rust-i18n has actually loaded a catalog for are returned, so a canonical
/// id whose `<id>.json` is not yet shipped is skipped instead of surfacing an
/// unresolvable entry in the pickers.
pub fn available_locales() -> Vec<Cow<'static, str>> {
    let loaded = rust_i18n::available_locales!();
    CANONICAL_LOCALES
        .iter()
        .copied()
        .filter(|canonical| {
            loaded
                .iter()
                .any(|locale| locale.eq_ignore_ascii_case(canonical))
        })
        .map(Cow::Borrowed)
        .collect()
}

/// A locale's name in its own language, for the language pickers.
pub fn locale_display_name(locale: &str) -> Cow<'static, str> {
    rust_i18n::t!("language.name", locale = locale)
}

fn is_simplified_chinese(lower: &str) -> bool {
    matches!(lower, "zh" | "zh-cn" | "zh-sg") || lower.starts_with("zh-hans")
}

fn is_traditional_chinese(lower: &str) -> bool {
    matches!(lower, "zh-tw" | "zh-hk" | "zh-mo") || lower.starts_with("zh-hant")
}

/// Every Portuguese tag folds onto the Brazilian catalog. European Portuguese
/// is not shipped yet; serving the Brazilian catalog is preferable to dropping
/// an existing Portuguese install back to English.
fn is_portuguese(lower: &str) -> bool {
    lower == "pt" || lower.starts_with("pt-")
}
