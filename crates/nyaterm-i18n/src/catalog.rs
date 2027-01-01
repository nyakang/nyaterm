//! Shared translations loaded from one embedded JSON document.

use std::{borrow::Cow, io::Read, sync::OnceLock};

use flate2::read::GzDecoder;

use crate::{locale::FALLBACK_LOCALE, normalize_locale, registry::CANONICAL_LOCALES};

// The build script emits keys in lexical order. IndexMap preserves that order
// for backend enumeration while sharing one hash lookup across all languages.
type Row = [Option<Box<str>>; CANONICAL_LOCALES.len()];
type Translations = indexmap::IndexMap<Box<str>, Row>;

fn load(resource: &[u8]) -> Result<Translations, String> {
    let mut json = Vec::new();
    GzDecoder::new(resource)
        .read_to_end(&mut json)
        .map_err(|err| format!("Cannot unpack translations: {err}"))?;
    let translations: Translations =
        serde_json::from_slice(&json).map_err(|err| format!("Cannot read translations: {err}"))?;
    for (index, language) in CANONICAL_LOCALES.iter().enumerate() {
        if !translations.values().any(|row| row[index].is_some()) {
            return Err(format!("Missing translation catalog for {language}"));
        }
    }
    Ok(translations)
}

fn translations() -> Result<&'static Translations, &'static String> {
    static BUNDLE: OnceLock<Result<Translations, String>> = OnceLock::new();
    BUNDLE
        .get_or_init(|| {
            load(include_bytes!(concat!(
                env!("OUT_DIR"),
                "/translations.json.gz"
            )))
        })
        .as_ref()
}

/// Prepare all translations before the first UI render.
pub fn preload() -> Result<(), String> {
    translations().map(|_| ()).map_err(Clone::clone)
}

/// Inspect a canonical catalog directly for coverage checks. Aliases,
/// missing messages and unknown locales never fall back to English here.
pub fn catalog_entry(locale: &str, key: &str) -> Option<&'static str> {
    let index = CANONICAL_LOCALES.iter().position(|&id| id == locale)?;
    translations().ok()?.get(key)?[index].as_deref()
}

fn column(language: &str) -> usize {
    // The active UI language is already canonical. Only aliases need normalization.
    let find = |id: &str| CANONICAL_LOCALES.iter().position(|&item| item == id);
    find(language)
        .or_else(|| find(&normalize_locale(language)))
        .expect("normalized locale is registered")
}

fn resolve<'a>(bundle: &'a Translations, language: &str, key: &str) -> Option<&'a str> {
    let row = bundle.get(key)?;
    row[column(language)]
        .as_deref()
        .or_else(|| row[column(FALLBACK_LOCALE)].as_deref())
}

fn lookup(language: &str, key: &str) -> Option<&'static str> {
    resolve(translations().ok()?, language, key)
}

#[derive(Clone, Copy, Default)]
pub struct SharedCatalogBackend;

impl rust_i18n::Backend for SharedCatalogBackend {
    fn available_locales(&self) -> Vec<Cow<'_, str>> {
        crate::available_locales()
    }

    fn translate(&self, locale: &str, key: &str) -> Option<Cow<'_, str>> {
        lookup(locale, key).map(Cow::Borrowed)
    }

    fn messages_for_locale(&self, locale: &str) -> Option<Vec<(Cow<'_, str>, Cow<'_, str>)>> {
        let index = column(locale);
        let bundle = translations().ok()?;
        let mut entries = Vec::with_capacity(bundle.len());
        for (key, row) in bundle {
            if let Some(text) = row[index].as_deref() {
                entries.push((Cow::Borrowed(key.as_ref()), Cow::Borrowed(text)));
            }
        }
        Some(entries)
    }
}

pub fn tr_static(key: &'static str) -> Cow<'static, str> {
    tr_locale_static(&rust_i18n::locale(), key)
}

pub fn tr_locale_static(locale: &str, key: &'static str) -> Cow<'static, str> {
    lookup(locale, key)
        .map(Cow::Borrowed)
        .unwrap_or(Cow::Borrowed(key))
}

pub fn tr(key: &str) -> Cow<'static, str> {
    tr_locale(&rust_i18n::locale(), key)
}

pub fn tr_locale(locale: &str, key: &str) -> Cow<'static, str> {
    lookup(locale, key)
        .map(Cow::Borrowed)
        .unwrap_or_else(|| Cow::Owned(key.to_owned()))
}

pub fn tr_args(key: &str, keys: &[&str], values: &[String]) -> Cow<'static, str> {
    tr_locale_args(&rust_i18n::locale(), key, keys, values)
}

pub fn tr_locale_args(
    locale: &str,
    key: &str,
    keys: &[&str],
    values: &[String],
) -> Cow<'static, str> {
    let source = lookup(locale, key).unwrap_or(key);
    Cow::Owned(rust_i18n::replace_patterns(source, keys, values))
}

#[cfg(test)]
mod tests {
    use super::{Row, Translations, column, load, resolve};
    use flate2::{Compression, write::GzEncoder};
    use std::io::Write;

    #[test]
    fn absent_messages_fall_back_but_empty_strings_are_translations() {
        let mut title = Row::default();
        title[column("en")] = Some("Title".into());
        let mut label = Row::default();
        label[column("en")] = Some("Label".into());
        label[column("fr")] = Some("".into());
        let bundle = Translations::from([("title".into(), title), ("label".into(), label)]);
        assert_eq!(resolve(&bundle, "fr-FR", "label"), Some(""));
        assert_eq!(resolve(&bundle, "fr", "title"), Some("Title"));
        assert_eq!(resolve(&bundle, "fr", "unknown"), None);
    }

    #[test]
    fn rejects_corrupt_or_incomplete_resources() {
        fn pack(json: &[u8]) -> Vec<u8> {
            let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
            gzip.write_all(json).unwrap();
            gzip.finish().unwrap()
        }
        assert!(load(b"invalid").is_err());
        assert!(load(&pack(b"{")).is_err());
        assert!(load(&pack(b"{}")).is_err());
        let mut english_only = Row::default();
        english_only[column("en")] = Some("Title".into());
        let missing = serde_json::json!({ "title": english_only });
        assert!(load(&pack(missing.to_string().as_bytes())).is_err());
        assert!(load(&pack(br#"{"title":["Title"]}"#)).is_err());
    }
}
