use super::{DirectoryKey, DirectorySnapshot};
use crate::features::transfers::file_operations::FileOperationEndpoint;
use std::collections::HashMap;

const MAX_BYTES: usize = 64 * 1024 * 1024;
#[derive(Default)]
pub(super) struct DirectoryCache {
    entries: HashMap<DirectoryKey, (DirectorySnapshot, u64, usize)>,
    clock: u64,
    bytes: usize,
}

impl DirectoryCache {
    pub(super) fn invalidate_path(&mut self, endpoint: &FileOperationEndpoint, path: &str) {
        let keys: Vec<_> = self
            .entries
            .keys()
            .filter(|key| &key.endpoint == endpoint && key.path == path)
            .cloned()
            .collect();
        for key in keys {
            self.remove(&key);
        }
    }
    pub(super) fn get(&mut self, key: &DirectoryKey) -> Option<DirectorySnapshot> {
        self.clock = self.clock.wrapping_add(1);
        let (snapshot, used, _) = self.entries.get_mut(key)?;
        *used = self.clock;
        Some(snapshot.clone())
    }
    fn remove(&mut self, key: &DirectoryKey) {
        if let Some((_, _, size)) = self.entries.remove(key) {
            self.bytes -= size;
        }
    }
    pub(super) fn insert(&mut self, key: DirectoryKey, snapshot: DirectorySnapshot) {
        self.remove(&key);
        if !snapshot.complete || snapshot.error.is_some() || !snapshot.pending_links.is_empty() {
            return;
        }
        let size = snapshot
            .entries
            .iter()
            .map(|entry| {
                std::mem::size_of_val(entry)
                    + entry.name.len()
                    + entry.path.len()
                    + entry.owner.len()
                    + entry.group.len()
                    + entry.raw_path_token.as_ref().map_or(0, String::len)
            })
            .sum::<usize>();
        if size > MAX_BYTES {
            return;
        }
        loop {
            let same_endpoint = self
                .entries
                .keys()
                .filter(|other| other.endpoint == key.endpoint)
                .count();
            if self.entries.len() < 128 && same_endpoint < 32 && self.bytes + size <= MAX_BYTES {
                break;
            }
            let oldest = self
                .entries
                .iter()
                .filter(|(other, _)| same_endpoint < 32 || other.endpoint == key.endpoint)
                .min_by_key(|(_, (_, used, _))| *used)
                .map(|(key, _)| key.clone());
            let Some(oldest) = oldest else { break };
            self.remove(&oldest);
        }
        self.clock = self.clock.wrapping_add(1);
        self.bytes += size;
        self.entries.insert(key, (snapshot, self.clock, size));
    }
    pub(super) fn invalidate(&mut self, endpoint: &FileOperationEndpoint) {
        let keys: Vec<_> = self
            .entries
            .keys()
            .filter(|key| &key.endpoint == endpoint)
            .cloned()
            .collect();
        for key in keys {
            self.remove(&key);
        }
    }
    pub(super) fn retain_context(&mut self, current: &DirectoryKey) {
        let keys: Vec<_> = self
            .entries
            .keys()
            .filter(|key| {
                key.endpoint == current.endpoint
                    && (key.access != current.access || key.service != current.service)
            })
            .cloned()
            .collect();
        for key in keys {
            self.remove(&key);
        }
    }
}
