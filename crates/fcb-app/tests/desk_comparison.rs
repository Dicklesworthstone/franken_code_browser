#![forbid(unsafe_code)]

mod support;
use support::{parse, Json};
use fcb::{ArenaOwnerId, ByteOffset, ByteRange, FileId, SourceRevision, SourceCapture};
use fcb::analysis::comparison::{ComparisonError, ComparisonQuality, ComparisonRelation, CorrespondenceKind};
use fcb_app::{EXIT_OK, EXIT_PARTIAL};
use fcb_app::host::{HostResponse, desk::{DeskSession, DeskLimits, DeskCommand, DeskPaneId,
    DeskError, DeskSessionError, comparison::{DeskComparison, DeskComparisonLimits, DeskComparisonError, ComparisonSide}}};

fn owner() -> ArenaOwnerId { ArenaOwnerId::new(5600).unwrap() }
fn source(id: u64, bytes: &[u8]) -> SourceCapture {
    SourceCapture::from_bytes(owner(), FileId::new(owner(), id).unwrap(), SourceRevision::new(owner(), id).unwrap(),
        format!("capture-{id}.rs"), bytes.to_vec()).unwrap()
}
fn setup(a: &[u8], b: &[u8]) -> (DeskSession, DeskPaneId, DeskPaneId) {
    let mut desk = DeskSession::new(owner(), DeskLimits::default()).unwrap();
    let before = desk.adopt(0, 1, source(1, a), 0, None, || false).unwrap().active.unwrap();
    desk.apply(1, 2, DeskCommand::Pin { pane: before, pinned: true }, || false).unwrap();
    let after = desk.adopt(2, 3, source(2, b), 0, None, || false).unwrap().active.unwrap();
    (desk, before, after)
}
fn prepare(d: &mut DeskSession, a: DeskPaneId, b: DeskPaneId) -> DeskComparison {
    let expected = d.model().revision();
    DeskComparison::prepare(d, expected, a, b, 1, DeskComparisonLimits::default(), || false).unwrap()
}
fn json(response: &HostResponse) -> Json {
    let value = parse(response.as_str().as_bytes()).unwrap();
    assert_eq!(value.get("schema").text(), "fcb.reading-desk/1");
    assert!(!value.get("native_presented").flag()); value
}

#[test]
fn exact_spans_partition_both_captures_and_equal_bytes_are_verified() {
    let a = b"prefix old tail\r\n"; let b = b"prefix NEW tail\r\n";
    let (mut d, before, after) = setup(a, b); let comparison = prepare(&mut d, before, after);
    assert_eq!(comparison.quality(), ComparisonQuality::Exact);
    assert_eq!(comparison.relation(), ComparisonRelation::Different);
    let (mut old_end, mut new_end) = (0, 0);
    for s in comparison.spans(&d, 3, 1).unwrap() {
        assert_eq!(s.before().start().get(), old_end); assert_eq!(s.after().start().get(), new_end);
        old_end = s.before().end().get(); new_end = s.after().end().get();
        if s.kind() == CorrespondenceKind::Equal {
            let (i, j) = s.before().as_usize_bounds().unwrap(); let (k, l) = s.after().as_usize_bounds().unwrap();
            assert_eq!(&a[i..j], &b[k..l]);
        }
    }
    assert_eq!((old_end, new_end), (a.len() as u64, b.len() as u64));
    let page = comparison.page(&mut d, 3, 1, 0, 128, || false).unwrap();
    assert_eq!(page.exit_code(), EXIT_OK); assert!(json(&page).get("comparison_complete").flag());
    assert_eq!(json(&page).get("additional_source_bytes_read").number(), 0);
    assert_eq!(d.model().revision(), 3); assert_eq!(d.model().history().len(), 2);
}

#[test]
fn exhausted_work_is_undetermined_not_an_identical_result() {
    let (mut d, a, b) = setup(b"same bytes", b"same bytes");
    let comparison = DeskComparison::prepare(&mut d, 3, a, b, 1,
        DeskComparisonLimits { max_work: 0, ..Default::default() }, || false).unwrap();
    assert_eq!(comparison.quality(), ComparisonQuality::WorkLimit);
    assert_eq!(comparison.relation(), ComparisonRelation::Undetermined);
    let page = comparison.page(&mut d, 3, 1, 0, 128, || false).unwrap();
    assert_eq!(page.exit_code(), EXIT_PARTIAL);
    let page = json(&page); assert!(!page.get("comparison_complete").flag());
    assert_eq!(page.get("unresolved_spans").number(), 1); assert_eq!(page.get("changed_spans").number(), 0);
    assert_eq!(page.get("edit_distance"), &Json::Null);
}

#[test]
fn edit_limit_preserves_verified_edges_and_labels_only_the_interior_unresolved() {
    let (mut d, a, b) = setup(b"head old tail", b"head NEW tail");
    let comparison = DeskComparison::prepare(&mut d, 3, a, b, 1,
        DeskComparisonLimits { max_edit_distance: 0, ..Default::default() }, || false).unwrap();
    assert_eq!(comparison.quality(), ComparisonQuality::EditLimit);
    assert_eq!(comparison.relation(), ComparisonRelation::Different);
    let spans = comparison.spans(&d, 3, 1).unwrap();
    assert_eq!(spans.len(), 3); assert_eq!(spans[0].kind(), CorrespondenceKind::Equal);
    assert_eq!(spans[1].kind(), CorrespondenceKind::Unresolved); assert_eq!(spans[2].kind(), CorrespondenceKind::Equal);
    assert_eq!(comparison.stats().edit_distance, None);
}

#[test]
fn independently_paged_windows_never_silently_truncate_a_large_unresolved_region() {
    let (mut d, a, b) = setup(b"abcdefghij", b"ABCDEFGHIJ");
    let comparison = DeskComparison::prepare(&mut d, 3, a, b, 1,
        DeskComparisonLimits { max_work: 0, ..Default::default() }, || false).unwrap();
    let first = json(&comparison.window(&mut d, 3, 1, 0, [0, 3], 4, || false).unwrap());
    assert_eq!(first.get("before").get("exact_utf8_text").text(), "abcd");
    assert_eq!(first.get("after").get("exact_utf8_text").text(), "DEFG");
    assert_eq!(first.get("before").get("next_skip").number(), 4);
    assert_eq!(first.get("after").get("next_skip").number(), 7);
    assert!(!first.get("before").get("whole_span_visible").flag());
    let last = json(&comparison.window(&mut d, 3, 1, 0, [8, 10], 4, || false).unwrap());
    assert_eq!(last.get("before").get("exact_utf8_text").text(), "ij");
    assert_eq!(last.get("after").get("original_hex").text(), "");
    assert_eq!(last.get("after").get("next_skip"), &Json::Null);
    assert!(!last.get("before").get("whole_span_visible").flag());
    assert!(comparison.window(&mut d, 3, 1, 0, [11, 0], 4, || false).is_err());
}

#[test]
fn insertion_side_selects_an_empty_caret_and_other_side_preserves_exact_bytes() {
    let (mut d, a, b) = setup(b"head tail", b"head INSERT tail"); let comparison = prepare(&mut d, a, b);
    let span = comparison.spans(&d, 3, 1).unwrap().iter().position(|s| s.kind() == CorrespondenceKind::Changed).unwrap();
    comparison.select(&mut d, 3, 4, 1, span, ComparisonSide::Before, || false).unwrap();
    assert!(d.model().selected_bytes(a, 4).unwrap().is_empty());
    assert_eq!(d.model().location(b, 4).unwrap().selection, None);
    comparison.select(&mut d, 4, 5, 1, span, ComparisonSide::After, || false).unwrap();
    assert_eq!(d.model().selected_bytes(b, 5).unwrap(), b"INSERT ");
    let original = d.model().location(b, 5).unwrap();
    d.apply(5, 6, DeskCommand::Bookmark { pane: b, label: "inserted content".into() }, || false).unwrap();
    assert_eq!(d.model().bookmarks()[0].location().selection, original.selection);
    d.apply(6, 7, DeskCommand::Back, || false).unwrap();
    d.apply(7, 8, DeskCommand::Forward, || false).unwrap();
    assert_eq!(d.model().selected_bytes(b, 8).unwrap(), b"INSERT ");
    assert!(comparison.validate_sources(&d, 8).is_ok());
}

#[test]
fn malformed_and_utf16_source_bytes_are_not_reconstructed_from_display_text() {
    let raw = [0xff, 0xfe, b'a', 0, b'\r', 0, b'\n', 0];
    let (mut d, a, b) = setup(&raw, &raw); let comparison = prepare(&mut d, a, b);
    let page = json(&comparison.window(&mut d, 3, 1, 0, [0, 0], 64, || false).unwrap());
    assert_eq!(page.get("before").get("original_hex").text(), "fffe61000d000a00");
    assert_eq!(page.get("before").get("exact_utf8_text"), &Json::Null);
    comparison.select(&mut d, 3, 4, 1, 0, ComparisonSide::Before, || false).unwrap();
    assert_eq!(d.model().selected_bytes(a, 4).unwrap(), raw);
}

#[test]
fn unicode_byte_windows_report_interior_scalars_without_lossy_replacement() {
    let (mut d, a, b) = setup("😀".as_bytes(), "😀".as_bytes()); let comparison = prepare(&mut d, a, b);
    let partial = json(&comparison.window(&mut d, 3, 1, 0, [1, 0], 2, || false).unwrap());
    assert_eq!(partial.get("before").get("original_hex").text(), "9f98");
    assert_eq!(partial.get("before").get("exact_utf8_text"), &Json::Null);
    assert_eq!(partial.get("after").get("exact_utf8_text"), &Json::Null);
    let whole = json(&comparison.window(&mut d, 3, 1, 0, [0, 0], 4, || false).unwrap());
    assert_eq!(whole.get("before").get("exact_utf8_text").text(), "😀");
}

#[test]
fn empty_captures_are_identical_and_a_duplicate_can_share_backing() {
    let (mut d, a, b) = setup(b"", b""); let comparison = prepare(&mut d, a, b);
    assert_eq!(comparison.relation(), ComparisonRelation::Identical);
    assert!(comparison.spans(&d, 3, 1).unwrap().is_empty());
    assert!(json(&comparison.page(&mut d, 3, 1, 0, 1, || false).unwrap()).get("spans").array().is_empty());
    assert_eq!(comparison.select(&mut d, 3, 4, 1, 0, ComparisonSide::Before, || false), Err(DeskComparisonError::MissingSpan));
    let clone = d.apply(3, 4, DeskCommand::Duplicate(a), || false).unwrap().active.unwrap();
    let same = prepare(&mut d, a, clone); assert_eq!(same.relation(), ComparisonRelation::Identical);
    assert!(std::ptr::eq(d.model().source(a, 4).unwrap().bytes(), d.model().source(clone, 4).unwrap().bytes()));
}

#[test]
fn replacing_either_pane_invalidates_old_comparison_navigation() {
    let (mut d, a, b) = setup(b"before", b"after"); let comparison = prepare(&mut d, a, b);
    d.adopt(3, 4, source(3, b"replacement"), 0, None, || false).unwrap();
    assert_eq!(comparison.select(&mut d, 4, 5, 1, 0, ComparisonSide::Before, || false), Err(DeskComparisonError::Analysis(ComparisonError::Stale)));
    assert_eq!(d.model().revision(), 4); assert_eq!(d.model().source(b, 4).unwrap().bytes(), b"replacement");
    d.apply(4, 5, DeskCommand::Back, || false).unwrap();
    assert!(comparison.validate_sources(&d, 5).is_ok());
    d.apply(5, 6, DeskCommand::Close(a), || false).unwrap();
    assert_eq!(comparison.validate_sources(&d, 6), Err(DeskComparisonError::Desk(DeskSessionError::Desk(DeskError::MissingPane))));
}

#[test]
fn stale_generations_limits_and_cancellation_preserve_selection_and_queries() {
    let (mut d, a, b) = setup(b"old needle", b"new needle"); let comparison = prepare(&mut d, a, b);
    d.search(3, b, 1, "needle", 10, 100, || false).unwrap();
    assert!(matches!(DeskComparison::prepare(&mut d, 3, a, b, 2, DeskComparisonLimits::default(), || true), Err(e) if e.is_canceled()));
    assert!(matches!(DeskComparison::prepare(&mut d, 3, a, b, 2,
        DeskComparisonLimits { max_source_bytes: 1, ..Default::default() }, || false), Err(DeskComparisonError::Analysis(ComparisonError::Limits))));
    assert_eq!(comparison.select(&mut d, 3, 4, 2, 0, ComparisonSide::After, || false), Err(DeskComparisonError::Analysis(ComparisonError::Stale)));
    assert_eq!(comparison.select(&mut d, 2, 4, 1, 0, ComparisonSide::After, || false), Err(DeskComparisonError::Desk(DeskSessionError::Desk(DeskError::StaleRevision))));
    assert_eq!(d.model().revision(), 3); assert_eq!(d.accepted_query(), Some(1));
    assert!(comparison.page(&mut d, 3, 1, 0, 128, || false).is_ok());
}

#[test]
fn cancellation_at_final_prepare_checkpoint_does_not_move_either_pane() {
    let (mut probe, a, b) = setup(b"old", b"new"); let mut calls = 0;
    DeskComparison::prepare(&mut probe, 3, a, b, 1, DeskComparisonLimits::default(), || { calls += 1; false }).unwrap();
    let (mut d, a, b) = setup(b"old", b"new"); let mut seen = 0;
    assert!(matches!(DeskComparison::prepare(&mut d, 3, a, b, 1, DeskComparisonLimits::default(), || { seen += 1; seen == calls }), Err(e) if e.is_canceled()));
    assert_eq!(d.model().revision(), 3); assert_eq!(d.model().location(a, 3).unwrap().selection, None);
    assert_eq!(d.model().location(b, 3).unwrap().selection, None);
}

#[test]
fn same_pane_is_rejected_but_different_panes_need_not_share_a_logical_file_id() {
    let (mut d, a, b) = setup(b"alpha", b"beta");
    assert!(matches!(DeskComparison::prepare(&mut d, 3, a, a, 1, DeskComparisonLimits::default(), || false), Err(DeskComparisonError::SamePane)));
    let comparison = prepare(&mut d, a, b); let page = json(&comparison.page(&mut d, 3, 1, 0, 128, || false).unwrap());
    assert_ne!(page.get("before_source").get("file_id"), page.get("after_source").get("file_id"));
    assert_eq!(page.get("alignment_semantics").text(), "deterministic-not-identity-proof");
}


fn anchored(a: &[u8], b: &[u8], start: u64, end: u64) -> (DeskSession, DeskPaneId, u64) {
    let (mut desk, before, after) = setup(a, b);
    let selected = ByteRange::new(ByteOffset::new(start), ByteOffset::new(end)).unwrap();
    desk.apply(3, 4, DeskCommand::Navigate { pane: before, offset: start, selection: Some(selected) }, || false).unwrap();
    let bookmark = desk.apply(4, 5, DeskCommand::Annotate {
        pane: before, label: "Keep this".into(), body: "Personal\0note\r\n".into(),
    }, || false).unwrap().created_bookmark.unwrap();
    desk.apply(5, 6, DeskCommand::Close(before), || false).unwrap();
    (desk, after, bookmark)
}

#[test]
fn guided_reattachment_uses_closed_bookmarks_capture_without_mutating_any_personal_state() {
    let (mut desk, after, bookmark) = anchored(b"head saved tail\n", b"new head saved tail\n", 5, 10);
    let original = desk.model().bookmarks()[0].location();
    let pane_before = desk.model().location(after, 6).unwrap();
    let history = desk.model().history().to_vec();
    let response = desk.suggest_bookmark_reattachment(6, bookmark, 1, after, DeskComparisonLimits {
        max_source_bytes: 4 * 1024 * 1024, ..Default::default()
    }, || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_OK);
    let value = json(&response);
    assert_eq!(value.get("command").text(), "suggest-reattachment");
    assert_eq!(value.get("outcome").text(), "mapped");
    assert_eq!(value.get("original_range").get("start").number(), 5);
    assert_eq!(value.get("target_range").get("start").number(), 9);
    assert_eq!(value.get("target_range").get("end").number(), 14);
    assert_eq!(value.get("before_source").get("file_id").number(), 1);
    assert_eq!(value.get("after_source").get("file_id").number(), 2);
    assert_eq!(value.get("alignment_semantics").text(), "deterministic-not-identity-proof");
    assert!(!value.get("source_reopened").flag());
    assert_eq!(value.get("additional_source_bytes_read").number(), 0);
    assert!(value.get("before_preview").get("text").text().starts_with("saved"));
    assert!(value.get("after_preview").get("text").text().starts_with("saved"));
    assert_eq!(desk.model().revision(), 6); assert_eq!(desk.model().last_attempt(), 6);
    assert_eq!(desk.model().bookmarks()[0].location(), original);
    assert_eq!(desk.model().bookmarks()[0].body(), "Personal\0note\r\n");
    assert_eq!(desk.model().bookmarks()[0].update_sequence(), 1);
    assert_eq!(desk.model().location(after, 6).unwrap(), pane_before);
    assert_eq!(desk.model().history(), history.as_slice());
}

#[test]
fn guided_mapping_excludes_changed_and_unresolved_ranges_but_can_use_a_verified_partial_edge() {
    for (start, end, max_work, max_edits, outcome, complete) in [
        (5, 8, 1024, 256, "changed", true),
        (5, 8, 1024, 0, "unresolved", false),
        (9, 13, 1024, 0, "mapped", false),
        (9, 13, 0, 256, "unresolved", false),
    ] {
        let (mut desk, after, bookmark) = anchored(b"head old tail", b"head NEW tail", start, end);
        let value = json(&desk.suggest_bookmark_reattachment(6, bookmark, 1, after,
            DeskComparisonLimits { max_work, max_edit_distance: max_edits, ..Default::default() }, || false).unwrap());
        assert_eq!(value.get("outcome").text(), outcome);
        assert_eq!(value.get("comparison_complete").flag(), complete);
        if outcome == "mapped" {
            assert_eq!(value.get("target_range").get("start").number(), 9);
            assert_eq!(value.get("comparison_quality").text(), "edit-limit");
        } else {
            assert_eq!(value.get("target_range"), &Json::Null);
            assert_eq!(value.get("after_preview"), &Json::Null);
        }
        assert_eq!(desk.model().revision(), 6); assert_eq!(desk.model().last_attempt(), 6);
    }
}

#[test]
fn guided_mapping_preserves_utf16_byte_coordinates_and_bounds_long_selection_previews() {
    fn utf16(text: &str) -> Vec<u8> {
        let mut bytes = vec![0xff, 0xfe]; bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes)); bytes
    }
    let (mut desk, after, bookmark) = anchored(&utf16("head saved\r\n"), &utf16("new head saved\r\n"), 12, 22);
    let value = json(&desk.suggest_bookmark_reattachment(6, bookmark, 1, after, DeskComparisonLimits::default(), || false).unwrap());
    assert_eq!(value.get("target_range").get("start").number(), 20);
    assert_eq!(value.get("target_range").get("end").number(), 30);
    assert!(value.get("before_preview").get("text").text().starts_with("saved"));
    assert_eq!(value.get("before_preview").get("selection_window_utf8_range").get("end").number(), 5);
    let bytes = vec![b'x'; 8192];
    let (mut desk, after, bookmark) = anchored(&bytes, &bytes, 0, 8192);
    let value = json(&desk.suggest_bookmark_reattachment(6, bookmark, 1, after, DeskComparisonLimits::default(), || false).unwrap());
    assert_eq!(value.get("outcome").text(), "mapped");
    assert_eq!(value.get("target_range").get("end").number(), 8192);
    assert!(value.get("before_preview").get("text").text().len() <= 4096);
    assert_eq!(value.get("before_preview").get("selection_window_utf8_range"), &Json::Null);
}

#[test]
fn guided_mapping_rejects_stale_note_revision_caps_and_cancellation_without_consuming_an_attempt() {
    let (mut desk, after, bookmark) = anchored(b"saved", b"prefix saved", 0, 5);
    for (expected, sequence, limits, canceled, error) in [
        (5, 1, DeskComparisonLimits::default(), false, DeskComparisonError::Desk(DeskError::StaleRevision.into())),
        (6, 2, DeskComparisonLimits::default(), false, DeskComparisonError::Desk(DeskError::StaleBookmark.into())),
        (6, 1, DeskComparisonLimits { max_source_bytes: 4, ..Default::default() }, false, DeskComparisonError::Analysis(ComparisonError::Limits)),
        (6, 1, DeskComparisonLimits::default(), true, DeskComparisonError::Desk(DeskError::Canceled.into())),
    ] {
        assert_eq!(desk.suggest_bookmark_reattachment(expected, bookmark, sequence, after, limits, || canceled).err(), Some(error));
        assert_eq!(desk.model().revision(), 6); assert_eq!(desk.model().last_attempt(), 6);
        assert_eq!(desk.model().bookmarks()[0].update_sequence(), 1);
    }
}


#[test]
fn guided_mapping_keeps_bom_and_partial_scalar_byte_ranges_separate_from_logical_preview() {
    for bytes in [b"\xff\xfe".as_slice(), b"\xef\xbb\xbfsource", b"\xff\xfea\0b\0"] {
        let selected_end = if bytes.starts_with(b"\xef") { 3 } else { 2 };
        let (mut desk, after, bookmark) = anchored(bytes, bytes, 0, selected_end);
        let value = json(&desk.suggest_bookmark_reattachment(6, bookmark, 1, after,
            DeskComparisonLimits::default(), || false).unwrap());
        assert_eq!(value.get("outcome").text(), "mapped");
        assert_eq!(value.get("target_range").get("start").number(), 0);
        assert_eq!(value.get("target_range").get("end").number(), selected_end);
        assert_eq!(value.get("before_preview").get("content_start").number(), selected_end);
        assert_eq!(value.get("before_preview").get("selection_window_utf8_range"), &Json::Null);
    }
}

#[test]
fn moved_bookmark_is_proposed_only_after_a_unique_exact_passage_search() {
    let old = b"old SMALL preserved region much longer than the note";
    let new = b"new preserved region much longer than the note SMALL!";
    let (mut desk, pane, bookmark) = anchored(old, new, 4, 9);
    let limits = DeskComparisonLimits { max_edit_distance: 0, max_work: 2048, ..Default::default() };
    let page = json(&desk.suggest_bookmark_reattachment(6, bookmark, 1, pane, limits, || false).unwrap());
    assert_eq!(page.get("outcome").text(), "relocated");
    assert_eq!(page.get("passage_search").text(), "unique");
    let at = new.len() as u64 - 6;
    assert_eq!(page.get("target_range").get("start").number(), at);
    assert_eq!(page.get("target_range").get("end").number(), at + 5);
    assert_eq!(page.get("additional_source_bytes_read").number(), 0);
    assert_eq!(desk.model().bookmarks()[0].location().offset, 4);
    assert_eq!(desk.model().revision(), 6);
}

#[test]
fn overlapping_or_partly_scanned_matches_cannot_be_proposed_as_unique() {
    for (target, limit, status) in [
        (&b"xxxxababa!"[..], 120, "multiple"),
        (&b"xxxxaba!---------------"[..], 14, "work-limit"),
        (&b"xxxabb!"[..], 120, "absent"),
    ] {
        let (mut desk, pane, bookmark) = anchored(b"@aba~", target, 1, 4);
        let limits = DeskComparisonLimits { max_edit_distance: 0, max_work: limit, ..Default::default() };
        let p = json(&desk.suggest_bookmark_reattachment(6, bookmark, 1, pane, limits, || false).unwrap());
        assert_eq!(p.get("passage_search").text(), status);
        if status == "multiple" { assert_eq!(p.get("outcome").text(), "ambiguous"); }
        assert_eq!(p.get("target_range"), &Json::Null);
        assert!(p.get("work_units").number() + p.get("passage_work_units").number() <= limit);
    }
}

#[test]
fn moved_passage_verifies_the_tail_beyond_the_matcher_prefix() {
    let mut needle = vec![b'x'; 65_536]; needle.extend_from_slice(b"\xffchosen");
    let mut original = vec![b'@']; original.extend_from_slice(&needle); original.push(b'~');
    let mut target = vec![b'!']; target.extend_from_slice(&needle[..65_536]); target.extend_from_slice(b"\xffother!");
    let at = target.len();
    target.extend_from_slice(&needle); target.push(b'*');
    let (mut desk, pane, bookmark) = anchored(&original, &target, 1, 1 + needle.len() as u64);
    let limits = DeskComparisonLimits { max_edit_distance: 0, ..Default::default() };
    let p = json(&desk.suggest_bookmark_reattachment(6, bookmark, 1, pane, limits, || false).unwrap());
    assert_eq!(p.get("outcome").text(), "relocated");
    assert_eq!(p.get("target_range").get("start").number(), at as u64);
}

#[test]
fn completed_alignment_with_an_unfinished_passage_search_reports_partial() {
    let (mut desk, pane, bookmark) = anchored(b"@aba~", b"xxxxabb!", 1, 4);
    let mut limits = DeskComparisonLimits::default();
    let full = desk.suggest_bookmark_reattachment(6, bookmark, 1, pane, limits, || false).unwrap();
    assert_eq!(full.exit_code(), EXIT_OK);
    let page = json(&full);
    assert_eq!(page.get("passage_search").text(), "absent");
    limits.max_work = page.get("work_units").number();
    let limited = desk.suggest_bookmark_reattachment(6, bookmark, 1, pane, limits, || false).unwrap();
    assert_eq!(limited.exit_code(), EXIT_PARTIAL);
    let page = json(&limited);
    assert!(page.get("comparison_complete").flag());
    assert_eq!(page.get("passage_search").text(), "work-limit");
    assert_eq!(page.get("target_range"), &Json::Null);
    assert_eq!(desk.model().revision(), 6);
}

#[test]
fn copy_pages_enumerate_overlaps_and_preserve_notes_after_pane_closure() {
    let (mut desk, pane, bookmark) = anchored(b"@aaa!", b"aaaaaaaaaa", 1, 4);
    let original = desk.model().bookmarks()[0].location();
    let mut starts = Vec::new();
    let mut cursor = 0;
    loop {
        let r = desk.bookmark_copies(6, bookmark, 1, pane, cursor, 1024, || false).unwrap();
        let page = json(&r);
        assert_eq!(page.get("start_byte").number(), cursor);
        assert!(page.get("before_preview").get("text").text().contains("aaa"));
        assert_eq!(page.get("additional_source_bytes_read").number(), 0);
        for row in page.get("copies").array() {
            let at = row.get("range").get("start").number();
            assert_eq!(row.get("range").get("end").number(), at + 3);
            assert!(row.get("preview").get("text").text().contains("aaa"));
            assert_eq!(row.get("preview").get("selection_window_utf8_range").get("start").number(), at);
            starts.push(at);
        }
        if page.get("next_start_byte") == &Json::Null { assert_eq!(r.exit_code(), EXIT_OK); break; }
        let next = page.get("next_start_byte").number();
        assert!(next > cursor); cursor = next;
        assert_eq!(r.exit_code(), EXIT_PARTIAL);
    }
    assert_eq!(starts, (0..8).collect::<Vec<_>>());
    assert_eq!(desk.model().bookmarks()[0].location(), original);
    assert_eq!(desk.model().last_attempt(), 6);
    for (seq, start, cancel) in [(2, 0, false), (1, 11, false), (1, 0, true)] {
        assert!(desk.bookmark_copies(6, bookmark, seq, pane, start, 1024, || cancel).is_err());
    }
}

#[test]
fn copy_search_resumes_across_a_work_cutoff_without_skipping_matches() {
    let (mut desk, pane, id) = anchored(b"abc", b"xabcxxabc", 0, 3);
    let mut cursor = 0;
    let mut matches = Vec::new();
    for _ in 0..10 {
        let page = json(&desk.bookmark_copies(6, id, 1, pane, cursor, 6, || false).unwrap());
        matches.extend(page.get("copies").array().iter().map(|row| row.get("range").get("start").number()));
        if page.get("next_start_byte") == &Json::Null { break; }
        let next = page.get("next_start_byte").number(); assert!(next > cursor); cursor = next;
    }
    assert_eq!(matches, vec![1, 6]);
    let limited = json(&desk.bookmark_copies(6, id, 1, pane, 1, 0, || false).unwrap());
    assert!(limited.get("work_limited").flag());
    assert_eq!(limited.get("next_start_byte").number(), 1);
}
