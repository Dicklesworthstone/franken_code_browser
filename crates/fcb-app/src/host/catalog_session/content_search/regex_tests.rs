#![forbid(unsafe_code)]

//! Continuous Regex shares the progressive scanner's real discovery and file
//! reads. These cases keep work, per-hit evidence and partial coverage distinct.

use super::*;
use super::tests::{counted, finish, fixture, owner, utf16};
use std::fs;

const WORK: u64 = 64 * 1024 * 1024;

fn number(response: &HostResponse, key: &str) -> u64 {
    let prefix = format!("\"{key}\":\"");
    response.as_str().split_once(&prefix).unwrap().1.split('"').next().unwrap().parse().unwrap()
}
fn work(session: &mut CatalogContentSearchSession) -> u64 {
    number(&session.info(|| false).unwrap(), "regex_transitions")
}
fn spelling<'a>(session: &'a CatalogContentSearchSession, hit: &Hit) -> &'a str {
    &session.matched_text[hit.text_start..hit.text_start + hit.text_len]
}
fn witness<'a>(session: &'a CatalogContentSearchSession, hit: &Hit) -> &'a [u8] {
    &session.witnesses[hit.witness_start..hit.witness_start + hit.witness_len]
}

#[test]
fn regex_streams_beyond_one_mebibyte_and_preserves_distinct_witnesses_after_live_edits() {
    let root = fixture("regex-large");
    let path = root.join("large.rs");
    let mut bytes = vec![b'x'; 1024 * 1024 + 1024];
    let late = bytes.len() - 10;
    bytes[16_382..16_386].copy_from_slice(b"id12");
    bytes[late..late + 5].copy_from_slice(b"id345");
    fs::write(&path, &bytes).unwrap();
    let pattern = r"id[0-9]{2,3}";
    let mut session = CatalogContentSearchSession::open_regex(owner(78401), &root, 7,
        pattern, counted(), WORK, || false).unwrap();
    assert_eq!(session.io.bytes_read, 0);
    assert_eq!(session.options.mode, CatalogContentSearchMode::Regex);
    finish(&mut session);
    assert!(session.complete()); assert_eq!(session.matches_seen, 2);
    assert_eq!(session.io.bytes_read, bytes.len() as u64);
    assert_eq!(session.witnesses, b"id12id345");
    assert_eq!(session.matched_text, "id12id345");
    assert_eq!(session.hits.iter().map(|hit| (hit.range.start().get(), hit.range.end().get()))
        .collect::<Vec<_>>(), [(16_382, 16_386), (late as u64, late as u64 + 5)]);
    assert_ne!(session.hits[0].digest, session.hits[1].digest);
    let report = session.info(|| false).unwrap();
    for expected in ["\"mode\":\"decoded-text-regex\"", "\"capture_kind\":\"match-witnesses-with-context\"",
        "\"regex_pattern\":\"id[0-9]{2,3}\"", "\"regex_syntax\":\"fcb-bounded-regex/1\"",
        "\"match_semantics\":\"leftmost-longest-nonoverlapping\"", "\"anchor_scope\":\"observed-stream\""] {
        assert!(report.as_str().contains(expected), "missing {expected}");
    }
    assert_eq!(number(&report, "max_regex_work"), WORK);
    assert!(number(&report, "regex_transitions") > 0);
    assert_eq!(number(&report, "retained_witness_bytes"), 9);
    let io = session.io; let revision = session.revision;
    fs::write(&path, b"the live source changed").unwrap();
    for (index, text) in ["id12", "id345"].into_iter().enumerate() {
        let hit = &session.hits[index];
        assert_eq!(spelling(&session, hit), text);
        assert_eq!(witness(&session, hit), text.as_bytes());
        let (start, end) = hit.context_original.as_usize_bounds().unwrap();
        assert_eq!(&session.contexts[hit.context_start..hit.context_start + hit.context_len], &bytes[start..end]);
        let retained = session.hit(7, revision, index, || false).unwrap();
        assert!(retained.as_str().contains(&format!("\"text\":\"{text}\"")));
        assert!(retained.as_str().contains("\"additional_source_bytes_read\":\"0\""));
        let excerpt = session.retained_excerpt(7, revision, index, || false).unwrap();
        assert_eq!(excerpt.extent().bytes(), &bytes[start..end]);
        drop(excerpt);
    }
    assert_eq!(session.io, io);
}

#[test]
fn regex_utf16_nul_and_surrogate_splits_keep_exact_variable_byte_ranges() {
    for (index, (little, bom)) in [(true, true), (false, true), (true, false), (false, false)].into_iter().enumerate() {
        let root = fixture("regex-utf16");
        // BOM + 8190 units, or 8191 units without BOM, puts the high surrogate
        // in the final two bytes of the first 16 KiB input block.
        let text = format!("{}🦀id12 \0 🦀id345", "x".repeat(if bom { 8190 } else { 8191 }));
        let encoded = utf16(&text, little);
        let bytes = if bom { encoded } else { encoded[2..].to_vec() };
        fs::write(root.join("source.rs"), &bytes).unwrap();
        let encoding = if bom { Encoding::Auto } else if little { Encoding::Utf16Le } else { Encoding::Utf16Be };
        let mut session = CatalogContentSearchSession::open_regex_with_encoding(owner(78410 + index as u64),
            &root, 7, r"🦀id[0-9]{2,3}|\0", counted(), CatalogDiscoveryPolicy::RepositoryRules,
            encoding, WORK, || false).unwrap();
        finish(&mut session);
        assert!(session.complete()); assert_eq!(session.matches_seen, 3);
        assert_eq!(session.hits.iter().map(|hit| (hit.range.start().get(), hit.range.end().get()))
            .collect::<Vec<_>>(), [(16_382, 16_394), (16_396, 16_398), (16_400, 16_414)]);
        assert_eq!(session.matched_text, "🦀id12\0🦀id345");
        assert_eq!(session.witnesses, utf16("🦀id12\0🦀id345", little)[2..]);
        assert_eq!(session.io.bytes_read, bytes.len() as u64);
        for (position, text) in ["🦀id12", "\0", "🦀id345"].into_iter().enumerate() {
            let hit = &session.hits[position];
            assert_eq!(spelling(&session, hit), text);
            assert_eq!(witness(&session, hit), &utf16(text, little)[2..]);
            assert_eq!(hit.file.encoding, Some(if little { DetectedEncoding::Utf16Le } else { DetectedEncoding::Utf16Be }));
            let io = session.io;
            let retained = session.hit(7, session.revision, position, || false).unwrap();
            assert!(retained.as_str().contains("\"additional_source_bytes_read\":\"0\""));
            assert_eq!(session.io, io);
        }
    }
}

#[test]
fn regex_work_is_shared_across_files_and_reported_while_a_file_is_still_active() {
    let reference = fixture("regex-work-reference");
    let text = b"r1 ".repeat(1024);
    fs::write(reference.join("one.rs"), &text).unwrap();
    let mut single = CatalogContentSearchSession::open_regex(owner(78420), &reference, 7,
        "r[0-9]", counted(), WORK, || false).unwrap();
    finish(&mut single); assert!(single.complete());
    let one_file_work = work(&mut single);
    assert!(one_file_work > 1);
    let allowance = one_file_work + one_file_work / 2;
    let root = fixture("regex-work-shared");
    for name in ["a.rs", "b.rs", "c.rs"] { fs::write(root.join(name), &text).unwrap(); }
    let mut session = CatalogContentSearchSession::open_regex(owner(78421), &root, 7,
        "r[0-9]", counted(), allowance, || false).unwrap();
    let mut previous = 0; let mut active_work_observed = false;
    for _ in 0..10_000 {
        if !session.more() { break; }
        let report = session.advance(7, session.revision, 1, || false).unwrap();
        let spent = number(&report, "regex_transitions");
        assert!(spent >= previous && spent <= allowance);
        if session.examined == 0 && session.active.is_some() && spent > 0 { active_work_observed = true; }
        previous = spent;
    }
    assert!(active_work_observed, "active work must appear before file publication");
    assert!(!session.more()); assert!(!session.complete());
    assert_eq!(session.stop_reason.unwrap().code(), "regex-work-limit");
    assert_eq!(session.examined, 2, "a fresh per-file budget would incorrectly finish all three files");
    assert_eq!(work(&mut session), allowance);
    assert!(session.matches_seen >= 1024 && session.matches_seen < 3072);
    assert!(session.io.bytes_read <= 2 * text.len() as u64);
    let final_reply = session.info(|| false).unwrap();
    assert!(final_reply.as_str().contains("\"match_count_complete\":false"));
    assert!(final_reply.as_str().contains("\"stop_reason\":\"regex-work-limit\""));
}

#[test]
fn regex_zero_work_can_finish_empty_members_and_excluded_paths_spend_no_work() {
    let root = fixture("regex-zero-empty");
    fs::write(root.join("empty.rs"), b"").unwrap();
    fs::write(root.join("also-empty.rs"), b"").unwrap();
    fs::write(root.join("excluded.txt"), b"r1").unwrap();
    let options = CatalogContentSearchOptions { scope: AtlasSearchScope::from_csv(Some("rs"), None).unwrap(), ..counted() };
    let mut empty = CatalogContentSearchSession::open_regex(owner(78430), &root, 7,
        "r[0-9]", options.clone(), 0, || false).unwrap();
    finish(&mut empty);
    assert!(empty.complete()); assert_eq!(empty.examined, 2); assert_eq!(empty.excluded, 1);
    assert_eq!(empty.io.bytes_read, 0); assert_eq!(work(&mut empty), 0);

    fs::write(root.join("empty.rs"), b"r1").unwrap();
    let mut zero = CatalogContentSearchSession::open_regex(owner(78431), &root, 7,
        "r[0-9]", options.clone(), 0, || false).unwrap();
    finish(&mut zero);
    assert!(!zero.complete()); assert_eq!(zero.stop_reason.unwrap().code(), "regex-work-limit");
    assert_eq!(zero.matches_seen, 0); assert_eq!(work(&mut zero), 0);

    let mut reference = CatalogContentSearchSession::open_regex(owner(78432), &root, 7,
        "r[0-9]", options.clone(), WORK, || false).unwrap();
    finish(&mut reference); assert!(reference.complete());
    let exact = work(&mut reference);
    let mut exhausted_exactly = CatalogContentSearchSession::open_regex(owner(78433), &root, 7,
        "r[0-9]", options, exact, || false).unwrap();
    finish(&mut exhausted_exactly);
    assert!(exhausted_exactly.complete(), "zero remaining work is not itself an incomplete file");
    assert_eq!(exhausted_exactly.matches_seen, 1); assert_eq!(exhausted_exactly.excluded, 1);
    assert_eq!(exhausted_exactly.io.bytes_read, 2); assert_eq!(work(&mut exhausted_exactly), exact);
}

#[test]
fn regex_occurrence_windows_count_only_and_stop_on_overflow_keep_distinct_policies() {
    let root = fixture("regex-pages");
    let text: String = (0..300).map(|value| format!("id{value} ")).collect();
    fs::write(root.join("many.rs"), &text).unwrap();
    let pattern = r"id[0-9]{1,3}";
    let mut first = CatalogContentSearchSession::open_regex(owner(78440), &root, 7,
        pattern, CatalogContentSearchOptions::default(), WORK, || false).unwrap();
    finish(&mut first);
    assert_eq!(first.matches_seen, 257); assert_eq!(first.hits.len(), 256);
    assert_eq!(first.stop_reason.unwrap().code(), "match-limit"); assert!(!first.complete());
    let mut options = counted(); options.start_after = 288; options.limits.max_matches = 16;
    let mut later = CatalogContentSearchSession::open_regex(owner(78441), &root, 8,
        pattern, options, WORK, || false).unwrap();
    finish(&mut later);
    assert!(later.complete()); assert_eq!(later.matches_seen, 300); assert_eq!(later.hits.len(), 12);
    assert_eq!(later.hits.first().unwrap().occurrence, 289);
    assert_eq!(later.hits.last().unwrap().occurrence, 300);
    assert_eq!(spelling(&later, later.hits.last().unwrap()), "id299");
    let page = later.page(8, later.revision, 0, 32, || false).unwrap();
    assert!(page.as_str().contains("\"skipped_matches\":\"288\""));
    assert!(page.as_str().contains("\"page_has_more_matches\":false"));
    let mut options = counted(); options.limits.max_matches = 0;
    let mut count = CatalogContentSearchSession::open_regex(owner(78442), &root, 9,
        pattern, options, WORK, || false).unwrap();
    finish(&mut count);
    assert!(count.complete()); assert_eq!(count.matches_seen, 300);
    assert!(count.hits.is_empty() && count.witnesses.is_empty() && count.matched_text.is_empty() && count.contexts.is_empty());
}

#[test]
fn regex_cutoffs_never_invent_eof_and_malformed_suffixes_keep_proven_prefixes() {
    let root = fixture("regex-eof");
    let path = root.join("source.rs"); fs::write(&path, b"id12x").unwrap();
    let mut options = counted(); options.limits.max_scan_bytes = 4;
    let mut partial = CatalogContentSearchSession::open_regex(owner(78450), &root, 7,
        "id12$", options.clone(), WORK, || false).unwrap();
    finish(&mut partial);
    assert!(!partial.complete()); assert_eq!(partial.matches_seen, 0);
    assert_eq!(partial.stop_reason.unwrap().code(), "byte-limit");
    fs::write(&path, b"id12").unwrap();
    let mut complete = CatalogContentSearchSession::open_regex(owner(78451), &root, 8,
        "id12$", options, WORK, || false).unwrap();
    finish(&mut complete);
    assert!(complete.complete()); assert_eq!(complete.matches_seen, 1);

    let mut malformed = b"id12 ".to_vec(); malformed.extend(vec![b'x'; 32 * 1024]); malformed.push(0xff);
    fs::write(&path, &malformed).unwrap();
    let mut prefix = CatalogContentSearchSession::open_regex(owner(78452), &root, 9,
        "id[0-9]{2}", counted(), WORK, || false).unwrap();
    finish(&mut prefix);
    assert!(!prefix.complete()); assert_eq!(prefix.unsupported, 1); assert_eq!(prefix.incomplete, 1);
    assert_eq!(prefix.matches_seen, 1); assert_eq!(prefix.hits.len(), 1);
    assert_eq!(spelling(&prefix, &prefix.hits[0]), "id12");
    assert_eq!(prefix.hits[0].file.state, StreamReadState::UnsupportedText);
    assert!(prefix.info(|| false).unwrap().as_str().contains("\"match_count_complete\":false"));
}

#[test]
fn regex_admission_replay_and_cancellation_preserve_query_authority() {
    let root = fixture("regex-cancel");
    fs::write(root.join("large.rs"), b"id12 ".repeat(20_000)).unwrap();
    for (pattern, code) in [("a+", "REGEX_UNBOUNDED_MATCH"), ("a?", "REGEX_NULLABLE_PATTERN"),
        ("(?i:a)", "REGEX_UNSUPPORTED_SYNTAX")] {
        let error = CatalogContentSearchSession::open_regex(owner(78460), &root, 7,
            pattern, counted(), WORK, || false).err().unwrap();
        assert_eq!(error.to_string(), code);
    }
    let mut insensitive = counted(); insensitive.scope = insensitive.scope.with_case_sensitive(false);
    assert!(matches!(CatalogContentSearchSession::open_regex(owner(78461), &root, 7,
        "id12", insensitive, WORK, || false), Err(CatalogContentSearchError::InvalidLimits)));
    assert!(matches!(CatalogContentSearchSession::open_regex(owner(78461), &root, 7,
        "id12", counted(), MAX_CATALOG_STREAM_REGEX_TRANSITIONS + 1, || false), Err(CatalogContentSearchError::InvalidLimits)));

    let mut session = CatalogContentSearchSession::open_regex(owner(78462), &root, 7,
        "id[0-9]{2}", counted(), WORK, || false).unwrap();
    assert!(matches!(session.advance(7, 1, 1, || true), Err(CatalogContentSearchError::Canceled)));
    assert_eq!(session.revision, 1); assert_eq!(session.io.bytes_read, 0);
    session.advance(7, 1, 1, || false).unwrap();
    let accepted = session.revision; let io = session.io; let spent = work(&mut session);
    session.advance(7, 1, 1, || false).unwrap();
    assert_eq!(session.revision, accepted); assert_eq!(session.io, io); assert_eq!(work(&mut session), spent);
    assert!(matches!(session.page(8, accepted, 0, 32, || false), Err(CatalogContentSearchError::StaleQuery)));
    assert!(matches!(session.page(7, accepted - 1, 0, 32, || false), Err(CatalogContentSearchError::StaleRevision)));
    while session.active.is_none() { session.advance(7, session.revision, 1, || false).unwrap(); }
    let mut polls = 0;
    let revision = session.revision;
    assert!(matches!(session.advance(7, revision, 1, || { polls += 1; polls >= 3 }), Err(CatalogContentSearchError::Canceled)));
    assert!(session.canceled && session.hits.is_empty());
    assert!(matches!(session.info(|| false), Err(CatalogContentSearchError::Canceled)));
}
