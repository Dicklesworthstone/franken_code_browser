#![forbid(unsafe_code)]

use super::*;
use std::{fs, path::PathBuf, sync::atomic::{AtomicU64, Ordering}};
use super::super::super::atlas_search::AtlasSearchPathKind;

pub(super) fn fixture(label: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let path = std::env::temp_dir().join(format!("fcb-catalog-stream-{label}-{}-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&path).unwrap();
    path // Fixtures remain available to the independent qualification runner.
}
pub(super) fn owner(value: u64) -> ArenaOwnerId { ArenaOwnerId::new(value).unwrap() }
pub(super) fn counted() -> CatalogContentSearchOptions {
    CatalogContentSearchOptions { count_all_matches: true, ..CatalogContentSearchOptions::default() }
}
pub(super) fn finish(session: &mut CatalogContentSearchSession) {
    for _ in 0..10_000 {
        if !session.more() { return; }
        let before = session.io;
        let reply = session.advance(session.generation.get(), session.revision, MAX_CATALOG_STREAM_STEPS, || false).unwrap();
        assert!(session.io.bytes_read - before.bytes_read <= (MAX_CATALOG_STREAM_STEPS * 16 * 1024) as u64);
        assert!(session.catalog.pages.len() <= super::super::MAX_CATALOG_RETAINED_PAGES);
        assert!(session.catalog.pages.iter().map(|page| page.files.len()).sum::<usize>()
            <= super::super::MAX_CATALOG_RETAINED_FILES);
        assert!(reply.as_str().contains("\"schema\":\"fcb.catalog-stream/1\""));
        assert!(!reply.as_str().contains("node_ordinal"));
        assert!(!reply.as_str().contains("layout_revision"));
    }
    panic!("catalog content scan did not reach a bounded terminal state");
}
pub(super) fn utf16(text: &str, little: bool) -> Vec<u8> {
    let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() });
    }
    bytes
}

#[test]
fn raw_search_context_transfers_original_bytes_without_rereading_changed_source() {
    let root = fixture("raw-context-keep");
    let path = root.join("binary.rs");
    let bytes = b"\xef\xbb\xbf\0\xff\x80\xd8\0";
    fs::write(&path, bytes).unwrap();
    let mut session = CatalogContentSearchSession::open_raw(owner(78301), &root, 7, b"\xff\x80",
        CatalogContentSearchOptions { mode: CatalogContentSearchMode::RawBytes, ..counted() }, || false).unwrap();
    finish(&mut session);
    let revision = session.revision; let before = session.io;
    fs::write(&path, b"unrelated replacement").unwrap();
    assert!(session.retained_byte_excerpt(8, revision, 0, || false).is_err());
    assert!(session.retained_byte_excerpt(7, revision - 1, 0, || false).is_err());
    assert!(session.retained_excerpt(7, revision, 0, || false).is_err());
    let excerpt = session.retained_byte_excerpt(7, revision, 0, || false).unwrap();
    assert_eq!(excerpt.encoding(), fcb::search::DetectedEncoding::Unsupported);
    assert_eq!(excerpt.extent().bytes(), bytes);
    assert_eq!(excerpt.selection(), excerpt.extent().range());
    let mut desk = crate::host::desk::DeskSession::new(owner(78302), crate::host::desk::DeskLimits::default()).unwrap();
    let kept = desk.import_search_byte_excerpt(0, 1, &excerpt, || false).unwrap();
    drop(excerpt);
    assert_eq!(session.io, before);
    drop(session);
    let saved = desk.observed_passage(1, kept.passage, || false).unwrap();
    assert!(saved.as_str().contains("\"original_hex\":\"efbbbf00ff80d800\""));
    assert!(saved.as_str().contains("\"encoding\":\"unselected\""));
    assert!(saved.as_str().contains("\"additional_source_bytes_read\":\"0\""));
}

#[test]
fn paused_revision_serves_exact_finalized_hits_and_resumes_the_unfinished_file() {
    for (ordinal, mode) in [CatalogContentSearchMode::Text, CatalogContentSearchMode::Occurrences,
        CatalogContentSearchMode::Expression].into_iter().enumerate() {
        let root = fixture("pause-resume");
        fs::write(root.join("one.rs"), b"").unwrap();
        fs::write(root.join("two.rs"), b"").unwrap();
        let options = CatalogContentSearchOptions { mode, ..counted() };
        let query = if mode == CatalogContentSearchMode::Expression { "needle required" } else { "needle" };
        let mut session = CatalogContentSearchSession::open(owner(78120 + ordinal as u64), &root,
            7, query, options, || false).unwrap();
        let initial = session.info(|| false).unwrap();
        assert!(initial.as_str().contains("\"retained_selection_available\":false"));
        // Use the discovered order rather than assuming filesystem ordering.
        let files = &session.catalog.pages.back().unwrap().files;
        assert_eq!(files.len(), 2);
        let early = root.join(files[0].path.raw().to_path_buf());
        let late = root.join(files[1].path.raw().to_path_buf());
        fs::write(&early, b"needle required").unwrap();
        let mut large = vec![b' '; 128 * 1024]; large.extend_from_slice(b"needle required");
        fs::write(&late, &large).unwrap();
        for _ in 0..100 {
            session.advance(7, session.revision, 1, || false).unwrap();
            if session.hits.len() == 1 && session.active.as_ref().is_some_and(|active|
                active.search.stats().bytes_read > 0 && active.search.state() == StreamReadState::Pending) {
                break;
            }
        }
        assert_eq!(session.hits.len(), 1);
        assert!(session.active.is_some(), "pause must retain the unfinished file");
        assert!(session.more()); assert!(!session.complete());
        let revision = session.revision;
        let io = session.io;
        let source = session.hits[0].file.request;
        fs::write(&early, b"the live file changed after its finalized observation").unwrap();
        let page = session.page(7, revision, 0, 32, || false).unwrap();
        assert!(page.as_str().contains("\"terminal\":false"));
        assert!(page.as_str().contains("\"selection_available\":false"), "preserve the legacy flag");
        assert!(page.as_str().contains("\"retained_selection_available\":true"));
        assert!(page.as_str().contains("\"search_complete\":false"));
        let hit = session.hit(7, revision, 0, || false).unwrap();
        assert!(hit.as_str().contains("\"original_hex\":\"6e6565646c65\""));
        assert!(hit.as_str().contains("\"additional_source_bytes_read\":\"0\""));
        {
            let excerpt = session.retained_excerpt(7, revision, 0, || false).unwrap();
            assert_eq!(excerpt.selection().start().get(), 0);
        }
        assert_eq!(session.io, io, "paging/selection must not consume or reread the paused input");
        assert_eq!(session.revision, revision);
        assert!(session.active.is_some());
        finish(&mut session);
        assert!(session.complete());
        assert_eq!(session.matches_seen, 2);
        assert_eq!(session.io.bytes_read, b"needle required".len() as u64 + large.len() as u64);
        assert_eq!(session.hits[0].file.request, source, "resume must not reassign accepted source identity");
        assert!(matches!(session.hit(7, revision, 0, || false), Err(CatalogContentSearchError::StaleRevision)));
    }
}

#[test]
fn discovers_a_match_after_twenty_thousand_files_without_retaining_the_visited_catalog() {
    let root = fixture("beyond-atlas-limit");
    for index in 0..20_600 { fs::write(root.join(format!("file-{index:05}.rs")), b"").unwrap(); }
    let mut options = counted(); options.limits.max_matches = 4;
    let mut session = CatalogContentSearchSession::open(owner(78101), &root, 1, "needle", options, || false).unwrap();
    let early_path = session.catalog.pages.back().unwrap().files[0].path.raw().to_path_buf();
    fs::write(root.join(&early_path), b"needle").unwrap();
    // The traversal itself selects the late source, avoiding an assumption
    // that a native directory iterator has lexical/insertion order.
    while session.catalog.catalogued_files <= 20_000 {
        assert!(session.more()); session.step(&mut || false).unwrap();
        assert!(session.catalog.pages.len() <= 4);
    }
    let late = session.catalog.pages.back().unwrap().files.last().unwrap();
    assert!(late.id.get() > 20_000);
    let late_id = late.id;
    let late_path = late.path.raw().to_path_buf();
    fs::write(root.join(&late_path), b"needle").unwrap();
    finish(&mut session);
    assert!(session.complete());
    assert_eq!(session.examined, 20_600);
    assert_eq!(session.matches_seen, 2);
    assert_eq!(session.hits.len(), 2);
    assert_eq!(session.hits[1].file.request.file(), late_id);
    assert!(session.catalog.pages.front().unwrap().id > 1, "the early hit's discovery page was evicted");
    assert_eq!(session.witnesses, b"needleneedle");
    assert_eq!(session.contexts, b"needleneedle");
    let before = session.io;
    fs::write(root.join(early_path), b"replaced early source").unwrap();
    fs::write(root.join(late_path), b"replaced late source").unwrap();
    for position in 0..2 {
        let witness = session.hit(1, session.revision, position, || false).unwrap();
        assert!(witness.as_str().contains("\"original_hex\":\"6e6565646c65\""));
        assert!(witness.as_str().contains("\"capture_kind\":\"literal-witnesses-with-context\""));
        assert!(witness.as_str().contains("\"context\":{\"state\":\"retained\""));
        assert!(witness.as_str().contains("\"text_original_range\":{\"start\":\"0\",\"end\":\"6\"}"));
        assert!(witness.as_str().contains("\"additional_source_bytes_read\":\"0\""));
    }
    assert_eq!(session.io, before);
}

#[test]
fn text_occurrences_and_expressions_keep_encoding_scope_and_original_witnesses() {
    let root = fixture("modes");
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join(".gitignore"), b"ignored.rs\n").unwrap();
    fs::write(root.join("src/good.rs"), utf16("needle required needle", true)).unwrap();
    fs::write(root.join("src/bad.rs"), b"needle required forbidden").unwrap();
    fs::write(root.join("src/other.txt"), b"needle required").unwrap();
    fs::write(root.join("src/ignored.rs"), b"needle required").unwrap();
    fs::write(root.join("src/malformed.rs"), b"needle required\xff").unwrap();
    let scope = AtlasSearchScope::from_csv(Some("rs"), None).unwrap()
        .with_path(AtlasSearchPathKind::Directory, "src").unwrap();
    let options = CatalogContentSearchOptions { mode: CatalogContentSearchMode::Expression,
        scope, ..counted() };
    let mut expression = CatalogContentSearchSession::open(owner(78102), &root, 1,
        "needle required -forbidden lang:rust", options, || false).unwrap();
    finish(&mut expression);
    assert_eq!(expression.matches_seen, 2);
    assert_eq!(expression.hits.len(), 2);
    assert_eq!(expression.unsupported, 1);
    assert!(!expression.complete());
    assert!(expression.catalog.aggregate.excluded > 0);
    assert!(expression.hits.iter().all(|hit| hit.path.as_str().unwrap() == "src/good.rs"));
    assert_eq!(expression.hits[0].file.encoding, Some(DetectedEncoding::Utf16Le));
    let witness = expression.hit(1, expression.revision, 0, || false).unwrap();
    assert!(witness.as_str().contains("\"original_hex\":\"6e006500650064006c006500\""));

    let scalar_root = fixture("lowercase");
    fs::write(scalar_root.join("text.txt"), utf16("\u{212a} K k", false)).unwrap();
    let mut options = counted(); options.scope = AtlasSearchScope::all().with_case_sensitive(false);
    let mut lowercase = CatalogContentSearchSession::open(owner(78103), &scalar_root, 1, "k", options, || false).unwrap();
    finish(&mut lowercase);
    assert!(lowercase.complete()); assert_eq!(lowercase.matches_seen, 3);
    assert_eq!(lowercase.matched_text, "\u{212a}Kk");
    assert_eq!(lowercase.witnesses, [0x21, 0x2a, 0, b'K', 0, b'k']);

    let token_root = fixture("tokens");
    fs::write(token_root.join("tokens.rs"), b"foo foobar foo_ Foo foo").unwrap();
    let options = CatalogContentSearchOptions { mode: CatalogContentSearchMode::Occurrences, ..counted() };
    let mut tokens = CatalogContentSearchSession::open(owner(78104), &token_root, 1, "foo", options, || false).unwrap();
    finish(&mut tokens);
    assert!(tokens.complete()); assert_eq!(tokens.matches_seen, 2);
    assert_eq!(tokens.hits[0].range.start().get(), 0);
    assert_eq!(tokens.hits[1].range.start().get(), 20);
}

#[test]
fn explicit_bomless_utf16_keeps_cross_chunk_expression_evidence_and_partial_coverage() {
    let phrase = "😀 Cafe\u{301}";
    for (little, encoding, detected, name) in [
        (true, Encoding::Utf16Le, DetectedEncoding::Utf16Le, "utf16le"),
        (false, Encoding::Utf16Be, DetectedEncoding::Utf16Be, "utf16be"),
    ] {
        let root = fixture("explicit-expression");
        // The supplementary scalar straddles the 16 KiB source-read boundary.
        // The required term arrives much later, so its first witness is tentative.
        let content = format!("{}{phrase}{}required", " ".repeat(8191), " ".repeat(65_536));
        let bytes = utf16(&content, little)[2..].to_vec();
        fs::write(root.join("source.rs"), &bytes).unwrap();
        let query = format!("\"{phrase}\" required");
        let mut options = CatalogContentSearchOptions { mode: CatalogContentSearchMode::Expression, ..counted() };
        let mut session = CatalogContentSearchSession::open_text_with_encoding(owner(78310), &root, 7,
            &query, options.clone(), CatalogDiscoveryPolicy::RepositoryRules, encoding, || false).unwrap();
        let requested = format!("\"requested_encoding\":\"{name}\"");
        for _ in 0..16 {
            if session.io.bytes_read > 0 { break; }
            let progress = session.advance(7, session.revision, 1, || false).unwrap();
            assert!(progress.as_str().contains(&requested));
        }
        assert_eq!(session.io.bytes_read, 16 * 1024);
        assert!(session.more());
        assert!(session.hits.is_empty());
        let io = session.io;
        let revision = session.revision;
        let page = session.page(7, revision, 0, 32, || false).unwrap();
        assert!(page.as_str().contains(&requested));
        assert_eq!(session.io, io, "paused receipt reads must not complete the expression");
        finish(&mut session);
        assert!(session.complete());
        assert_eq!(session.matches_seen, 1);
        assert_eq!(session.hits[0].range.start().get(), 16_382);
        assert_eq!(session.hits[0].range.end().get(), 16_398);
        assert_eq!(session.hits[0].file.encoding, Some(detected));
        assert_eq!(session.witnesses, utf16(phrase, little)[2..]);
        assert_eq!(session.matched_text, phrase);
        assert_eq!(session.io.bytes_read, bytes.len() as u64);
        let hit = session.hit(7, session.revision, 0, || false).unwrap();
        assert!(hit.as_str().contains(&requested));
        let excerpt = session.retained_excerpt(7, session.revision, 0, || false).unwrap();
        assert_eq!(excerpt.encoding(), detected);
        drop(excerpt);

        // A valid early match cannot qualify an unread later predicate.
        options.limits.max_scan_bytes = 32 * 1024;
        let mut limited = CatalogContentSearchSession::open_text_with_encoding(owner(78311), &root, 8,
            &query, options, CatalogDiscoveryPolicy::RepositoryRules, encoding, || false).unwrap();
        finish(&mut limited);
        assert!(!limited.complete());
        assert_eq!(limited.matches_seen, 0);
        assert!(limited.hits.is_empty());
        assert_eq!(limited.io.bytes_read, 32 * 1024);
        let report = limited.info(|| false).unwrap();
        assert!(report.as_str().contains(&requested));
        assert!(report.as_str().contains("\"search_complete\":false"));
    }
}

#[test]
fn later_windows_skip_occurrences_without_retaining_their_paths_or_witnesses() {
    let root = fixture("later-window");
    fs::write(root.join("many.txt"), b"banana banana banana").unwrap();
    let mut options = counted(); options.start_after = 3; options.limits.max_matches = 2;
    let mut session = CatalogContentSearchSession::open(owner(78105), &root, 7, "ana", options, || false).unwrap();
    finish(&mut session);
    assert!(session.complete()); assert_eq!(session.matches_seen, 6);
    assert_eq!(session.hits.iter().map(|hit| hit.occurrence).collect::<Vec<_>>(), [4, 5]);
    assert_eq!(session.hits.iter().map(|hit| hit.range.start().get()).collect::<Vec<_>>(), [10, 15]);
    assert_eq!(session.witnesses, b"ana");
    let reply = session.info(|| false).unwrap();
    assert!(reply.as_str().contains("\"retained_witness_bytes\":\"3\""));
    assert!(reply.as_str().contains("\"skipped_matches\":\"3\""));
    assert!(reply.as_str().contains("\"page_has_more_matches\":true"));
    assert!(reply.as_str().contains("\"match_count_complete\":true"));
}

#[test]
fn a_full_retained_page_still_detects_an_additional_match_in_the_next_file() {
    let root = fixture("exact-row-cap");
    fs::write(root.join("a.txt"), b"needle").unwrap();
    fs::write(root.join("b.txt"), b"needle").unwrap();
    let mut options = CatalogContentSearchOptions::default(); options.limits.max_matches = 1;
    let mut session = CatalogContentSearchSession::open(owner(78106), &root, 1, "needle", options, || false).unwrap();
    finish(&mut session);
    assert_eq!(session.examined, 2);
    assert_eq!(session.hits.len(), 1); assert_eq!(session.matches_seen, 2);
    assert_eq!(session.stop_reason.unwrap().code(), "match-limit");
    assert!(!session.complete());
}

#[test]
fn stop_keeps_proved_active_matches_and_does_not_promote_an_unfinished_expression() {
    for expression in [false, true] {
        let root = fixture("stop");
        fs::write(root.join("large.rs"), b"needle required ".repeat(16_384)).unwrap();
        let mut options = counted();
        if expression { options.mode = CatalogContentSearchMode::Expression; }
        let mut session = CatalogContentSearchSession::open(owner(78107 + u64::from(expression)), &root, 1,
            if expression { "needle required" } else { "needle" }, options, || false).unwrap();
        while session.active.is_none() { session.step(&mut || false).unwrap(); }
        session.step(&mut || false).unwrap();
        assert!(session.io.bytes_read > 0);
        assert!(session.hits.is_empty());
        let reply = session.stop(1, || false).unwrap();
        assert!(session.active.is_none()); assert!(!session.more());
        assert!(reply.as_str().contains("\"stop_reason\":\"user-stopped\""));
        assert_eq!(session.hits.is_empty(), expression);
        assert!(reply.as_str().contains("\"files_unexamined\":\"0\""));
        assert_eq!(session.examined, 1); assert_eq!(session.incomplete, 1);
        if !expression {
            assert!(session.matches_seen > 0);
            assert!(session.hits.iter().all(|hit| hit.file.state == StreamReadState::UserStopped && !hit.file.complete));
        }
        assert!(!session.complete());
    }
    let root = fixture("stop-candidate");
    fs::write(root.join("unopened.rs"), b"needle").unwrap();
    let mut session = CatalogContentSearchSession::open(owner(78109), &root, 1, "needle", counted(), || false).unwrap();
    session.step(&mut || false).unwrap();
    assert!(session.candidate.is_some());
    let reply = session.stop(1, || false).unwrap();
    assert!(session.candidate.is_none()); assert_eq!(session.io.bytes_read, 0);
    assert!(reply.as_str().contains("\"files_unexamined\":\"1\""));
}

#[test]
fn cancellation_before_work_can_retry_but_a_canceled_reader_cannot_publish() {
    let root = fixture("cancel");
    fs::write(root.join("large.txt"), b"needle ".repeat(10_000)).unwrap();
    let mut session = CatalogContentSearchSession::open(owner(78110), &root, 1, "needle", counted(), || false).unwrap();
    assert!(matches!(session.advance(1, 1, 1, || true), Err(CatalogContentSearchError::Canceled)));
    assert_eq!(session.revision, 1); assert_eq!(session.io.bytes_read, 0);
    while session.active.is_none() { session.step(&mut || false).unwrap(); }
    let mut polls = 0;
    assert!(matches!(session.advance(1, 1, 1, || { polls += 1; polls >= 3 }), Err(CatalogContentSearchError::Canceled)));
    assert!(session.canceled);
    assert!(matches!(session.info(|| false), Err(CatalogContentSearchError::Canceled)));
    assert!(session.hits.is_empty());
}

#[test]
fn source_admission_denial_retains_the_unread_candidate_and_output_retry_is_idempotent() {
    let root = fixture("admission");
    fs::write(root.join("only.txt"), b"needle").unwrap();
    let mut session = CatalogContentSearchSession::open(owner(78111), &root, 1, "needle", counted(), || false).unwrap();
    session.step(&mut || false).unwrap();
    assert!(session.candidate.is_some());
    let id = session.catalog.next_id().unwrap();
    let remaining = crate::MANAGED_BYTES - session.catalog.budget.accounting().reserved().get();
    let pressure = session.catalog.budget.try_reserve_managed(session.owner(), id, ByteLength::new(remaining)).unwrap();
    assert!(session.step(&mut || false).is_err());
    assert!(session.candidate.is_some()); assert_eq!(session.next_entry, 1); assert_eq!(session.examined, 0);
    drop(pressure);
    finish(&mut session);
    assert!(session.complete()); assert_eq!(session.matches_seen, 1);

    let second_root = fixture("lost-output");
    for index in 0..600 { fs::write(second_root.join(format!("excluded-{index}.txt")), b"needle").unwrap(); }
    let options = CatalogContentSearchOptions { scope: AtlasSearchScope::from_csv(Some("rs"), None).unwrap(), ..counted() };
    let mut session = CatalogContentSearchSession::open(owner(78112), &second_root, 1, "needle", options, || false).unwrap();
    let id = session.catalog.next_id().unwrap();
    let remaining = crate::MANAGED_BYTES - session.catalog.budget.accounting().reserved().get();
    let pressure = session.catalog.budget.try_reserve_managed(session.owner(), id, ByteLength::new(remaining)).unwrap();
    assert!(session.advance(1, 1, 16, || false).is_err());
    assert_eq!(session.revision, 2); assert_eq!(session.excluded, 16);
    drop(pressure);
    let replay = session.advance(1, 1, 16, || false).unwrap();
    assert_eq!(session.excluded, 16); assert_eq!(session.io.bytes_read, 0);
    assert!(replay.as_str().contains("\"revision\":\"2\""));
    finish(&mut session); assert!(session.complete()); assert_eq!(session.excluded, 600);
}

#[test]
fn a_byte_budget_never_qualifies_an_incomplete_expression_and_exclusions_spend_no_payload() {
    let root = fixture("byte-cap");
    fs::write(root.join("large.rs"), b"needle required more source").unwrap();
    let mut options = counted(); options.mode = CatalogContentSearchMode::Expression; options.limits.max_scan_bytes = 6;
    let mut session = CatalogContentSearchSession::open(owner(78113), &root, 1, "needle required", options, || false).unwrap();
    finish(&mut session);
    assert_eq!(session.io.bytes_read, 6); assert_eq!(session.matches_seen, 0); assert!(session.hits.is_empty());
    assert!(!session.complete()); assert_eq!(session.stop_reason.unwrap().code(), "byte-limit");

    let second_root = fixture("excluded-after-cap");
    for index in 0..600 { fs::write(second_root.join(format!("file-{index}.txt")), b"do not read").unwrap(); }
    let mut session = CatalogContentSearchSession::open(owner(78114), &second_root, 1, "needle", counted(), || false).unwrap();
    // Name the exact first discovered file as the only admitted path. Its source
    // exhausts the budget, but later excluded metadata must finish the walk.
    let first = session.catalog.pages.back().unwrap().files[0].path.as_str().unwrap().to_string();
    fs::write(second_root.join(&first), b"needle").unwrap();
    session.options.scope = AtlasSearchScope::all().with_path(AtlasSearchPathKind::File, &first).unwrap();
    session.options.limits.max_scan_bytes = 6;
    finish(&mut session);
    assert!(session.complete()); assert_eq!(session.matches_seen, 1);
    assert_eq!(session.io.bytes_read, 6); assert_eq!(session.excluded, 599);
}


#[test]
fn lowercase_identifier_discovery_retains_case_variants_in_later_windows() {
    for little in [true, false] {
        let root = fixture("lowercase-occurrences");
        fs::write(root.join("tokens.rs"), utf16("K k K Ko _k k_ 1K // K", little)).unwrap();
        let mut options = counted();
        options.mode = CatalogContentSearchMode::Occurrences;
        options.scope = AtlasSearchScope::all().with_case_sensitive(false);
        options.start_after = 1;
        options.limits.max_matches = 2;
        let mut session = CatalogContentSearchSession::open(owner(if little { 78130 } else { 78131 }),
            &root, 9, "k", options, || false).unwrap();
        finish(&mut session);
        assert!(session.complete());
        assert_eq!(session.matches_seen, 4);
        assert_eq!(session.hits.len(), 2);
        assert_eq!(session.matched_text, "kK");
        assert_eq!(session.hits.iter().map(|hit| hit.occurrence).collect::<Vec<_>>(), [2, 3]);
        let mut expected = utf16("kK", little);
        expected.drain(..2);
        assert_eq!(session.witnesses, expected);
        let before = session.io;
        fs::write(root.join("tokens.rs"), b"replaced").unwrap();
        for position in 0..2 {
            let reply = session.hit(9, session.revision, position, || false).unwrap();
            assert!(reply.as_str().contains("\"mode\":\"whole-token-occurrences\""));
            assert!(reply.as_str().contains("\"case_sensitive\":false"));
            assert!(reply.as_str().contains("\"additional_source_bytes_read\":\"0\""));
        }
        assert_eq!(session.io, before);
    }
}

#[test]
fn focused_discovery_ignores_unrelated_siblings_and_applies_ancestor_rules() {
    let root = fixture("direct-search");
    fs::create_dir_all(root.join("src/nested")).unwrap();
    fs::create_dir(root.join("src-other")).unwrap();
    fs::write(root.join(".gitignore"), b"src/nested/secret.rs\n").unwrap();
    fs::write(root.join("src-other/.gitignore"), vec![0xff; 128]).unwrap();
    fs::write(root.join("src-other/also.rs"), b"needle").unwrap();
    fs::write(root.join("src/nested/file.rs"), b"needle").unwrap();
    fs::write(root.join("src/nested/secret.rs"), b"needle").unwrap();

    for (i, (kind, path, policy, expected)) in [
        (AtlasSearchPathKind::Directory, "src/nested", CatalogDiscoveryPolicy::RepositoryRules, 1),
        (AtlasSearchPathKind::File, "src/nested/file.rs", CatalogDiscoveryPolicy::RepositoryRules, 1),
        (AtlasSearchPathKind::File, "src/nested/secret.rs", CatalogDiscoveryPolicy::RepositoryRules, 0),
        (AtlasSearchPathKind::Directory, "src/nested", CatalogDiscoveryPolicy::IncludeExcluded, 2),
        (AtlasSearchPathKind::File, "src/nested/secret.rs", CatalogDiscoveryPolicy::IncludeExcluded, 1),
    ].into_iter().enumerate() {
        let scope = AtlasSearchScope::all().with_path(kind, path).unwrap();
        let mut session = CatalogContentSearchSession::open_with_policy(owner(78200 + i as u64), &root,
            1, "needle", CatalogContentSearchOptions { scope, ..counted() }, policy, || false).unwrap();
        finish(&mut session);
        assert!(session.complete());
        assert_eq!(session.catalog.catalogued_files, expected);
        assert_eq!(session.matches_seen, expected);
        assert_eq!(session.io.bytes_read, 6 * expected);
        let receipt = session.info(|| false).unwrap();
        assert!(receipt.as_str().contains(&format!("\"discovery_scope\":\"{}\"", kind.name())));
    }
    let scope = AtlasSearchScope::all().with_path(AtlasSearchPathKind::File, "missing.rs").unwrap();
    assert!(CatalogContentSearchSession::open(owner(78206), &root, 1, "needle",
        CatalogContentSearchOptions { scope, ..counted() }, || false).is_err());
}


fn raw_policy(response: &HostResponse, needle: &[u8]) {
    let hex: String = needle.iter().map(|byte| format!("{byte:02x}")).collect();
    for expected in ["\"mode\":\"exact-raw-bytes\"".to_owned(), "\"needle\":null".to_owned(),
        format!("\"needle_hex\":\"{hex}\""), format!("\"needle_bytes\":\"{}\"", needle.len()),
        "\"case_sensitive\":true".to_owned()] {
        assert!(response.as_str().contains(&expected), "missing {expected}");
    }
}

#[test]
fn raw_catalog_oracle_preserves_binary_boms_partial_units_and_cross_chunk_hits() {
    let root = fixture("raw-oracle");
    let mut split = vec![b'x'; 16 * 1024 + 2];
    split[16 * 1024 - 1..16 * 1024 + 2].copy_from_slice(b"\xff\0\x80");
    let corpus: Vec<(&str, Vec<u8>)> = vec![("a.bin", b"\0\0\0\xff\0\x80".to_vec()),
        ("b.txt", "\u{feff}aé𝄞".as_bytes().to_vec()), ("c.txt", b"\xff\xfe\x34\xd8\x1e\xdd".to_vec()),
        ("d.txt", b"\xfe\xff".to_vec()), ("e.bin", split), ("f.txt", b"\xff\xfea".to_vec())];
    for (path, bytes) in &corpus { fs::write(root.join(path), bytes).unwrap(); }
    let needles: &[&[u8]] = &[b"\0\0", b"\xff\0\x80", b"\xa9", b"\xf0\x9d", b"\xff\xfe", b"\xd8\x1e", b"\xfe\xff", b"\xef\xbb", b"absent"];
    for (number, &needle) in needles.iter().enumerate() {
        let mut borrowed = needle.to_vec();
        let mut session = CatalogContentSearchSession::open_raw(owner(78200 + number as u64), &root, 7,
            &borrowed, counted(), || false).unwrap();
        borrowed.fill(b'z');
        raw_policy(&session.info(|| false).unwrap(), needle);
        finish(&mut session);
        assert!(session.complete()); assert_eq!(session.unsupported, 0);
        assert_eq!(session.needle.raw_value(), Some(needle));
        assert!(session.matched_text.is_empty());
        let mut expected: Vec<_> = corpus.iter().flat_map(|(path, bytes)| bytes.windows(needle.len()).enumerate()
            .filter(move |(_, window)| *window == needle)
            .map(move |(offset, _)| ((*path).to_owned(), offset as u64))).collect();
        expected.sort();
        let mut actual: Vec<_> = session.hits.iter().map(|hit|
            (hit.path.as_str().unwrap().to_owned(), hit.range.start().get())).collect();
        actual.sort(); assert_eq!(actual, expected);
        assert_eq!(session.matches_seen, expected.len() as u64);
        for position in 0..session.hits.len() {
            let hit = &session.hits[position];
            assert!(hit.file.raw_bytes); assert_eq!(hit.file.encoding, None);
            assert_eq!(hit.range.len().get(), needle.len() as u64);
            assert_eq!(&session.witnesses[hit.witness_start..hit.witness_start + hit.witness_len], needle);
            let source = &corpus.iter().find(|(path, _)| *path == hit.path.as_str().unwrap()).unwrap().1;
            let (start, end) = hit.context_original.as_usize_bounds().unwrap();
            assert_eq!(&session.contexts[hit.context_start..hit.context_start + hit.context_len], &source[start..end]);
            let response = session.hit(7, session.revision, position, || false).unwrap();
            raw_policy(&response, needle);
            assert!(response.as_str().contains("\"encoding\":\"raw-bytes\""));
            assert!(response.as_str().contains("\"text\":null"));
            assert!(response.as_str().contains("\"text_unavailable_reason\":\"encoding-unavailable\""));
            assert!(response.as_str().contains("\"additional_source_bytes_read\":\"0\""));
            assert!(session.retained_excerpt(7, session.revision, position, || false).is_err(),
                "raw evidence must not become a decoded Desk excerpt without decoder proof");
        }
    }
    let mut text = CatalogContentSearchSession::open(owner(78209), &root, 1, "a", counted(), || false).unwrap();
    finish(&mut text);
    assert!(text.unsupported > 0); assert!(!text.complete(), "raw success must not weaken decoded coverage");
}

#[test]
fn raw_catalog_windows_scopes_limits_and_old_witnesses_remain_exact() {
    let root = fixture("raw-windows");
    fs::create_dir(root.join("src")).unwrap(); fs::create_dir(root.join("src-other")).unwrap();
    fs::write(root.join("src/a.bin"), b"\0\0\0\0\0\0").unwrap();
    fs::write(root.join("src-other/a.bin"), b"\0\0\0").unwrap();
    let scope = AtlasSearchScope::all().with_path(AtlasSearchPathKind::Directory, "src").unwrap();
    let mut options = CatalogContentSearchOptions { scope, start_after: 2, ..counted() };
    options.limits.max_matches = 2;
    let mut session = CatalogContentSearchSession::open_raw(owner(78210), &root, 9, b"\0\0",
        options.clone(), || false).unwrap();
    finish(&mut session);
    assert!(session.complete()); assert_eq!(session.matches_seen, 5);
    assert_eq!(session.hits.len(), 2);
    assert_eq!(session.hits.iter().map(|hit| (hit.occurrence, hit.range.start().get())).collect::<Vec<_>>(), [(3, 2), (4, 3)]);
    assert!(session.hits.iter().all(|hit| hit.path.as_str().unwrap() == "src/a.bin"));
    let io = session.io; let revision = session.revision;
    fs::write(root.join("src/a.bin"), b"current bytes no longer match").unwrap();
    let witness = session.hit(9, revision, 1, || false).unwrap();
    assert!(witness.as_str().contains("\"original_hex\":\"0000\"")); raw_policy(&witness, b"\0\0");
    assert_eq!(session.io, io);
    let mut far_options = options.clone(); far_options.start_after = (1u64 << 53) + 11;
    let mut far = CatalogContentSearchSession::open_raw(owner(78211), &root, 10, b"\0\0", far_options, || false).unwrap();
    finish(&mut far); assert!(far.hits.is_empty());
    assert!(far.info(|| false).unwrap().as_str().contains("\"page_start_after\":\"9007199254741003\""));

    let oversized = vec![0xff; MAX_ATLAS_STREAM_SEARCH_NEEDLE_BYTES + 1];
    for needle in [&[][..], oversized.as_slice()] {
        assert!(matches!(CatalogContentSearchSession::open_raw(owner(78212), &root, 1, needle, counted(), || false),
            Err(CatalogContentSearchError::InvalidLimits)));
    }
    let mut invalid = counted(); invalid.scope = invalid.scope.with_case_sensitive(false);
    assert!(matches!(CatalogContentSearchSession::open_raw(owner(78212), &root, 1, b"\0", invalid, || false),
        Err(CatalogContentSearchError::InvalidLimits)));
    let mut invalid = counted(); invalid.mode = CatalogContentSearchMode::RawBytes;
    assert!(matches!(CatalogContentSearchSession::open(owner(78212), &root, 1, "00", invalid, || false),
        Err(CatalogContentSearchError::InvalidLimits)));

    fs::write(root.join("partial.bin"), b"\xff\0\x80 more context").unwrap();
    let mut limited = counted(); limited.scope = AtlasSearchScope::all().with_path(AtlasSearchPathKind::File, "partial.bin").unwrap();
    limited.limits.max_scan_bytes = 3;
    let mut limited = CatalogContentSearchSession::open_raw(owner(78213), &root, 1, b"\xff\0\x80", limited, || false).unwrap();
    finish(&mut limited);
    assert!(!limited.complete()); assert_eq!(limited.io.bytes_read, 3);
    assert_eq!(limited.matches_seen, 1); assert_eq!(limited.stop_reason.unwrap().code(), "byte-limit");
    assert_eq!(limited.contexts, b"\xff\0\x80");
    assert!(limited.hits[0].context_original.end() < limited.hits[0].context_requested.end());
}

#[test]
fn raw_catalog_pause_recovery_and_cancellation_preserve_frozen_policy() {
    let root = fixture("raw-pause"); fs::write(root.join("one.bin"), b"").unwrap(); fs::write(root.join("two.bin"), b"").unwrap();
    let mut session = CatalogContentSearchSession::open_raw(owner(78220), &root, 7, b"\xff\0\x80", counted(), || false).unwrap();
    let files = &session.catalog.pages.back().unwrap().files;
    let early = root.join(files[0].path.raw().to_path_buf()); let late = root.join(files[1].path.raw().to_path_buf());
    fs::write(&early, b"\xff\0\x80").unwrap();
    let mut large = vec![b'x'; 128 * 1024]; large.extend_from_slice(b"\xff\0\x80"); fs::write(&late, &large).unwrap();
    for _ in 0..100 {
        session.advance(7, session.revision, 1, || false).unwrap();
        if session.hits.len() == 1 && session.active.as_ref().is_some_and(|active| active.search.stats().bytes_read > 0) { break; }
    }
    assert_eq!(session.hits.len(), 1); assert!(session.active.is_some()); assert!(session.more());
    let revision = session.revision; let io = session.io;
    fs::write(&early, b"changed source").unwrap();
    let paused = session.hit(7, revision, 0, || false).unwrap(); raw_policy(&paused, b"\xff\0\x80");
    assert!(paused.as_str().contains("\"original_hex\":\"ff0080\"")); assert_eq!(session.io, io);
    assert!(matches!(session.advance(7, revision, 1, || true), Err(CatalogContentSearchError::Canceled)));
    assert_eq!(session.revision, revision); assert_eq!(session.io, io);
    let source = session.hits[0].file.request;
    finish(&mut session);
    assert!(session.complete()); assert_eq!(session.matches_seen, 2); assert_eq!(session.hits[0].file.request, source);
    assert_eq!(session.io.bytes_read, 3 + large.len() as u64);
    assert!(matches!(session.hit(7, revision, 0, || false), Err(CatalogContentSearchError::StaleRevision)));

    let root = fixture("raw-lost-output");
    for index in 0..600 { fs::write(root.join(format!("excluded-{index}.txt")), b"\xff\0\x80").unwrap(); }
    let options = CatalogContentSearchOptions { scope: AtlasSearchScope::from_csv(Some("rs"), None).unwrap(), ..counted() };
    let mut replay = CatalogContentSearchSession::open_raw(owner(78221), &root, 1, b"\xff\0\x80", options, || false).unwrap();
    let id = replay.catalog.next_id().unwrap();
    let available = crate::MANAGED_BYTES - replay.catalog.budget.accounting().reserved().get();
    let pressure = replay.catalog.budget.try_reserve_managed(replay.owner(), id, ByteLength::new(available)).unwrap();
    assert!(replay.advance(1, 1, 16, || false).is_err()); assert_eq!(replay.revision, 2); assert_eq!(replay.excluded, 16);
    drop(pressure);
    let response = replay.advance(1, 1, 16, || false).unwrap();
    raw_policy(&response, b"\xff\0\x80"); assert_eq!(replay.excluded, 16); assert_eq!(replay.io.bytes_read, 0);
    finish(&mut replay); assert!(replay.complete()); assert_eq!(replay.excluded, 600);
}

#[test]
fn raw_catalog_reaches_later_files_after_atlas_ceiling_and_eviction() {
    let root = fixture("raw-beyond-atlas");
    for index in 0..20_100 { fs::write(root.join(format!("file-{index:05}.bin")), b"").unwrap(); }
    let mut options = counted(); options.limits.max_matches = 4;
    let mut session = CatalogContentSearchSession::open_raw(owner(78230), &root, 1, b"\xff\0\x80", options, || false).unwrap();
    let early = session.catalog.pages.back().unwrap().files[0].path.raw().to_path_buf();
    fs::write(root.join(&early), b"\xff\0\x80").unwrap();
    for _ in 0..150_000 {
        if session.catalog.catalogued_files > 20_000 { break; }
        assert!(session.more()); session.step(&mut || false).unwrap();
        assert!(session.catalog.pages.len() <= super::super::MAX_CATALOG_RETAINED_PAGES);
    }
    assert!(session.catalog.catalogued_files > 20_000);
    let late = session.catalog.pages.back().unwrap().files.last().unwrap();
    let late_id = late.id; let late_path = late.path.raw().to_path_buf();
    assert!(late_id.get() > 20_000);
    fs::write(root.join(&late_path), b"\xff\0\x80").unwrap();
    finish(&mut session);
    assert!(session.complete()); assert_eq!(session.examined, 20_100); assert_eq!(session.matches_seen, 2);
    assert_eq!(session.hits[1].file.request.file(), late_id);
    assert!(session.catalog.pages.front().unwrap().id > 1);
    fs::write(root.join(&early), b"changed").unwrap(); fs::write(root.join(&late_path), b"changed").unwrap();
    let io = session.io;
    for position in 0..2 {
        let receipt = session.hit(1, session.revision, position, || false).unwrap(); raw_policy(&receipt, b"\xff\0\x80");
        assert!(receipt.as_str().contains("\"original_hex\":\"ff0080\""));
    }
    assert_eq!(session.io, io);
}
