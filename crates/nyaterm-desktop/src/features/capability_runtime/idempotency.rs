//! The application supplies operation identity and time; core owns replay policy.
use std::time::Instant;

pub(super) use nyaterm_core::capabilities::idempotency::Lookup;
use nyaterm_core::capabilities::idempotency::{IdempotencyLedger as Ledger, LedgerError};
use nyaterm_mcp_protocol::RpcError;
use serde_json::Value;

use crate::features::mcp::server::rpc_failure;

#[derive(Default)]
pub(super) struct IdempotencyLedger(Ledger);

impl IdempotencyLedger {
    pub fn contains(&self, owner: &str, tool: &str, key: &str) -> bool {
        self.0.contains(owner, tool, key)
    }

    pub fn begin(
        &mut self,
        owner: &str,
        tool: &str,
        key: Option<&str>,
        arguments: &Value,
    ) -> Result<Lookup, RpcError> {
        let operation = nyaterm_core::uuid();
        self.0
            .begin(owner, tool, key, arguments, Instant::now(), operation)
            .map_err(ledger_error)
    }

    pub fn finish(&mut self, operation: &str, result: Result<Value, RpcError>) {
        self.0.finish(operation, result, Instant::now());
    }

    pub fn requires_cleanup(&self) -> bool {
        self.0.requires_cleanup()
    }

    pub fn cleanup(&mut self) {
        self.0.cleanup(Instant::now());
    }

    pub fn forget_expired_owner(&mut self, owner: &str) {
        self.0.forget_expired_owner(owner);
    }

    pub fn alias(&mut self, operation: &str, original: &str) {
        self.0.alias(operation, original);
    }

    pub fn pin(&mut self, operation: &str, pinned: bool) {
        self.0.pin(operation, pinned, Instant::now());
    }
}

fn ledger_error(error: LedgerError) -> RpcError {
    match error {
        LedgerError::Conflict => rpc_failure(
            "idempotency_conflict",
            "The key belongs to different operation parameters.",
        ),
        LedgerError::Expired => rpc_failure(
            "idempotency_expired",
            "The operation result expired. It will not be executed again with this key.",
        ),
        LedgerError::Capacity => {
            rpc_failure("resource_limit", "The client idempotency ledger is full.")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::ledger_error;
    use nyaterm_core::capabilities::idempotency::LedgerError;

    #[test]
    fn ledger_failures_keep_the_existing_rpc_codes() {
        for (error, code) in [
            (LedgerError::Conflict, "idempotency_conflict"),
            (LedgerError::Expired, "idempotency_expired"),
            (LedgerError::Capacity, "resource_limit"),
        ] {
            assert_eq!(ledger_error(error).code, code);
        }
    }
}
