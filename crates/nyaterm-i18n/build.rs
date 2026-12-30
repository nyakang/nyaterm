use std::{collections::BTreeMap, env, fs, io::Write, path::PathBuf};

use flate2::{Compression, write::ZlibEncoder};
use serde::de::{Deserialize, Deserializer, Error, MapAccess, Visitor};

const LOCALES: &[&str] = &["en", "zh-CN", "zh-TW", "ja", "ko", "fr", "pt-BR", "ru"];
const ABSENT: u32 = u32::MAX;

enum CatalogValue {
    Text(String),
    Group(BTreeMap<String, CatalogValue>),
}

impl<'de> Deserialize<'de> for CatalogValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct CatalogVisitor;
        impl<'de> Visitor<'de> for CatalogVisitor {
            type Value = CatalogValue;
            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("a translation string or a nonempty namespace object")
            }
            fn visit_str<E: Error>(self, value: &str) -> Result<Self::Value, E> {
                Ok(CatalogValue::Text(value.to_owned()))
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
                let mut entries = BTreeMap::new();
                while let Some((key, value)) = map.next_entry::<String, CatalogValue>()? {
                    if key.is_empty() {
                        return Err(M::Error::custom("empty translation key"));
                    }
                    if entries.insert(key.clone(), value).is_some() {
                        return Err(M::Error::custom(format!(
                            "duplicate translation key: {key}"
                        )));
                    }
                }
                if entries.is_empty() {
                    return Err(M::Error::custom("empty translation namespace"));
                }
                Ok(CatalogValue::Group(entries))
            }
        }
        deserializer.deserialize_any(CatalogVisitor)
    }
}

fn flatten(prefix: &str, value: CatalogValue, output: &mut BTreeMap<String, String>) {
    match value {
        CatalogValue::Group(entries) => {
            assert!(
                !entries.is_empty(),
                "empty translation namespace at {prefix}"
            );
            for (key, child) in entries {
                assert!(!key.is_empty(), "empty translation key at {prefix}");
                let full = if prefix.is_empty() {
                    key
                } else {
                    format!("{prefix}.{key}")
                };
                flatten(&full, child, output);
            }
        }
        CatalogValue::Text(text) => {
            assert!(
                output.insert(prefix.to_owned(), text).is_none(),
                "duplicate translation key: {prefix}"
            );
        }
    }
}

fn read_catalog(locale: &str) -> BTreeMap<String, String> {
    let path = format!("locales/{locale}.json");
    println!("cargo:rerun-if-changed={path}");
    let source = fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
    let value: CatalogValue =
        serde_json::from_str(&source).unwrap_or_else(|error| panic!("{path}: {error}"));
    let mut output = BTreeMap::new();
    flatten("", value, &mut output);
    output
}

fn write_table(path: PathBuf, values: impl Iterator<Item = Option<String>>) {
    let values: Vec<_> = values.collect();
    let mut header = Vec::with_capacity(4 + values.len() * 4);
    header.extend_from_slice(&(values.len() as u32).to_le_bytes());
    let mut payload = Vec::new();
    for value in values {
        match value {
            Some(value) => {
                let length =
                    u32::try_from(value.len()).expect("translation entry exceeds u32::MAX");
                assert_ne!(
                    length, ABSENT,
                    "translation entry length collides with absent marker"
                );
                header.extend_from_slice(&length.to_le_bytes());
                payload.extend_from_slice(value.as_bytes());
            }
            None => header.extend_from_slice(&ABSENT.to_le_bytes()),
        }
    }
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(&header).unwrap();
    encoder.write_all(&payload).unwrap();
    fs::write(path, encoder.finish().unwrap()).unwrap();
}

fn main() {
    println!("cargo:rerun-if-changed=locales");
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set by Cargo"));
    let catalogs: Vec<_> = LOCALES
        .iter()
        .map(|locale| (*locale, read_catalog(locale)))
        .collect();
    let keys: Vec<String> = catalogs
        .iter()
        .flat_map(|(_, catalog)| catalog.keys().cloned())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    write_table(
        out_dir.join("keys.bin.zlib"),
        keys.iter().cloned().map(Some),
    );

    let mut generated = String::from(
        "pub(crate) const KEY_BLOB: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/keys.bin.zlib\"));\n",
    );
    generated.push_str("pub(crate) const CATALOG_BLOBS: &[(&str, &[u8])] = &[\n");
    for (locale, catalog) in &catalogs {
        let file = format!("{locale}.bin.zlib");
        write_table(
            out_dir.join(&file),
            keys.iter().map(|key| catalog.get(key).cloned()),
        );
        generated.push_str(&format!(
            "    (\"{locale}\", include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{file}\"))),\n"
        ));
    }
    generated.push_str("];");
    fs::write(out_dir.join("catalogs.rs"), generated).unwrap();
}
