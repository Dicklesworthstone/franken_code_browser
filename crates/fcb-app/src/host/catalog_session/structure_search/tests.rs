#![forbid(unsafe_code)]

use super::*;
use std::{fs, path::PathBuf, sync::atomic::{AtomicU64, Ordering}};
use fcb::ByteOffset;
use fcb::document::reader::{DocumentReadOptions, DocumentReader};
use fcb_core::{DocumentGeneration, DocumentId};
use super::super::super::atlas_search::AtlasSearchPathKind;

fn fixture(label: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let root = std::env::temp_dir().join(format!("fcb-catalog-structure-{label}-{}-{}-{}",
        std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&root).unwrap();
    root // Retain fixtures for the independent qualification runner.
}
fn owner(value: u64) -> ArenaOwnerId { ArenaOwnerId::new(value).unwrap() }
fn symbols() -> CatalogStructureSearchOptions {
    CatalogStructureSearchOptions::new(CatalogStructureSearchMode::Symbols)
}
fn drain(session: &mut CatalogStructureSearchSession) {
    for _ in 0..20_000 {
        if !session.more() { return; }
        let before_bytes = session.io.bytes;
        let before_calls = session.io.calls;
        session.advance_work(session.generation.get(), session.revision, MAX_CATALOG_STRUCTURE_STEPS, &mut || false).unwrap();
        assert!(session.io.bytes - before_bytes <= (MAX_CATALOG_STRUCTURE_STEPS * session.options.mode.source_limit()) as u64);
        assert!(session.io.calls >= before_calls && session.io.calls <= session.options.max_read_calls);
        assert!(session.io.bytes <= session.options.max_scan_bytes);
        assert!(session.catalog.pages.len() <= super::super::MAX_CATALOG_RETAINED_PAGES);
        assert!(session.catalog.pages.iter().map(|page| page.files.len()).sum::<usize>()
            <= super::super::MAX_CATALOG_RETAINED_FILES);
        assert!(session.hits.len() <= session.options.max_matches);
        assert!(session.retained_source_bytes <= MAX_CATALOG_STRUCTURE_RETAINED_SOURCE_BYTES);
    }
    panic!("bounded structural query did not terminate");
}
fn selected_bytes(hit: &Hit) -> &[u8] {
    &hit.source.capture.bytes()[hit.row.selected.start().get() as usize..hit.row.selected.end().get() as usize]
}
fn utf16(text: &str, little: bool) -> Vec<u8> {
    let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() });
    }
    bytes
}

#[test]
fn late_symbols_survive_twenty_thousand_files_page_eviction_and_live_replacement() {
    let root = fixture("beyond-atlas");
    for index in 0..20_600 { fs::write(root.join(format!("file-{index:05}.rs")), b"").unwrap(); }
    let mut options = symbols(); options.max_matches = 4;
    let mut session = CatalogStructureSearchSession::open(owner(78501), &root, 7, "target", options, || false).unwrap();
    let early_path = session.catalog.pages.back().unwrap().files[0].path.raw().to_path_buf();
    let source = b"fn target() {}\n";
    fs::write(root.join(&early_path), source).unwrap();
    // Select a late entry from actual discovery, not from an invented native
    // directory ordering. The last entry of its batch has not been examined.
    while session.catalog.catalogued_files <= 20_000 {
        assert!(session.more()); session.step(&mut || false).unwrap();
    }
    let late = session.catalog.pages.back().unwrap().files.last().unwrap();
    assert!(late.id.get() > 20_000);
    let late_id = late.id;
    let late_path = late.path.raw().to_path_buf();
    fs::write(root.join(&late_path), source).unwrap();
    drain(&mut session);
    assert!(session.complete());
    assert_eq!(session.examined, 20_600);
    assert_eq!(session.matches_seen, 2);
    assert_eq!(session.hits.len(), 2);
    assert_eq!(session.hits[1].source.capture.request().file(), late_id);
    assert!(session.catalog.pages.front().unwrap().id > 1);
    assert!(session.hits.iter().all(|hit| selected_bytes(hit) == b"target"));
    let report = session.info(|| false).unwrap();
    assert!(report.as_str().contains("\"search_complete\":true"));
    assert!(report.as_str().contains("\"semantic_complete\":false"));
    assert!(!report.as_str().contains("node_ordinal"));
    assert!(!report.as_str().contains("source_manifest"));
    let io = (session.io.bytes, session.io.calls);
    fs::remove_file(root.join(early_path)).unwrap();
    fs::write(root.join(late_path), b"fn replacement() {}\n").unwrap();
    for index in 0..2 {
        let witness = session.hit(7, session.revision, index, || false).unwrap();
        assert!(witness.as_str().contains("\"original_hex\":\"746172676574\""));
        let (reader, receipt) = session.open_hit_reader(owner(78601 + index as u64),
            7, session.revision, index, || false).unwrap();
        assert_eq!(reader.capture().bytes(), source);
        assert_eq!(reader.capture_sha256(), session.hits[index].source.digest);
        assert!(receipt.as_str().contains("\"activation_source\":\"retained-search-capture\""));
        assert!(receipt.as_str().contains("\"additional_source_bytes_read\":\"0\""));
    }
    assert_eq!((session.io.bytes, session.io.calls), io);
}

#[test]
fn directory_file_and_visible_scopes_precede_source_budgets() {
    let root = fixture("scope-before-budgets");
    fs::create_dir(root.join("src")).unwrap();
    let source = b"fn target() {}\n";
    fs::write(root.join("src/target.rs"), source).unwrap();
    fs::write(root.join("src/unsupported.txt"), b"target").unwrap();
    fs::write(root.join("outside.rs"), vec![b'x'; MAX_SYMBOL_SOURCE_BYTES + 1]).unwrap();
    for (offset, scope) in [
        AtlasSearchScope::from_csv(Some("rs"), None).unwrap().with_path(AtlasSearchPathKind::Directory, "src").unwrap(),
        AtlasSearchScope::all().with_path(AtlasSearchPathKind::File, "src/target.rs").unwrap(),
        AtlasSearchScope::all().with_path(AtlasSearchPathKind::Visible, "7372632f7461726765742e7273").unwrap(),
    ].into_iter().enumerate() {
        let mut options = symbols(); options.scope = scope; options.max_scan_bytes = source.len() as u64;
        let mut session = CatalogStructureSearchSession::open(owner(78510 + offset as u64),
            &root, 1, "target", options, || false).unwrap();
        assert_eq!(session.io.bytes, 0, "open only discovers metadata");
        drain(&mut session);
        assert!(session.complete());
        assert_eq!(session.eligible, 1);
        // The folder has two files and the exact target just one. Only the
        // visible-set predicate requires observing all three project files.
        let expected_catalogued = [2, 1, 3][offset];
        assert_eq!(session.catalog.catalogued_files, expected_catalogued);
        assert_eq!(session.excluded, expected_catalogued - 1);
        assert_eq!(session.io.bytes, source.len() as u64);
        assert_eq!(session.matches_seen, 1);
        assert_eq!(session.unsupported, 0);
        assert_eq!(session.oversized, 0);
    }
    let mut missing = symbols();
    missing.scope = AtlasSearchScope::all().with_path(AtlasSearchPathKind::Visible,
        "6d697373696e672e7273,7372632f7461726765742e7273").unwrap();
    let mut session = CatalogStructureSearchSession::open(owner(78513), &root, 1, "target", missing, || false).unwrap();
    drain(&mut session);
    assert_eq!(session.matches_seen, 1);
    assert!(!session.complete(), "a missing frozen region member cannot become a successful miss");
    assert!(session.info(|| false).unwrap().as_str().contains("\"scope_region_missing_files\":\"1\""));
}

fn heading_agrees_with_public_oracle(session: &CatalogStructureSearchSession, hit: &Hit) -> bool {
    let owner = session.owner();
    let document = DocumentReader::prepare(&hit.source.capture,
        DocumentId::new(owner, hit.source.capture.request().file().get()).unwrap(),
        DocumentGeneration::new(owner, session.generation.get()).unwrap(), DocumentReadOptions::default(),
        &session.catalog.budget, fcb::search::ResourceAllocationId::new(900_001).unwrap(), || false).unwrap();
    document.qualify_heading_source_ranges(&session.catalog.budget,
        fcb::search::ResourceAllocationId::new(900_002).unwrap(), || false).unwrap();
    let heading = &document.headings()[hit.row.candidate_id as usize - 1];
    hit.row.selected == document.original_span(heading.source_span).unwrap()
        && hit.row.name == heading.title && hit.row.heading_slug.as_deref() == Some(heading.slug.as_str())
}

#[test]
fn late_headings_in_large_documents_survive_replacement_and_over_limit_is_partial() {
    let root = fixture("late-heading");
    let prefix = format!("```text\n{}\n```\n\n", "a".repeat(300 * 1024));
    let text = format!("{prefix}# Late marker\n");
    fs::write(root.join("long.md"), &text).unwrap();
    let options = CatalogStructureSearchOptions::new(CatalogStructureSearchMode::Headings);
    let mut session = CatalogStructureSearchSession::open(owner(78529), &root, 1, "Late", options.clone(), || false).unwrap();
    drain(&mut session);
    assert!(session.complete());
    assert_eq!(session.matches_seen, 1);
    fs::write(root.join("long.md"), "replaced").unwrap();
    let hit = &session.hits[0];
    assert_eq!(hit.row.selected.start().get(), prefix.len() as u64);
    assert_eq!(hit.row.heading_slug.as_deref(), Some("late-marker"));
    assert!(selected_bytes(hit).starts_with(b"# Late marker"));
    fs::write(root.join("long.md"), vec![b'x'; MAX_HEADING_SEARCH_SOURCE_BYTES + 1]).unwrap();
    let mut next = CatalogStructureSearchSession::open(owner(78530), &root, 2, "Late", options, || false).unwrap();
    drain(&mut next);
    assert!(!next.complete());
    assert_eq!(next.matches_seen, 0);
    assert_eq!(next.io.bytes, 0);
}

#[test]
fn utf16_headings_keep_punctuation_duplicate_ids_and_original_source_ranges() {
    let root = fixture("heading-provenance");
    let text = "ordinary text\n\n# Target, Café!\n\n## Target, Café!\n";
    for (name, little) in [("little.md", true), ("big.MARKDOWN", false)] {
        fs::write(root.join(name), utf16(text, little)).unwrap();
    }
    let options = CatalogStructureSearchOptions::new(CatalogStructureSearchMode::Headings);
    let mut session = CatalogStructureSearchSession::open(owner(78520), &root, 3, "Target", options, || false).unwrap();
    drain(&mut session);
    assert!(session.complete());
    assert_eq!(session.matches_seen, 4);
    assert_eq!(session.hits.len(), 4);
    for hit in &session.hits {
        assert!(heading_agrees_with_public_oracle(&session, hit));
        assert_eq!(hit.row.name, "Target, Café!");
        assert!(hit.row.selected.start().get() >= 2);
        assert!(selected_bytes(hit).windows(2).any(|bytes| bytes == [b'#', 0] || bytes == [0, b'#']));
    }
    assert_ne!(session.hits[0].row.heading_slug, session.hits[1].row.heading_slug);
    // Negative control: an unrelated but valid in-bounds range must fail the
    // independent public heading catalog, even though the title stays correct.
    let correct = session.hits[0].row.selected;
    session.hits[0].row.selected = ByteRange::new(ByteOffset::new(2), ByteOffset::new(6)).unwrap();
    assert!(!heading_agrees_with_public_oracle(&session, &session.hits[0]));
    session.hits[0].row.selected = correct;
}

#[test]
fn unsupported_oversized_unavailable_and_analysis_limited_sources_stay_incomplete() {
    let root = fixture("coverage");
    fs::write(root.join("good.rs"), b"fn target() {}\n").unwrap();
    fs::write(root.join("unsupported.bin"), b"target").unwrap();
    fs::write(root.join("invalid.rs"), b"\xff fn target() {}").unwrap();
    fs::write(root.join("large.rs"), vec![b'x'; MAX_SYMBOL_SOURCE_BYTES + 1]).unwrap();
    fs::write(root.join("complex.rs"), "\n".repeat(65_537)).unwrap();
    fs::write(root.join("missing.rs"), b"fn target() {}\n").unwrap();
    let mut session = CatalogStructureSearchSession::open(owner(78530), &root, 1, "target", symbols(), || false).unwrap();
    fs::remove_file(root.join("missing.rs")).unwrap();
    drain(&mut session);
    assert_eq!(session.examined, 6);
    assert_eq!(session.matches_seen, 1);
    assert_eq!(session.unsupported, 2);
    assert_eq!(session.oversized, 1);
    assert_eq!(session.unavailable, 1);
    assert_eq!(session.analysis_limited, 1);
    assert_eq!(session.incomplete, 5);
    assert!(!session.complete());
    let info = session.info(|| false).unwrap();
    assert!(info.as_str().contains("\"match_count_complete\":false"));
    assert!(info.as_str().contains("\"STRUCTURE_FILE_BYTE_LIMIT\""));
    assert!(info.as_str().contains("\"SYMBOL_COMPLEXITY_LIMIT\""));
}

#[test]
fn counted_name_windows_keep_matching_semantics_and_bounded_storage_separate() {
    let root = fixture("name-modes");
    fs::write(root.join("names.rs"), b"fn target() {}\nfn target_more() {}\nfn other_target() {}\n").unwrap();
    for (index, mode, expected) in [(0, SymbolNameMode::Exact, 1), (1, SymbolNameMode::Prefix, 2),
        (2, SymbolNameMode::Contains, 3)] {
        let mut options = symbols(); options.name_mode = mode; options.max_matches = 1;
        if mode == SymbolNameMode::Contains { options.start_after = 1; }
        let mut session = CatalogStructureSearchSession::open(owner(78540 + index),
            &root, 1, "target", options, || false).unwrap();
        drain(&mut session);
        assert!(session.complete());
        assert_eq!(session.matches_seen, expected);
        assert_eq!(session.hits.len(), 1);
        assert_eq!(session.hits[0].row.occurrence, if mode == SymbolNameMode::Contains { 2 } else { 1 });
        let info = session.info(|| false).unwrap();
        assert!(info.as_str().contains("\"match_count_complete\":true"));
        if expected > 1 { assert!(info.as_str().contains("\"truncated\":true")); }
    }
}

#[test]
fn insensitive_symbol_windows_count_all_modes_and_keep_original_utf8_and_utf16_names() {
    let root = fixture("name-case-windows");
    let text = "fn Target() {}\nfn TARGET_more() {}\nfn other_tArGeT() {}\n";
    for (file, source) in [("utf8.rs", text.as_bytes().to_vec()),
        ("little.rs", utf16(text, true)), ("big.rs", utf16(text, false))] {
        fs::write(root.join(file), source).unwrap();
    }
    for (file_index, file) in ["utf8.rs", "little.rs", "big.rs"].into_iter().enumerate() {
        for (index, mode, expected) in [(0, SymbolNameMode::Exact, 1),
            (1, SymbolNameMode::Prefix, 2), (2, SymbolNameMode::Contains, 3)] {
            let mut options = symbols();
            options.scope = AtlasSearchScope::all().with_case_sensitive(false)
                .with_path(AtlasSearchPathKind::File, file).unwrap();
            options.name_mode = mode; options.max_matches = 1;
            options.start_after = if mode == SymbolNameMode::Exact { 0 } else { 1 };
            let mut session = CatalogStructureSearchSession::open(owner(78700 + file_index as u64 * 10 + index),
                &root, 5, "target", options, || false).unwrap();
            drain(&mut session);
            assert!(session.complete());
            assert_eq!(session.matches_seen, expected);
            assert_eq!(session.hits.len(), 1);
            let hit = &session.hits[0];
            let original_name = if mode == SymbolNameMode::Exact { "Target" } else { "TARGET_more" };
            assert_eq!(hit.row.name, original_name);
            assert_eq!(hit.row.occurrence, session.options.start_after + 1);
            let bytes = if file_index == 0 { original_name.as_bytes().to_vec() }
                else { utf16(original_name, file_index == 1)[2..].to_vec() };
            assert_eq!(selected_bytes(hit), bytes);
            let report = session.info(|| false).unwrap();
            assert!(report.as_str().contains("\"name_case\":\"unicode-lowercase\""));
            assert!(report.as_str().contains("\"case_sensitive\":false"));
            assert!(report.as_str().contains("\"match_count_complete\":true"));
            assert_eq!(report.as_str().contains("\"page_has_more_matches\":true"), mode == SymbolNameMode::Contains);
        }
    }
    let mut legacy = CatalogStructureSearchSession::open(owner(78730), &root, 1,
        "target", symbols(), || false).unwrap();
    drain(&mut legacy);
    assert!(legacy.complete()); assert_eq!(legacy.matches_seen, 0);
    assert!(legacy.info(|| false).unwrap().as_str().contains("\"name_case\":\"sensitive\""));
}

#[test]
fn insensitive_headings_use_scalar_lowercase_without_full_folding_or_normalization() {
    let root = fixture("heading-case-provenance");
    let text = "# CAFÉ\n\n## İ\n\n### Straße\n\n#### Kelvin\n\n##### e\u{301}\n";
    fs::write(root.join("utf8.md"), text).unwrap();
    fs::write(root.join("utf16.md"), utf16(text, true)).unwrap();
    for (index, (query, mode, expected_title)) in [
        ("café", SymbolNameMode::Exact, Some("CAFÉ")),
        ("ca", SymbolNameMode::Prefix, Some("CAFÉ")),
        ("fé", SymbolNameMode::Contains, Some("CAFÉ")),
        ("i\u{307}", SymbolNameMode::Exact, Some("İ")),
        ("\u{307}", SymbolNameMode::Contains, Some("İ")),
        ("kelvin", SymbolNameMode::Exact, Some("Kelvin")),
        ("STRASSE", SymbolNameMode::Exact, None),
        ("é", SymbolNameMode::Exact, None),
    ].into_iter().enumerate() {
        let mut options = CatalogStructureSearchOptions::new(CatalogStructureSearchMode::Headings);
        options.scope = AtlasSearchScope::all().with_case_sensitive(false); options.name_mode = mode;
        let mut session = CatalogStructureSearchSession::open(owner(78740 + index as u64), &root,
            7, query, options, || false).unwrap();
        drain(&mut session);
        assert!(session.complete());
        assert_eq!(session.matches_seen, if expected_title.is_some() { 2 } else { 0 }, "{query}");
        for hit in &session.hits {
            assert_eq!(Some(hit.row.name.as_str()), expected_title);
            assert!(heading_agrees_with_public_oracle(&session, hit));
            assert_eq!(hit.source.capture.bytes(), if hit.source.path.as_bytes() == b"utf8.md" {
                text.as_bytes().to_vec()
            } else { utf16(text, true) });
        }
    }
}

#[test]
fn insensitive_name_matching_observes_cancellation_inside_a_long_title() {
    let name = "X".repeat(4096);
    let mut polls = 0;
    assert_eq!(matches_name(&name, "missing", SymbolNameMode::Contains, false, &mut || {
        polls += 1; polls == 3
    }), Err(CatalogStructureSearchError::Canceled));
    assert_eq!(polls, 3);
}

#[test]
fn stopped_and_canceled_queries_keep_only_previously_accepted_capture_receipts() {
    let root = fixture("cancel");
    for index in 0..3 { fs::write(root.join(format!("source-{index}.rs")), b"fn target() {}\n").unwrap(); }
    let mut session = CatalogStructureSearchSession::open(owner(78550), &root, 1, "target", symbols(), || false).unwrap();
    let initial = session.revision;
    assert!(matches!(session.advance(1, initial, 1, || true), Err(CatalogStructureSearchError::Canceled)));
    assert_eq!(session.revision, initial);
    let first = session.advance(1, initial, 1, || false).unwrap();
    let replay = session.advance(1, initial, MAX_CATALOG_STRUCTURE_STEPS, || false).unwrap();
    assert_eq!(first.as_str(), replay.as_str());
    while session.hits.is_empty() { session.advance_work(1, session.revision, 1, &mut || false).unwrap(); }
    let retained = session.hits[0].source.digest;
    let before = session.hits.len();
    let mut polls = 0;
    let canceled = session.advance(1, session.revision, MAX_CATALOG_STRUCTURE_STEPS, || {
        polls += 1; polls >= 6
    });
    assert!(matches!(canceled, Err(CatalogStructureSearchError::Canceled)));
    assert!(session.canceled);
    assert_eq!(session.hits.len(), before);
    assert_eq!(session.hits[0].source.digest, retained);
    assert!(!session.complete());
    assert!(session.info(|| false).unwrap().as_str().contains("\"state\":\"canceled\""));
    let (reader, _) = session.open_hit_reader(owner(78650), 1, session.revision, 0, || false).unwrap();
    assert_eq!(reader.capture_sha256(), retained);

    let mut stopped = CatalogStructureSearchSession::open(owner(78551), &root, 2, "target", symbols(), || false).unwrap();
    while stopped.hits.is_empty() { stopped.advance_work(2, stopped.revision, 1, &mut || false).unwrap(); }
    let info = stopped.stop(2, || false).unwrap();
    assert!(!stopped.more());
    assert_eq!(stopped.hits.len(), 1);
    assert!(info.as_str().contains("\"stop_reason\":\"user-stopped\""));
    assert!(info.as_str().contains("\"search_complete\":false"));
    assert!(matches!(stopped.page(3, stopped.revision, 0, 1, || false), Err(CatalogStructureSearchError::StaleQuery)));
    assert!(matches!(stopped.open_hit_reader(owner(78651), 2, 1, 0, || false), Err(CatalogStructureSearchError::StaleRevision)));
}

#[test]
fn byte_and_call_exhaustion_do_not_report_empty_complete_inventories() {
    let root = fixture("io-limits");
    for index in 0..2 { fs::write(root.join(format!("source-{index}.rs")), b"fn target() {}\n").unwrap(); }
    let mut bytes = symbols(); bytes.max_scan_bytes = 1;
    let mut limited = CatalogStructureSearchSession::open(owner(78560), &root, 1, "target", bytes, || false).unwrap();
    drain(&mut limited);
    assert_eq!(limited.io.bytes, 0);
    assert_eq!(limited.matches_seen, 0);
    assert!(!limited.complete());
    assert!(limited.info(|| false).unwrap().as_str().contains("\"stop_reason\":\"source-byte-limit\""));
    let mut calls = symbols(); calls.max_read_calls = 1;
    let mut limited = CatalogStructureSearchSession::open(owner(78561), &root, 1, "target", calls, || false).unwrap();
    drain(&mut limited);
    assert!(limited.io.calls <= 1);
    assert!(!limited.complete());
    assert!(limited.info(|| false).unwrap().as_str().contains("\"stop_reason\":\"read-call-limit\""));
}

#[test]
fn explicit_discovery_policy_is_immutable_and_scope_filtered_before_capture() {
    let root = fixture("discovery-policy");
    fs::write(root.join(".gitignore"), b"ignored.rs\n").unwrap();
    fs::write(root.join("ignored.rs"), b"fn target() {}\n").unwrap();
    for (offset, policy, expected) in [(0, CatalogDiscoveryPolicy::RepositoryRules, 0),
        (1, CatalogDiscoveryPolicy::IncludeExcluded, 1)] {
        let mut options = symbols(); options.scope = AtlasSearchScope::from_csv(Some("rs"), None).unwrap();
        let mut session = CatalogStructureSearchSession::open_with_policy(owner(78570 + offset),
            &root, 1, "target", options, policy, || false).unwrap();
        drain(&mut session);
        assert!(session.complete());
        assert_eq!(session.matches_seen, expected);
        let info = session.info(|| false).unwrap();
        assert!(info.as_str().contains(policy.name()));
        assert_eq!(session.catalog.discovery_policy(), policy);
    }
}

#[test]
fn a_single_post_read_cancel_poll_keeps_its_error_and_actual_io_debits() {
    let root = fixture("one-shot-cancel");
    let source = b"fn target() {}\n";
    fs::write(root.join("source.rs"), source).unwrap();
    let mut session = CatalogStructureSearchSession::open(owner(78580), &root, 1, "target", symbols(), || false).unwrap();
    let entry = &session.catalog.pages.back().unwrap().files[0];
    let file = entry.id;
    let path = entry.path.clone();
    let request = CaptureRequest::new(file, SourceRevision::new(session.owner(), 1).unwrap()).unwrap();
    let id = session.catalog.next_id().unwrap();
    let mut io = workspace::IoCounts::default();
    let mut polls = 0;
    let result = workspace::read_capture_with_call_limit(&root, request, &path, MAX_SYMBOL_SOURCE_BYTES,
        1024, 16, &mut io, &session.catalog.budget, id, &mut || {
            polls += 1;
            // Helper entry, loop entry, shared step entry, pre-read, post-read.
            // Subsequent polls are false; the actual error carries cancellation.
            polls == 5
        });
    assert!(matches!(result, Err(SourceError::Canceled)));
    assert_eq!(io.bytes, source.len() as u64);
    assert_eq!(io.calls, 1);
}

#[test]
fn progressive_symbols_retain_large_late_line_evidence_after_source_and_query_close() {
    let prefix = "// 😀 captured context\r\n".repeat(5_000);
    let text = format!("{prefix}fn late_target() {{}}\r\n");
    for little in [true, false] {
        let root = fixture("large-symbols");
        let source = utf16(&text, little);
        assert!(source.len() > 64 * 1024 && source.len() < MAX_SYMBOL_SOURCE_BYTES);
        fs::write(root.join("large.rs"), &source).unwrap();
        let mut session = CatalogStructureSearchSession::open(owner(78750), &root, 1,
            "late_target", symbols(), || false).unwrap();
        drain(&mut session);
        assert!(session.complete()); assert_eq!(session.matches_seen, 1);
        assert_eq!(session.hits.len(), 1);
        let expected = utf16("late_target", little)[2..].to_vec();
        assert_eq!(selected_bytes(&session.hits[0]), expected);
        let io = (session.io.bytes, session.io.calls);
        fs::write(root.join("large.rs"), b"fn replacement() {}\n").unwrap();
        let (mut reader, receipt) = session.open_hit_reader(owner(78751), 1, session.revision, 0, || false).unwrap();
        assert_eq!((session.io.bytes, session.io.calls), io);
        assert!(receipt.as_str().contains("\"additional_source_bytes_read\":\"0\""));
        drop(session);
        assert_eq!(reader.capture().bytes(), source);
        let outline = reader.prepare_outline(1, Default::default(), || false).unwrap();
        assert!(outline.as_str().contains("\"declaration_line\":\"5001\""), "{}", outline.as_str());
        let copied = reader.copy_symbol(1, 1, false, || false).unwrap();
        let expected_hex = expected.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
        assert!(copied.as_str().contains(&expected_hex));
    }
}

#[cfg(unix)]
#[test]
fn raw_file_and_folder_targets_retire_the_walker_with_exact_search_and_reader_identity() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt};
    let root = fixture("raw-scope");
    let directory = b"src-\xff"; let file = b"src-\xff/\xfe.rs";
    let bytes = utf16("fn target() {}\n", false);
    fs::create_dir(root.join(OsStr::from_bytes(directory))).unwrap();
    fs::write(root.join(OsStr::from_bytes(file)), &bytes).unwrap();
    fs::write(root.join("decoy.rs"), b"fn target() {}\n").unwrap();
    for (i, (kind, target, echo)) in [
        (AtlasSearchPathKind::Directory, directory.as_slice(), "7372632dff"),
        (AtlasSearchPathKind::File, file.as_slice(), "7372632dff2ffe2e7273"),
    ].into_iter().enumerate() {
        let mut options = symbols();
        options.scope = AtlasSearchScope::all().with_raw_path(kind, target).unwrap();
        options.max_scan_bytes = bytes.len() as u64;
        let mut session = CatalogStructureSearchSession::open(owner(79500 + i as u64), &root,
            1, "target", options, || false).unwrap();
        drain(&mut session);
        assert!(session.complete());
        assert_eq!(session.catalog.catalogued_files, 1); assert_eq!(session.matches_seen, 1);
        let page = session.info(|| false).unwrap();
        assert!(page.as_str().contains("\"scope_path\":null"));
        assert!(page.as_str().contains(&format!("\"scope_path_hex\":\"{echo}\"")));
        assert_eq!(selected_bytes(&session.hits[0]), b"\0t\0a\0r\0g\0e\0t");
        let (reader, _) = session.open_hit_reader(owner(79550 + i as u64), 1, session.revision, 0, || false).unwrap();
        assert_eq!(reader.capture().bytes(), bytes);
    }
}

#[test]
fn progressive_qualified_symbol_windows_preserve_scope_case_and_exact_leaf_captures() {
    let root = fixture("qualified-symbols");
    fs::create_dir(root.join("src")).unwrap();
    let text = "// 🦀\nmod api { fn Run() {} fn Runner() {} }\nmod other { fn Run() {} }\n";
    let source = utf16(text, false);
    fs::write(root.join("src/main.rs"), &source).unwrap();
    fs::write(root.join("outside.rs"), &source).unwrap();
    let mut options = symbols();
    options.name_mode = SymbolNameMode::Prefix;
    options.scope = AtlasSearchScope::all().with_case_sensitive(false)
        .with_path(AtlasSearchPathKind::Directory, "src").unwrap();
    options.max_matches = 1; options.start_after = 1;
    let mut session = CatalogStructureSearchSession::open(owner(78801), &root, 1,
        "api::ru", options, || false).unwrap();
    drain(&mut session);
    assert!(session.complete());
    assert_eq!(session.examined, 1);
    assert_eq!(session.matches_seen, 2);
    assert_eq!(session.hits.len(), 1);
    assert_eq!(session.hits[0].row.name, "Runner");
    assert_eq!(session.hits[0].row.qualified_name.as_ref().map(OwnedQualifiedSymbolName::text), Some("api::Runner"));
    assert_eq!(session.hits[0].row.occurrence, 2);
    assert_eq!(session.metadata_bytes, "Runner".len() + "api::Runner".len());
    assert_eq!(selected_bytes(&session.hits[0]), &utf16("Runner", false)[2..]);
    let page = session.page(1, session.revision, 0, 32, || false).unwrap();
    assert!(page.as_str().contains("\"qualified_name\":\"api::Runner\""));
    assert!(page.as_str().contains("\"qualification_basis\":\"lexical-named-ancestors-v1\""));
    fs::write(root.join("src/main.rs"), b"fn replaced() {}").unwrap();
    let (reader, receipt) = session.open_hit_reader(owner(78802), 1, session.revision, 0, || false).unwrap();
    assert_eq!(reader.capture().bytes(), source);
    assert!(receipt.as_str().contains("\"additional_source_bytes_read\":\"0\""));
}


#[test]
fn project_symbol_windows_reach_late_qualified_names_and_keep_exact_captures() {
    let root = fixture("late-matching-symbol-window");
    let mut text = String::from("// 😀\n");
    for ordinal in 0..4500 { text.push_str(&format!("fn unrelated_{ordinal}() {{}}\n")); }
    text.push_str("mod late {\n");
    text.push_str(&"fn Target() {}\n".repeat(5003));
    text.push_str("}\n");
    for (index, little) in [None, Some(true), Some(false)].into_iter().enumerate() {
        let source = little.map_or_else(|| text.as_bytes().to_vec(), |little| utf16(&text, little));
        fs::write(root.join("source.rs"), &source).unwrap();
        let mut options = symbols(); options.name_mode = SymbolNameMode::Exact;
        options.scope = AtlasSearchScope::all().with_case_sensitive(false)
            .with_path(AtlasSearchPathKind::File, "source.rs").unwrap();
        options.start_after = 5000; options.max_matches = 2; options.max_scan_bytes = source.len() as u64;
        let mut session = CatalogStructureSearchSession::open(owner(78900 + index as u64),
            &root, 7, "LATE::target", options, || false).unwrap();
        drain(&mut session);
        assert!(session.complete()); assert_eq!(session.matches_seen, 5003);
        assert_eq!(session.analysis_limited, 0); assert_eq!(session.metadata_omitted, 0);
        assert_eq!(session.hits.len(), 2); assert_eq!(session.io.bytes, source.len() as u64);
        assert_eq!(session.hits[0].row.occurrence, 5001); assert_eq!(session.hits[0].row.candidate_id, 9502);
        assert_eq!(session.hits[1].row.occurrence, 5002); assert_eq!(session.hits[1].row.candidate_id, 9503);
        assert_eq!(session.hits[0].row.qualified_name.as_ref().unwrap().text(), "late::Target");
        let expected = little.map_or_else(|| b"Target".to_vec(), |little| utf16("Target", little)[2..].to_vec());
        assert_eq!(selected_bytes(&session.hits[0]), expected);
        let info = session.info(|| false).unwrap();
        assert!(info.as_str().contains("\"match_count_complete\":true"));
        assert!(info.as_str().contains("\"page_has_more_matches\":true"));
        fs::write(root.join("source.rs"), b"fn changed() {}\n").unwrap();
        let (reader, receipt) = session.open_hit_reader(owner(78910 + index as u64),
            7, session.revision, 0, || false).unwrap();
        assert_eq!(reader.capture().bytes(), source);
        assert!(receipt.as_str().contains("\"additional_source_bytes_read\":\"0\""));
    }
}

#[test]
fn project_symbol_counts_continue_after_row_capacity_and_skip_across_files() {
    let root = fixture("dense-symbol-counts");
    let source = "fn target() {}\n".repeat(5003);
    fs::write(root.join("a.rs"), &source).unwrap();
    fs::write(root.join("b.rs"), &source).unwrap();
    for (index, start, capacity, expected) in [
        (0, 5002, 2, vec![(5003, 5003), (5004, 1)]),
        (1, 0, 1, vec![(1, 1)]),
        (2, 10006, 2, vec![]),
    ] {
        let mut options = symbols(); options.name_mode = SymbolNameMode::Exact;
        options.start_after = start; options.max_matches = capacity;
        let mut session = CatalogStructureSearchSession::open(owner(78920 + index),
            &root, 1, "target", options, || false).unwrap();
        drain(&mut session);
        assert!(session.complete()); assert_eq!(session.matches_seen, 10006);
        assert_eq!(session.matching_files, 2); assert_eq!(session.scanned, 2);
        assert_eq!(session.analysis_limited, 0); assert_eq!(session.io.bytes, 2 * source.len() as u64);
        assert_eq!(session.hits.iter().map(|hit| (hit.row.occurrence, hit.row.candidate_id)).collect::<Vec<_>>(), expected);
        assert!(session.hits.len() <= capacity);
        assert!(session.info(|| false).unwrap().as_str().contains("\"match_count_complete\":true"));
    }
}

#[test]
fn project_symbol_metadata_refills_keep_later_labels_reachable_without_more_source_io() {
    let root = fixture("symbol-metadata-refill");
    let mut source = format!("mod {} {{ mod mid {{\n", "x".repeat(4096));
    source.push_str(&"fn wanted() {}\n".repeat(4097));
    source.push_str("} }\nmod mid { fn wanted() {} }\n");
    fs::write(root.join("source.rs"), &source).unwrap();
    let mut options = symbols(); options.name_mode = SymbolNameMode::Exact; options.max_matches = 1;
    let mut session = CatalogStructureSearchSession::open(owner(78930), &root, 1,
        "mid::wanted", options, || false).unwrap();
    drain(&mut session);
    assert!(session.complete()); assert_eq!(session.matches_seen, 4098);
    assert_eq!(session.metadata_omitted, 4097); assert_eq!(session.analysis_limited, 0);
    assert_eq!(session.io.bytes, source.len() as u64); assert_eq!(session.scanned, 1);
    assert_eq!(session.hits.len(), 1); assert_eq!(session.hits[0].row.candidate_id, 4101);
    assert_eq!(session.hits[0].row.occurrence, 4098);
    assert_eq!(session.hits[0].row.qualified_name.as_ref().unwrap().text(), "mid::wanted");
}
