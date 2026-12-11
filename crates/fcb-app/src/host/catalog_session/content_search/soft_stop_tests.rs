#![forbid(unsafe_code)]

//! Soft stop publishes proved active-source evidence without treating a pause
//! or read boundary as EOF. Hard cancellation retains its separate authority.

use super::*;
use super::tests::{counted, fixture, owner, utf16};
use std::fs;

#[test]
fn stopping_active_regex_keeps_exact_utf8_utf16_and_nul_evidence_without_more_work() {
    for (index, encoding) in [Encoding::Utf8, Encoding::Utf16Le, Encoding::Utf16Be].into_iter().enumerate() {
        let root = fixture("soft-stop-regex");
        let path = root.join("large.rs");
        let source = format!(" id12 \0 id345 {}", "x".repeat(512 * 1024));
        let bytes = match encoding {
            Encoding::Utf16Le => utf16(&source, true)[2..].to_vec(),
            Encoding::Utf16Be => utf16(&source, false)[2..].to_vec(),
            _ => source.as_bytes().to_vec(),
        };
        fs::write(&path, &bytes).unwrap();
        let mut session = CatalogContentSearchSession::open_regex_with_encoding(owner(78500 + index as u64),
            &root, 7, r"id[0-9]{2,3}|\0", counted(), CatalogDiscoveryPolicy::RepositoryRules,
            encoding, 64 * 1024 * 1024, || false).unwrap();
        for _ in 0..1000 {
            session.advance(7, session.revision, 1, || false).unwrap();
            if session.regex_transitions > 0 { break; }
        }
        assert!(session.regex_transitions > 0);
        assert_eq!(session.active.as_ref().unwrap().search.state(), StreamReadState::Pending);
        assert!(session.hits.is_empty());
        assert!(session.io.bytes_read < bytes.len() as u64);
        let before = session.io; let work = session.regex_transitions; let prior_revision = session.revision;
        let stopped = session.stop(7, || false).unwrap();
        assert_eq!(session.io, before); assert_eq!(session.regex_transitions, work);
        assert!(session.active.is_none() && session.finished.is_none() && !session.more());
        assert_eq!(session.examined, 1); assert_eq!(session.incomplete, 1);
        assert_eq!(session.matches_seen, 3); assert_eq!(session.hits.len(), 3);
        assert!(!session.complete());
        assert!(stopped.as_str().contains("\"stop_reason\":\"user-stopped\""));
        assert!(stopped.as_str().contains("\"file_state\":\"user-stopped\""));
        assert!(stopped.as_str().contains("\"match_count_complete\":false"));
        assert!(stopped.as_str().contains("\"selection_available\":true"));
        assert!(matches!(session.page(7, prior_revision, 0, 32, || false), Err(CatalogContentSearchError::StaleRevision)));
        let revision = session.revision;
        fs::write(&path, b"live source replaced after stopping").unwrap();
        for (position, expected) in ["id12", "\0", "id345"].into_iter().enumerate() {
            let hit = &session.hits[position];
            assert_eq!(hit.file.state, StreamReadState::UserStopped); assert!(!hit.file.complete);
            assert_eq!(&session.matched_text[hit.text_start..hit.text_start + hit.text_len], expected);
            let (start, end) = hit.range.as_usize_bounds().unwrap();
            assert_eq!(&session.witnesses[hit.witness_start..hit.witness_start + hit.witness_len], &bytes[start..end]);
            let original = hit.context_original;
            let retained = session.hit(7, revision, position, || false).unwrap();
            assert!(retained.as_str().contains("\"additional_source_bytes_read\":\"0\""));
            assert!(retained.as_str().contains("\"regex_revalidated\":false"));
            let excerpt = session.retained_excerpt(7, revision, position, || false).unwrap();
            let (start, end) = original.as_usize_bounds().unwrap();
            assert_eq!(excerpt.extent().bytes(), &bytes[start..end]);
        }
        let repeated = session.stop(7, || false).unwrap();
        assert_eq!(session.revision, revision); assert_eq!(session.io, before);
        assert_eq!(session.regex_transitions, work); assert_eq!(session.matches_seen, 3);
        assert_eq!(stopped.as_str(), repeated.as_str());
        assert!(matches!(session.advance(7, revision, 1, || false), Err(CatalogContentSearchError::NoMoreResults)));
    }
}

#[test]
fn stopping_retains_a_partial_context_suffix_without_reading_the_unobserved_bytes() {
    let root = fixture("soft-stop-context");
    let mut bytes = vec![b'x'; 64 * 1024];
    bytes[16_378..16_384].copy_from_slice(b"needle");
    fs::write(root.join("large.rs"), &bytes).unwrap();
    let mut session = CatalogContentSearchSession::open(owner(78510), &root, 7,
        "needle", counted(), || false).unwrap();
    for _ in 0..100 {
        session.advance(7, session.revision, 1, || false).unwrap();
        if session.io.bytes_read > 0 { break; }
    }
    assert_eq!(session.io.bytes_read, 16 * 1024);
    let before = session.io;
    session.stop(7, || false).unwrap();
    assert_eq!(session.io, before); assert_eq!(session.hits.len(), 1);
    let hit = &session.hits[0];
    assert_eq!(hit.context_original.end().get(), 16 * 1024);
    assert!(hit.context_requested.end() > hit.context_original.end());
    let (start, end) = hit.context_original.as_usize_bounds().unwrap();
    assert_eq!(&session.contexts[hit.context_start..hit.context_start + hit.context_len], &bytes[start..end]);
    let witness = session.hit(7, session.revision, 0, || false).unwrap();
    assert!(witness.as_str().contains("\"original_hex\":\"6e6565646c65\""));
    assert!(witness.as_str().contains("\"complete\":false"));
    assert_eq!(session.io, before);
}

#[test]
fn stopping_a_prefix_never_completes_pending_regex_or_identifier_boundaries() {
    let root = fixture("soft-stop-boundary");
    let mut bytes = vec![b' '; 64 * 1024];
    bytes[16_378..16_384].copy_from_slice(b"needle");
    bytes[16_384..16_389].copy_from_slice(b"_tail");
    fs::write(root.join("large.rs"), &bytes).unwrap();
    for (index, pattern) in ["needle$", r"\bneedle\b"].into_iter().enumerate() {
        let mut session = CatalogContentSearchSession::open_regex(owner(78520 + index as u64), &root, 7,
            pattern, counted(), 64 * 1024 * 1024, || false).unwrap();
        for _ in 0..1000 {
            session.advance(7, session.revision, 1, || false).unwrap();
            if session.io.scanned_bytes == 16 * 1024 { break; }
        }
        assert_eq!(session.io.scanned_bytes, 16 * 1024, "the pending boundary must actually reach the matcher");
        assert_eq!(session.io.bytes_read, 16 * 1024, "do not read the scalar that resolves the boundary");
        let before = session.io; let work = session.regex_transitions;
        session.stop(7, || false).unwrap();
        assert_eq!(session.io, before); assert_eq!(session.regex_transitions, work);
        assert_eq!(session.matches_seen, 0); assert!(session.hits.is_empty()); assert!(!session.complete());
    }
    let mut options = counted(); options.mode = CatalogContentSearchMode::Occurrences;
    let mut session = CatalogContentSearchSession::open(owner(78522), &root, 7, "needle", options, || false).unwrap();
    for _ in 0..100 {
        session.advance(7, session.revision, 1, || false).unwrap();
        if session.io.bytes_read > 0 { break; }
    }
    let before = session.io;
    session.stop(7, || false).unwrap();
    assert_eq!(session.io, before); assert_eq!(session.matches_seen, 0); assert!(session.hits.is_empty());
    assert_eq!(session.incomplete, 1);
}
