#![forbid(unsafe_code)]
#![cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]

mod support;
#[path = "support/saved_desk.rs"] mod fixture;
use fixture::{Fixture, entry};
use support::{Json, parse};
use std::{ffi::OsString, fs, path::Path, os::unix::ffi::OsStrExt};
use fcb::search::trail::TrailView;
use fcb_app::{run, EXIT_OK, EXIT_ERROR, EXIT_CANCELED};

const SOURCE: &[u8] = b"fn alpha() {}\nfn beta() {}\n";
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
fn path_hex(path: &Path) -> String { hex(path.as_os_str().as_bytes()) }
fn invoke(script: &str) -> (u8, Vec<Json>) {
    let args: Vec<OsString> = vec!["desk".into(), "--stdio".into()];
    let mut input = script.as_bytes(); let mut out = Vec::new(); let mut err = Vec::new();
    let exit = run(&args, &mut input, &mut out, &mut err, || false);
    assert!(err.is_empty(), "{}", String::from_utf8_lossy(&err));
    let rows = out.split(|byte| *byte == b'\n').filter(|line| !line.is_empty())
        .map(|line| parse(line).unwrap()).collect();
    (exit, rows)
}
fn result(row: &Json) -> &Json { row.get("result") }
fn write_command(operation: u64, generation: u64, mask: u64, parent: u64, digest: &str,
    title: &str, note: &str, destination: &Path) -> String {
    format!("0\tsaved-trail-context-write\t1\t{operation}\t{generation}\t{mask}\t{parent}\t{digest}\t{}\t{}\t{}\n",
        hex(title.as_bytes()), hex(note.as_bytes()), path_hex(destination))
}

#[test]
fn stdio_context_review_batch_write_receipt_and_attachment_share_exact_source() {
    let f = Fixture::new(&[entry(b"source.rs", SOURCE)], true);
    let destination = f.root.join("review.fcbt");
    let script = format!("0\tsaved-open-hex\t{}\n\
        0\tsaved-trail-context\t1\t11\t0\t3\t8\t16\t33554432\t262144\n\
        0\tsaved-trail-context-page\t1\t11\n{}\
        0\tsaved-trail-write-receipt\t1\t41\n\
        0\tsaved-trail-attach\t1\t7\t{}\n\
        0\tsaved-trail-page\t1\t7\t0\t32\n0\tquit\n",
        path_hex(&f.path), write_command(41, 11, 7, 0, "-", "Reviewed trail", "Selected first", &destination),
        path_hex(&destination));
    let (exit, rows) = invoke(&script); assert_eq!(exit, EXIT_OK); assert_eq!(rows.len(), 8);
    assert_eq!(result(&rows[1]).get("candidate_count").number(), 3);
    assert_eq!(result(&rows[1]).get("source_digest"), result(&rows[2]).get("source_digest"));
    assert_eq!(result(&rows[1]).get("candidates"), result(&rows[2]).get("candidates"));
    assert_eq!(result(&rows[3]).get("added_items").number(), 3);
    assert_eq!(result(&rows[3]), result(&rows[4]));
    assert_ne!(rows[3].get("effect").text(), "none");
    assert_eq!(rows[3].get("saved_trail_generation"), &Json::Null);
    assert_eq!(rows[5].get("saved_trail_generation").number(), 7);
    assert_eq!(result(&rows[6]).get("total_items").number(), 3);
    assert!(rows.iter().all(|row| row.get("accepted_revision").number() == 0));
    let bytes = fs::read(&destination).unwrap(); let trail = TrailView::open(&bytes, || false).unwrap();
    assert_eq!(trail.entry(0).unwrap().rationale, "Selected first");
    assert_eq!(trail.entry(0).unwrap().range.start().get(), 3);
    assert_eq!(trail.entry(0).unwrap().range.end().get(), 8);
    assert!(!f.root.join("source.rs").exists());
}

#[test]
fn stdio_reviewed_append_preserves_parent_and_uses_one_new_immutable_artifact() {
    let f = Fixture::new(&[entry(b"source.rs", SOURCE)], true);
    let initial = f.root.join("initial.fcbt");
    let script = format!("0\tsaved-open-hex\t{}\n0\tsaved-trail-context\t1\t1\t0\t3\t8\t16\t1024\t1024\n{}",
        path_hex(&f.path), write_command(1, 1, 1, 0, "-", "Kept title", "Earlier visit", &initial));
    assert_eq!(invoke(&script).0, EXIT_OK);
    let old = fs::read(&initial).unwrap(); let view = TrailView::open(&old, || false).unwrap();
    let digest = view.digest().to_hex(); let appended = f.root.join("appended.fcbt");
    let script = format!("0\tsaved-open-hex\t{}\n0\tsaved-trail-attach\t1\t7\t{}\n\
        0\tsaved-trail-context\t1\t3\t0\t3\t8\t16\t1024\t1024\n{}\
        0\tsaved-trail-page\t1\t7\t0\t32\n",
        path_hex(&f.path), path_hex(&initial),
        write_command(2, 3, 7, 7, &digest, "Kept title", "Reviewed again", &appended));
    let (exit, rows) = invoke(&script); assert_eq!(exit, EXIT_OK);
    assert_eq!(result(&rows[3]).get("total_items").number(), 4);
    assert_eq!(result(&rows[4]).get("total_items").number(), 1);
    assert_eq!(fs::read(&initial).unwrap(), old);
    let bytes = fs::read(&appended).unwrap(); let trail = TrailView::open(&bytes, || false).unwrap();
    assert_eq!(trail.len(), 4); assert_eq!(trail.entry(0).unwrap().rationale, "Earlier visit");
    assert_eq!(trail.entry(1).unwrap().rationale, "Reviewed again");
    assert_eq!(trail.entry(0).unwrap().range, trail.entry(1).unwrap().range);
}

#[test]
fn stdio_bad_masks_and_stale_reviews_cannot_write_or_hide_budget_omissions() {
    let f = Fixture::new(&[entry(b"source.rs", SOURCE)], true);
    let invalid = f.root.join("invalid.fcbt"); let valid = f.root.join("valid.fcbt");
    let mut script = format!("0\tsaved-open-hex\t{}\n0\tsaved-trail-context\t1\t1\t0\t3\t8\t16\t1024\t5\n",
        path_hex(&f.path));
    for (op, mask) in [(1, 0), (2, 2), (3, 4294967296), (4, 3)] {
        script.push_str(&write_command(op, 1, mask, 0, "-", "T", "", &invalid));
    }
    script.push_str("0\tsaved-trail-context\t1\t2\t0\t3\t8\t16\t1024\t5\n");
    script.push_str(&write_command(5, 1, 1, 0, "-", "T", "", &invalid));
    script.push_str(&write_command(6, 2, 1, 0, "-", "T", "", &valid));
    let (exit, rows) = invoke(&script); assert_eq!(exit, EXIT_ERROR);
    for i in [2, 3, 4, 5, 7] { assert_eq!(rows[i].get("exit_code").number(), EXIT_ERROR as u64); }
    assert!(!invalid.exists()); assert!(valid.exists());
    assert_eq!(rows[8].get("saved_trail_context_generation").number(), 2);
    let bytes = fs::read(&valid).unwrap(); let view = TrailView::open(&bytes, || false).unwrap();
    assert_eq!(view.len(), 1); assert_eq!(view.reference_bytes(), 5);
}

#[test]
fn stdio_hex_framing_preserves_unicode_nul_newlines_raw_paths_and_utf16_ranges() {
    use std::os::unix::ffi::OsStringExt;
    let mut raw = vec![0xff, 0xfe];
    for unit in "fn alpha() {}\r\nfn beta() {}\r\n".encode_utf16() { raw.extend(unit.to_le_bytes()); }
    let f = Fixture::new(&[entry(b"raw-\xff.rs", &raw)], true);
    let destination = f.root.join(OsString::from_vec(b"trail\t\xff.fcbt".to_vec()));
    let title = " 雪\0title\n"; let note = " \r\n\0選択\t ";
    let script = format!("0\tsaved-open-hex\t{}\n0\tsaved-trail-context\t1\t1\t0\t3\t8\t16\t1024\t1024\n{}",
        path_hex(&f.path), write_command(1, 1, 1, 0, "-", title, note, &destination));
    assert_eq!(invoke(&script).0, EXIT_OK);
    let bytes = fs::read(&destination).unwrap(); let trail = TrailView::open(&bytes, || false).unwrap();
    assert_eq!(trail.title(), title); let entry = trail.entry(0).unwrap();
    assert_eq!(entry.rationale, note); assert_eq!(entry.path, b"raw-\xff.rs");
    assert_eq!(entry.range.start().get(), 3); assert_eq!(entry.range.end().get(), 8);
    assert_eq!(entry.source_length, raw.len() as u64);
}

#[test]
fn stdio_cancellation_after_create_or_write_still_delivers_the_actual_terminal_effect() {
    let f = Fixture::new(&[entry(b"source.rs", SOURCE)], true);
    let args: Vec<OsString> = vec!["desk".into(), "--stdio".into()];
    for after_bytes in [false, true] {
        let destination = f.root.join(if after_bytes { "written.fcbt" } else { "created.fcbt" });
        let script = format!("0\tsaved-open-hex\t{}\n0\tsaved-trail-context\t1\t1\t0\t3\t8\t16\t1024\t1024\n{}",
            path_hex(&f.path), write_command(1, 1, 7, 0, "-", "Context", "Selected", &destination));
        let mut input = script.as_bytes(); let mut out = Vec::new(); let mut err = Vec::new();
        let exit = run(&args, &mut input, &mut out, &mut err,
            || fs::metadata(&destination).is_ok_and(|metadata| !after_bytes || metadata.len() > 0));
        assert_eq!(exit, EXIT_CANCELED);
        assert!(err.is_empty(), "the effect receipt must drain despite cancellation");
        assert!(out.ends_with(b"\n"));
        let rows: Vec<Json> = out.split(|byte| *byte == b'\n').filter(|line| !line.is_empty())
            .map(|line| parse(line).unwrap()).collect();
        assert_eq!(rows.len(), 3);
        let row = &rows[2]; let receipt = result(row);
        assert_eq!(row.get("exit_code").number(), EXIT_CANCELED as u64);
        assert_ne!(row.get("effect").text(), "none");
        assert_eq!(row.get("effect"), receipt.get("effect"));
        assert_eq!(row.get("last_saved_trail_write_operation").number(), 1);
        assert_eq!(receipt.get("bytes_written").number(), fs::metadata(&destination).unwrap().len());
        assert_eq!(receipt.get("complete_artifact").flag(), after_bytes);
        if after_bytes {
            let bytes = fs::read(&destination).unwrap();
            assert_eq!(TrailView::open(&bytes, || false).unwrap().len(), 3);
        }
    }
}
