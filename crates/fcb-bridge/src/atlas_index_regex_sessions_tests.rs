#![forbid(unsafe_code)]

use super::*;
use crate::reader_sessions::Command as ReaderCommand;
use std::{fs, path::PathBuf};

fn root(source: &[u8]) -> PathBuf {
    let path = std::env::temp_dir().join(format!("fcb-index-regex-registry-{}-{}", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
    fs::create_dir_all(&path).unwrap();
    fs::write(path.join("source.rs"), source).unwrap();
    path
}

fn open(table: &AtlasSessions, path: &std::path::Path) -> u64 {
    let handle = table.create().unwrap();
    table.open(handle, path, AtlasSessionOptions::default(), || false).unwrap();
    table.execute_index(handle, IndexCommand::Prepare { generation: 1,
        options: AtlasIndexOptions { max_files: 100, max_file_bytes: 8192,
            max_source_bytes: 65536, max_index_grams: 0 } }, || false).unwrap();
    handle
}

fn command<'a>(generation: u64, scope: &'a AtlasSearchScope) -> IndexCommand<'a> {
    IndexCommand::BeginRegex { generation, index_generation: 1, pattern: r"cat\d+", scope,
        result_offset: 0, max_matches: 10, max_scan_bytes: 65536, max_transitions: 1_000_000 }
}

fn query(table: &AtlasSessions, handle: u64, generation: u64) -> String {
    table.execute_index(handle, command(generation, &AtlasSearchScope::all()), || false).unwrap();
    for _ in 0..100 {
        let page = table.execute(handle, Command::SearchStep { generation }, || false).unwrap();
        if page.as_str().contains("\"search_in_progress\":false") { return page.as_str().to_owned(); }
    }
    panic!("bounded regex registry query did not finish");
}

fn page(table: &AtlasSessions, handle: u64, generation: u64) -> String {
    table.execute(handle, Command::SearchPage { generation, start: 0, limit: 64 }, || false)
        .unwrap().as_str().to_owned()
}

#[test]
fn indexed_regex_query_uses_retained_sources_and_independent_reader_lifetimes() {
    let table = AtlasSessions::new();
    let readers = ReaderSessions::new();
    let path = root(b"cat1 cat22");
    let handle = open(&table, &path);
    fs::write(path.join("source.rs"), b"replacement with no occurrence").unwrap();
    let found = query(&table, handle, 2);
    assert!(found.contains("\"matches_seen\":\"2\""), "{found}");
    assert!(found.contains("\"source_bytes_read\":\"0\""), "{found}");
    let reader = readers.create().unwrap();
    let linked = table.open_search_reader(handle, &readers, reader, 2, 2, || false).unwrap();
    assert!(linked.as_str().contains("\"source_reopened\":false"));
    table.execute_index(handle, IndexCommand::Clear { generation: 3 }, || false).unwrap();
    assert!(page(&table, handle, 2).contains("\"matched_text\":\"cat22\""));
    table.close(handle).unwrap();
    let copied = readers.execute(reader, ReaderCommand::CopyRange { start: 5, end: 10 }, || false).unwrap();
    assert!(copied.as_str().contains("\"original_hex\":\"6361743232\""));
    readers.close(reader).unwrap();
}

#[test]
fn indexed_regex_cancellation_keeps_previous_query_and_reusable_index() {
    let table = AtlasSessions::new();
    let handle = open(&table, &root(b"cat1 cat22"));
    query(&table, handle, 2);
    table.execute_index(handle, command(3, &AtlasSearchScope::all()), || false).unwrap();
    let mut canceled = false;
    let result = table.execute(handle, Command::SearchStep { generation: 3 }, || {
        if !canceled { table.cancel(handle).unwrap(); canceled = true; }
        false
    });
    assert!(canceled);
    assert_eq!(result.err(), Some(AccessError::Canceled));
    assert!(page(&table, handle, 2).contains("\"matches_seen\":\"2\""));
    assert!(query(&table, handle, 4).contains("\"matches_seen\":\"2\""));
    table.close(handle).unwrap();
}

#[test]
fn indexed_regex_busy_and_equal_generation_owners_do_not_alias() {
    let table = AtlasSessions::new();
    let a = open(&table, &root(b"cat1"));
    let b = open(&table, &root(b"no matching capture"));
    let cell = table.get(a).unwrap();
    let locked = lock(&cell.state).unwrap();
    let blocked = table.execute_index(a, command(2, &AtlasSearchScope::all()), || false);
    assert_eq!(blocked.err(), Some(AccessError::Busy));
    assert!(query(&table, b, 2).contains("\"matches_seen\":\"0\""));
    drop(locked);
    drop(cell);
    assert!(query(&table, a, 2).contains("\"matches_seen\":\"1\""));
    table.close(a).unwrap();
    assert!(query(&table, b, 3).contains("\"matches_seen\":\"0\""));
    table.close(b).unwrap();
}

#[test]
fn indexed_regex_close_holds_source_permit_until_the_call_drains() {
    let table = AtlasSessions::new();
    let handle = open(&table, &root(b"cat1"));
    let others: Vec<_> = (1..MAX_ATLAS_SESSIONS).map(|_| table.create().unwrap()).collect();
    let mut closed = false;
    let result = table.execute_index(handle, command(2, &AtlasSearchScope::all()), || {
        if !closed {
            table.close(handle).unwrap();
            closed = true;
            assert_eq!(table.create().err(), Some(AccessError::Capacity));
        }
        false
    });
    assert!(closed);
    assert_eq!(result.err(), Some(AccessError::Closed));
    let replacement = table.create().unwrap();
    assert_ne!(replacement, handle);
    table.close(replacement).unwrap();
    for other in others { table.close(other).unwrap(); }
}
