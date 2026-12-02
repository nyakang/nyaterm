//! Side-effect results outlive RPC waiters. Expired keys are never replayed.
use nyaterm_mcp_protocol::RpcError;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const RESULT_TTL: Duration = Duration::from_secs(600);
const MAX_ENTRIES: usize = 1024;
const MAX_OWNER_ENTRIES: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LedgerError {
    #[error("the key belongs to different operation parameters")]
    Conflict,
    #[error("the operation result expired and cannot be executed again")]
    Expired,
    #[error("the client idempotency ledger is full")]
    Capacity,
}

pub enum Lookup {
    New(String),
    Pending(String),
    Complete(Result<Value, RpcError>),
}
struct Entry {
    fingerprint: [u8; 32],
    operation: String,
    result: Option<Result<Value, RpcError>>,
    completed: Option<Instant>,
    pinned: bool,
}
#[derive(Default)]
pub struct IdempotencyLedger {
    entries: HashMap<(String, String, String), Entry>,
}
impl IdempotencyLedger {
    pub fn contains(&self, owner: &str, tool: &str, key: &str) -> bool {
        self.entries
            .contains_key(&(owner.into(), tool.into(), key.into()))
    }
    pub fn begin(
        &mut self,
        owner: &str,
        tool: &str,
        key: Option<&str>,
        arguments: &Value,
        now: Instant,
        operation: String,
    ) -> Result<Lookup, LedgerError> {
        let Some(key) = key else {
            return Ok(Lookup::New(operation));
        };
        let key = (owner.into(), tool.into(), key.into());
        let fingerprint: [u8; 32] =
            Sha256::digest(serde_json::to_vec(arguments).expect("JSON value")).into();
        if let Some(entry) = self.entries.get(&key) {
            if entry.fingerprint != fingerprint {
                return Err(LedgerError::Conflict);
            }
            if !entry.pinned
                && entry
                    .completed
                    .is_some_and(|at| now.saturating_duration_since(at) >= RESULT_TTL)
            {
                return Err(LedgerError::Expired);
            }
            return Ok(if let Some(result) = &entry.result {
                Lookup::Complete(result.clone())
            } else {
                Lookup::Pending(entry.operation.clone())
            });
        }
        if self.entries.len() >= MAX_ENTRIES
            || self.entries.keys().filter(|(id, _, _)| id == owner).count() >= MAX_OWNER_ENTRIES
        {
            return Err(LedgerError::Capacity);
        }
        self.entries.insert(
            key,
            Entry {
                fingerprint,
                operation: operation.clone(),
                result: None,
                completed: None,
                pinned: false,
            },
        );
        Ok(Lookup::New(operation))
    }
    pub fn finish(&mut self, operation: &str, result: Result<Value, RpcError>, now: Instant) {
        for entry in self
            .entries
            .values_mut()
            .filter(|entry| entry.operation == operation)
        {
            entry.result = Some(result.clone());
            entry.completed = Some(now);
        }
    }
    pub fn requires_cleanup(&self) -> bool {
        self.entries.values().any(|entry| entry.result.is_some())
    }
    pub fn cleanup(&mut self, now: Instant) {
        for entry in self.entries.values_mut() {
            if !entry.pinned
                && entry
                    .completed
                    .is_some_and(|at| now.saturating_duration_since(at) >= RESULT_TTL)
            {
                entry.result = None;
            }
        }
    }
    pub fn forget_expired_owner(&mut self, owner: &str) {
        // Called only after the Host has irreversibly expired this issued identity.
        self.entries.retain(|(id, _, _), _| id != owner);
    }
    pub fn alias(&mut self, operation: &str, original: &str) {
        for entry in self
            .entries
            .values_mut()
            .filter(|e| e.operation == operation)
        {
            entry.operation = original.into();
        }
    }
    pub fn pin(&mut self, operation: &str, pinned: bool, now: Instant) {
        for entry in self
            .entries
            .values_mut()
            .filter(|e| e.operation == operation)
        {
            if entry.pinned && !pinned {
                entry.completed = Some(now);
            }
            entry.pinned = pinned;
        }
    }
}

#[cfg(test)]
mod tests;
