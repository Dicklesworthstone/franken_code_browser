#![forbid(unsafe_code)]

//! Real retained-source, fork, response and document lifetimes under explicit
//! small host pools. No test saturates or assumes exclusive global capacity.

use std::path::Path;
use fcb::{ArenaOwnerId, ByteLength};
use fcb::analysis::comparison::ComparisonError;
use fcb::document::reader::DocumentReadError;
use fcb_core::{ResourceAllocationId, ResourceBudget, ResourcePool};
use fcb_app::{AppError, MAX_MANAGED_RESOURCE_BYTES, managed_budget, managed_resource_accounting};
use fcb_app::host::reader::{ReaderComparisonLimits, ReaderDocumentOptions,
    ReaderSession, ReaderSessionError};

fn owner(value: u64) -> ArenaOwnerId { ArenaOwnerId::new(value).unwrap() }
fn pool(bytes: u64) -> ResourcePool { ResourcePool::new(ByteLength::new(bytes)).unwrap() }
fn source(pool: &ResourcePool, id: u64, bytes: &[u8]) -> ReaderSession {
    ReaderSession::from_bytes_in_pool(owner(id), Path::new("retained.txt"), bytes, pool, || false).unwrap()
}

#[test]
fn pinned_source_and_returned_response_remain_charged_until_their_last_owners_close() {
    let pool = pool(16 * 1024 * 1024);
    let bytes = vec![b'x'; 1024 * 1024];
    let mut parent = source(&pool, 9451, &bytes);
    let original = pool.accounting().reserved().get();
    let pointer = parent.capture().bytes().as_ptr();
    let child = parent.fork(owner(9452), || false).unwrap();
    let pinned = pool.accounting().reserved().get();
    assert!(pinned > original && pinned - original < bytes.len() as u64,
        "a pin must charge private state without reserving a second source");
    assert_eq!(child.capture().bytes().as_ptr(), pointer);
    let response = parent.info(|| false).unwrap();
    let response_charge = pool.accounting().reserved().get() - pinned;
    assert!(response_charge > 0);

    drop(parent);
    assert_eq!(child.capture().bytes(), bytes);
    assert!(pool.accounting().reserved().get() > response_charge,
        "closing the original reader must not release its pinned backing");
    drop(child);
    assert_eq!(pool.accounting().reserved().get(), response_charge,
        "the returned response keeps its own aggregate reservation after both readers close");
    assert!(response.as_str().contains("\"command\":\"info\""));
    drop(response);
    assert_eq!(pool.accounting().reserved().get(), 0);
    assert_eq!(pool.accounting().active_allocations(), 0);
}

#[test]
fn equal_supplied_captures_are_independent_and_canceled_admission_returns_capacity() {
    let pool = pool(8 * 1024 * 1024);
    let bytes = vec![b'q'; 1024 * 1024];
    let first = source(&pool, 9461, &bytes);
    let one = pool.accounting().reserved().get();
    let second = source(&pool, 9462, &bytes);
    assert_eq!(pool.accounting().reserved().get(), 2 * one,
        "equal bytes are not authority to alias independently supplied captures");
    assert_ne!(first.capture().bytes().as_ptr(), second.capture().bytes().as_ptr());
    let before = pool.accounting().reserved();
    for stop_at in 1..=3 {
        let mut calls = 0;
        let attempted = ReaderSession::from_bytes_in_pool(owner(9463 + stop_at),
            Path::new("retained.txt"), &bytes, &pool, || {
                calls += 1;
                calls == stop_at
            });
        assert_eq!(attempted.err(), Some(ReaderSessionError::Canceled));
        assert_eq!(pool.accounting().reserved(), before);
    }
    drop(first);
    assert_eq!(pool.accounting().reserved().get(), one);
    drop(second);
    assert_eq!(pool.accounting().reserved().get(), 0);
}

#[test]
fn sibling_pressure_blocks_forks_document_replacement_and_comparison_without_losing_source() {
    let pool = pool(64 * 1024 * 1024);
    let mut reader = source(&pool, 9471, b"# Kept\n\noriginal bytes\n");
    let other = reader.fork(owner(9472), || false).unwrap();
    let options = ReaderDocumentOptions { max_source_bytes: 1024, max_flow_lines: 64,
        max_flow_items: 128, max_blocks: 64, ..Default::default() };
    reader.prepare_document(1, options, || false).unwrap();
    let retained = pool.accounting().reserved();
    let competing = ResourceBudget::new_in_pool(owner(9473), ByteLength::new(64 * 1024 * 1024), &pool).unwrap();
    let pressure = competing.try_reserve_managed(owner(9473), ResourceAllocationId::new(1).unwrap(),
        pool.accounting().ordinary_available()).unwrap();
    assert_eq!(pool.accounting().ordinary_available().get(), 0);

    assert_eq!(reader.fork(owner(9474), || false).err(),
        Some(ReaderSessionError::App(AppError::Admission)));
    assert_eq!(reader.prepare_document(2, options, || false).err(),
        Some(ReaderSessionError::Document(DocumentReadError::ResourceDenied)));
    assert_eq!(reader.document_generation(), Some(1),
        "denied candidate work must preserve the accepted document");
    assert_eq!(reader.compare_retained(&other, owner(9475), 1, ReaderComparisonLimits::default(), || false).err(),
        Some(ReaderSessionError::Comparison(ComparisonError::ResourceDenied)));
    assert_eq!(reader.capture().bytes(), b"# Kept\n\noriginal bytes\n");
    assert_eq!(pool.accounting().ordinary_available().get(), 0);

    drop(pressure);
    assert_eq!(pool.accounting().reserved(), retained,
        "failed private work must release every transient reservation");
    assert!(reader.document_window(1, 0, 8, || false).is_ok());
    assert!(reader.compare_retained(&other, owner(9476), 2, ReaderComparisonLimits::default(), || false).is_ok());
    reader.prepare_document(3, options, || false).unwrap();
    assert_eq!(reader.document_generation(), Some(3));
    drop(other);
    drop(reader);
    assert_eq!(pool.accounting().reserved().get(), 0);
}

#[test]
fn application_factory_attaches_local_ledgers_to_the_declared_aggregate_ceiling() {
    let budget = managed_budget(owner(9481), ByteLength::new(1024)).unwrap();
    let parent = budget.pool().expect("application ledgers must join aggregate admission");
    let lease = budget.try_reserve_managed(owner(9481), ResourceAllocationId::new(1).unwrap(),
        ByteLength::new(32)).unwrap();
    assert_eq!(budget.accounting().capacity().get(), 1024);
    assert_eq!(budget.accounting().reserved().get(), 32);
    assert_eq!(parent.accounting().capacity().get(), MAX_MANAGED_RESOURCE_BYTES);
    let application = managed_resource_accounting();
    assert_eq!(application.capacity().get(), MAX_MANAGED_RESOURCE_BYTES);
    assert!(application.reserved().get() >= lease.info().bytes().get(),
        "the live local allocation must remain part of aggregate accounting");
}
