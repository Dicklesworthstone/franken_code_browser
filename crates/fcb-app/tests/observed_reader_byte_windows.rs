#![forbid(unsafe_code)]
#![cfg(unix)]

//! Byte windows borrow the exact accepted observation. Live replacement,
//! malformed input and text boundary adjustment cannot rewrite byte identity.
mod support;

use std::{fs::{self, OpenOptions}, os::unix::fs::FileExt, path::PathBuf,
    sync::atomic::{AtomicU64, Ordering}, time::{SystemTime, UNIX_EPOCH}};
use fcb::ArenaOwnerId;
use fcb_app::{host::{HostResponse, observed_reader::{
    ObservedReaderEncoding, ObservedReaderSession, MAX_OBSERVED_READER_WINDOW_BYTES},
    reader::ReaderColumnKind}, EXIT_PARTIAL};
use support::{Json, parse};

struct Fixture(PathBuf);
impl Fixture {
    fn new(bytes: &[u8]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let root = std::env::temp_dir().join(format!("fcb-observed-byte-window-{}-{now}-{}",
            std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("source"), bytes).unwrap();
        Self(root)
    }
    fn file(&self) -> fs::File {
        OpenOptions::new().read(true).write(true).open(self.0.join("source")).unwrap()
    }
    fn reader(&self) -> ObservedReaderSession {
        static NEXT: AtomicU64 = AtomicU64::new(98_200);
        ObservedReaderSession::open(ArenaOwnerId::new(NEXT.fetch_add(1, Ordering::Relaxed)).unwrap(),
            &self.0, b"source", || false).unwrap()
    }
}
impl Drop for Fixture { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
fn bounds(value: &Json) -> (u64, u64) { (value.get("start").number(), value.get("end").number()) }
fn ids(info: &Json) -> Vec<u64> {
    info.get("retained_observations").array().iter().map(Json::number).collect()
}
fn assert_window(page: &Json, bytes: &[u8], start: u64, end: u64) {
    let window = page.get("byte_window");
    assert_eq!(bounds(window.get("original_range")), (start, end));
    assert_eq!(window.get("original_hex").text(), hex(&bytes[start as usize..end as usize]));
    assert!(end - start <= MAX_OBSERVED_READER_WINDOW_BYTES as u64);
    let (capture_start, capture_end) = bounds(page.get("captured_range"));
    assert!(capture_start <= start && end <= capture_end);
    let (requested_start, requested_end) = bounds(page.get("requested_visible_range"));
    assert_eq!((start, end), (requested_start.max(capture_start), requested_end.min(capture_end)));
    if start < end && end < page.get("observed_length").number() {
        assert_eq!(window.get("next_offset").number(), end);
    } else { assert_eq!(window.get("next_offset"), &Json::Null); }
    let (text_start, text_end) = bounds(page.get("visible_range"));
    assert_eq!(page.get("original_hex").text(), hex(&bytes[text_start as usize..text_end as usize]));
}
fn assert_copy(reader: &mut ObservedReaderSession, page: &Json, start: u64, end: u64, bytes: &[u8]) {
    let copied = json(&reader.copy_range(page.get("observation").number(), start, end, || false).unwrap());
    assert_eq!(copied.get("copy_domain").text(), "original-bytes");
    assert_eq!(bounds(copied.get("original_range")), (start, end));
    assert_eq!(copied.get("original_hex").text(), hex(&bytes[start as usize..end as usize]));
    assert_eq!(copied.get("additional_source_bytes_read").number(), 0);
    for field in ["owner", "file_id", "observation", "extent_sha256", "captured_range",
        "observed_length", "requested_visible_range"] {
        assert_eq!(copied.get(field), page.get(field));
    }
}

#[test]
fn bom_only_and_empty_observations_keep_bytes_when_the_text_window_is_empty() {
    for (bytes, encoding) in [
        (b"".as_slice(), ObservedReaderEncoding::Utf8),
        (b"\xef\xbb\xbf", ObservedReaderEncoding::Utf8),
        (b"\xff\xfe", ObservedReaderEncoding::Utf16Le),
        (b"\xfe\xff", ObservedReaderEncoding::Utf16Be),
    ] {
        let fixture = Fixture::new(bytes);
        let mut reader = fixture.reader();
        let page = json(&reader.read_window(0, 4, encoding, || false).unwrap());
        assert_window(&page, bytes, 0, bytes.len() as u64);
        assert_eq!(page.get("text").text(), "");
        assert_eq!(bounds(page.get("visible_range")), (bytes.len() as u64, bytes.len() as u64));
        assert_copy(&mut reader, &page, 0, bytes.len() as u64, bytes);
        let eof = json(&reader.read_window(bytes.len() as u64, 4, encoding, || false).unwrap());
        assert_window(&eof, bytes, bytes.len() as u64, bytes.len() as u64);
    }
}

#[test]
fn requested_bytes_exclude_context_and_preserve_malformed_scalars_in_all_encodings() {
    let bytes = b"\x00\xff\x80\x1bA\xef\xbb\xbf\xf0\x9f\x98\x80B\r\n";
    let fixture = Fixture::new(bytes);
    let mut reader = fixture.reader();
    let page = json(&reader.read_window(0, 4, ObservedReaderEncoding::Utf8, || false).unwrap());
    assert_window(&page, bytes, 0, 4);
    assert!(page.get("has_replacements").flag());
    assert!(page.get("captured_bytes").number() > 4);
    assert_copy(&mut reader, &page, 0, 4, bytes);
    let page = json(&reader.read_window(9, 4, ObservedReaderEncoding::Utf8, || false).unwrap());
    assert_window(&page, bytes, 9, 13);
    assert!(bounds(page.get("visible_range")).0 < 9);
    assert_copy(&mut reader, &page, 9, 11, bytes);

    for encoding in [ObservedReaderEncoding::Utf16Le, ObservedReaderEncoding::Utf16Be] {
        let little = encoding == ObservedReaderEncoding::Utf16Le;
        let bytes: Vec<u8> = "\u{feff}A😀B".encode_utf16()
            .flat_map(|unit| if little { unit.to_le_bytes() } else { unit.to_be_bytes() }).collect();
        let fixture = Fixture::new(&bytes);
        let mut reader = fixture.reader();
        let page = json(&reader.read_window(5, 4, encoding, || false).unwrap());
        assert_window(&page, &bytes, 5, 9);
        assert_ne!(page.get("byte_window").get("original_range"), page.get("visible_range"));
        assert_copy(&mut reader, &page, 5, 7, &bytes);

        let mut malformed = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
        malformed.extend(if little { 0xd800u16.to_le_bytes() } else { 0xd800u16.to_be_bytes() });
        malformed.push(0x7f);
        let fixture = Fixture::new(&malformed);
        let mut reader = fixture.reader();
        let page = json(&reader.read_window(1, 4, encoding, || false).unwrap());
        assert_window(&page, &malformed, 1, 5);
        assert!(page.get("has_replacements").flag());
        assert_copy(&mut reader, &page, 3, 5, &malformed);
    }
}

#[test]
fn byte_pages_and_exact_copies_survive_live_overwrite_and_path_replacement() {
    let bytes = b"prefix\x00\xffA\xf0\x9f\x98\x80tail\r\n";
    let fixture = Fixture::new(bytes);
    let file = fixture.file();
    let mut reader = fixture.reader();
    let page = json(&reader.read_window(5, 8, ObservedReaderEncoding::Utf8, || false).unwrap());
    assert_window(&page, bytes, 5, 13);
    let observation = page.get("observation").number();
    fs::rename(fixture.0.join("source"), fixture.0.join("previous")).unwrap();
    fs::write(fixture.0.join("source"), b"unrelated replacement").unwrap();
    assert_eq!(file.write_at(&vec![b'Z'; bytes.len()], 0).unwrap(), bytes.len());
    let before = json(&reader.info(|| false).unwrap());

    let replay = json(&reader.retained_window(observation, || false).unwrap());
    for field in ["byte_window", "original_hex", "text", "observation", "extent_sha256",
        "captured_range", "requested_visible_range"] {
        assert_eq!(replay.get(field), page.get(field));
    }
    assert_eq!(replay.get("additional_source_bytes_read").number(), 0);
    assert_copy(&mut reader, &replay, 7, 10, bytes);
    let after = json(&reader.info(|| false).unwrap());
    assert_eq!(after.get("payload_bytes_read"), before.get("payload_bytes_read"));
    assert_eq!(after.get("read_calls"), before.get("read_calls"));

    let current = json(&reader.read_window(5, 8, ObservedReaderEncoding::Utf8, || false).unwrap());
    assert_window(&current, &vec![b'Z'; bytes.len()], 5, 13);
    assert_ne!(current.get("observation"), page.get("observation"));
    assert_ne!(current.get("extent_sha256"), page.get("extent_sha256"));
}

#[test]
fn lines_positions_and_tail_pages_keep_requested_byte_bounds() {
    let bytes = b"\xef\xbb\xbffirst\r\nsecond\r\nlast";
    let fixture = Fixture::new(bytes);
    let mut reader = fixture.reader();
    let lines = json(&reader.read_lines(1, 1, 64, 1024, ObservedReaderEncoding::Utf8, || false).unwrap());
    let (start, end) = bounds(lines.get("requested_visible_range"));
    assert_window(&lines, bytes, start, end);
    assert_eq!(start, 0);
    assert!(lines.get("byte_window").get("original_hex").text().starts_with("efbbbf"));

    let position = json(&reader.read_position(2, 2, ReaderColumnKind::UnicodeScalar,
        8, 1024, ObservedReaderEncoding::Utf8, || false).unwrap());
    let (start, end) = bounds(position.get("requested_visible_range"));
    assert_window(&position, bytes, start, end);
    let tail = json(&reader.read_tail(8, ObservedReaderEncoding::Utf8, || false).unwrap());
    assert_window(&tail, bytes, bytes.len() as u64 - 5, bytes.len() as u64);
    assert_copy(&mut reader, &tail, bytes.len() as u64 - 2, bytes.len() as u64, bytes);
}

#[test]
fn far_sparse_file_windows_retain_only_the_bounded_requested_bytes_and_context() {
    let fixture = Fixture::new(b"");
    let file = fixture.file();
    let start = 5 * 1024 * 1024 * 1024u64 + 1;
    let bytes = b"\x00\xff\xef\xbb\xbf\xf0\x9f\x98\x80A\r\n";
    file.set_len(start + bytes.len() as u64 + 32).unwrap();
    assert_eq!(file.write_at(bytes, start).unwrap(), bytes.len());
    let mut reader = fixture.reader();
    let response = reader.read_window(start, bytes.len(), ObservedReaderEncoding::Utf8, || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_PARTIAL);
    let page = json(&response);
    let window = page.get("byte_window");
    assert_eq!(bounds(window.get("original_range")), (start, start + bytes.len() as u64));
    assert_eq!(window.get("original_hex").text(), hex(bytes));
    assert_eq!(window.get("next_offset").number(), start + bytes.len() as u64);
    assert!(page.get("captured_bytes").number() <= bytes.len() as u64 + 16);
    assert!(page.get("additional_source_bytes_read").number() <= bytes.len() as u64 + 16);
    let copy = json(&reader.copy_range(page.get("observation").number(), start, start + 2, || false).unwrap());
    assert_eq!(copy.get("original_hex").text(), "00ff");
    assert_eq!(copy.get("extent_sha256"), page.get("extent_sha256"));
}

#[test]
fn late_cancellation_and_truncation_never_publish_a_fabricated_byte_observation() {
    let bytes = b"\x00\xfffirst\r\nsecond";
    let fixture = Fixture::new(bytes);
    let mut baseline = fixture.reader();
    let mut polls = 0;
    baseline.read_window(0, 8, ObservedReaderEncoding::Utf8, || { polls += 1; false }).unwrap();
    assert!(polls > 1);

    let mut reader = fixture.reader();
    let old = json(&reader.read_window(0, 8, ObservedReaderEncoding::Utf8, || false).unwrap());
    let old_id = old.get("observation").number();
    let mut seen = 0;
    let error = reader.read_window(0, 8, ObservedReaderEncoding::Utf8,
        || { seen += 1; seen == polls }).err().unwrap();
    assert!(error.is_canceled());
    assert_eq!(ids(&json(&reader.info(|| false).unwrap())), [old_id]);

    let file = fixture.file();
    let mut seen = 0;
    let attempted = reader.read_window(0, bytes.len(), ObservedReaderEncoding::Utf8, || {
        seen += 1;
        if seen == 3 { file.set_len(2).unwrap(); }
        false
    });
    assert!(attempted.is_err(), "a truncated decoder observation cannot imply missing bytes were captured");
    assert_eq!(ids(&json(&reader.info(|| false).unwrap())), [old_id]);
    let replay = json(&reader.retained_window(old_id, || false).unwrap());
    assert_eq!(replay.get("byte_window"), old.get("byte_window"));
    assert_copy(&mut reader, &replay, 0, 2, bytes);
}
