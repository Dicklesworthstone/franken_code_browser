#![forbid(unsafe_code)]

use super::*;
use std::{fs, path::PathBuf, sync::atomic::{AtomicU64, Ordering}};
use super::super::super::atlas_search::AtlasSearchPathKind;

fn fixture(label: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let root = std::env::temp_dir().join(format!("fcb-catalog-regex-{label}-{}-{}-{}",
        std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&root).unwrap(); root
}
fn owner(value: u64) -> ArenaOwnerId { ArenaOwnerId::new(value).unwrap() }
fn drain(session: &mut CatalogRegexSearchSession) {
    for _ in 0..20_000 {
        if !session.more() { return; }
        session.advance_work(session.generation.get(), session.revision, MAX_CATALOG_REGEX_STEPS, &mut || false).unwrap();
        assert!(session.io.bytes <= session.options.max_scan_bytes);
        assert!(session.io.calls <= session.options.max_read_calls);
        assert!(session.transitions <= session.options.max_transitions);
        assert!(session.hits.len() <= session.options.max_matches);
        assert!(session.retained_source_bytes <= MAX_CATALOG_REGEX_RETAINED_SOURCE_BYTES);
        assert!(session.catalog.pages.len() <= super::super::MAX_CATALOG_RETAINED_PAGES);
    }
    panic!("bounded regex query did not terminate");
}
fn utf16(text: &str, little: bool) -> Vec<u8> {
    let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() });
    }
    bytes
}
fn bytes(hit: &Hit) -> &[u8] {
    &hit.source.capture.bytes()[hit.row.original.start().get() as usize..hit.row.original.end().get() as usize]
}

#[test]
fn late_regex_matches_survive_catalog_eviction_and_live_file_replacement() {
    let root = fixture("late-captures");
    for index in 0..20_600 { fs::write(root.join(format!("file-{index:05}.txt")), b"").unwrap(); }
    let mut session = CatalogRegexSearchSession::open(owner(79101), &root, 7, "target[0-9]+",
        CatalogRegexSearchOptions::default(), || false).unwrap();
    let early = session.catalog.pages.back().unwrap().files[0].path.raw().to_path_buf();
    fs::write(root.join(&early), b"target42").unwrap();
    while session.catalog.catalogued_files <= 20_000 {
        assert!(session.more()); session.step(&mut || false).unwrap();
    }
    let late = session.catalog.pages.back().unwrap().files.last().unwrap();
    let late_path = late.path.raw().to_path_buf(); let late_id = late.id;
    fs::write(root.join(&late_path), b"target99").unwrap();
    drain(&mut session);
    assert!(session.complete()); assert_eq!(session.examined, 20_600);
    assert_eq!(session.matches_seen, 2); assert_eq!(session.hits.len(), 2);
    assert_eq!(session.hits[1].source.capture.request().file(), late_id);
    assert!(session.catalog.pages.front().unwrap().id > 1);
    let io = (session.io.bytes, session.io.calls);
    fs::write(root.join(early), b"changed").unwrap();
    fs::write(root.join(late_path), b"also changed").unwrap();
    for index in 0..2 {
        let (reader, response) = session.open_hit_reader(owner(79102 + index as u64), 7,
            session.revision, index, || false).unwrap();
        assert_eq!(reader.capture().bytes(), bytes(&session.hits[index]));
        assert!(response.as_str().contains("\"activation_source\":\"retained-search-capture\""));
        assert!(response.as_str().contains("\"additional_source_bytes_read\":\"0\""));
    }
    assert_eq!((session.io.bytes, session.io.calls), io);
}

#[test]
fn complete_member_anchors_utf16_and_global_occurrence_windows_are_preserved() {
    let root = fixture("encoding-window");
    for (name, original) in [("one.txt", "café café".as_bytes().to_vec()),
        ("two.txt", utf16("café café", true)), ("three.txt", utf16("café café", false))] {
        fs::write(root.join(name), original).unwrap();
    }
    let options = CatalogRegexSearchOptions { max_matches: 2, start_after: 3, ..Default::default() };
    let mut session = CatalogRegexSearchSession::open(owner(79110), &root, 1, "café", options, || false).unwrap();
    drain(&mut session);
    assert!(session.complete()); assert_eq!(session.matches_seen, 6);
    assert_eq!(session.hits.iter().map(|hit| hit.row.occurrence).collect::<Vec<_>>(), [4, 5]);
    for hit in &session.hits {
        assert_eq!(hit.row.text, "café"); assert_eq!(hit.row.witness, hit.row.original);
        let map = CaptureEncodingMap::build_with_base_offset(bytes(hit), hit.source.encoding,
            hit.row.original.start().get(), 0, 0, 0).unwrap();
        assert_eq!(map.decoded_text(), "café");
    }
    let page = session.info(|| false).unwrap();
    assert!(page.as_str().contains("\"match_count_complete\":true"));
    assert!(page.as_str().contains("\"truncated\":true"));
    assert!(page.as_str().contains("\"skipped_matches\":\"3\""));
    // A byte budget cannot turn a prefix into an artificial end-of-input.
    let file = root.join("anchored.txt"); fs::write(&file, b"target tail").unwrap();
    let options = CatalogRegexSearchOptions { max_scan_bytes: 6,
        scope: AtlasSearchScope::all().with_path(AtlasSearchPathKind::File, "anchored.txt").unwrap(),
        ..Default::default() };
    let mut limited = CatalogRegexSearchSession::open(owner(79111), &root, 1, "target$", options, || false).unwrap();
    drain(&mut limited);
    assert!(!limited.complete()); assert_eq!(limited.matches_seen, 0); assert!(limited.hits.is_empty());
    assert!(matches!(limited.stop_reason, Some(Stop::ByteLimit)));
}

#[test]
fn wide_matches_retain_the_full_target_with_a_scalar_aligned_preview() {
    let root = fixture("wide-match");
    let source = format!("{}😀{}", "a".repeat(511), "b".repeat(20_000));
    let original = utf16(&source, true); fs::write(root.join("wide.txt"), &original).unwrap();
    let mut session = CatalogRegexSearchSession::open(owner(79120), &root, 1, ".+",
        CatalogRegexSearchOptions::default(), || false).unwrap();
    drain(&mut session);
    assert!(session.complete()); assert_eq!(session.matches_seen, 1);
    let hit = &session.hits[0];
    assert_eq!(hit.row.original.start().get(), 2);
    assert_eq!(hit.row.original.end().get(), original.len() as u64);
    assert_eq!(hit.row.witness.len().get(), 1022);
    assert_eq!(hit.row.text, "a".repeat(511));
    let report = session.hit(1, session.revision, 0, || false).unwrap();
    assert!(report.as_str().contains("\"witness_complete\":false"));
    let (reader, _) = session.open_hit_reader(owner(79121), 1, session.revision, 0, || false).unwrap();
    assert_eq!(reader.capture().bytes(), original);
}

#[test]
fn incomplete_members_never_contribute_tentative_hits_or_complete_counts() {
    let root = fixture("coverage");
    fs::write(root.join("valid.txt"), b"target42").unwrap();
    fs::write(root.join("malformed.txt"), b"target42\xff").unwrap();
    fs::write(root.join("oversized.txt"), vec![b'x'; MAX_CATALOG_REGEX_FILE_BYTES + 1]).unwrap();
    fs::write(root.join("expanded.txt"), utf16(&"日".repeat(400_000), true)).unwrap();
    let mut session = CatalogRegexSearchSession::open(owner(79130), &root, 1, "target[0-9]+",
        CatalogRegexSearchOptions::default(), || false).unwrap();
    drain(&mut session);
    assert!(!session.complete()); assert_eq!(session.matches_seen, 1); assert_eq!(session.scanned, 1);
    assert_eq!(session.incomplete, 3); assert_eq!(session.unsupported, 1);
    assert_eq!(session.oversized, 1); assert_eq!(session.decoded_limited, 1);
    assert_eq!(session.examined, session.scanned + session.incomplete);
    assert_eq!(bytes(&session.hits[0]), b"target42");
    let report = session.info(|| false).unwrap();
    assert!(report.as_str().contains("\"match_count_complete\":false"));
    assert!(report.as_str().contains("\"decoded_limited_files\":\"1\""));
}

#[test]
fn transition_exhaustion_and_cancellation_preserve_only_accepted_members() {
    let root = fixture("work-cancel"); fs::write(root.join("source.txt"), b"target42 target99").unwrap();
    let options = CatalogRegexSearchOptions { max_transitions: 1, ..Default::default() };
    let mut limited = CatalogRegexSearchSession::open(owner(79140), &root, 1, "target[0-9]+", options, || false).unwrap();
    drain(&mut limited);
    assert!(!limited.complete()); assert_eq!(limited.matches_seen, 0); assert!(limited.hits.is_empty());
    assert_eq!(limited.work_limited, 1); assert!(limited.transitions <= 1);
    let mut session = CatalogRegexSearchSession::open(owner(79141), &root, 1, "target[0-9]+",
        CatalogRegexSearchOptions::default(), || false).unwrap();
    while session.candidate.is_none() { session.step(&mut || false).unwrap(); }
    let before = session.revision;
    let mut polls = 0;
    assert!(session.advance_work(1, before, 1, &mut || { polls += 1; polls == 4 }).unwrap_err().is_canceled());
    assert!(session.canceled); assert!(session.hits.is_empty()); assert_eq!(session.matches_seen, 0);
    let io = (session.io.bytes, session.io.calls);
    session.advance_work(1, before, 1, &mut || false).unwrap();
    assert_eq!((session.io.bytes, session.io.calls), io, "lost-reply retry cannot read again");
    assert!(session.info(|| false).unwrap().as_str().contains("\"state\":\"canceled\""));
}

#[test]
fn explicit_path_scope_excludes_unrelated_oversized_sources_before_admission() {
    let root = fixture("scoped"); fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("src/source.txt"), b"target42").unwrap();
    fs::write(root.join("outside.txt"), vec![b'x'; MAX_CATALOG_REGEX_FILE_BYTES + 1]).unwrap();
    let options = CatalogRegexSearchOptions { scope: AtlasSearchScope::all()
        .with_path(AtlasSearchPathKind::Directory, "src").unwrap(), max_scan_bytes: 8, ..Default::default() };
    let mut session = CatalogRegexSearchSession::open(owner(79150), &root, 1, "target[0-9]+", options, || false).unwrap();
    drain(&mut session);
    assert!(session.complete()); assert_eq!(session.examined, 1); assert_eq!(session.io.bytes, 8);
    assert_eq!(session.oversized, 0); assert_eq!(session.matches_seen, 1);
    assert!(matches!(session.page(2, session.revision, 0, 1, || false), Err(CatalogRegexSearchError::StaleQuery)));
    assert!(matches!(session.page(1, session.revision + 1, 0, 1, || false), Err(CatalogRegexSearchError::StaleRevision)));
}

#[test]
fn nullable_and_unsupported_patterns_have_typed_errors_and_count_only_is_explicit() {
    let root = fixture("pattern"); fs::write(root.join("source.txt"), b"aa aa").unwrap();
    assert!(matches!(CatalogRegexSearchSession::open(owner(79160), &root, 1, "a*",
        CatalogRegexSearchOptions::default(), || false), Err(CatalogRegexSearchError::Regex(RegexError::NullablePattern))));
    assert!(matches!(CatalogRegexSearchSession::open(owner(79161), &root, 1, "(?=aa)aa",
        CatalogRegexSearchOptions::default(), || false), Err(CatalogRegexSearchError::Regex(RegexError::UnsupportedSyntax))));
    let options = CatalogRegexSearchOptions { max_matches: 0, ..Default::default() };
    let mut session = CatalogRegexSearchSession::open(owner(79162), &root, 1, "a|aa", options, || false).unwrap();
    drain(&mut session);
    assert!(session.complete()); assert_eq!(session.matches_seen, 2); assert!(session.hits.is_empty());
    assert_eq!(session.retained_source_bytes, 0);
}

#[test]
fn source_retention_limit_does_not_stop_counting_or_erase_earlier_captures() {
    let root = fixture("retained-cap");
    let mut original = vec![b'x'; MAX_CATALOG_REGEX_FILE_BYTES]; original[..6].copy_from_slice(b"needle");
    let files = MAX_CATALOG_REGEX_RETAINED_SOURCE_BYTES / original.len() + 1;
    for index in 0..files { fs::write(root.join(format!("source-{index}.txt")), &original).unwrap(); }
    let options = CatalogRegexSearchOptions { max_transitions: MAX_CATALOG_REGEX_TRANSITIONS, ..Default::default() };
    let mut session = CatalogRegexSearchSession::open(owner(79170), &root, 1, "needle", options, || false).unwrap();
    drain(&mut session);
    assert!(session.complete()); assert_eq!(session.matches_seen, files as u64);
    assert_eq!(session.retained_source_bytes, MAX_CATALOG_REGEX_RETAINED_SOURCE_BYTES);
    assert_eq!(session.hits.len(), files - 1); assert_eq!(session.source_retention_omitted, 1);
    assert!(session.hits.iter().all(|hit| bytes(hit) == b"needle"));
    let report = session.info(|| false).unwrap();
    assert!(report.as_str().contains("\"match_count_complete\":true"));
    assert!(report.as_str().contains("\"source_retention_omitted_files\":\"1\""));
    assert!(report.as_str().contains("\"truncated\":true"));
}

#[test]
fn a_member_growing_past_its_cap_does_not_masquerade_as_global_byte_exhaustion() {
    let root = fixture("grown-member");
    fs::write(root.join("one.txt"), b"").unwrap(); fs::write(root.join("two.txt"), b"").unwrap();
    let options = CatalogRegexSearchOptions { max_scan_bytes: 8, ..Default::default() };
    let mut session = CatalogRegexSearchSession::open(owner(79180), &root, 1, "target[0-9]+", options, || false).unwrap();
    let page = session.catalog.pages.back().unwrap();
    let first = page.files[0].path.raw().to_path_buf(); let second = page.files[1].path.raw().to_path_buf();
    fs::write(root.join(first), vec![b'x'; MAX_CATALOG_REGEX_FILE_BYTES + 1]).unwrap();
    fs::write(root.join(second), b"target42").unwrap();
    drain(&mut session);
    assert_eq!(session.oversized, 1); assert_eq!(session.scanned, 1);
    assert_eq!(session.matches_seen, 1); assert_eq!(session.io.bytes, 8);
    assert!(session.stop_reason.is_none()); assert!(!session.complete());
}
