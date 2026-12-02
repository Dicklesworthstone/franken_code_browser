#![forbid(unsafe_code)]

//! Shared admission must constrain real independent local ledgers without
//! merging allocation identities or releasing shared backing prematurely.

use std::sync::{Arc, Barrier};
use fcb_core::{
    ArenaOwnerId, ByteLength, CoreError, ResourceAllocationId, ResourceBudget,
    ResourceKind, ResourcePool, ResourceReservationClass,
    resources::ResourceAdmissionError,
};

fn owner(value: u64) -> ArenaOwnerId { ArenaOwnerId::new(value).unwrap() }
fn allocation(value: u64) -> ResourceAllocationId { ResourceAllocationId::new(value).unwrap() }
fn bytes(value: u64) -> ByteLength { ByteLength::new(value) }
fn local(pool: &ResourcePool, id: u64, capacity: u64) -> ResourceBudget {
    ResourceBudget::new_in_pool(owner(id), bytes(capacity), pool).unwrap()
}

#[test]
fn independent_local_keys_share_one_aggregate_ceiling() {
    let pool = ResourcePool::new(bytes(10)).unwrap();
    // Equal domain and allocation integers still name distinct local ledgers.
    // Service caps may exceed a small embedding host's aggregate allowance.
    let left = local(&pool, 1, 100);
    let right = local(&pool, 1, 100);
    assert_eq!(pool.accounting().reserved().get(), 0);
    let a = left.try_reserve_managed(owner(2), allocation(1), bytes(6)).unwrap();
    let before = (pool.accounting(), right.accounting());
    assert!(matches!(right.try_reserve_managed(owner(2), allocation(1), bytes(5)),
        Err(CoreError::LimitExceeded)));
    assert_eq!((pool.accounting(), right.accounting()), before);
    let b = right.try_reserve_queue_bytes(owner(2), allocation(1), bytes(4)).unwrap();
    assert_eq!(a.info().allocation(), b.info().allocation());
    assert_eq!(a.info().domain(), b.info().domain());
    assert_eq!(pool.accounting().reserved().get(), 10);
    assert_eq!(pool.accounting().managed().get(), 6);
    assert_eq!(pool.accounting().queue().get(), 4);
    assert_eq!(pool.accounting().active_allocations(), 2);
    assert_eq!(pool.accounting().active_leases(), 2);

    let before = (pool.accounting(), left.accounting(), right.accounting());
    assert!(matches!(right.try_share(owner(3), &a), Err(CoreError::OwnershipMismatch)));
    assert!(matches!(left.try_reserve_managed(owner(4), allocation(1), bytes(1)),
        Err(CoreError::OwnershipMismatch)));
    assert_eq!((pool.accounting(), left.accounting(), right.accounting()), before);
    drop(a);
    assert_eq!(pool.accounting().reserved().get(), 4);
    let replacement = left.try_reserve_managed(owner(4), allocation(1), bytes(6)).unwrap();
    drop(b);
    drop(replacement);
    assert_eq!(pool.accounting().reserved().get(), 0);
    assert_eq!(pool.accounting().active_allocations(), 0);
    assert_eq!(pool.accounting().active_leases(), 0);
    assert_eq!(pool.accounting().peak_reserved().get(), 10);
}

#[test]
fn denied_local_or_shared_growth_changes_neither_ledger_nor_peak() {
    let pool = ResourcePool::new(bytes(12)).unwrap();
    let left = local(&pool, 10, 8);
    let right = local(&pool, 11, 12);
    let lease = left.try_reserve_queue_bytes(owner(10), allocation(1), bytes(6)).unwrap();
    let blocker = right.try_reserve_managed(owner(11), allocation(1), bytes(6)).unwrap();
    let before = (pool.accounting(), left.accounting(), right.accounting());
    assert_eq!(lease.reconcile(bytes(7)), Err(ResourceAdmissionError::ReconciliationDenied {
        class: ResourceReservationClass::Ordinary, reserved: bytes(6), actual: bytes(7), available: bytes(0),
    }));
    assert_eq!((pool.accounting(), left.accounting(), right.accounting()), before);
    assert_eq!(lease.info().bytes(), bytes(6));

    drop(blocker);
    lease.reconcile(bytes(7)).unwrap();
    assert_eq!(pool.accounting().queue(), bytes(7));
    let before = (pool.accounting(), left.accounting());
    assert_eq!(lease.reconcile(bytes(9)), Err(ResourceAdmissionError::ReconciliationDenied {
        class: ResourceReservationClass::Ordinary, reserved: bytes(7), actual: bytes(9), available: bytes(1),
    }));
    assert!(matches!(left.try_reserve_managed(owner(10), allocation(2), bytes(2)),
        Err(CoreError::LimitExceeded)));
    assert_eq!((pool.accounting(), left.accounting()), before);
    assert_eq!(lease.reconcile(bytes(0)), Err(ResourceAdmissionError::InvalidBytes));
    assert!(matches!(left.try_reserve_managed(owner(10), allocation(2), bytes(0)),
        Err(CoreError::InvalidId)));
    assert_eq!((pool.accounting(), left.accounting()), before);

    lease.reconcile(bytes(2)).unwrap();
    assert_eq!(pool.accounting().reserved(), bytes(2));
    assert_eq!(left.accounting().reserved(), bytes(2));
    assert_eq!(pool.accounting().peak_reserved(), bytes(12));
    drop(lease);
    assert_eq!(pool.accounting().reserved(), bytes(0));
}

#[test]
fn sharing_and_cloning_charge_backing_once_until_the_last_reference() {
    let pool = ResourcePool::new(bytes(16)).unwrap();
    let observer = pool.clone();
    let budget = local(&pool, 20, 16);
    let original = budget.try_reserve_managed(owner(21), allocation(1), bytes(6)).unwrap();
    let clone = original.clone();
    let shared = budget.try_share(owner(22), &original).unwrap();
    let shared_clone = shared.clone();
    assert_eq!(pool.accounting().reserved(), bytes(6));
    assert_eq!(pool.accounting().active_allocations(), 1);
    assert_eq!(pool.accounting().active_leases(), 2);

    shared.reconcile(bytes(9)).unwrap();
    assert_eq!(clone.info().bytes(), bytes(9));
    assert_eq!(shared_clone.info().bytes(), bytes(9));
    assert_eq!(pool.accounting().reserved(), bytes(9));
    drop(budget);
    drop(pool);
    drop(original);
    drop(shared);
    assert_eq!(observer.accounting().reserved(), bytes(9));
    assert_eq!(observer.accounting().active_leases(), 2);
    drop(clone);
    assert_eq!(observer.accounting().reserved(), bytes(9));
    assert_eq!(observer.accounting().active_leases(), 1);
    shared_clone.reconcile(bytes(3)).unwrap();
    assert_eq!(shared_clone.accounting().reserved(), bytes(3));
    assert_eq!(observer.accounting().reserved(), bytes(3));
    drop(shared_clone);
    assert_eq!(observer.accounting().reserved(), bytes(0));
    assert_eq!(observer.accounting().active_allocations(), 0);
    assert_eq!(observer.accounting().active_leases(), 0);
}

#[test]
fn protected_capacity_must_fit_both_local_and_aggregate_classes() {
    let pool = ResourcePool::new_with_protected_capacity(bytes(12), bytes(2), bytes(3)).unwrap();
    let left = ResourceBudget::new_in_pool_with_protected_capacity(
        owner(30), bytes(12), bytes(2), bytes(3), &pool).unwrap();
    let right = ResourceBudget::new_in_pool_with_protected_capacity(
        owner(31), bytes(20), bytes(4), bytes(5), &pool).unwrap();
    let ordinary = left.try_reserve_managed(owner(30), allocation(1), bytes(5)).unwrap();
    let second = right.try_reserve_managed(owner(31), allocation(1), bytes(2)).unwrap();
    assert_eq!(pool.accounting().ordinary_available(), bytes(0));
    let terminal = left.try_reserve_terminal(owner(30), allocation(2), ResourceKind::Queue, bytes(2)).unwrap();
    let retirement = right.try_reserve_retirement(owner(31), allocation(2), ResourceKind::Managed, bytes(3)).unwrap();
    let before = (pool.accounting(), left.accounting(), right.accounting());
    assert!(matches!(right.try_reserve_managed(owner(31), allocation(3), bytes(1)),
        Err(CoreError::LimitExceeded)));
    assert_eq!(right.try_reserve_terminal(owner(31), allocation(3), ResourceKind::Queue, bytes(1)).unwrap_err(),
        ResourceAdmissionError::CapacityExhausted {
            class: ResourceReservationClass::Terminal, requested: bytes(1), available: bytes(0),
        });
    assert_eq!(retirement.reconcile(bytes(4)), Err(ResourceAdmissionError::ReconciliationDenied {
        class: ResourceReservationClass::Retirement, reserved: bytes(3), actual: bytes(4), available: bytes(0),
    }));
    assert_eq!((pool.accounting(), left.accounting(), right.accounting()), before);
    terminal.reconcile(bytes(1)).unwrap();
    assert_eq!(pool.accounting().terminal_available(), bytes(1));
    assert_eq!(pool.accounting().ordinary_available(), bytes(0));
    assert!(matches!(right.try_reserve_managed(owner(31), allocation(3), bytes(1)),
        Err(CoreError::LimitExceeded)));
    let completion = right.try_reserve_terminal(owner(31), allocation(3), ResourceKind::Queue, bytes(1)).unwrap();
    drop((ordinary, second, terminal, retirement, completion));
    assert_eq!(pool.accounting().reserved(), bytes(0));
    assert_eq!(pool.accounting().protected_reserved(), bytes(0));

    // Local protection does not manufacture unavailable aggregate headroom.
    let ordinary_pool = ResourcePool::new(bytes(10)).unwrap();
    let protected = ResourceBudget::new_in_pool_with_protected_capacity(
        owner(32), bytes(10), bytes(2), bytes(0), &ordinary_pool).unwrap();
    assert!(protected.try_reserve_terminal(owner(32), allocation(1), ResourceKind::Queue, bytes(1)).is_err());
    assert_eq!(ordinary_pool.accounting().reserved(), bytes(0));
    // The converse also holds: a child cannot borrow protection it lacks.
    let ordinary_child = local(&pool, 33, 10);
    assert!(ordinary_child.try_reserve_terminal(owner(33), allocation(1), ResourceKind::Queue, bytes(1)).is_err());
    assert_eq!(pool.accounting().reserved(), bytes(0));
}

#[test]
fn independent_pools_and_detached_budgets_cannot_affect_each_other() {
    let first = ResourcePool::new(bytes(5)).unwrap();
    let second = ResourcePool::new(bytes(5)).unwrap();
    let a = local(&first, 40, 10);
    let b = local(&second, 40, 10);
    let detached = ResourceBudget::new(owner(40), bytes(10)).unwrap();
    assert!(detached.pool().is_none());
    let inherited = a.pool().unwrap();
    let sibling = local(&inherited, 41, 10);
    let a_lease = a.try_reserve_managed(owner(40), allocation(1), bytes(5)).unwrap();
    let b_lease = b.try_reserve_managed(owner(40), allocation(1), bytes(5)).unwrap();
    let detached_lease = detached.try_reserve_managed(owner(40), allocation(1), bytes(10)).unwrap();
    assert!(matches!(sibling.try_reserve_managed(owner(41), allocation(1), bytes(1)),
        Err(CoreError::LimitExceeded)));
    assert!(matches!(b.try_share(owner(42), &a_lease), Err(CoreError::OwnershipMismatch)));
    drop(a_lease);
    assert_eq!(first.accounting().reserved(), bytes(0));
    assert_eq!(second.accounting().reserved(), bytes(5));
    assert_eq!(detached.accounting().reserved(), bytes(10));
    drop(b_lease);
    drop(detached_lease);
    assert_eq!(second.accounting().reserved(), bytes(0));
}

#[test]
fn concurrent_local_admissions_cannot_overrun_the_shared_ceiling() {
    const WORKERS: usize = 8;
    let pool = ResourcePool::new(bytes(12)).unwrap();
    let start = Arc::new(Barrier::new(WORKERS + 1));
    let admitted = Arc::new(Barrier::new(WORKERS + 1));
    let release = Arc::new(Barrier::new(WORKERS + 1));
    let mut workers = Vec::new();
    for index in 0..WORKERS {
        let budget = local(&pool, 50 + index as u64, 100);
        let start = Arc::clone(&start);
        let admitted = Arc::clone(&admitted);
        let release = Arc::clone(&release);
        workers.push(std::thread::spawn(move || {
            start.wait();
            let result = budget.try_reserve_managed(budget.domain(), allocation(1), bytes(3));
            admitted.wait();
            release.wait();
            result.map(|lease| { drop(lease); true })
        }));
    }
    start.wait();
    admitted.wait();
    let saturated = pool.accounting();
    release.wait();
    let mut successes = 0;
    for worker in workers {
        match worker.join().unwrap() {
            Ok(true) => successes += 1,
            Err(CoreError::LimitExceeded) => {},
            other => panic!("unexpected concurrent admission result: {other:?}"),
        }
    }
    assert_eq!(successes, 4);
    assert_eq!(saturated.reserved(), bytes(12));
    assert_eq!(saturated.active_allocations(), 4);
    assert_eq!(saturated.active_leases(), 4);
    assert_eq!(pool.accounting().reserved(), bytes(0));
    assert_eq!(pool.accounting().active_allocations(), 0);
    assert_eq!(pool.accounting().active_leases(), 0);
    assert_eq!(pool.accounting().peak_reserved(), bytes(12));
}

#[test]
fn simultaneous_denied_reconciliation_preserves_every_counter() {
    let pool = ResourcePool::new(bytes(10)).unwrap();
    let left = local(&pool, 70, 20);
    let right = local(&pool, 71, 20);
    let a = left.try_reserve_managed(owner(70), allocation(1), bytes(5)).unwrap();
    let b = right.try_reserve_queue_bytes(owner(71), allocation(1), bytes(5)).unwrap();
    let before = (pool.accounting(), left.accounting(), right.accounting());
    let gate = Barrier::new(3);
    let outcomes = std::thread::scope(|scope| {
        let a = scope.spawn(|| { gate.wait(); a.reconcile(bytes(6)) });
        let b = scope.spawn(|| { gate.wait(); b.reconcile(bytes(6)) });
        gate.wait();
        (a.join().unwrap(), b.join().unwrap())
    });
    let expected = Err(ResourceAdmissionError::ReconciliationDenied {
        class: ResourceReservationClass::Ordinary, reserved: bytes(5), actual: bytes(6), available: bytes(0),
    });
    assert_eq!(outcomes, (expected, expected));
    assert_eq!((pool.accounting(), left.accounting(), right.accounting()), before);
    assert_eq!(a.info().bytes(), bytes(5));
    assert_eq!(b.info().bytes(), bytes(5));
    drop((a, b));
    assert_eq!(pool.accounting().reserved(), bytes(0));
}

#[test]
fn aggregate_outlives_every_public_pool_and_budget_handle() {
    let pool = ResourcePool::new(bytes(10)).unwrap();
    let left = local(&pool, 75, 20);
    let right = local(&pool, 76, 20);
    let a = left.try_reserve_managed(owner(75), allocation(1), bytes(5)).unwrap();
    let b = right.try_reserve_managed(owner(76), allocation(1), bytes(5)).unwrap();
    drop((pool, left, right));
    // Only leases retain the aggregate now. It must still refuse overlap.
    assert_eq!(a.reconcile(bytes(6)), Err(ResourceAdmissionError::ReconciliationDenied {
        class: ResourceReservationClass::Ordinary, reserved: bytes(5), actual: bytes(6), available: bytes(0),
    }));
    drop(b);
    a.reconcile(bytes(10)).unwrap();
    assert_eq!(a.info().bytes(), bytes(10));
    assert_eq!(a.accounting().reserved(), bytes(10));
    drop(a);
}

#[test]
fn invalid_pool_or_local_configuration_does_not_change_admission() {
    assert!(matches!(ResourcePool::new(bytes(0)), Err(CoreError::InvalidId)));
    assert!(matches!(ResourcePool::new_with_protected_capacity(bytes(3), bytes(2), bytes(2)),
        Err(CoreError::LimitExceeded)));
    assert!(matches!(ResourcePool::new_with_protected_capacity(bytes(u64::MAX), bytes(u64::MAX), bytes(1)),
        Err(CoreError::ArithmeticOverflow)));
    let pool = ResourcePool::new(bytes(10)).unwrap();
    let before = pool.accounting();
    assert!(ResourceBudget::new_in_pool(owner(80), bytes(0), &pool).is_err());
    assert!(ResourceBudget::new_in_pool_with_protected_capacity(
        owner(80), bytes(2), bytes(2), bytes(1), &pool).is_err());
    assert_eq!(pool.accounting(), before);
}
