mod registry;
mod source;

use std::{collections::BTreeMap, env, fs, io::Write, path::PathBuf};

use flate2::{Compression, write::GzEncoder};

fn main() -> Result<(), String> {
    // Store each key once. Language columns follow the shared picker order.
    let mut bundle = BTreeMap::new();
    for (column, &language) in registry::CANONICAL_LOCALES.iter().enumerate() {
        let path = format!("locales/{language}.json");
        println!("cargo:rerun-if-changed={path}");
        let json = fs::read_to_string(&path).map_err(|err| format!("{path}: {err}"))?;
        let messages = source::parse(&json).map_err(|err| format!("{path}: {err}"))?;
        for (key, text) in messages {
            let row = bundle
                .entry(key)
                .or_insert_with(|| vec![None; registry::CANONICAL_LOCALES.len()]);
            row[column] = Some(text);
        }
    }

    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("translations.json.gz");
    let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
    let json = serde_json::to_vec(&bundle).map_err(|err| err.to_string())?;
    gzip.write_all(&json).map_err(|err| err.to_string())?;
    let bytes = gzip.finish().map_err(|err| err.to_string())?;
    fs::write(output, bytes).map_err(|err| err.to_string())
}
