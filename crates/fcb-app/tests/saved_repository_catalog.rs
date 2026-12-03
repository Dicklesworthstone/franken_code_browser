#![forbid(unsafe_code)]
#![cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]

//! Direct production-host FCBC opening/publication regressions. These sources
//! are authored code-first; independent executable verification remains pending.
mod support;
#[path = "support/saved_desk.rs"] mod fixture;
use fixture::{Fixture, owner, entry};
use support::{Json, parse};
use std::{ffi::OsString, fs::{self, File, OpenOptions}, io::{Seek, SeekFrom, Write},
    os::unix::ffi::{OsStrExt, OsStringExt}, path::Path};
use fcb::search::snapshot::{SnapshotData, SnapshotEntry};
use fcb::search::snapshot_catalog::CatalogError;
use fcb_app::{EXIT_OK, EXIT_PARTIAL, EXIT_ERROR, EXIT_CANCELED};
use fcb_app::host::{HostResponse, saved_repository::{SavedRepositorySession, SavedRepositoryError,
    Sha256Digest, SnapshotLimits, catalog::{MAX_CATALOG_BYTES, MAX_CATALOG_READ_CALLS}}};

fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn pin(value: &Json) -> Sha256Digest { Sha256Digest::from_hex(value.get("catalog_digest").text()).unwrap() }
fn reads(saved: &mut SavedRepositorySession) -> (u64, u64) {
    let info = json(&saved.info(|| false).unwrap());
    (info.get("member_bytes_read").number(), info.get("member_read_calls").number())
}
fn open(f: &Fixture, catalog: &Path, trusted_pin: Sha256Digest, n: u64) -> SavedRepositorySession {
    SavedRepositorySession::open_with_catalog(owner(n), &f.path, catalog, trusted_pin,
        Default::default(), || false).unwrap()
}
fn damage(path: &Path, offset: usize) {
    let mut file = OpenOptions::new().write(true).open(path).unwrap();
    file.seek(SeekFrom::Start(offset as u64)).unwrap();
    file.write_all(b"X").unwrap(); file.flush().unwrap();
}

#[test]
fn export_uses_held_metadata_and_trusted_reopen_separates_catalog_io_from_archive_boundaries() {
    let utf16 = b"\xff\xfen\0e\0e\0d\0l\0e\0";
    let f = Fixture::new(&[entry(b"a.rs", b"needle"), entry(b"b.rs", b"unrelated"), entry(b"c.txt", utf16)], true);
    let (index, index_pin) = f.index(); let mut saved = f.open(70001);
    let initial = json(&saved.info(|| false).unwrap());
    assert_eq!(initial.get("archive_open_validation").text(), "full-archive");
    assert!(initial.get("archive_body_verified_on_open").flag());
    assert_eq!(initial.get("catalog_digest"), &Json::Null);
    assert_eq!(initial.get("catalog_path"), &Json::Null);
    assert_eq!(initial.get("catalog_bytes_read").number(), 0);
    assert_eq!(initial.get("catalog_read_calls").number(), 0);
    assert!(initial.get("can_write_catalog").flag());
    assert_eq!(initial.get("last_catalog_write_attempt").number(), 0);
    assert_eq!(initial.get("last_catalog_write_operation"), &Json::Null);
    saved.attach_index(9, &index, index_pin, || false).unwrap();
    let searched = saved.search(7, "needle", 8, || false).unwrap();
    let expected_hits = json(&searched).get("hits").clone();
    let (reader, _) = saved.open_hit_reader(owner(70002), 7, 1, || false).unwrap();
    let before = reads(&mut saved); let destination = f.root.join("opening.fcbc");
    let response = saved.write_catalog(17, &destination, || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_OK); let receipt = json(&response);
    assert_eq!(receipt.get("command").text(), "catalog-write");
    assert_eq!(receipt.get("operation").number(), 17);
    assert_eq!(receipt.get("catalog_kind").text(), "saved-source-catalog-v1");
    assert_eq!(receipt.get("catalog_pin_scope").text(), "full-artifact-sha256");
    assert_eq!(receipt.get("max_catalog_bytes").number(), MAX_CATALOG_BYTES as u64);
    assert_eq!(receipt.get("archive_validation_bytes").number(), f.bytes.len() as u64);
    assert_eq!(receipt.get("member_bytes_read").number(), 0);
    assert_eq!(receipt.get("member_read_calls").number(), 0);
    assert!(!receipt.get("archive_path_reopened").flag());
    assert!(!receipt.get("source_payload_in_catalog").flag());
    assert!(receipt.get("open_eligible").flag());
    assert_eq!(receipt.get("bytes_written"), receipt.get("catalog_bytes"));
    assert_eq!(reads(&mut saved), before);
    assert_eq!(saved.index_generation(), Some(9)); assert_eq!(saved.accepted_generation(), Some(7));
    assert_eq!(reader.capture().bytes(), b"needle");
    assert_eq!(saved.catalog_receipt(17, || false).unwrap().as_str(), response.as_str());
    let mut reopened = open(&f, &destination, pin(&receipt), 70003);
    assert_eq!(reopened.archive_digest(), saved.archive_digest());
    assert_ne!(reopened.owner(), saved.owner());
    let info = json(&reopened.info(|| false).unwrap());
    assert_eq!(info.get("archive_open_validation").text(), "trusted-catalog-and-boundaries");
    assert!(!info.get("archive_body_verified_on_open").flag());
    assert_eq!(info.get("member_verification").text(), "digest-before-publication");
    assert!(!info.get("can_write_catalog").flag());
    assert_eq!(info.get("initial_archive_bytes_read").number(), 56);
    assert_eq!(info.get("catalog_digest"), receipt.get("catalog_digest"));
    assert_eq!(info.get("catalog_bytes_read"), receipt.get("catalog_bytes"));
    assert!(info.get("catalog_read_calls").number() > 0);
    assert!(info.get("catalog_read_calls").number() <= MAX_CATALOG_READ_CALLS);
    assert_eq!(info.get("member_bytes_read").number(), 0);
    reopened.members(0, 8, || false).unwrap();
    assert_eq!(reads(&mut reopened), (0, 0));
    reopened.attach_index(1, &index, index_pin, || false).unwrap();
    let actual = reopened.search(1, "needle", 8, || false).unwrap();
    assert_eq!(actual.exit_code(), EXIT_OK);
    assert_eq!(json(&actual).get("hits"), &expected_hits);
    let (second_reader, _) = reopened.open_hit_reader(owner(70004), 1, 2, || false).unwrap();
    assert_eq!(second_reader.capture().bytes(), utf16);
    drop(reopened); drop(saved);
    assert_eq!(reader.capture().bytes(), b"needle");
    assert_eq!(second_reader.capture().bytes(), utf16);
}

#[test]
fn wrong_catalog_pin_fails_before_missing_archive_access_and_valid_catalog_checks_archive_identity() {
    let f = Fixture::new(&[entry(b"a", b"needle")], true); let mut saved = f.open(71001);
    let catalog = f.root.join("opening.fcbc"); let receipt = json(&saved.write_catalog(1, &catalog, || false).unwrap());
    let missing = f.root.join("never-created.fcbs");
    let error = SavedRepositorySession::open_with_catalog(owner(71002), &missing, &catalog,
        Sha256Digest::new([0; 32]), Default::default(), || false).err().unwrap();
    assert_eq!(error, SavedRepositoryError::Catalog(CatalogError::PinMismatch));
    let wrong = Fixture::new(&[entry(b"a", b"xxxxxx")], true);
    assert_eq!(wrong.bytes.len(), f.bytes.len());
    let error = SavedRepositorySession::open_with_catalog(owner(71003), &wrong.path, &catalog,
        pin(&receipt), Default::default(), || false).err().unwrap();
    assert_eq!(error, SavedRepositoryError::Catalog(CatalogError::SourceLayout));
    assert_eq!(saved.archive_digest().to_hex(), receipt.get("archive_digest").text());
    assert_eq!(json(&saved.search(1, "needle", 8, || false).unwrap()).get("retained_hits").number(), 1);
}

#[test]
fn catalog_open_cannot_mint_full_validation_but_failed_export_keeps_query_index_and_reader() {
    let f = Fixture::new(&[entry(b"a", b"needle")], true); let (index, index_pin) = f.index();
    let mut full = f.open(72001); let catalog = f.root.join("opening.fcbc");
    let original = full.write_catalog(1, &catalog, || false).unwrap(); let trusted_pin = pin(&json(&original));
    let mut saved = open(&f, &catalog, trusted_pin, 72002);
    saved.attach_index(6, &index, index_pin, || false).unwrap();
    saved.search(5, "needle", 8, || false).unwrap();
    let (reader, _) = saved.open_hit_reader(owner(72003), 5, 1, || false).unwrap();
    let destination = f.root.join("must-not-be-minted.fcbc"); let before = reads(&mut saved);
    let response = saved.write_catalog(1, &destination, || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_ERROR); let receipt = json(&response);
    assert_eq!(receipt.get("error").get("code").text(), "CATALOG_FULL_VALIDATION_REQUIRED");
    assert_eq!(receipt.get("effect").text(), "none");
    assert_eq!(receipt.get("archive_open_validation").text(), "trusted-catalog-and-boundaries");
    assert!(!receipt.get("archive_body_verified_on_open").flag());
    assert_eq!(receipt.get("archive_validation_bytes").number(), 56);
    assert_eq!(receipt.get("catalog_digest"), &Json::Null);
    assert_eq!(receipt.get("catalog_bytes").number(), 0);
    assert!(!receipt.get("open_eligible").flag()); assert!(!destination.exists());
    assert_eq!(saved.catalog_receipt(1, || false).unwrap().as_str(), response.as_str());
    assert_eq!(full.catalog_receipt(1, || false).unwrap().as_str(), original.as_str());
    assert_eq!(reads(&mut saved), before);
    assert_eq!(saved.index_generation(), Some(6)); assert_eq!(saved.accepted_generation(), Some(5));
    assert_eq!(reader.capture().bytes(), b"needle");
    assert_eq!(json(&saved.results(5, 0, 8, || false).unwrap()).get("retained_hits").number(), 1);
}

#[test]
fn unread_body_damage_stays_unknown_until_selected_and_does_not_change_verified_prior_readers() {
    let damaged_source = b"unique unrelated source";
    let f = Fixture::new(&[entry(b"a", b"needle"), entry(b"b", damaged_source)], true);
    let (index, index_pin) = f.index(); let mut full = f.open(73001);
    let catalog = f.root.join("opening.fcbc");
    let receipt = json(&full.write_catalog(1, &catalog, || false).unwrap());
    let at = f.bytes.windows(damaged_source.len()).position(|bytes| bytes == damaged_source).unwrap();
    damage(&f.path, at);
    // The full validator notices the corruption, while the explicitly trusted
    // route intentionally certifies metadata/boundaries only.
    assert!(SavedRepositorySession::open(owner(73002), &f.path, Default::default(), || false).is_err());
    let mut saved = open(&f, &catalog, pin(&receipt), 73003);
    let info = json(&saved.info(|| false).unwrap());
    assert_eq!(info.get("initial_archive_bytes_read").number(), 56);
    assert!(!info.get("archive_body_verified_on_open").flag());
    saved.attach_index(6, &index, index_pin, || false).unwrap();
    let searched = saved.search(5, "needle", 8, || false).unwrap();
    assert_eq!(searched.exit_code(), EXIT_OK);
    assert_eq!(json(&searched).get("member_bytes_read").number(), 6);
    let (reader, _) = saved.open_hit_reader(owner(73004), 5, 1, || false).unwrap();
    let error = saved.open_member_reader(owner(73005), 1, || false).err().unwrap();
    assert_eq!(error.to_string(), "SNAPSHOT_MEMBER_CHANGED");
    assert_eq!(saved.index_generation(), Some(6)); assert_eq!(saved.accepted_generation(), Some(5));
    assert_eq!(json(&saved.results(5, 0, 8, || false).unwrap()).get("retained_hits").number(), 1);
    assert_eq!(reader.capture().bytes(), b"needle");
    assert!(!json(&saved.info(|| false).unwrap()).get("archive_body_verified_on_open").flag());
}

#[test]
fn export_after_path_replacement_keeps_the_original_capture_and_raw_catalog_path() {
    let f = Fixture::new(&[entry(b"a", b"needle")], true);
    let other = Fixture::new(&[entry(b"a", b"xxxxxx")], true);
    let mut saved = f.open(74001); let original_digest = saved.archive_digest();
    let held_path = f.root.join("held.fcbs");
    fs::rename(&f.path, &held_path).unwrap(); fs::write(&f.path, &other.bytes).unwrap();
    let catalog = f.root.join(OsString::from_vec(b"opening-\xff.fcbc".to_vec()));
    let before = reads(&mut saved);
    let response = saved.write_catalog(1, &catalog, || false).unwrap(); let receipt = json(&response);
    assert_eq!(response.exit_code(), EXIT_OK);
    assert_eq!(receipt.get("archive_digest").text(), original_digest.to_hex());
    assert_eq!(reads(&mut saved), before);
    let mut held = SavedRepositorySession::open_with_catalog(owner(74002), &held_path, &catalog,
        pin(&receipt), Default::default(), || false).unwrap();
    let info = json(&held.info(|| false).unwrap());
    let hex: String = catalog.as_os_str().as_bytes().iter().map(|byte| format!("{byte:02x}")).collect();
    assert_eq!(info.get("catalog_path").get("encoding").text(), "unix-bytes");
    assert_eq!(info.get("catalog_path").get("hex").text(), hex);
    assert_eq!(held.archive_digest(), original_digest);
    assert_eq!(json(&held.search(1, "needle", 8, || false).unwrap()).get("retained_hits").number(), 1);
    let error = SavedRepositorySession::open_with_catalog(owner(74003), &f.path, &catalog,
        pin(&receipt), Default::default(), || false).err().unwrap();
    assert_eq!(error, SavedRepositoryError::Catalog(CatalogError::SourceLayout));
}

#[test]
fn create_only_effects_and_lost_reply_recovery_preserve_files_and_have_independent_operation_ids() {
    let f = Fixture::new(&[entry(b"a", b"needle")], true);
    let (index, index_pin) = f.index(); let index_bytes = fs::read(&index).unwrap();
    let mut saved = f.open(75001); saved.attach_index(6, &index, index_pin, || false).unwrap();
    saved.search(5, "needle", 8, || false).unwrap();
    let (reader, _) = saved.open_hit_reader(owner(75002), 5, 1, || false).unwrap();
    let existing = f.root.join("existing.fcbc"); fs::write(&existing, b"keep this file").unwrap();
    let refused = saved.write_catalog(1, &existing, || false).unwrap();
    assert_eq!(refused.exit_code(), EXIT_ERROR);
    assert_eq!(json(&refused).get("error").get("code").text(), "SAVED_CATALOG_DESTINATION_EXISTS");
    assert_eq!(json(&refused).get("effect").text(), "none");
    assert_eq!(fs::read(&existing).unwrap(), b"keep this file");
    for (operation, after_write) in [(2, false), (3, true)] {
        let destination = f.root.join(format!("canceled-{operation}.fcbc"));
        let response = saved.write_catalog(operation, &destination, || {
            if after_write { fs::metadata(&destination).is_ok_and(|m| m.len() > 0) }
            else { destination.exists() }
        }).unwrap();
        assert_eq!(response.exit_code(), EXIT_CANCELED); let receipt = json(&response);
        assert_eq!(receipt.get("open_eligible").flag(), after_write);
        if after_write {
            assert_eq!(receipt.get("effect").text(), "complete-file-sync-unconfirmed");
            assert_eq!(receipt.get("bytes_written"), receipt.get("catalog_bytes"));
            let verified = open(&f, &destination, pin(&receipt), 75003);
            assert_eq!(verified.archive_digest(), saved.archive_digest());
        } else {
            assert_eq!(receipt.get("effect").text(), "destination-created-incomplete");
            assert_eq!(receipt.get("bytes_written").number(), 0);
        }
        let before = reads(&mut saved);
        fs::rename(&destination, f.root.join(format!("preserved-{operation}.fcbc"))).unwrap();
        fs::write(&destination, b"another occupant").unwrap();
        drop(response);
        assert_eq!(json(&saved.catalog_receipt(operation, || false).unwrap()), receipt);
        assert_eq!(reads(&mut saved), before);
        assert_eq!(fs::read(&destination).unwrap(), b"another occupant");
        assert_eq!(saved.write_catalog(operation, &destination, || false).err(), Some(SavedRepositoryError::StaleCatalogWrite));
    }
    let catalog_receipt = saved.catalog_receipt(3, || false).unwrap();
    // Catalog publication is independent of the index build attempt sequence.
    saved.build_index(3, &f.root.join("new-index.fcbd"), Default::default(), || false).unwrap();
    assert_eq!(saved.catalog_receipt(3, || false).unwrap().as_str(), catalog_receipt.as_str());
    assert_eq!(saved.index_generation(), Some(6)); assert_eq!(saved.accepted_generation(), Some(5));
    assert_eq!(reader.capture().bytes(), b"needle");
    assert_eq!(fs::read(&index).unwrap(), index_bytes);
}

#[test]
fn every_observed_export_cancel_retains_effect_and_invalid_attempts_keep_the_last_receipt() {
    let f = Fixture::new(&[entry(b"a", b"needle"), entry(b"b", b"other")], true);
    let mut saved = f.open(76001); saved.search(5, "needle", 8, || false).unwrap();
    let (reader, _) = saved.open_hit_reader(owner(76002), 5, 1, || false).unwrap();
    let mut polls = 0;
    let baseline = saved.write_catalog(1, &f.root.join("baseline.fcbc"), || { polls += 1; false }).unwrap();
    let canceled_path = f.root.join("pre-admission.fcbc");
    assert_eq!(saved.write_catalog(2, &canceled_path, || true).err(), Some(SavedRepositoryError::Canceled));
    assert_eq!(saved.write_catalog(3, Path::new(""), || false).err(), Some(SavedRepositoryError::InvalidLimits));
    assert_eq!(saved.last_catalog_write_attempt(), 3); assert_eq!(saved.last_catalog_write_operation(), Some(1));
    assert_eq!(saved.catalog_receipt(1, || false).unwrap().as_str(), baseline.as_str());
    assert!(!canceled_path.exists());
    let before = reads(&mut saved);
    let mut before_artifact = false; let mut after_artifact = false; let mut after_create = false;
    for stop_at in 2..=polls {
        let operation = stop_at as u64 + 2; let mut calls = 0;
        let destination = f.root.join(format!("stop-{stop_at}.fcbc"));
        let response = saved.write_catalog(operation, &destination,
            || { calls += 1; calls == stop_at }).unwrap();
        assert_eq!(response.exit_code(), EXIT_CANCELED, "checkpoint {stop_at}");
        let receipt = json(&response);
        before_artifact |= receipt.get("catalog_digest") == &Json::Null;
        after_artifact |= receipt.get("catalog_digest") != &Json::Null;
        after_create |= receipt.get("effect").text() != "none";
        assert_eq!(saved.catalog_receipt(operation, || false).unwrap().as_str(), response.as_str());
        assert_eq!(saved.accepted_generation(), Some(5));
        assert_eq!(reader.capture().bytes(), b"needle");
        if receipt.get("effect").text() == "none" { assert!(!destination.exists()); }
        else { assert_eq!(fs::metadata(&destination).unwrap().len(), receipt.get("bytes_written").number()); }
    }
    assert!(before_artifact && after_artifact && after_create);
    assert_eq!(reads(&mut saved), before);
}

#[test]
fn catalog_open_cancellation_never_returns_partial_source_state_or_harms_an_existing_reader() {
    let f = Fixture::new(&[entry(b"a", b"needle"), entry(b"b", b"other")], true);
    let mut saved = f.open(77001); let catalog = f.root.join("opening.fcbc");
    let receipt = json(&saved.write_catalog(1, &catalog, || false).unwrap());
    saved.search(4, "needle", 8, || false).unwrap();
    let (reader, _) = saved.open_hit_reader(owner(77002), 4, 1, || false).unwrap();
    let mut polls = 0;
    let opened = SavedRepositorySession::open_with_catalog(owner(77003), &f.path, &catalog,
        pin(&receipt), Default::default(), || { polls += 1; false }).unwrap();
    drop(opened);
    for stop_at in 1..=polls {
        let mut calls = 0;
        let error = SavedRepositorySession::open_with_catalog(owner(77100 + stop_at as u64), &f.path,
            &catalog, pin(&receipt), Default::default(), || { calls += 1; calls == stop_at }).err().unwrap();
        assert!(error.is_canceled(), "checkpoint {stop_at}: {error}");
        assert_eq!(saved.accepted_generation(), Some(4));
        assert_eq!(reader.capture().bytes(), b"needle");
    }
    assert_eq!(json(&saved.results(4, 0, 8, || false).unwrap()).get("retained_hits").number(), 1);
}

#[test]
fn incomplete_discovery_unavailable_members_and_empty_captures_survive_catalog_reopening() {
    let f = Fixture::new(&[entry(b"empty", b""), entry(b"needle", b"needle"),
        SnapshotEntry { path: b"missing", observed_bytes: 99, data: SnapshotData::Unavailable("DENIED") }], false);
    let mut full = f.open(78001); let catalog = f.root.join("opening.fcbc");
    let response = full.write_catalog(1, &catalog, || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_PARTIAL); let receipt = json(&response);
    assert!(receipt.get("open_eligible").flag()); assert!(!receipt.get("discovery_complete").flag());
    let mut saved = open(&f, &catalog, pin(&receipt), 78002);
    let info = json(&saved.info(|| false).unwrap());
    assert_eq!(info.get("members_total").number(), 3);
    assert_eq!(info.get("captured_members").number(), 2);
    assert!(!info.get("discovery_complete").flag());
    let (empty, _) = saved.open_member_reader(owner(78003), 0, || false).unwrap();
    assert!(empty.capture().bytes().is_empty());
    assert!(saved.open_member_reader(owner(78004), 1, || false).is_err());
    let result = saved.search(1, "needle", 8, || false).unwrap();
    assert_eq!(result.exit_code(), EXIT_PARTIAL);
    assert_eq!(json(&result).get("retained_hits").number(), 1);
}

#[test]
fn catalog_loading_and_decoding_honor_size_and_session_limits_before_archive_access() {
    let f = Fixture::new(&[entry(b"a", b"needle")], true); let mut full = f.open(79001);
    let catalog = f.root.join("opening.fcbc"); let receipt = json(&full.write_catalog(1, &catalog, || false).unwrap());
    let missing = f.root.join("absent.fcbs");
    let limits = SnapshotLimits { max_files: 0, ..Default::default() };
    let error = SavedRepositorySession::open_with_catalog(owner(79002), &missing, &catalog,
        pin(&receipt), limits, || false).err().unwrap();
    assert_eq!(error, SavedRepositoryError::Catalog(CatalogError::Limits));
    let oversized = f.root.join("oversized.fcbc");
    File::create(&oversized).unwrap().set_len(MAX_CATALOG_BYTES as u64 + 1).unwrap();
    let error = SavedRepositorySession::open_with_catalog(owner(79003), &missing, &oversized,
        pin(&receipt), Default::default(), || false).err().unwrap();
    assert_eq!(error, SavedRepositoryError::Catalog(CatalogError::Limits));
    let invalid = SnapshotLimits { max_file_bytes: 32 * 1024 * 1024 + 1, ..Default::default() };
    let error = SavedRepositorySession::open_with_catalog(owner(79004), &f.path, &catalog,
        pin(&receipt), invalid, || false).err().unwrap();
    assert_eq!(error, SavedRepositoryError::InvalidLimits);
}
