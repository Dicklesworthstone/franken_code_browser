#![forbid(unsafe_code)]

use super::*;
use fcb::analysis::comparison::ComparisonError;
use fcb_app::host::observed_reader::MAX_OBSERVED_READER_WINDOW_BYTES;
use std::{fs::{self, OpenOptions}, os::unix::fs::FileExt, path::PathBuf,
    time::{SystemTime, UNIX_EPOCH}};

fn root() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!("fcb-observed-comparison-{}-{}-{}",
        std::process::id(), SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&path).unwrap();
    path
}
fn selected(start: u64, end: u64) -> ByteRange {
    ByteRange::new(fcb_core::ByteOffset::new(start), fcb_core::ByteOffset::new(end)).unwrap()
}
fn limits() -> ObservedReaderComparisonLimits {
    ObservedReaderComparisonLimits { max_source_bytes: MAX_OBSERVED_READER_WINDOW_BYTES,
        ..Default::default() }
}
fn observe(sessions: &ObservedReaderSessions, handle: u64, offset: u64, bytes: usize,
    encoding: ObservedReaderEncoding) -> HostResponse {
    sessions.execute(handle, Command::Window { offset, bytes, encoding }, || false).unwrap()
}
fn pair(sessions: &ObservedReaderSessions) -> ([u64; 2], PathBuf) {
    let path = root();
    fs::write(path.join("before.rs"), b"abcXdef\n").unwrap();
    fs::write(path.join("after.rs"), b"abcYdef\n").unwrap();
    let handles = [sessions.create().unwrap(), sessions.create().unwrap()];
    for (handle, name) in handles.into_iter().zip([b"before.rs".as_slice(), b"after.rs"]) {
        sessions.open(handle, &path, name, || false).unwrap();
        observe(sessions, handle, 0, 8, ObservedReaderEncoding::Utf8);
    }
    (handles, path)
}
fn compare(sessions: &ObservedReaderSessions, handles: [u64; 2], generation: u64,
    canceled: impl FnMut() -> bool) -> Result<HostResponse, AccessError> {
    sessions.compare_ranges(handles[0], 1, selected(0, 8),
        handles[1], 1, selected(0, 8), generation, limits(), canceled)
}
fn close(sessions: &ObservedReaderSessions, handles: [u64; 2]) {
    for handle in handles { sessions.close(handle).unwrap(); }
}
fn field<'a>(text: &'a str, name: &str) -> &'a str {
    let marker = format!("\"{name}\":\"");
    text.split(marker.as_str()).nth(1).unwrap().split('"').next().unwrap()
}

#[test]
fn sparse_passages_keep_original_receipts_and_bytes_after_live_sources_change() {
    let sessions = ObservedReaderSessions::new();
    let path = root();
    let offset = (1u64 << 32) + 4096;
    let handles = [sessions.create().unwrap(), sessions.create().unwrap()];
    let before_file = OpenOptions::new().read(true).write(true).create_new(true)
        .open(path.join("before.rs")).unwrap();
    let after_file = OpenOptions::new().read(true).write(true).create_new(true)
        .open(path.join("after.rs")).unwrap();
    for (file, bytes) in [(&before_file, b"abcXdef\n"), (&after_file, b"abcYdef\n")] {
        file.set_len(offset + 64).unwrap();
        assert_eq!(file.write_at(bytes, offset).unwrap(), bytes.len());
    }
    for (handle, name) in handles.into_iter().zip([b"before.rs".as_slice(), b"after.rs"]) {
        sessions.open(handle, &path, name, || false).unwrap();
    }
    let before_page = observe(&sessions, handles[0], offset, 8, ObservedReaderEncoding::Utf8);
    let after_page = observe(&sessions, handles[1], offset, 8, ObservedReaderEncoding::Utf8);
    let before_info = sessions.execute(handles[0], Command::Info, || false).unwrap();
    let after_info = sessions.execute(handles[1], Command::Info, || false).unwrap();
    before_file.set_len(0).unwrap();
    after_file.set_len(0).unwrap();
    let response = sessions.compare_ranges(handles[0], 1, selected(offset, offset + 8),
        handles[1], 1, selected(offset, offset + 8), 1, limits(), || false).unwrap();
    let text = response.as_str();
    assert!(text.contains("\"comparison_scope\":\"retained-observed-ranges\""), "{text}");
    assert!(text.contains("\"comparison_complete\":true"));
    assert!(text.contains("\"relation\":\"different\""));
    assert!(text.contains("\"whole_file_comparison\":false"));
    assert!(text.contains("\"source_reopened\":false"));
    assert!(!text.contains("\"capture_sha256\""));
    assert!(text.contains(&format!("\"before_source\":{{\"owner\":\"{}\",\"file_id\":\"1\",\"source_revision\":\"1\"",
        handles[0])));
    assert!(text.contains(&format!("\"after_source\":{{\"owner\":\"{}\",\"file_id\":\"1\",\"source_revision\":\"1\"",
        handles[1])));
    assert!(text.contains(&format!("\"before_range\":{{\"start\":\"{offset}\",\"end\":\"{}\"}}", offset + 3)));
    for page in [&before_page, &after_page] {
        assert!(text.contains(field(page.as_str(), "extent_sha256")));
        assert!(text.contains(&format!("\"observed_length\":\"{}\"", offset + 64)));
    }
    assert_eq!(sessions.execute(handles[0], Command::Info, || false).unwrap().as_str(), before_info.as_str());
    assert_eq!(sessions.execute(handles[1], Command::Info, || false).unwrap().as_str(), after_info.as_str());
    let copy = sessions.execute(handles[0], Command::Copy { observation: 1, start: offset, end: offset + 8 }, || false).unwrap();
    assert!(copy.as_str().contains("\"original_hex\":\"616263586465660a\""));
    assert!(copy.as_str().contains("\"additional_source_bytes_read\":\"0\""));
    close(&sessions, handles);
    // A retained host report remains evidence of the accepted immutable inputs.
    assert!(response.as_str().contains("\"comparison_quality\":\"exact\""));
}

#[test]
fn owner_order_is_safe_in_both_directions_and_busy_does_not_consume_generation() {
    let sessions = ObservedReaderSessions::new();
    let (handles, _) = pair(&sessions);
    for handle in handles {
        let cell = sessions.get(handle).unwrap();
        let guard = cell.state.lock().unwrap();
        assert_eq!(compare(&sessions, handles, 1, || false).err(), Some(AccessError::Busy));
        assert_eq!(compare(&sessions, [handles[1], handles[0]], 1, || false).err(), Some(AccessError::Busy));
        drop(guard);
    }
    assert!(compare(&sessions, handles, 1, || false).is_ok());
    assert!(compare(&sessions, [handles[1], handles[0]], 1, || false).is_ok());
    assert_eq!(compare(&sessions, handles, 1, || false).err(),
        Some(AccessError::Reader(ObservedReaderError::Comparison(ComparisonError::Stale))));
    assert_eq!(compare(&sessions, [handles[0], handles[0]], 2, || false).err(),
        Some(AccessError::InvalidArgument));
    assert_eq!(compare(&sessions, [handles[0], 0], 2, || false).err(), Some(AccessError::Unknown));
    close(&sessions, handles);
}

#[test]
fn cancellation_or_close_of_either_source_suppresses_delivery_and_keeps_admission_until_drain() {
    for retire in [false, true] { for side in [0, 1] {
        let sessions = ObservedReaderSessions::new();
        let (handles, _) = pair(&sessions);
        let mut once = false;
        let result = compare(&sessions, handles, 1, || {
            if !once {
                once = true;
                if retire { sessions.close(handles[side]).unwrap(); }
                else { sessions.cancel(handles[side]).unwrap(); }
                assert_eq!(sessions.live.load(Ordering::Acquire), 2);
            }
            false
        });
        assert!(result.err().expect("revoked observation pair must not publish").canceled());
        if retire {
            assert_eq!(sessions.live.load(Ordering::Acquire), 1);
            sessions.close(handles[1 - side]).unwrap();
        } else {
            assert_eq!(compare(&sessions, handles, 1, || false).err(),
                Some(AccessError::Reader(ObservedReaderError::Comparison(ComparisonError::Stale))));
            assert!(compare(&sessions, handles, 2, || false).is_ok());
            close(&sessions, handles);
        }
        assert_eq!(sessions.live.load(Ordering::Acquire), 0);
    } }
}

#[test]
fn revocation_from_the_final_cancellation_poll_cannot_publish_a_completed_response() {
    for side in [0, 1] {
        let sessions = ObservedReaderSessions::new();
        let (handles, _) = pair(&sessions);
        let mut polls = 0;
        compare(&sessions, handles, 1, || { polls += 1; false }).unwrap();
        let mut seen = 0;
        let result = compare(&sessions, handles, 2, || {
            seen += 1;
            if seen == polls { sessions.cancel(handles[side]).unwrap(); }
            false
        });
        assert_eq!(seen, polls);
        assert_eq!(result.err(), Some(AccessError::Canceled));
        assert!(compare(&sessions, handles, 3, || false).is_ok());
        close(&sessions, handles);
    }
}

#[test]
fn decoder_context_and_evicted_observations_never_turn_into_new_source_authority() {
    let sessions = ObservedReaderSessions::new();
    let (handles, path) = pair(&sessions);
    for name in ["before.rs", "after.rs"] {
        fs::write(path.join(name), b"0123456789abcdefobservedrest").unwrap();
    }
    for handle in handles { observe(&sessions, handle, 16, 8, ObservedReaderEncoding::Utf8); }
    // Offset 15 is present in the captured decoder context but not the accepted byte window.
    let invalid = sessions.compare_ranges(handles[0], 2, selected(15, 16),
        handles[1], 2, selected(16, 17), 1, limits(), || false);
    assert_eq!(invalid.err(), Some(AccessError::Reader(ObservedReaderError::InvalidRange)));
    assert!(sessions.compare_ranges(handles[0], 2, selected(16, 24),
        handles[1], 2, selected(16, 24), 1, limits(), || false).is_ok());
    for _ in 0..8 { observe(&sessions, handles[0], 16, 8, ObservedReaderEncoding::Utf8); }
    let info = sessions.execute(handles[0], Command::Info, || false).unwrap();
    let missing = sessions.compare_ranges(handles[0], 2, selected(16, 24),
        handles[1], 2, selected(16, 24), 2, limits(), || false);
    assert_eq!(missing.err(), Some(AccessError::Reader(ObservedReaderError::MissingObservation)));
    assert_eq!(sessions.execute(handles[0], Command::Info, || false).unwrap().as_str(), info.as_str());
    close(&sessions, handles);
}

#[test]
fn raw_utf16_fragments_and_empty_observed_points_keep_absolute_byte_semantics() {
    let sessions = ObservedReaderSessions::new();
    let (handles, path) = pair(&sessions);
    fs::write(path.join("before.rs"), [0xff, 0xfe, b'A', 0]).unwrap();
    fs::write(path.join("after.rs"), [0xff, 0xfe, b'B', 0]).unwrap();
    for handle in handles { observe(&sessions, handle, 0, 4, ObservedReaderEncoding::Utf16Le); }
    let response = sessions.compare_ranges(handles[0], 2, selected(2, 3),
        handles[1], 2, selected(2, 3), 1, limits(), || false).unwrap();
    assert!(response.as_str().contains("\"comparison_complete\":true"));
    assert!(response.as_str().contains("\"relation\":\"different\""));
    assert_eq!(response.as_str().matches("\"encoding\":\"utf16le\"").count(), 2);
    let insertion = sessions.compare_ranges(handles[0], 2, selected(2, 2),
        handles[1], 2, selected(2, 3), 2, limits(), || false).unwrap();
    assert!(insertion.as_str().contains("\"edit_distance\":\"1\""));
    let empty = sessions.compare_ranges(handles[0], 2, selected(4, 4),
        handles[1], 2, selected(4, 4), 3, limits(), || false).unwrap();
    assert!(empty.as_str().contains("\"relation\":\"identical\""));
    let hole = sessions.compare_ranges(handles[0], 2, selected(5, 5),
        handles[1], 2, selected(4, 4), 4, limits(), || false);
    assert_eq!(hole.err(), Some(AccessError::Reader(ObservedReaderError::InvalidRange)));
    close(&sessions, handles);
}

#[test]
fn budget_limited_refinement_is_explicit_and_later_exact_refinement_reuses_the_same_inputs() {
    let sessions = ObservedReaderSessions::new();
    let (handles, path) = pair(&sessions);
    let partial = sessions.compare_ranges(handles[0], 1, selected(0, 8),
        handles[1], 1, selected(0, 8), 1, ObservedReaderComparisonLimits {
            max_source_bytes: MAX_OBSERVED_READER_WINDOW_BYTES, max_edit_distance: 0, max_work: 0,
        }, || false).unwrap();
    assert!(partial.as_str().contains("\"comparison_complete\":false"));
    assert!(partial.as_str().contains("\"kind\":\"unresolved\""));
    assert!(partial.as_str().contains("\"work_units\":\"0\""));
    fs::write(path.join("before.rs"), b"replacement unrelated to retained bytes").unwrap();
    fs::write(path.join("after.rs"), b"another replacement").unwrap();
    let refined = compare(&sessions, handles, 2, || false).unwrap();
    assert!(refined.as_str().contains("\"comparison_complete\":true"));
    assert!(refined.as_str().contains("\"edit_distance\":\"2\""));
    assert!(partial.as_str().contains("\"comparison_complete\":false"));
    assert_eq!(compare(&sessions, handles, 0, || false).err(),
        Some(AccessError::Reader(ObservedReaderError::Comparison(ComparisonError::Stale))));
    let excessive = sessions.compare_ranges(handles[0], 1, selected(0, 8),
        handles[1], 1, selected(0, 8), 3, ObservedReaderComparisonLimits {
            max_edit_distance: 513, ..limits()
        }, || false);
    assert_eq!(excessive.err(), Some(AccessError::Reader(ObservedReaderError::Comparison(ComparisonError::Limits))));
    close(&sessions, handles);
}
