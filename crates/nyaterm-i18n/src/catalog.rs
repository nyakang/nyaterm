//! Compressed built-in catalogs and the shared rust-i18n backend facade.

use flate2::read::ZlibDecoder;
use std::{borrow::Cow, io::Read, sync::OnceLock};

include!(concat!(env!("OUT_DIR"), "/catalogs.rs"));

pub(crate) const CANONICAL_LOCALES: &[&str] =
    &["en", "zh-CN", "zh-TW", "ja", "ko", "fr", "pt-BR", "ru"];

#[cfg(test)]
pub(crate) const CATALOGS: &[(&str, &str)] = &[
    ("en", include_str!("../locales/en.json")),
    ("zh-CN", include_str!("../locales/zh-CN.json")),
    ("zh-TW", include_str!("../locales/zh-TW.json")),
    ("ja", include_str!("../locales/ja.json")),
    ("ko", include_str!("../locales/ko.json")),
    ("fr", include_str!("../locales/fr.json")),
    ("pt-BR", include_str!("../locales/pt-BR.json")),
    ("ru", include_str!("../locales/ru.json")),
];
const ABSENT: u32 = u32::MAX;
const I18N_PRELOAD_STACK_BYTES: usize = 16 * 1024 * 1024;

struct StringTable {
    bytes: Box<str>,
    offsets: Box<[u32]>,
    present: Option<Box<[u64]>>,
}
impl StringTable {
    fn decode(blob: &[u8]) -> Self {
        let mut decoder = ZlibDecoder::new(blob);
        let mut raw = Vec::new();
        decoder
            .read_to_end(&mut raw)
            .expect("built-in i18n catalog must be valid zlib data");
        assert!(raw.len() >= 4, "built-in i18n catalog is truncated");
        let count = u32::from_le_bytes(raw[..4].try_into().unwrap()) as usize;
        let header_len = 4usize
            .checked_add(count.checked_mul(4).expect("catalog header overflow"))
            .expect("catalog header overflow");
        assert!(
            raw.len() >= header_len,
            "built-in i18n catalog header is truncated"
        );
        let mut offsets = Vec::with_capacity(count + 1);
        let mut present = None;
        let mut cursor = 0u32;
        offsets.push(0);
        for index in 0..count {
            let offset = 4 + index * 4;
            let length = u32::from_le_bytes(raw[offset..offset + 4].try_into().unwrap());
            if length == ABSENT {
                let bits = present.get_or_insert_with(|| vec![u64::MAX; count.div_ceil(64)]);
                bits[index / 64] &= !(1u64 << (index % 64));
            } else {
                cursor = cursor
                    .checked_add(length)
                    .expect("catalog payload overflow");
            }
            offsets.push(cursor);
        }
        let payload = raw.split_off(header_len);
        assert_eq!(
            payload.len(),
            cursor as usize,
            "built-in i18n catalog payload length mismatch"
        );
        let text = String::from_utf8(payload).expect("built-in i18n catalog must be UTF-8");
        Self {
            bytes: text.into_boxed_str(),
            offsets: offsets.into_boxed_slice(),
            present: present.map(Vec::into_boxed_slice),
        }
    }
    fn len(&self) -> usize {
        self.offsets.len() - 1
    }
    fn get(&self, index: usize) -> Option<&str> {
        if index >= self.len() {
            return None;
        }
        if let Some(bits) = &self.present
            && bits[index / 64] & (1u64 << (index % 64)) == 0
        {
            return None;
        }
        Some(&self.bytes[self.offsets[index] as usize..self.offsets[index + 1] as usize])
    }
    fn index_of(&self, key: &str) -> Option<usize> {
        let mut low = 0;
        let mut high = self.len();
        while low < high {
            let mid = low + (high - low) / 2;
            match self.get(mid).unwrap_or("").cmp(key) {
                std::cmp::Ordering::Less => low = mid + 1,
                std::cmp::Ordering::Greater => high = mid,
                std::cmp::Ordering::Equal => return Some(mid),
            }
        }
        None
    }
}

static KEY_TABLE: OnceLock<StringTable> = OnceLock::new();
static LOCALE_TABLES: [OnceLock<StringTable>; 8] = [const { OnceLock::new() }; 8];
static PRELOAD_RESULT: OnceLock<Result<(), String>> = OnceLock::new();
fn key_table() -> &'static StringTable {
    KEY_TABLE.get_or_init(|| StringTable::decode(KEY_BLOB))
}
fn locale_table(locale: &str) -> Option<&'static StringTable> {
    let locale = crate::normalize_locale(locale);
    let index = CANONICAL_LOCALES
        .iter()
        .position(|candidate| candidate.eq_ignore_ascii_case(locale.as_ref()))?;
    Some(LOCALE_TABLES[index].get_or_init(|| StringTable::decode(CATALOG_BLOBS[index].1)))
}
fn lookup(locale: &str, key: &str) -> Option<&'static str> {
    let index = key_table().index_of(key)?;
    locale_table(locale)
        .and_then(|table| table.get(index))
        .or_else(|| locale_table("en").and_then(|table| table.get(index)))
}

pub fn preload() -> Result<(), String> {
    PRELOAD_RESULT
        .get_or_init(|| {
            std::thread::Builder::new()
                .name("nyaterm-i18n-preload".into())
                .stack_size(I18N_PRELOAD_STACK_BYTES)
                .spawn(|| {
                    let _ = key_table();
                    for locale in CANONICAL_LOCALES {
                        let _ = locale_table(locale);
                    }
                })
                .map_err(|error| format!("failed to spawn i18n preload worker: {error}"))?
                .join()
                .map_err(|_| "i18n preload worker panicked".to_owned())
        })
        .clone()
}

#[derive(Clone, Copy, Default)]
pub struct SharedCatalogBackend;
impl rust_i18n::Backend for SharedCatalogBackend {
    fn available_locales(&self) -> Vec<Cow<'_, str>> {
        CANONICAL_LOCALES
            .iter()
            .map(|locale| Cow::Borrowed(*locale))
            .collect()
    }
    fn translate(&self, locale: &str, key: &str) -> Option<Cow<'_, str>> {
        lookup(locale, key).map(Cow::Borrowed)
    }
    fn messages_for_locale(&self, locale: &str) -> Option<Vec<(Cow<'_, str>, Cow<'_, str>)>> {
        let table = locale_table(locale)?;
        let keys = key_table();
        Some(
            (0..keys.len())
                .filter_map(|index| {
                    Some((
                        Cow::Borrowed(keys.get(index)?),
                        Cow::Borrowed(table.get(index)?),
                    ))
                })
                .collect(),
        )
    }
}

pub fn tr_static(key: &'static str) -> Cow<'static, str> {
    tr_locale_static(&rust_i18n::locale(), key)
}
pub fn tr_locale_static(locale: &str, key: &'static str) -> Cow<'static, str> {
    let _ = preload();
    lookup(locale, key)
        .map(Cow::Borrowed)
        .unwrap_or(Cow::Borrowed(key))
}
pub fn tr(key: &str) -> Cow<'static, str> {
    tr_locale(&rust_i18n::locale(), key)
}
pub fn tr_locale(locale: &str, key: &str) -> Cow<'static, str> {
    let _ = preload();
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
    let _ = preload();
    let source = lookup(locale, key).unwrap_or(key);
    Cow::Owned(rust_i18n::replace_patterns(source, keys, values))
}
