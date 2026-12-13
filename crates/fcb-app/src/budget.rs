#![forbid(unsafe_code)]

//! Application composition's aggregate managed-resource ceiling. Independent
//! service ledgers retain their own limits and allocation identity spaces while
//! every live reservation also consumes this shared pool. The public fcb
//! engine's default budgets remain detached and explicitly host-owned.

use std::sync::OnceLock;
use fcb_core::{ArenaOwnerId, ByteLength, CoreError, ResourceAccounting,
    ResourceBudget, ResourcePool};

/// Aggregate admitted Rust resources in this loaded application composition.
/// This is not measured process memory and does not include native/GPU storage
/// that has not been explicitly admitted through this pool.
pub const MAX_MANAGED_RESOURCE_BYTES: u64 = 6 * 1024 * 1024 * 1024;

static MANAGED_POOL: OnceLock<ResourcePool> = OnceLock::new();

fn managed_pool() -> &'static ResourcePool {
    MANAGED_POOL.get_or_init(|| ResourcePool::new(ByteLength::new(MAX_MANAGED_RESOURCE_BYTES))
        .expect("nonzero application managed-resource capacity"))
}

/// Create an independent local ledger joined to the application's hard pool.
/// Creation reserves no payload bytes. Each later reservation must satisfy
/// both the supplied local capacity and the shared application ceiling.
/// Equal owner/allocation integers in different ledgers do not alias; genuine
/// shared backing is charged once through cloned/shared resource leases.
pub fn managed_budget(owner: ArenaOwnerId, capacity: ByteLength) -> Result<ResourceBudget, CoreError> {
    ResourceBudget::new_in_pool(owner, capacity, managed_pool())
}

/// One transient Markdown analysis at a time per worker. Use the document
/// reader's ceiling for parser scratch, independently of the retained result
/// ledger. Both are charged to the application pool while they overlap.
pub(crate) fn heading_budget(owner: ArenaOwnerId) -> Result<ResourceBudget, crate::AppError> {
    managed_budget(owner, ByteLength::new(crate::host::reader::MAX_READER_DOCUMENT_MANAGED_BYTES))
        .map_err(|_| crate::AppError::Admission)
}

/// Observe live aggregate reservations, including responses and source leases
/// whose originating session or local budget handle has already been closed.
pub fn managed_resource_accounting() -> ResourceAccounting { managed_pool().accounting() }
