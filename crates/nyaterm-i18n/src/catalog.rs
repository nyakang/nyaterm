//! The single compiled catalog, its consumer bridge and startup initialization.

use std::borrow::Cow;

// One registry controls picker order, incremental rebuild tracking and fixtures.
// Production tracks source bytes without retaining a second runtime catalog.
macro_rules! catalogs {
    ($($locale:literal),+ $(,)?) => {
        pub(crate) const CANONICAL_LOCALES: &[&str] = &[$($locale),+];

        // rust-i18n's macro reads files outside rustc's dependency tracking.
        const _: &[&str] = &[$(include_str!(concat!("../locales/", $locale, ".json"))),+];

        #[cfg(test)]
        pub(crate) const CATALOGS: &[(&str, &str)] = &[
            $(($locale, include_str!(concat!("../locales/", $locale, ".json")))),+
        ];
    };
}

catalogs!("en", "zh-CN", "zh-TW", "ja", "ko", "fr", "pt-BR", "ru");

const I18N_PRELOAD_STACK_BYTES: usize = 16 * 1024 * 1024;
static I18N_PRELOAD_RESULT: std::sync::OnceLock<Result<(), String>> = std::sync::OnceLock::new();

/// Build rust-i18n's generated backend before the first UI render.
///
/// rust-i18n 4.2 expands every catalog entry into one lazy initializer. With
/// NyaTerm's full multilingual catalog that initializer exceeds the default
/// Windows main-thread stack. A short-lived worker gives that one-time build a
/// bounded stack without moving GPUI off the platform main thread or increasing
/// the executable's stack reservation permanently.
pub fn preload() -> Result<(), String> {
    I18N_PRELOAD_RESULT
        .get_or_init(|| {
            std::thread::Builder::new()
                .name("nyaterm-i18n-preload".to_string())
                .stack_size(I18N_PRELOAD_STACK_BYTES)
                .spawn(|| {
                    let _ = crate::_rust_i18n_backend();
                })
                .map_err(|error| format!("failed to spawn i18n preload worker: {error}"))?
                .join()
                .map_err(|_| "i18n preload worker panicked".to_string())
        })
        .clone()
}

/// A lightweight adapter for rust-i18n's public `backend` option.
/// It borrows the single generated catalog; consumers compile no copy of it.
#[derive(Clone, Copy, Default)]
pub struct SharedCatalogBackend;
impl rust_i18n::Backend for SharedCatalogBackend {
    fn available_locales(&self) -> Vec<std::borrow::Cow<'_, str>> {
        // The generated rust-i18n backend has a large one-time initializer.
        // Callers can reach this bridge directly (for example, presentation
        // crate tests or plugin hosts) before the application bootstrap has
        // had a chance to preload it. Keep that first call on the dedicated
        // larger-stack worker as well.
        let _ = crate::preload();
        crate::_rust_i18n_backend().available_locales()
    }
    fn translate(&self, locale: &str, key: &str) -> Option<std::borrow::Cow<'_, str>> {
        let _ = crate::preload();
        crate::_rust_i18n_backend().translate(locale, key)
    }
    fn messages_for_locale(
        &self,
        locale: &str,
    ) -> Option<Vec<(std::borrow::Cow<'_, str>, std::borrow::Cow<'_, str>)>> {
        let _ = crate::preload();
        crate::_rust_i18n_backend().messages_for_locale(locale)
    }
}

/// Translate a static key using the current process-wide locale without
/// invoking the `rust-i18n` procedural macro at call sites.
pub fn tr_static(key: &'static str) -> Cow<'static, str> {
    let locale = rust_i18n::locale();
    tr_locale_static(locale.as_ref(), key)
}

/// Translate a static key against an explicit locale, falling back to English
/// and finally borrowing `key` with zero allocation.
pub fn tr_locale_static(locale: &str, key: &'static str) -> Cow<'static, str> {
    let _ = crate::preload();
    crate::_rust_i18n_try_translate(locale, key).unwrap_or(Cow::Borrowed(key))
}

/// Translate a dynamic key using the current process-wide locale.
pub fn tr(key: &str) -> Cow<'static, str> {
    let locale = rust_i18n::locale();
    tr_locale(locale.as_ref(), key)
}

/// Translate a dynamic key against an explicit locale.
pub fn tr_locale(locale: &str, key: &str) -> Cow<'static, str> {
    let _ = crate::preload();
    crate::_rust_i18n_try_translate(locale, key).unwrap_or_else(|| Cow::Owned(key.to_owned()))
}

/// Translate a key with `%{name}` placeholder substitutions using the current
/// process-wide locale.
pub fn tr_args(key: &str, keys: &[&str], values: &[String]) -> Cow<'static, str> {
    let locale = rust_i18n::locale();
    tr_locale_args(locale.as_ref(), key, keys, values)
}

/// Translate a key with `%{name}` placeholder substitutions against an
/// explicit locale.
pub fn tr_locale_args(
    locale: &str,
    key: &str,
    keys: &[&str],
    values: &[String],
) -> Cow<'static, str> {
    let _ = crate::preload();
    let template = crate::_rust_i18n_try_translate(locale, key);
    let source = template.as_deref().unwrap_or(key);
    Cow::Owned(rust_i18n::replace_patterns(source, keys, values))
}
