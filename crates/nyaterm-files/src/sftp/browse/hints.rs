//! Older v3 servers may only expose names in the human-readable listing.
use crate::sftp::remote_metadata::{attrs_to_sftp_file_type, format_sftp_permissions};
use russh_sftp::protocol::FileAttributes;
use std::collections::HashMap;

#[derive(Default)]
pub(in crate::sftp) struct ListingHints {
    pub(super) owners: HashMap<u32, String>,
    pub(super) groups: HashMap<u32, String>,
}

impl ListingHints {
    pub(in crate::sftp) fn observe(&mut self, text: Option<&str>, attrs: &FileAttributes) {
        let (Some(text), Some(mode), Some(size)) = (text, attrs.permissions, attrs.size) else {
            return;
        };
        let mut fields = text.split_ascii_whitespace();
        let (Some(permissions), Some(links), Some(owner), Some(group), Some(bytes)) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            return;
        };
        // longname is not standardized. Only trust Unix-style columns matching
        // the structured attributes. Never derive a path or an ID from this text.
        if links.parse::<u32>().is_err()
            || bytes.parse::<u64>() != Ok(size)
            || permissions != format_sftp_permissions(attrs_to_sftp_file_type(attrs), mode)
        {
            return;
        }
        for (cache, id, name) in [
            (&mut self.owners, attrs.uid, owner),
            (&mut self.groups, attrs.gid, group),
        ] {
            if let Some(id) = id
                && cache.len() < 4096
                && name.len() <= 256
                && !name.bytes().all(|b| b.is_ascii_digit())
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-$@".contains(&b))
            {
                cache.entry(id).or_insert_with(|| name.to_owned());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ListingHints;
    use russh_sftp::protocol::FileAttributes;

    #[test]
    fn accepts_matching_unix_columns_and_ignores_misaligned_or_numeric_hints() {
        let attrs = FileAttributes {
            uid: Some(1001),
            gid: Some(42),
            size: Some(12),
            permissions: Some(0o100644),
            ..FileAttributes::empty()
        };
        let mut hints = ListingHints::default();
        for text in [
            "-rw-r--r-- 1 1001 42 12",
            "-rw-r--r-- 1 wrong wrong 15",
            "bad 1 wrong wrong 12",
            "-rw-r--r-- 1 name with spaces 12",
        ] {
            hints.observe(Some(text), &attrs);
        }
        assert!(hints.owners.is_empty() && hints.groups.is_empty());
        hints.observe(
            Some("-rw-r--r-- 1 www www-data 12 Jan 01 00:00 a b"),
            &attrs,
        );
        assert_eq!(hints.owners[&1001], "www");
        assert_eq!(hints.groups[&42], "www-data");
    }
}
