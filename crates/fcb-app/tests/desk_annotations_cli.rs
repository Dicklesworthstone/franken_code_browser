#![forbid(unsafe_code)]
#![cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]

mod support;
use support::{Json, parse};
use std::{ffi::OsString, fs, path::PathBuf, sync::atomic::{AtomicU64, Ordering}, time::{SystemTime, UNIX_EPOCH}};
use fcb_app::{run, EXIT_OK, EXIT_ERROR};
use fcb::ui::reading_panes::desk::MAX_ANNOTATION_BODY_BYTES;

fn fixture() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let path = std::env::temp_dir().join(format!("fcb-desk-notes-{}-{stamp}-{}",
        std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&path).unwrap(); path
}
fn invoke(text: &str) -> (u8, Vec<Json>, Vec<u8>) {
    let mut input = text.as_bytes(); let mut output = Vec::new(); let mut error = Vec::new();
    let args = [OsString::from("desk"), OsString::from("--stdio")];
    let exit = run(&args, &mut input, &mut output, &mut error, || false);
    let records = output.split(|b| *b == b'\n').filter(|line| !line.is_empty())
        .map(|line| parse(line).unwrap()).collect();
    (exit, records, error)
}
fn hex(text: &str) -> String { text.bytes().map(|b| format!("{b:02x}")).collect() }

#[test]
fn notes_are_editable_durable_and_keep_original_source_after_path_reuse() {
    let root = fixture(); let path = root.join("source.rs"); let saved = root.join("notes.fcbdesk");
    fs::write(&path, b"before\nexact\n").unwrap();
    let label = "🧭 Reading rationale";
    let body = "First line\n\tSecond line\0with NUL and \\";
    let edited = "Revised\nKeep this exact range: <not executable>";
    let commands = format!(
        "0\topen\t{}\n1\tselect\t1\t7\t12\n2\tannotate-hex\t1\t{}\t{}\n3\tedit-bookmark-hex\t1\t{}\t{}\n4\tsave\t{}\t13\n4\tquit\n",
        path.display(), hex(label), hex(body), hex(label), hex(edited), saved.display());
    let (exit, records, errors) = invoke(&commands);
    assert_eq!(exit, EXIT_OK); assert!(errors.is_empty()); assert_eq!(records.len(), 6);
    let created = &records[2].get("result").get("bookmarks").array()[0];
    assert_eq!(created.get("label").text(), label);
    assert_eq!(created.get("body").text(), body);
    assert_eq!(created.get("update_sequence").number(), 1);
    let changed = &records[3].get("result").get("bookmarks").array()[0];
    assert_eq!(changed.get("body").text(), edited);
    assert_eq!(changed.get("update_sequence").number(), 2);
    assert_eq!(changed.get("selection").get("start").number(), 7);
    assert_eq!(records[4].get("effect").text(), "complete-file-and-parent-sync-requested");

    fs::rename(&path, root.join("original.rs")).unwrap();
    fs::write(&path, b"unrelated replacement").unwrap();
    let commands = format!("0\trestore\t{}\n1\trecall\t1\n2\tcopy\t1\n2\tstate\n2\tforget\t1\n5\tquit\n", saved.display());
    let (exit, records, errors) = invoke(&commands);
    assert_eq!(exit, EXIT_OK); assert!(errors.is_empty());
    let restored = &records[0].get("result").get("bookmarks").array()[0];
    assert_eq!(restored.get("body").text(), edited);
    assert_eq!(restored.get("update_sequence").number(), 2);
    assert_eq!(records[2].get("result").get("original_hex").text(), "6578616374");
    assert_eq!(records[3].get("result").get("initial_source_bytes_read").number(), 0);
    assert!(records[5].get("result").get("bookmarks").array().is_empty());
    assert_eq!(fs::read(&path).unwrap(), b"unrelated replacement");
}

#[test]
fn empty_body_can_turn_a_note_into_a_relabelled_bookmark() {
    let root = fixture(); let path = root.join("a.rs"); fs::write(&path, b"capture").unwrap();
    let commands = format!(
        "0\topen\t{}\n1\tannotate\t1\tTitle\tNote body\n2\tedit-bookmark\t1\tRenamed\t\n3\tedit-bookmark-hex\t1\t4c616e646d61726b\t\n4\tquit\n", path.display());
    let (exit, records, errors) = invoke(&commands);
    assert_eq!(exit, EXIT_OK); assert!(errors.is_empty());
    let marks = records[4].get("result").get("bookmarks").array();
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].get("bookmark").number(), 1);
    assert_eq!(marks[0].get("label").text(), "Landmark");
    assert_eq!(marks[0].get("body").text(), "");
    assert_eq!(marks[0].get("update_sequence").number(), 3);
}

#[test]
fn malformed_or_oversized_note_text_never_replaces_accepted_personal_state() {
    let root = fixture(); let path = root.join("a.rs"); fs::write(&path, b"capture").unwrap();
    let commands = format!(
        "0\topen\t{}\n1\tannotate\t1\tOriginal\tKeep me\n2\tedit-bookmark-hex\t1\t53686f756c64206661696c\tff\n2\tedit-bookmark-hex\t1\t53686f756c64206661696c\txyz\n2\tedit-bookmark\t1\tToo big\t{}\n2\tstate\n2\tquit\n",
        path.display(), "x".repeat(MAX_ANNOTATION_BODY_BYTES + 1));
    let (exit, records, errors) = invoke(&commands);
    assert_eq!(exit, EXIT_ERROR); assert!(errors.is_empty()); assert_eq!(records.len(), 7);
    assert_eq!(records[2].get("error").get("code").text(), "DESK_INVALID_TEXT");
    assert_eq!(records[3].get("error").get("code").text(), "DESK_INVALID_HEX");
    assert_eq!(records[4].get("error").get("code").text(), "DESK_INVALID_BODY");
    assert_eq!(records[5].get("accepted_revision").number(), 2);
    let mark = &records[5].get("result").get("bookmarks").array()[0];
    assert_eq!(mark.get("body").text(), "Keep me");
    assert_eq!(mark.get("label").text(), "Original");
    assert_eq!(mark.get("update_sequence").number(), 1);
}

#[test]
fn review_and_confirm_moved_note_against_two_retained_captures() {
    use std::io::{BufRead, BufReader, Write};
    use std::process::{Command, Stdio};

    let path = fixture().join("source.rs");
    fs::write(&path, b"old SMALL preserved region much longer than the note").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_fcb")).args(["desk", "--stdio"])
        .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut replies = BufReader::new(child.stdout.take().unwrap());
    let mut accepted = 0;
    let mut send = |command: &str| -> Json {
        writeln!(input, "{accepted}\t{command}").unwrap();
        input.flush().unwrap();
        let mut line = Vec::new();
        assert!(replies.read_until(b'\n', &mut line).unwrap() > 0);
        let reply = parse(&line).unwrap();
        accepted = reply.get("accepted_revision").number();
        reply
    };
    send(&format!("open\t{}", path.display()));
    send("select\t1\t4\t9"); send("annotate\t1\tLandmark\tKeep this note"); send("pin\t1");
    let moved = b"new preserved region much longer than the note SMALL!";
    fs::write(&path, moved).unwrap();
    send(&format!("open\t{}", path.display()));
    let before = send("close\t1");
    let original = &before.get("result").get("bookmarks").array()[0];
    let revision = before.get("accepted_revision").number();
    let default_proposal = send("suggest-reattachment\t1\t1\t2");
    assert_eq!(default_proposal.get("accepted_revision").number(), revision);
    assert_eq!(default_proposal.get("result").get("command").text(), "suggest-reattachment");
    let proposal = send("suggest-reattachment\t1\t1\t2\t2048\t0");
    assert_eq!(proposal.get("accepted_revision").number(), revision);
    let proposal = proposal.get("result");
    assert_eq!(proposal.get("outcome").text(), "relocated");
    assert_eq!(proposal.get("passage_search").text(), "unique");
    assert_eq!(proposal.get("additional_source_bytes_read").number(), 0);
    let copies = send("bookmark-copies\t1\t1\t2\t0\t2048");
    assert_eq!(copies.get("accepted_revision").number(), revision);
    let alternatives = copies.get("result");
    assert_eq!(alternatives.get("copies").array().len(), 1);
    assert_eq!(alternatives.get("copies").array()[0].get("range"), proposal.get("target_range"));
    assert_eq!(alternatives.get("next_start_byte"), &Json::Null);
    let start = proposal.get("target_range").get("start").number();
    let end = proposal.get("target_range").get("end").number();
    assert_eq!(&moved[start as usize..end as usize], b"SMALL");
    let target = proposal.get("after_source");
    let file = target.get("file_id").number();
    let source_rev = target.get("source_revision").number();
    let confirmation = |seq, file, source_rev, start, end|
        format!("reattach-range\t1\t{seq}\t2\t{file}\t{source_rev}\t{start}\t{end}");
    for (command, code) in [
        (String::from("suggest-reattachment\t1\t2\t2"), "DESK_STALE_BOOKMARK"),
        (confirmation(2, file, source_rev, start, end), "DESK_STALE_BOOKMARK"),
        (confirmation(1, file + 1, source_rev, start, end), "DESK_STALE_REVISION"),
        (confirmation(1, file, source_rev + 1, start, end), "DESK_STALE_REVISION"),
        (confirmation(1, file, source_rev, 0, end - start), "DESK_SELECTION_MISMATCH"),
    ] {
        let refusal = send(&command);
        assert_eq!(refusal.get("error").get("code").text(), code);
        assert_eq!(refusal.get("accepted_revision").number(), revision);
    }
    assert_eq!(&send("state").get("result").get("bookmarks").array()[0], original);
    fs::write(&path, b"unrelated live bytes").unwrap();
    let changed = send(&confirmation(1, file, source_rev, start, end));
    let mark = &changed.get("result").get("bookmarks").array()[0];
    assert_eq!(mark.get("update_sequence").number(), 2);
    assert_eq!(mark.get("label").text(), "Landmark");
    assert_eq!(mark.get("body").text(), "Keep this note");
    assert_eq!(mark.get("file_id").number(), file);
    assert_eq!(mark.get("source_revision").number(), source_rev);
    assert_eq!(mark.get("selection"), proposal.get("target_range"));
    assert_eq!(send(&confirmation(1, file, source_rev, start, end)).get("error").get("code").text(), "DESK_STALE_BOOKMARK");
    send("recall\t1");
    assert_eq!(send("copy\t2").get("result").get("original_hex").text(), hex("SMALL"));
    send("quit");
    assert_eq!(child.wait().unwrap().code(), Some(i32::from(EXIT_ERROR)));
    assert_eq!(fs::read(&path).unwrap(), b"unrelated live bytes");
}
