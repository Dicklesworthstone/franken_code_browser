#![forbid(unsafe_code)]
#![cfg(unix)]

//! Native host -> frozen atlas -> exact original-byte stream. Code-first;
//! independent executable and physical-Mac qualification remain pending.
mod support;
use std::{cell::Cell, fs, path::PathBuf, sync::atomic::{AtomicU64, Ordering}};
use fcb::ArenaOwnerId;
use fcb_app::host::{HostResponse, atlas_session::{AtlasSession, AtlasSessionOptions},
    atlas_search::{AtlasSearchPathKind, AtlasSearchScope},
    atlas_stream_search::{RetainedAtlasStreamSearch, AtlasStreamSearchOptions, AtlasStreamSearchError}};
use support::{Json, parse};

fn fixture() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!("fcb-host-raw-stream-{}-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&path).unwrap(); path
}
fn atlas(root: &PathBuf, owner: u64) -> AtlasSession {
    AtlasSession::open(ArenaOwnerId::new(owner).unwrap(), root, AtlasSessionOptions::default(), || false).unwrap()
}
fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
fn raw(service: &mut RetainedAtlasStreamSearch, atlas: &AtlasSession, needle: &[u8],
    options: AtlasStreamSearchOptions, scope: AtlasSearchScope, start_after: u64) -> Json {
    json(&service.search_scoped_raw_page_with_progress(atlas, needle, options, scope, start_after,
        true, || false, || false, |_| {}).unwrap())
}
fn policy(value: &Json, needle: &[u8]) {
    assert_eq!(value.get("mode").text(), "exact-raw-bytes");
    assert_eq!(value.get("needle"), &Json::Null);
    assert_eq!(value.get("needle_hex").text(), hex(needle));
    assert_eq!(value.get("needle_bytes").number(), needle.len() as u64);
    assert!(value.get("case_sensitive").flag());
    assert_eq!(value.get("source_observation").text(), "per-file-streams-not-atomic-workspace");
}

#[test]
fn binary_bom_and_partial_code_unit_hits_match_a_byte_oracle_without_decoding() {
    let cases: &[(&[u8], &[u8])] = &[
        (b"\xff\0\x80 \xff\0\x80", b"\xff\0\x80"), (b"\0\0\0", b"\0\0"),
        (b"\xef\xbb\xbfA", b"\xef\xbb"), (b"\xff\xfe", b"\xfe"),
        (b"\xfe\xff\0A", b"\xfe\xff"), ("é".as_bytes(), b"\xa9"),
        (b"\xff\xfe\x34\xd8\x1e\xdd", b"\xd8\x1e"), (b"\xff\xfeA", b"A")];
    for (number, &(source, needle)) in cases.iter().enumerate() {
        let root = fixture(); fs::write(root.join("source.bin"), source).unwrap();
        let atlas = atlas(&root, 78300 + number as u64);
        let mut service = RetainedAtlasStreamSearch::new(&atlas).unwrap();
        let mut borrowed = needle.to_vec();
        let report = raw(&mut service, &atlas, &borrowed, AtlasStreamSearchOptions::default(), AtlasSearchScope::all(), 0);
        borrowed.fill(42);
        policy(&report, needle);
        assert!(report.get("search_complete").flag()); assert_eq!(report.get("unsupported_files").number(), 0);
        let expected: Vec<_> = source.windows(needle.len()).enumerate()
            .filter(|(_, bytes)| *bytes == needle).map(|(start, _)| start as u64).collect();
        assert_eq!(report.get("matches_seen").number(), expected.len() as u64);
        assert_eq!(report.get("retained_witness_bytes").number(), needle.len() as u64);
        let generation = report.get("query_generation").number();
        let io = (service.source_bytes_read(), service.read_calls());
        fs::write(root.join("source.bin"), b"new current source").unwrap();
        for (index, expected) in expected.into_iter().enumerate() {
            let selected = json(&service.hit(&atlas, generation, index).unwrap()); policy(&selected, needle);
            let hit = selected.get("hit");
            assert_eq!(hit.get("encoding").text(), "raw-bytes"); assert_eq!(hit.get("text"), &Json::Null);
            assert_eq!(hit.get("original_hex").text(), hex(needle));
            assert_eq!(hit.get("original_range").get("start").number(), expected);
            assert_eq!(hit.get("original_range").get("end").number(), expected + needle.len() as u64);
            assert_eq!(hit.get("witness_sha256").text(), fcb::store::Sha256::digest(needle).to_hex());
            let context = hit.get("context");
            assert_eq!(context.get("original_hex").text(), hex(source));
            assert_eq!(context.get("text"), &Json::Null);
            assert_eq!(context.get("text_unavailable_reason").text(), "encoding-unavailable");
            assert_eq!(selected.get("additional_source_bytes_read").number(), 0);
            assert!(service.retained_excerpt(&atlas, generation, index, || false).is_err());
        }
        assert_eq!(io, (service.source_bytes_read(), service.read_calls()));
    }
}

#[test]
fn raw_scopes_count_overlaps_and_preserve_visible_membership_and_window_identity() {
    let root = fixture(); fs::create_dir(root.join("src")).unwrap(); fs::create_dir(root.join("src-other")).unwrap();
    fs::write(root.join("src/a.bin"), b"\0\0\0\0\0\0").unwrap();
    fs::write(root.join("src/b.txt"), b"\0\0\0").unwrap();
    fs::write(root.join("src-other/a.bin"), b"\0\0\0\0").unwrap();
    let atlas = atlas(&root, 78310); let mut service = RetainedAtlasStreamSearch::new(&atlas).unwrap();
    let scope = AtlasSearchScope::from_csv(Some("bin"), None).unwrap()
        .with_path(AtlasSearchPathKind::Directory, "src").unwrap();
    let report = raw(&mut service, &atlas, b"\0\0",
        AtlasStreamSearchOptions { max_matches: 2, ..Default::default() }, scope, 2);
    assert!(report.get("search_complete").flag()); assert_eq!(report.get("matches_seen").number(), 5);
    assert_eq!(report.get("eligible_files").number(), 1); assert_eq!(report.get("excluded_files").number(), 2);
    assert_eq!(report.get("skipped_matches").number(), 2); assert!(report.get("page_has_more_matches").flag());
    let hits = report.get("hits").array(); assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].get("occurrence_id").number(), 3); assert_eq!(hits[1].get("occurrence_id").number(), 4);
    assert_eq!(hits[0].get("original_range").get("start").number(), 2);
    let generation = report.get("query_generation").number();
    let page = json(&service.page(&atlas, generation, 1, 1).unwrap()); policy(&page, b"\0\0");
    assert_eq!(&page.get("hits").array()[0], &hits[1]);

    let membership = [hex(b"missing.bin"), hex(b"src/b.txt")].join(",");
    let visible = AtlasSearchScope::all().with_path(AtlasSearchPathKind::Visible, &membership).unwrap();
    let visible = raw(&mut service, &atlas, b"\0\0", AtlasStreamSearchOptions::default(), visible, 0);
    assert_eq!(visible.get("eligible_files").number(), 1); assert_eq!(visible.get("matches_seen").number(), 2);
    assert_eq!(visible.get("scope_region_missing_files").number(), 1); assert!(!visible.get("search_complete").flag());
    let empty = AtlasSearchScope::all().with_path(AtlasSearchPathKind::Visible, "").unwrap();
    let empty = raw(&mut service, &atlas, b"\0\0", AtlasStreamSearchOptions::default(), empty, 0);
    assert_eq!(empty.get("eligible_files").number(), 0); assert_eq!(empty.get("matches_seen").number(), 0);
    assert_eq!(empty.get("payload_bytes_read").number(), 0);
    let far = raw(&mut service, &atlas, b"\0\0", AtlasStreamSearchOptions::default(),
        AtlasSearchScope::all(), (1u64 << 53) + 7);
    assert_eq!(far.get("page_start_after").number(), (1u64 << 53) + 7);
    assert_eq!(far.get("matches_seen").number(), 10); assert!(far.get("hits").array().is_empty());
}

#[test]
fn raw_progress_cancel_preserves_prior_text_and_stop_keeps_only_finalized_witnesses() {
    let root = fixture(); fs::write(root.join("a.txt"), b"before").unwrap();
    fs::write(root.join("b.bin"), b"\xff\0\x80").unwrap();
    fs::write(root.join("c.bin"), vec![b'x'; 256 * 1024]).unwrap();
    let atlas = atlas(&root, 78320); let mut service = RetainedAtlasStreamSearch::new(&atlas).unwrap();
    let old = json(&service.search(&atlas, "before", AtlasStreamSearchOptions::default(), || false).unwrap());
    let old_generation = old.get("query_generation").number();
    let cancel = Cell::new(false);
    let canceled = service.search_scoped_raw_page_with_progress(&atlas, b"\xff\0\x80",
        AtlasStreamSearchOptions::default(), AtlasSearchScope::all(), 0, true,
        || cancel.get(), || false, |response| {
            let progress = json(response); policy(&progress, b"\xff\0\x80");
            assert!(!progress.get("terminal").flag()); assert!(!progress.get("selection_available").flag());
            if !progress.get("hits").array().is_empty() { cancel.set(true); }
        });
    assert!(matches!(canceled, Err(AtlasStreamSearchError::Canceled))); assert!(cancel.get());
    assert_eq!(service.accepted_generation(), Some(old_generation));
    let retained = json(&service.hit(&atlas, old_generation, 0).unwrap());
    assert_eq!(retained.get("hit").get("text").text(), "before");
    let stop = Cell::new(false);
    let stopped = service.search_scoped_raw_page_with_progress(&atlas, b"\xff\0\x80",
        AtlasStreamSearchOptions::default(), AtlasSearchScope::all(), 0, true, || false, || stop.get(),
        |response| { let progress = json(response); if !progress.get("hits").array().is_empty() { stop.set(true); } }).unwrap();
    let stopped = json(&stopped); policy(&stopped, b"\xff\0\x80");
    assert_eq!(stopped.get("stop_reason").text(), "user-stopped"); assert!(!stopped.get("search_complete").flag());
    assert_eq!(stopped.get("matches_seen").number(), 1); assert_eq!(stopped.get("payload_bytes_read").number(), 9);
    let generation = stopped.get("query_generation").number();
    let hit = json(&service.hit(&atlas, generation, 0).unwrap());
    assert_eq!(hit.get("hit").get("original_hex").text(), "ff0080");
    assert!(matches!(service.hit(&atlas, old_generation, 0), Err(AtlasStreamSearchError::StaleQuery)));
    service.clear(&atlas).unwrap();
    assert!(matches!(service.hit(&atlas, generation, 0), Err(AtlasStreamSearchError::MissingQuery)));
}

#[test]
fn raw_invalid_admission_and_partial_context_never_replace_or_widen_evidence() {
    let root = fixture(); fs::write(root.join("only.bin"), b"\xff\0\x80 unread trailing context").unwrap();
    let atlas = atlas(&root, 78330); let mut service = RetainedAtlasStreamSearch::new(&atlas).unwrap();
    let report = raw(&mut service, &atlas, b"\xff\0\x80",
        AtlasStreamSearchOptions { max_scan_bytes: 3, ..Default::default() }, AtlasSearchScope::all(), 0);
    assert!(!report.get("search_complete").flag()); assert_eq!(report.get("stop_reason").text(), "byte-limit");
    assert_eq!(report.get("payload_bytes_read").number(), 3);
    let context = report.get("hits").array()[0].get("context");
    assert_eq!(context.get("original_hex").text(), "ff0080"); assert!(!context.get("complete").flag());
    let generation = report.get("query_generation").number();
    let before = (service.source_bytes_read(), service.read_calls());
    let oversized = vec![0xff; 1025];
    for needle in [&[][..], oversized.as_slice()] {
        assert!(matches!(service.search_scoped_raw_page_with_progress(&atlas, needle,
            AtlasStreamSearchOptions::default(), AtlasSearchScope::all(), 0, true, || false, || false,
            |_| panic!("invalid query must not publish")), Err(AtlasStreamSearchError::InvalidLimits)));
    }
    assert!(matches!(service.search_scoped_raw_page_with_progress(&atlas, b"\xff",
        AtlasStreamSearchOptions::default(), AtlasSearchScope::all().with_case_sensitive(false), 0,
        true, || false, || false, |_| panic!("raw case folding is invalid")), Err(AtlasStreamSearchError::InvalidLimits)));
    assert_eq!(service.accepted_generation(), Some(generation));
    let selected = json(&service.hit(&atlas, generation, 0).unwrap()); policy(&selected, b"\xff\0\x80");
    assert_eq!(selected.get("hit").get("context"), context);
    assert_eq!(before, (service.source_bytes_read(), service.read_calls()));
}
