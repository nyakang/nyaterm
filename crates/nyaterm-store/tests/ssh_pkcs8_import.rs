//! Independent OpenSSL fixtures supplied by scripts/test/ssh-gm/extensions/run.py.
use nyaterm_core::{SshKey, ssh_keys::normalize_private_key_import};
use nyaterm_store::ConnectionStore;
use std::{fs, io::Write, path::PathBuf};

#[test]
#[ignore = "requires disposable OpenSSL keys; run scripts/test/ssh-gm/extensions/run.py"]
fn import_pkcs8_fixtures_for_authentication() {
    let root = PathBuf::from(std::env::var_os("GM_EXT_FIXTURES").unwrap());
    let store = ConnectionStore::open(root.join("store")).unwrap();
    let imported = root.join("imported");
    fs::create_dir_all(&imported).unwrap();
    for stem in ["plain", "aes256-sha256", "aes128-sha256", "scrypt-aes256"] {
        for extension in ["pem", "der"] {
            let name = format!("{stem}.{extension}");
            let path = root.join(&name);
            let draft: SshKey = serde_json::from_value(serde_json::json!({
                "id":name, "name":"fixture", "key_file_path":path.to_str().unwrap(),
            }))
            .unwrap();
            store.save_ssh_key(draft).unwrap();
            let key = store
                .load_decrypted_ssh_key_by_id(&name)
                .unwrap()
                .unwrap()
                .key_data
                .unwrap();
            let bytes = zeroize::Zeroizing::new(fs::read(path).unwrap());
            assert_eq!(key, normalize_private_key_import(&bytes).unwrap());
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut output = options.open(imported.join(name)).unwrap();
            output.write_all(key.as_bytes()).unwrap();
        }
    }
}
