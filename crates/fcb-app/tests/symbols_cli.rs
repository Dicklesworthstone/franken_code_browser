#![forbid(unsafe_code)]
#![cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]

mod support;
use std::{ffi::OsString, fs, io::{self, Read, Write}, path::PathBuf, process::Command,
    sync::atomic::{AtomicU64, Ordering}, time::{SystemTime, UNIX_EPOCH}};
use fcb_app::{run, EXIT_OK, EXIT_NO_MATCH, EXIT_PARTIAL, EXIT_ERROR, EXIT_CANCELED};
use support::{Json, parse};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let nonce = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let path = std::env::temp_dir().join(format!("fcb-symbols-{}-{nonce}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&path).unwrap(); fs::create_dir(path.join("root")).unwrap(); Self(path)
    }
    fn root(&self) -> PathBuf { self.0.join("root") }
    fn file(&self, path: &str, bytes: &[u8]) -> PathBuf {
        let path = self.root().join(path); fs::write(&path, bytes).unwrap(); path
    }
    fn file_args(&self, path: &str) -> Vec<OsString> { vec!["symbols".into(), self.root().join(path).into_os_string(), "--json".into()] }
    fn workspace_args(&self) -> Vec<OsString> { vec!["symbols".into(), self.root().into_os_string(), "--workspace".into(), "--json".into()] }
    fn archive(&self) -> PathBuf { self.0.join("source.fcbs") }
    fn save(&self) {
        let args = vec!["snapshot".into(), "save".into(), self.root().into_os_string(), "--output".into(), self.archive().into_os_string(), "--json".into()];
        assert_eq!(invoke(&args, || false).0, EXIT_OK);
    }
    fn saved_args(&self) -> Vec<OsString> { vec!["symbols".into(), self.archive().into_os_string(), "--snapshot".into(), "--json".into()] }
}
impl Drop for Fixture { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
struct NeverRead;
impl Read for NeverRead {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> { panic!("symbols must not implicitly read stdin") }
}
fn invoke(args: &[OsString], canceled: impl FnMut() -> bool) -> (u8, Json) {
    let mut stdout = Vec::new(); let mut stderr = Vec::new();
    let exit = run(args, &mut NeverRead, &mut stdout, &mut stderr, canceled);
    assert!(stderr.is_empty(), "{}", String::from_utf8_lossy(&stderr));
    let json = parse(&stdout).unwrap_or_else(|error| panic!("{error}: {}", String::from_utf8_lossy(&stdout)));
    assert_eq!(json.get("schema").text(), "fcb.cli/1");
    (exit, json)
}
fn values(args: &mut Vec<OsString>, values: &[&str]) { args.extend(values.iter().map(OsString::from)); }
fn utf16(text: &str, little: bool) -> Vec<u8> {
    let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
    for unit in text.encode_utf16() { bytes.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() }); }
    bytes
}

#[test]
fn file_lookup_preserves_duplicate_names_parent_ids_and_original_name_ranges() {
    let fixture = Fixture::new();
    let bytes = b"// fn fake() {}\nimpl Thing { fn run(&self) {} }\nfn run() {}\nfn runner() {}\n";
    fixture.file("main.rs", bytes);
    let mut args = fixture.file_args("main.rs"); values(&mut args, &["--name", "run"]);
    let (exit, output) = invoke(&args, || false);
    assert_eq!(exit, EXIT_OK); assert!(output.get("processing_complete").flag());
    assert!(!output.get("compiler_resolved").flag()); assert!(!output.get("symbol_inventory_complete").flag());
    let candidates = output.get("candidates").array(); assert_eq!(candidates.len(), 2);
    assert_ne!(candidates[0].get("candidate_id").number(), candidates[1].get("candidate_id").number());
    assert_eq!(candidates[0].get("kind").text(), "method");
    assert_eq!(candidates[1].get("kind").text(), "function");
    for candidate in candidates {
        let range = candidate.get("name_range");
        let start = range.get("start").number() as usize; let end = range.get("end").number() as usize;
        assert_eq!(&bytes[start..end], b"run");
    }
    assert_eq!(fs::read(fixture.root().join("main.rs")).unwrap(), bytes);
}

#[test]
fn utf16_and_utf8_bom_sources_return_original_not_decoded_offsets() {
    let fixture = Fixture::new();
    let text = "// 😀\r\nfn greet() {}\n";
    for (i, raw) in [utf16(text, true), utf16(text, false), [b"\xef\xbb\xbf".as_slice(), text.as_bytes()].concat()].into_iter().enumerate() {
        let name = format!("file-{i}.rs"); fixture.file(&name, &raw);
        let mut args = fixture.file_args(&name); values(&mut args, &["--name", "greet"]);
        let (exit, output) = invoke(&args, || false); assert_eq!(exit, EXIT_OK);
        let candidate = &output.get("candidates").array()[0];
        assert_eq!(candidate.get("line").number(), 2);
        let start = candidate.get("name_range").get("start").number() as usize;
        let end = candidate.get("name_range").get("end").number() as usize;
        let expected = if i < 2 { utf16("greet", i == 0)[2..].to_vec() } else { b"greet".to_vec() };
        assert_eq!(&raw[start..end], expected);
        assert_eq!(start, if i < 2 { 22 } else { 15 });
    }
}

#[test]
fn live_workspace_uses_supported_routes_and_exposes_unsupported_files() {
    let fixture = Fixture::new();
    fixture.file("a.rs", b"fn work() {}\n");
    fixture.file("b.py", b"def work():\n    pass\n");
    fixture.file("c.ts", b"export function work() {}\n");
    fixture.file("README.md", b"# work\n");
    let mut args = fixture.workspace_args(); values(&mut args, &["--name", "work"]);
    let (exit, output) = invoke(&args, || false);
    assert_eq!(exit, EXIT_PARTIAL); assert!(output.get("discovery_complete").flag());
    assert_eq!(output.get("candidates").array().len(), 3);
    assert_eq!(output.get("stats").get("analyzed_files").number(), 3);
    assert_eq!(output.get("stats").get("unsupported_language_files").number(), 1);
    assert_eq!(output.get("notices").array()[0].get("reason").text(), "SYMBOL_UNSUPPORTED_LANGUAGE");
    let files: Vec<_> = output.get("candidates").array().iter().map(|candidate| candidate.get("file_id").number()).collect();
    assert_ne!(files[0], files[1]); assert_ne!(files[1], files[2]);
}

#[test]
fn name_filtering_precedes_display_limits_and_exact_capacity_does_not_imply_truncation() {
    let fixture = Fixture::new(); fixture.file("a.rs", b"fn alpha() {}\nfn beta() {}\nfn better() {}\n");
    let mut exact = fixture.file_args("a.rs"); values(&mut exact, &["--name", "beta", "--limit", "1"]);
    let (exit, output) = invoke(&exact, || false);
    assert_eq!(exit, EXIT_OK); assert!(!output.get("listing_truncated").flag());
    assert_eq!(output.get("candidates").array()[0].get("name").text(), "beta");
    let mut prefix = fixture.file_args("a.rs"); values(&mut prefix, &["--name", "bet", "--match", "prefix", "--limit", "1"]);
    let (exit, output) = invoke(&prefix, || false);
    assert_eq!(exit, EXIT_PARTIAL); assert!(output.get("listing_truncated").flag());
    assert_eq!(output.get("stats").get("matching_candidates_seen").number(), 2);
    let mut zero = fixture.file_args("a.rs"); values(&mut zero, &["--limit", "0"]);
    let (exit, output) = invoke(&zero, || false);
    assert_eq!(exit, EXIT_PARTIAL); assert!(output.get("candidates").array().is_empty());
    assert_eq!(output.get("stats").get("matching_candidates_seen").number(), 3);
}

#[test]
fn oversized_and_total_budget_refusals_do_not_read_prefixes_as_complete_files() {
    let fixture = Fixture::new(); fixture.file("big.rs", &vec![b'x'; fcb::search::MAX_SYMBOL_SOURCE_BYTES + 1]);
    let (exit, output) = invoke(&fixture.file_args("big.rs"), || false);
    assert_eq!(exit, EXIT_PARTIAL); assert_eq!(output.get("stats").get("member_payload_bytes_read").number(), 0);
    assert_eq!(output.get("notices").array()[0].get("reason").text(), "SYMBOL_SOURCE_LIMIT");
    fixture.file("small.rs", b"fn actual() {}\n");
    let mut args = fixture.file_args("small.rs"); values(&mut args, &["--max-bytes", "0"]);
    let (exit, output) = invoke(&args, || false);
    assert_eq!(exit, EXIT_PARTIAL); assert!(!output.get("processing_complete").flag());
    assert_eq!(output.get("stats").get("member_payload_bytes_read").number(), 0);
    assert_eq!(output.get("notices").array()[0].get("reason").text(), "SYMBOL_TOTAL_SOURCE_LIMIT");
}

#[test]
fn malformed_and_recursive_source_do_not_escape_as_valid_outline_evidence() {
    let fixture = Fixture::new(); fixture.file("bad.rs", b"fn bad() {}\xff");
    let (exit, output) = invoke(&fixture.file_args("bad.rs"), || false);
    assert_eq!(exit, EXIT_PARTIAL); assert!(output.get("candidates").array().is_empty());
    assert_eq!(output.get("notices").array()[0].get("reason").text(), "SYMBOL_UNSUPPORTED_ENCODING");
    fixture.file("deep.rs", &b"impl T {".repeat(129));
    let (exit, output) = invoke(&fixture.file_args("deep.rs"), || false);
    assert_eq!(exit, EXIT_PARTIAL); assert_eq!(output.get("notices").array()[0].get("reason").text(), "SYMBOL_COMPLEXITY_LIMIT");
}

#[test]
fn saved_symbol_lookup_is_offline_and_raw_member_names_are_reversible() {
    use std::os::unix::ffi::OsStringExt;
    let fixture = Fixture::new();
    let raw_name = b"raw\\name\xff.rs";
    fs::write(fixture.root().join(OsString::from_vec(raw_name.to_vec())), b"fn archived() {}\n").unwrap();
    fixture.save();
    fs::rename(fixture.root(), fixture.0.join("retired-root")).unwrap();
    let hex = raw_name.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    let mut args = fixture.saved_args(); values(&mut args, &["--member-hex", &hex, "--name", "archived"]);
    let (exit, output) = invoke(&args, || false);
    assert_eq!(exit, EXIT_OK); assert!(!output.get("live_roots_accessed").flag());
    assert_eq!(output.get("candidates").array()[0].get("path").get("hex").text(), hex);
    assert!(output.get("stats").get("archive_validation_bytes").number() > 0);
    assert_eq!(output.get("candidates").array()[0].get("name").text(), "archived");
    let mut absent = fixture.saved_args(); values(&mut absent, &["--member", "missing.rs"]);
    assert_eq!(invoke(&absent, || false).0, EXIT_ERROR);
}

#[test]
fn scoped_discovery_limits_and_notice_limits_are_independent_of_candidate_output() {
    let fixture = Fixture::new();
    for i in 0..70 { fixture.file(&format!("unknown-{i:03}.txt"), b"plain"); }
    let (exit, output) = invoke(&fixture.workspace_args(), || false);
    assert_eq!(exit, EXIT_PARTIAL); assert_eq!(output.get("notices").array().len(), 64);
    assert_eq!(output.get("stats").get("notices_omitted").number(), 6);
    assert_eq!(output.get("stats").get("member_payload_bytes_read").number(), 0);
    let mut limited = fixture.workspace_args(); values(&mut limited, &["--max-files", "1"]);
    let (exit, output) = invoke(&limited, || false);
    assert_eq!(exit, EXIT_PARTIAL); assert!(!output.get("discovery_complete").flag());
    assert_eq!(output.get("stats").get("known_files").number(), 1);
}

#[test]
fn completed_candidate_processing_is_not_an_exhaustive_definition_claim() {
    let fixture = Fixture::new(); fixture.file("a.rs", b"// no recognized declaration\n");
    let mut args = fixture.file_args("a.rs"); values(&mut args, &["--name", "missing"]);
    let (exit, output) = invoke(&args, || false);
    assert_eq!(exit, EXIT_NO_MATCH); assert!(output.get("processing_complete").flag());
    assert!(!output.get("symbol_inventory_complete").flag()); assert!(!output.get("compiler_resolved").flag());
    assert_eq!(output.get("stats").get("files_without_recognized_declarations").number(), 1);
}

#[test]
fn cancellation_and_failed_output_never_mutate_sources_or_append_second_documents() {
    let fixture = Fixture::new(); let source = b"fn keep() {}\n"; fixture.file("a.rs", source);
    let (exit, error) = invoke(&fixture.file_args("a.rs"), || true);
    assert_eq!(exit, EXIT_CANCELED); assert_eq!(error.get("status").text(), "error");
    struct Broken;
    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> { Err(io::ErrorKind::BrokenPipe.into()) }
        fn flush(&mut self) -> io::Result<()> { Ok(()) }
    }
    let mut stderr = Vec::new();
    assert_eq!(run(&fixture.file_args("a.rs"), &mut NeverRead, &mut Broken, &mut stderr, || false), EXIT_ERROR);
    assert!(String::from_utf8(stderr).unwrap().contains("CLI_OUTPUT_INTERRUPTED"));
    assert_eq!(fs::read(fixture.root().join("a.rs")).unwrap(), source);
}

#[test]
fn actual_binary_exercises_workspace_and_offline_symbol_routes() {
    let fixture = Fixture::new(); fixture.file("a.rs", b"fn execute() {}\n"); fixture.file("b.py", b"def execute():\n    pass\n");
    let mut live = fixture.workspace_args(); values(&mut live, &["--name", "execute"]);
    let result = Command::new(env!("CARGO_BIN_EXE_fcb")).args(live).output().unwrap();
    assert_eq!(result.status.code(), Some(EXIT_OK as i32));
    assert_eq!(parse(&result.stdout).unwrap().get("candidates").array().len(), 2);
    fixture.save(); fs::rename(fixture.root(), fixture.0.join("moved-root")).unwrap();
    let mut args = fixture.saved_args(); values(&mut args, &["--name", "exec", "--match", "prefix"]);
    let result = Command::new(env!("CARGO_BIN_EXE_fcb")).args(args).output().unwrap();
    assert_eq!(result.status.code(), Some(EXIT_OK as i32));
    let parsed = parse(&result.stdout).unwrap();
    assert_eq!(parsed.get("candidates").array().len(), 2); assert!(!parsed.get("live_roots_accessed").flag());
}


#[test]
fn swift_file_and_explicit_language_commands_return_real_declaration_ranges() {
    let fixture = Fixture::new();
    let source = b"import class Foundation.NSObject\nstruct Browser {\n    func open() {}\n}\n";
    fixture.file("Browser.swift", source);
    fixture.file("source.txt", source);
    for (path, explicit) in [("Browser.swift", false), ("source.txt", true)] {
        let mut args = fixture.file_args(path);
        values(&mut args, &["--name", "open"]);
        if explicit { values(&mut args, &["--language", "swift"]); }
        let (exit, output) = invoke(&args, || false);
        assert_eq!(exit, EXIT_OK);
        assert!(!output.get("compiler_resolved").flag());
        assert!(!output.get("symbol_inventory_complete").flag());
        let candidates = output.get("candidates").array();
        assert_eq!(candidates.len(), 1);
        let candidate = &candidates[0];
        assert_eq!(candidate.get("language").text(), "swift");
        assert_eq!(candidate.get("kind").text(), "method");
        assert_eq!(candidate.get("line").number(), 3);
        let name = candidate.get("name_range");
        assert_eq!(&source[name.get("start").number() as usize..name.get("end").number() as usize], b"open");
        assert_eq!(output.get("stats").get("unsupported_language_files").number(), 0);
    }
}

#[test]
fn swift_workspace_and_offline_snapshot_routes_count_only_recognized_file_suffixes() {
    let fixture = Fixture::new();
    fixture.file("Browser.SWIFT", b"actor Browser { func open() {} }\n");
    fixture.file("notes.txt", b"func open() {}\n");
    let mut args = fixture.workspace_args();
    values(&mut args, &["--name", "open"]);
    let (exit, output) = invoke(&args, || false);
    assert_eq!(exit, EXIT_PARTIAL);
    assert_eq!(output.get("candidates").array().len(), 1);
    assert_eq!(output.get("candidates").array()[0].get("language").text(), "swift");
    assert_eq!(output.get("stats").get("analyzed_files").number(), 1);
    assert_eq!(output.get("stats").get("unsupported_language_files").number(), 1);
    fixture.save();
    fs::rename(fixture.root(), fixture.0.join("retired-root")).unwrap();
    let mut saved = fixture.saved_args();
    values(&mut saved, &["--name", "open"]);
    let (exit, output) = invoke(&saved, || false);
    assert_eq!(exit, EXIT_PARTIAL);
    assert!(!output.get("live_roots_accessed").flag());
    assert_eq!(output.get("candidates").array().len(), 1);
    assert_eq!(output.get("candidates").array()[0].get("name").text(), "open");
    assert_eq!(output.get("candidates").array()[0].get("language").text(), "swift");
    assert_eq!(output.get("stats").get("unsupported_language_files").number(), 1);
}


#[test]
fn java_and_csharp_file_and_language_alias_routes_select_method_names() {
    for (language, alias, filename) in [("java", "java", "Browser.java"), ("csharp", "cs", "Browser.cs")] {
        let fixture = Fixture::new();
        let source = b"class Browser {\n    public void open() { String text = \"void fake() {}\"; }\n}\n";
        fixture.file(filename, source);
        fixture.file("capture.txt", source);
        for (path, explicit) in [(filename, false), ("capture.txt", true)] {
            let mut args = fixture.file_args(path); values(&mut args, &["--name", "open"]);
            if explicit { values(&mut args, &["--language", alias]); }
            let (exit, output) = invoke(&args, || false);
            assert_eq!(exit, EXIT_OK);
            assert!(!output.get("compiler_resolved").flag());
            assert!(!output.get("symbol_inventory_complete").flag());
            let candidates = output.get("candidates").array(); assert_eq!(candidates.len(), 1);
            assert_eq!(candidates[0].get("language").text(), language);
            assert_eq!(candidates[0].get("kind").text(), "method");
            let range = candidates[0].get("name_range");
            assert_eq!(&source[range.get("start").number() as usize..range.get("end").number() as usize], b"open");
            assert_eq!(output.get("stats").get("unsupported_language_files").number(), 0);
        }
    }
}

#[test]
fn java_and_csharp_workspace_and_offline_archives_share_utf16_name_evidence() {
    let fixture = Fixture::new();
    fixture.file("Browser.JAVA", b"class Browser { void open() {} }\n");
    let csharp = utf16("namespace Sample; class Browser { public void open() {} }\n", false);
    fixture.file("Browser.CS", &csharp);
    let mut live = fixture.workspace_args(); values(&mut live, &["--name", "open"]);
    let (exit, output) = invoke(&live, || false);
    assert_eq!(exit, EXIT_OK); assert_eq!(output.get("candidates").array().len(), 2);
    fixture.save(); fs::rename(fixture.root(), fixture.0.join("retired-root")).unwrap();
    let mut saved = fixture.saved_args(); values(&mut saved, &["--name", "open"]);
    let (exit, output) = invoke(&saved, || false);
    assert_eq!(exit, EXIT_OK); assert!(!output.get("live_roots_accessed").flag());
    let candidates = output.get("candidates").array(); assert_eq!(candidates.len(), 2);
    let candidate = candidates.iter().find(|c| c.get("language").text() == "csharp").unwrap();
    let range = candidate.get("name_range");
    let expected: Vec<_> = "open".encode_utf16().flat_map(u16::to_be_bytes).collect();
    assert_eq!(&csharp[range.get("start").number() as usize..range.get("end").number() as usize], expected);
    assert_eq!(output.get("stats").get("analyzed_files").number(), 2);
    assert_eq!(output.get("stats").get("unsupported_language_files").number(), 0);
}

#[test]
fn java_prelexical_escape_refusal_cannot_be_reported_as_complete_no_match() {
    let fixture = Fixture::new();
    fixture.file("Escaped.java", br"// \u000a class Hidden { void open() {} }");
    let mut args = fixture.file_args("Escaped.java"); values(&mut args, &["--name", "open"]);
    let (exit, output) = invoke(&args, || false);
    assert_eq!(exit, EXIT_PARTIAL); assert!(!output.get("processing_complete").flag());
    assert!(output.get("candidates").array().is_empty());
    assert_eq!(output.get("stats").get("refused_files").number(), 1);
}

#[test]
fn javascript_family_file_and_explicit_language_routes_select_multiline_method_names() {
    for (extension, language) in [("js", "javascript"), ("ts", "typescript"), ("jsx", "jsx"), ("tsx", "tsx")] {
        let fixture = Fixture::new();
        let body = if extension.ends_with('x') { "return <div>function Fake()</div>;" } else { "return this;" };
        let source = format!("/* function open() {{}} */\nclass Browser {{\n    open(\n        value\n    ) {{ {body} }}\n}}\n");
        let filename = format!("Browser.{extension}");
        fixture.file(&filename, source.as_bytes());
        fixture.file("capture.txt", source.as_bytes());
        for (path, explicit) in [(filename.as_str(), false), ("capture.txt", true)] {
            let mut args = fixture.file_args(path); values(&mut args, &["--name", "open"]);
            if explicit { values(&mut args, &["--language", language]); }
            let (exit, output) = invoke(&args, || false);
            assert_eq!(exit, EXIT_OK);
            assert!(!output.get("compiler_resolved").flag());
            assert!(!output.get("symbol_inventory_complete").flag());
            let candidates = output.get("candidates").array();
            assert_eq!(candidates.len(), 1);
            let candidate = &candidates[0];
            assert_eq!(candidate.get("language").text(), language);
            assert_eq!(candidate.get("kind").text(), "method");
            assert_eq!(candidate.get("line").number(), 3);
            let range = candidate.get("name_range");
            assert_eq!(&source.as_bytes()[range.get("start").number() as usize..range.get("end").number() as usize], b"open");
            assert_eq!(output.get("stats").get("unsupported_language_files").number(), 0);
        }
    }
}

#[test]
fn javascript_family_live_and_offline_symbols_share_qualified_original_name_evidence() {
    let fixture = Fixture::new();
    fixture.file("module.MJS", b"/* function open() {} */\nexport const open = (\nvalue\n) => value;\n");
    fixture.file("View.JSX", b"class View { open() { return <div>function Fake()</div>; } }\n");
    let typed = utf16("// \u{1f600}\r\ninterface Port { open(value: string): string; }\r\n", false);
    fixture.file("Port.MTS", &typed);
    fixture.file("View.TSX", b"function open() { return <div title=\"function Fake() {}\" />; }\n");
    let mut live = fixture.workspace_args(); values(&mut live, &["--name", "open"]);
    let (exit, output) = invoke(&live, || false);
    assert_eq!(exit, EXIT_OK);
    assert_eq!(output.get("candidates").array().len(), 4);
    assert_eq!(output.get("stats").get("analyzed_files").number(), 4);
    fixture.save();
    fs::rename(fixture.root(), fixture.0.join("retired-js-root")).unwrap();
    let mut saved = fixture.saved_args(); values(&mut saved, &["--name", "open"]);
    let (exit, output) = invoke(&saved, || false);
    assert_eq!(exit, EXIT_OK);
    assert!(!output.get("live_roots_accessed").flag());
    assert!(!output.get("compiler_resolved").flag());
    assert!(!output.get("symbol_inventory_complete").flag());
    let candidates = output.get("candidates").array();
    assert_eq!(candidates.len(), 4);
    for language in ["javascript", "typescript", "jsx", "tsx"] {
        assert_eq!(candidates.iter().filter(|c| c.get("language").text() == language).count(), 1);
    }
    let candidate = candidates.iter().find(|c| c.get("language").text() == "typescript").unwrap();
    let range = candidate.get("name_range");
    let expected: Vec<_> = "open".encode_utf16().flat_map(u16::to_be_bytes).collect();
    assert_eq!(&typed[range.get("start").number() as usize..range.get("end").number() as usize], expected);
    assert_eq!(output.get("stats").get("unsupported_language_files").number(), 0);
}

#[test]
fn c_and_cpp_file_and_explicit_language_routes_return_exact_function_names() {
    for (filename, alias, source, kind) in [
        ("engine.c", "c", b"int open(int value) { return value; }\n".as_slice(), "function"),
        ("engine.h", "h", b"int open(int value);\n".as_slice(), "function"),
        ("Widget.cc", "cpp", b"namespace demo { struct Widget { int open(int n) const { return n; } }; }\n".as_slice(), "method"),
        ("Widget.cxx", "cxx", b"class Widget { public: int open(int n) { return n; } };\n".as_slice(), "method"),
    ] {
        let fixture = Fixture::new();
        fixture.file(filename, source);
        fixture.file("capture.txt", source);
        for (path, explicit) in [(filename, false), ("capture.txt", true)] {
            let mut args = fixture.file_args(path);
            values(&mut args, &["--name", "open"]);
            if explicit { values(&mut args, &["--language", alias]); }
            let (exit, output) = invoke(&args, || false);
            assert_eq!(exit, EXIT_OK);
            assert!(output.get("processing_complete").flag());
            assert!(!output.get("compiler_resolved").flag());
            assert!(!output.get("symbol_inventory_complete").flag());
            let candidates = output.get("candidates").array();
            assert_eq!(candidates.len(), 1);
            let candidate = &candidates[0];
            assert_eq!(candidate.get("language").text(), "cpp");
            assert_eq!(candidate.get("kind").text(), kind);
            let range = candidate.get("name_range");
            assert_eq!(&source[range.get("start").number() as usize..range.get("end").number() as usize], b"open");
        }
    }
}

#[test]
fn cpp_live_and_offline_lookup_keeps_utf16_evidence_and_excludes_lexical_decoys() {
    let fixture = Fixture::new();
    fixture.file("engine.c", b"int open(int n) { return n; }\n");
    fixture.file("engine.h", b"int open(int n);\n");
    let header = utf16("// 😀\r\nnamespace demo { struct Widget { int open(int n) const { return n; } }; }\r\n", false);
    fixture.file("Widget.HPP", &header);
    fixture.file("decoys.cpp", br#"/*
struct open {};
*/
const char *text = R"tag(
class open {};
)tag";
"#);
    let mut live = fixture.workspace_args();
    values(&mut live, &["--name", "open"]);
    let (exit, output) = invoke(&live, || false);
    assert_eq!(exit, EXIT_OK);
    assert_eq!(output.get("candidates").array().len(), 3);
    assert_eq!(output.get("stats").get("analyzed_files").number(), 4);
    fixture.save();
    fs::rename(fixture.root(), fixture.0.join("retired-cpp-root")).unwrap();
    let mut saved = fixture.saved_args();
    values(&mut saved, &["--name", "open"]);
    let (exit, output) = invoke(&saved, || false);
    assert_eq!(exit, EXIT_OK);
    assert!(!output.get("live_roots_accessed").flag());
    assert!(!output.get("compiler_resolved").flag());
    assert!(!output.get("symbol_inventory_complete").flag());
    let candidates = output.get("candidates").array();
    assert_eq!(candidates.len(), 3);
    assert!(candidates.iter().all(|candidate| candidate.get("language").text() == "cpp"));
    let method = candidates.iter().find(|candidate| candidate.get("kind").text() == "method").unwrap();
    let range = method.get("name_range");
    let expected: Vec<_> = "open".encode_utf16().flat_map(u16::to_be_bytes).collect();
    assert_eq!(&header[range.get("start").number() as usize..range.get("end").number() as usize], expected);
    assert_eq!(output.get("stats").get("unsupported_language_files").number(), 0);
}

#[test]
fn large_symbol_files_keep_late_name_offsets_across_live_and_offline_cli_routes() {
    let prefix = "// 😀 retained context\r\n".repeat(5_000);
    let text = format!("{prefix}fn late_target() {{}}\r\n");
    for encoding in 0..3 {
        let fixture = Fixture::new();
        let source = match encoding {
            0 => [b"\xef\xbb\xbf".as_slice(), text.as_bytes()].concat(),
            1 => utf16(&text, true),
            _ => utf16(&text, false),
        };
        let expected = match encoding {
            0 => b"late_target".to_vec(),
            1 => utf16("late_target", true)[2..].to_vec(),
            _ => utf16("late_target", false)[2..].to_vec(),
        };
        assert!(source.len() > 64 * 1024);
        fixture.file("large.rs", &source);
        fixture.save();
        for mut args in [fixture.file_args("large.rs"), fixture.workspace_args()] {
            values(&mut args, &["--name", "late_target"]);
            let (exit, output) = invoke(&args, || false);
            assert_eq!(exit, EXIT_OK); assert!(output.get("processing_complete").flag());
            let rows = output.get("candidates").array(); assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].get("line").number(), 5001);
            let range = rows[0].get("name_range");
            assert_eq!(&source[range.get("start").number() as usize..range.get("end").number() as usize], expected);
        }
        fs::rename(fixture.root(), fixture.0.join("retired-root")).unwrap();
        let mut args = fixture.saved_args(); values(&mut args, &["--name", "late_target"]);
        let (exit, output) = invoke(&args, || false);
        assert_eq!(exit, EXIT_OK); assert!(!output.get("live_roots_accessed").flag());
        let rows = output.get("candidates").array(); assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].get("line").number(), 5001);
        let range = rows[0].get("name_range");
        assert_eq!(&source[range.get("start").number() as usize..range.get("end").number() as usize], expected);
    }
}

#[test]
fn qualified_heading_search_counts_only_documents_and_preserves_source_ranges() {
    let fixture = Fixture::new();
    let raw = utf16("# Deploy!\r\n\r\nordinary Deploy! text\r\n\r\n# Deploy!\r\n", false);
    fixture.file("GUIDE.MD", &raw);
    fixture.file("main.rs", b"// # Deploy!");
    fixture.save();
    // The archive search must never rebind a member to this replacement.
    let args = |mut a: Vec<OsString>| {
        values(&mut a, &["--headings", "--name", "ploy", "--match", "contains"]); a
    };
    let live = invoke(&args(fixture.workspace_args()), || false);
    fixture.file("GUIDE.MD", b"# Replaced\n");
    let saved = invoke(&args(fixture.saved_args()), || false);
    for (exit, output) in [live, saved] {
        assert_eq!(exit, EXIT_OK);
        assert!(output.get("heading_count_complete").flag());
        assert_eq!(output.get("path_excluded_files").number(), 1);
        assert_eq!(output.get("stats").get("member_payload_bytes_read").number(), raw.len() as u64);
        let rows = output.get("candidates").array();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].get("heading_slug").text(), "deploy");
        assert_eq!(rows[1].get("heading_slug").text(), "deploy-2");
        for row in rows {
            assert_eq!(row.get("name").text(), "Deploy!");
            assert_eq!(row.get("level").number(), 1);
            let range = row.get("original_range");
            let start = range.get("start").number() as usize;
            let end = range.get("end").number() as usize;
            assert!(raw[start..end].starts_with(&utf16("# Deploy!", false)[2..]));
        }
    }
}

#[test]
fn large_utf16_heading_search_matches_the_same_late_bytes_in_the_workspace_and_offline_archive() {
    let fixture = Fixture::new();
    let paragraph = format!("{}\r\n\r\n", "a".repeat(124));
    let prefix = format!("# First 😀\r\n\r\n{}", paragraph.repeat(1100));
    let start = utf16(&prefix, false).len();
    assert!(start > 256 * 1024);
    let source = utf16(&format!("{prefix}## Late title\r\n"), false);
    fixture.file("guide.md", &source);
    fixture.save();
    let search = |mut args: Vec<OsString>| {
        values(&mut args, &["--headings", "--name", "Late title", "--match", "exact"]);
        invoke(&args, || false)
    };
    let live = search(fixture.workspace_args());
    fixture.file("guide.md", b"# Changed\n");
    let saved = search(fixture.saved_args());
    for (exit, output) in [live, saved] {
        assert_eq!(exit, EXIT_OK);
        assert!(output.get("heading_count_complete").flag());
        assert_eq!(output.get("stats").get("member_payload_bytes_read").number(), source.len() as u64);
        let rows = output.get("candidates").array();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].get("candidate_id").number(), 2);
        assert_eq!(rows[0].get("heading_slug").text(), "late-title");
        let range = rows[0].get("original_range");
        assert_eq!(range.get("start").number(), start as u64);
        let end = range.get("end").number() as usize;
        assert!(source[start..end].starts_with(&utf16("## Late title", false)[2..]));
    }
}

#[test]
fn explicit_markdown_input_and_zero_row_counts_are_independent_of_suffix_and_visibility() {
    let fixture = Fixture::new();
    fixture.file("NOTES", b"# Install once\n\n# Install twice\n");
    let mut args = fixture.file_args("NOTES");
    values(&mut args, &["--headings", "--name", "Install", "--match", "prefix", "--limit", "0"]);
    let (exit, output) = invoke(&args, || false);
    assert_eq!(exit, EXIT_PARTIAL);
    assert!(output.get("heading_count_complete").flag());
    assert!(output.get("listing_truncated").flag());
    assert!(output.get("candidates").array().is_empty());
    assert_eq!(output.get("stats").get("matching_candidates_seen").number(), 2);
    let (exit, _) = invoke(&args, || true);
    assert_eq!(exit, EXIT_CANCELED);
    let mut other = fixture.file_args("NOTES");
    values(&mut other, &["--headings", "--name", "absent"]);
    assert_eq!(invoke(&other, || false).0, EXIT_NO_MATCH);
}

#[test]
fn unqualified_markdown_and_exhausted_source_budget_remain_partial() {
    let fixture = Fixture::new();
    fixture.file("unqualified.md", b"> # Nested\n");
    let mut args = fixture.file_args("unqualified.md");
    values(&mut args, &["--headings"]);
    let (exit, output) = invoke(&args, || false);
    assert_eq!(exit, EXIT_PARTIAL);
    assert!(!output.get("heading_count_complete").flag());
    assert!(output.get("candidates").array().is_empty());
    assert_eq!(output.get("notices").array()[0].get("reason").text(), "DOCUMENT_READ_INVALID_PROVENANCE");
    values(&mut args, &["--max-bytes", "0"]);
    let (exit, output) = invoke(&args, || false);
    assert_eq!(exit, EXIT_PARTIAL);
    assert_eq!(output.get("stats").get("member_payload_bytes_read").number(), 0);
    assert!(!output.get("heading_count_complete").flag());
    for invalid in [vec!["--language", "rust"], vec!["--encoding", "utf8"], vec!["--references"]] {
        let mut flags = args.clone();
        values(&mut flags, &invalid);
        assert_eq!(invoke(&flags, || false).0, EXIT_ERROR);
    }
}

#[test]
fn qualified_cli_symbols_share_leaf_evidence_across_file_workspace_and_offline_archive() {
    let fixture = Fixture::new();
    let text = "// 🦀\nmod api { fn run() {} }\nmod other { fn run() {} }\n";
    let source = utf16(text, false);
    fixture.file("main.rs", &source);
    for mut args in [fixture.file_args("main.rs"), fixture.workspace_args()] {
        values(&mut args, &["--name", "api::run"]);
        let (exit, page) = invoke(&args, || false);
        assert_eq!(exit, EXIT_OK);
        assert!(page.get("processing_complete").flag());
        assert_eq!(page.get("candidates").array().len(), 1);
        let row = &page.get("candidates").array()[0];
        assert_eq!(row.get("name").text(), "run");
        assert_eq!(row.get("qualified_name").text(), "api::run");
        assert_eq!(row.get("qualification_basis").text(), "lexical-named-ancestors-v1");
        let range = row.get("name_range");
        assert_eq!(&source[range.get("start").number() as usize..range.get("end").number() as usize],
            &utf16("run", false)[2..]);
    }
    fixture.save();
    fs::rename(fixture.root(), fixture.0.join("moved-root")).unwrap();
    let mut args = fixture.saved_args();
    values(&mut args, &["--name", "api::run"]);
    let (exit, page) = invoke(&args, || false);
    assert_eq!(exit, EXIT_OK);
    assert_eq!(page.get("candidates").array()[0].get("qualified_name").text(), "api::run");
    assert!(!page.get("compiler_resolved").flag());
    let mut bare = fixture.saved_args();
    values(&mut bare, &["--name", "run"]);
    assert_eq!(invoke(&bare, || false).1.get("candidates").array().len(), 2);
}

#[test]
fn rust_named_data_members_are_navigable_in_files_live_roots_and_saved_captures() {
    let fixture = Fixture::new();
    let source = utf16("mod wire { enum Event { Data { payload: Vec<u8> } } struct Other { payload: u32 } }", false);
    fixture.file("model.rs", &source);
    fixture.save();
    for mut args in [fixture.file_args("model.rs"), fixture.workspace_args(), fixture.saved_args()] {
        values(&mut args, &["--name", "wire::Event::Data::payload"]);
        let (exit, page) = invoke(&args, || false);
        assert_eq!(exit, EXIT_OK);
        let rows = page.get("candidates").array();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].get("qualified_name").text(), "wire::Event::Data::payload");
        let range = rows[0].get("name_range");
        assert_eq!(&source[range.get("start").number() as usize..range.get("end").number() as usize],
            &utf16("payload", false)[2..]);
    }
}

#[test]
fn qualified_cpp_enumerators_select_exact_utf16_names_in_file_workspace_and_offline_capture() {
    let fixture = Fixture::new();
    let text = "// 😀\nnamespace api { enum class State { Idle, Ready = 1 << 2 }; }
namespace other { enum class State { Ready }; }";
    let source = utf16(text, false);
    fixture.file("protocol.hpp", &source);
    fixture.save();
    let verify = |mut args: Vec<OsString>| {
        values(&mut args, &["--name", "api::State::Ready"]);
        let (exit, page) = invoke(&args, || false);
        assert_eq!(exit, EXIT_OK);
        let rows = page.get("candidates").array();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].get("qualified_name").text(), "api::State::Ready");
        assert_eq!(rows[0].get("kind").text(), "variant");
        let range = rows[0].get("name_range");
        let start = range.get("start").number() as usize;
        assert_eq!(start, 2 + 2 * text[..text.find("Ready").unwrap()].encode_utf16().count());
        assert_eq!(&source[start..range.get("end").number() as usize],
            &utf16("Ready", false)[2..]);
    };
    verify(fixture.file_args("protocol.hpp"));
    verify(fixture.workspace_args());
    fs::rename(fixture.root(), fixture.0.join("moved-root")).unwrap();
    verify(fixture.saved_args());
}

#[test]
fn macro_definitions_are_searchable_through_file_live_and_saved_symbol_routes() {
    for (path, text, query) in [
        ("macros.rs", "mod tools { macro_rules! emit { () => { fn hidden() {} }; } }", "tools::emit"),
        ("macros.hpp", "#define emit(value) do { value; } while (0)\n", "emit"),
    ] {
        let fixture = Fixture::new();
        let source = utf16(text, false);
        fixture.file(path, &source);
        fixture.save();
        for mut args in [fixture.file_args(path), fixture.workspace_args(), fixture.saved_args()] {
            values(&mut args, &["--name", query]);
            let (exit, page) = invoke(&args, || false);
            assert_eq!(exit, EXIT_OK);
            let rows = page.get("candidates").array();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].get("name").text(), "emit");
            assert_eq!(rows[0].get("kind").text(), "macro");
            let range = rows[0].get("name_range");
            assert_eq!(&source[range.get("start").number() as usize..range.get("end").number() as usize],
                &utf16("emit", false)[2..]);
        }
    }
}

#[test]
fn go_qualified_members_share_original_evidence_in_files_workspaces_and_offline_snapshots() {
    let text = "// 😀\r\npackage model\r\ntype Server struct { Port int; *io.Reader }\r\ntype Other struct { Port string }\r\ntype Service interface { Read(p []byte) (n int, err error) }\r\n";
    for (encoding, source) in [text.as_bytes().to_vec(), utf16(text, true), utf16(text, false)]
        .into_iter().enumerate() {
        let fixture = Fixture::new();
        fixture.file("model.go", &source);
        fixture.save();
        for (query, name, kind) in [("Server.Port", "Port", "property"),
            ("Server.Reader", "Reader", "property"), ("Service.Read", "Read", "method")] {
            for mut args in [fixture.file_args("model.go"), fixture.workspace_args()] {
                values(&mut args, &["--name", query]);
                let (exit, page) = invoke(&args, || false);
                assert_eq!(exit, EXIT_OK);
                assert!(page.get("processing_complete").flag());
                assert!(!page.get("compiler_resolved").flag());
                let rows = page.get("candidates").array();
                assert_eq!(rows.len(), 1);
                assert_eq!(rows[0].get("name").text(), name);
                assert_eq!(rows[0].get("kind").text(), kind);
                assert_eq!(rows[0].get("qualified_name").text(), query);
                assert_eq!(rows[0].get("depth").number(), 1);
                let range = rows[0].get("name_range");
                let expected = if encoding == 0 { name.as_bytes().to_vec() }
                    else { utf16(name, encoding == 1)[2..].to_vec() };
                assert_eq!(&source[range.get("start").number() as usize..range.get("end").number() as usize], expected);
            }
        }
        fs::rename(fixture.root(), fixture.0.join("moved-root")).unwrap();
        for (query, name) in [("Server.Port", "Port"), ("Server.Reader", "Reader"), ("Service.Read", "Read")] {
            let mut args = fixture.saved_args();
            values(&mut args, &["--name", query]);
            let (exit, page) = invoke(&args, || false);
            assert_eq!(exit, EXIT_OK);
            assert!(!page.get("live_roots_accessed").flag());
            assert!(!page.get("compiler_resolved").flag());
            let rows = page.get("candidates").array();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].get("qualified_name").text(), query);
            let range = rows[0].get("name_range");
            let expected = if encoding == 0 { name.as_bytes().to_vec() }
                else { utf16(name, encoding == 1)[2..].to_vec() };
            assert_eq!(&source[range.get("start").number() as usize..range.get("end").number() as usize], expected);
        }
    }
}

#[test]
fn python_callback_defaults_and_soft_keywords_keep_exact_public_symbol_evidence() {
    let fixture = Fixture::new();
    let callback = "match = lambda handler=lambda case=1: case, timeout=30: handler(timeout)";
    let source = format!(concat!(
        "DEFAULT_CALLBACK = lambda value=0: value\n",
        "class Record:\n",
        "    {}\n",
        "    type type[match] = list[match]\n",
        "    case: int = 0\n",
        "    CHAIN = ALSO = lambda value=1: value\n",
    ), callback);
    let bytes = utf16(&source, false);
    fixture.file("record.py", &bytes);
    fixture.save();

    // The live file, repository query and independently reopened archive must
    // agree on the qualified name and the original UTF-16 declaration bytes.
    let verify = |mut args: Vec<OsString>| {
        values(&mut args, &["--name", "Record.match"]);
        let (exit, page) = invoke(&args, || false);
        assert_eq!(exit, EXIT_OK);
        let rows = page.get("candidates").array();
        assert_eq!(rows.len(), 1);
        let row = &rows[0];
        assert_eq!(row.get("qualified_name").text(), "Record.match");
        assert_eq!(row.get("kind").text(), "property");
        for (field, expected) in [("original_range", callback), ("name_range", "match")] {
            let range = row.get(field);
            let start = range.get("start").number() as usize;
            let end = range.get("end").number() as usize;
            assert_eq!(&bytes[start..end], &utf16(expected, false)[2..]);
        }
    };
    verify(fixture.file_args("record.py"));
    verify(fixture.workspace_args());
    let (exit, page) = invoke(&fixture.file_args("record.py"), || false);
    assert_eq!(exit, EXIT_OK);
    let labels: Vec<_> = page.get("candidates").array().iter()
        .map(|row| (row.get("name").text(), row.get("kind").text())).collect();
    assert_eq!(labels, [("DEFAULT_CALLBACK", "const"), ("Record", "class"),
        ("match", "property"), ("type", "type"), ("case", "property")]);
    fs::rename(fixture.root(), fixture.0.join("moved-root")).unwrap();
    verify(fixture.saved_args());
}

#[test]
fn counted_reference_pages_cross_file_boundaries_and_keep_exact_source_ranges() {
    let fixture = Fixture::new();
    fixture.file("a.rs", b"hit hit hit\n");
    fixture.file("b.rs", &utf16("hit hit", false));
    fixture.save();
    for mut base in [fixture.workspace_args(), fixture.saved_args()] {
        values(&mut base, &["--references", "--name", "hit", "--count-all"]);
        let (_, all) = invoke(&base, || false);
        let all = all.get("candidates").array();
        assert_eq!(all.len(), 5);
        for offset in [0, 2, 4, 5] {
            let mut args = base.clone();
            values(&mut args, &["--limit", "2", "--skip-matches", &offset.to_string()]);
            let (_, page) = invoke(&args, || false);
            assert!(page.get("candidate_count_complete").flag());
            assert_eq!(page.get("stats").get("matching_candidates_seen").number(), 5);
            assert_eq!(page.get("skipped_matches").number(), offset as u64);
            let rows = page.get("candidates").array();
            let expected = &all[offset..(offset + 2).min(all.len())];
            assert_eq!(rows.len(), expected.len());
            for (row, other) in rows.iter().zip(expected) {
                assert_eq!(row.get("file_id").number(), other.get("file_id").number());
                assert_eq!(row.get("original_range").get("start").number(),
                    other.get("original_range").get("start").number());
            }
            if offset < 4 { assert_eq!(page.get("next_match_offset").number(), (offset + 2) as u64); }
            else { assert!(matches!(page.get("next_match_offset"), Json::Null)); }
        }
        values(&mut base, &["--limit", "0"]);
        let (_, count) = invoke(&base, || false);
        assert_eq!(count.get("stats").get("matching_candidates_seen").number(), 5);
        assert!(count.get("candidate_count_complete").flag());
        assert!(count.get("candidates").array().is_empty());
        assert!(matches!(count.get("next_match_offset"), Json::Null));
    }
}

#[test]
fn outline_and_heading_pages_skip_filtered_matches_in_original_order() {
    let fixture = Fixture::new();
    fixture.file("a.rs", b"fn one() {}\nfn skip() {}\nfn only() {}\nfn once() {}");
    fixture.file("a.md", b"# one\n\n## skip\n\n## only\n\n## once\n");
    for (path, headings) in [("a.rs", false), ("a.md", true)] {
        let mut args = fixture.file_args(path);
        if headings { values(&mut args, &["--headings"]); }
        values(&mut args, &["--match", "prefix", "--name", "on", "--skip-matches", "1", "--limit", "1"]);
        let (exit, page) = invoke(&args, || false);
        assert_eq!(exit, EXIT_PARTIAL);
        assert_eq!(page.get("candidates").array()[0].get("name").text(), "only");
        assert_eq!(page.get("next_match_offset").number(), 2);
        assert_eq!(page.get("stats").get("matching_candidates_seen").number(), 3);
    }
}

#[test]
fn late_qualified_symbols_keep_source_ordinals_and_original_utf16_name_evidence() {
    let fixture = Fixture::new();
    let mut text = String::new();
    for ordinal in 0..4200 { text.push_str(&format!("fn filler_{ordinal}() {{}}\n")); }
    text.push_str("mod api { impl Thing { fn target_needle(&self) {} } }\n");
    let sources = [text.as_bytes().to_vec(), utf16(&text, true), utf16(&text, false)];
    for (index, bytes) in sources.iter().enumerate() { fixture.file(&format!("late-{index}.rs"), bytes); }
    fixture.save();
    let verify = |mut args: Vec<OsString>, expected_rows: usize| {
        values(&mut args, &["--name", "api::Thing::target_needle", "--limit", "3"]);
        let (exit, page) = invoke(&args, || false);
        assert_eq!(exit, EXIT_OK);
        assert!(page.get("processing_complete").flag());
        assert!(page.get("candidate_count_complete").flag());
        assert!(!page.get("symbol_inventory_complete").flag());
        assert_eq!(page.get("stats").get("matching_candidates_seen").number(), expected_rows as u64);
        assert_eq!(page.get("stats").get("item_limited_files").number(), 0);
        assert_eq!(page.get("stats").get("files_without_recognized_declarations").number(), 0);
        let rows = page.get("candidates").array();
        assert_eq!(rows.len(), expected_rows);
        for row in rows {
            assert_eq!(row.get("candidate_id").number(), 4203);
            assert_eq!(row.get("parent_candidate_id").number(), 4202);
            assert_eq!(row.get("qualified_name").text(), "api::Thing::target_needle");
            assert_eq!(row.get("name").text(), "target_needle");
            assert_eq!(row.get("kind").text(), "method");
            assert_eq!(row.get("line").number(), 4201);
            let path = row.get("path").get("hex").text();
            let index = (0..3).find(|index| {
                let suffix: String = format!("late-{index}.rs").bytes()
                    .map(|byte| format!("{byte:02x}")).collect();
                path.ends_with(&suffix)
            }).unwrap();
            let range = row.get("name_range");
            let start = range.get("start").number() as usize;
            let end = range.get("end").number() as usize;
            let expected = if index == 0 { b"target_needle".to_vec() }
                else { utf16("target_needle", index == 1)[2..].to_vec() };
            assert_eq!(&sources[index][start..end], expected);
        }
    };
    for index in 0..3 { verify(fixture.file_args(&format!("late-{index}.rs")), 1); }
    verify(fixture.workspace_args(), 3);
    fs::rename(fixture.root(), fixture.0.join("retired-late-root")).unwrap();
    verify(fixture.saved_args(), 3);
}

#[test]
fn symbol_pages_cross_the_old_inventory_boundary_without_truncating_counts() {
    let fixture = Fixture::new();
    let mut source = String::new();
    for ordinal in 0..4105 { source.push_str(&format!("fn item_{ordinal:04}() {{}}\n")); }
    fixture.file("many.rs", source.as_bytes());
    fixture.save();
    for base in [fixture.file_args("many.rs"), fixture.workspace_args(), fixture.saved_args()] {
        for (skip, limit, expected) in [(4094, 4, 4), (4098, 4, 4), (4102, 4, 3), (4105, 4, 0), (u64::MAX, 4, 0), (0, 0, 0)] {
            let mut args = base.clone();
            values(&mut args, &["--skip-matches", &skip.to_string(), "--limit", &limit.to_string()]);
            let (exit, page) = invoke(&args, || false);
            assert_eq!(exit, EXIT_PARTIAL, "The row window is smaller than the complete candidate count");
            assert!(page.get("processing_complete").flag());
            assert!(page.get("candidate_count_complete").flag());
            assert!(page.get("listing_truncated").flag());
            assert_eq!(page.get("stats").get("matching_candidates_seen").number(), 4105);
            assert_eq!(page.get("stats").get("item_limited_files").number(), 0);
            assert_eq!(page.get("skipped_matches").number(), skip.min(4105));
            let rows = page.get("candidates").array();
            assert_eq!(rows.len(), expected);
            for (index, row) in rows.iter().enumerate() {
                let ordinal = skip + index as u64;
                assert_eq!(row.get("candidate_id").number(), ordinal + 1);
                assert_eq!(row.get("name").text(), format!("item_{ordinal:04}"));
                let range = row.get("name_range");
                assert_eq!(&source.as_bytes()[range.get("start").number() as usize..range.get("end").number() as usize],
                    row.get("name").text().as_bytes());
            }
            if expected > 0 && skip + (expected as u64) < 4105 {
                assert_eq!(page.get("next_match_offset").number(), skip + expected as u64);
            } else { assert!(matches!(page.get("next_match_offset"), Json::Null)); }
        }
        let mut absent = base;
        values(&mut absent, &["--name", "missing_declaration", "--limit", "0"]);
        let (exit, page) = invoke(&absent, || false);
        assert_eq!(exit, EXIT_NO_MATCH);
        assert!(page.get("candidate_count_complete").flag());
        assert_eq!(page.get("stats").get("matching_candidates_seen").number(), 0);
        assert_eq!(page.get("stats").get("files_without_recognized_declarations").number(), 0);
    }
}

#[test]
fn filtered_late_symbol_offsets_count_matches_across_files_not_declaration_ids() {
    let fixture = Fixture::new();
    for (file, count) in [("a.rs", 3), ("b.rs", 2)] {
        let mut source = String::new();
        for ordinal in 0..4200 { source.push_str(&format!("fn filler_{ordinal}() {{}}\n")); }
        for ordinal in 0..count { source.push_str(&format!("fn target_{ordinal}() {{}}\n")); }
        fixture.file(file, source.as_bytes());
    }
    fixture.save();
    for mut base in [fixture.workspace_args(), fixture.saved_args()] {
        values(&mut base, &["--name", "target_", "--match", "prefix"]);
        let (_, all) = invoke(&base, || false);
        let all = all.get("candidates").array();
        assert_eq!(all.len(), 5);
        for offset in [0, 2, 4, 5] {
            let mut args = base.clone();
            values(&mut args, &["--skip-matches", &offset.to_string(), "--limit", "2"]);
            let (_, page) = invoke(&args, || false);
            assert!(page.get("candidate_count_complete").flag());
            assert_eq!(page.get("stats").get("matching_candidates_seen").number(), 5);
            assert_eq!(page.get("stats").get("item_limited_files").number(), 0);
            let expected = &all[offset..(offset + 2).min(all.len())];
            let rows = page.get("candidates").array();
            assert_eq!(rows.len(), expected.len());
            for (row, other) in rows.iter().zip(expected) {
                assert_eq!(row.get("candidate_id").number(), other.get("candidate_id").number());
                assert!(row.get("candidate_id").number() > 4096);
                assert_eq!(row.get("file_id").number(), other.get("file_id").number());
                assert_eq!(row.get("original_range").get("start").number(), other.get("original_range").get("start").number());
            }
        }
    }
}

#[test]
fn a_late_complexity_refusal_discards_tentative_symbol_matches() {
    let fixture = Fixture::new();
    let mut source = "fn target() {}\n".to_owned();
    for ordinal in 0..4200 { source.push_str(&format!("fn filler_{ordinal}() {{}}\n")); }
    source.push_str(&"impl TooDeep {".repeat(129));
    fixture.file("deep.rs", source.as_bytes());
    let mut args = fixture.file_args("deep.rs");
    values(&mut args, &["--name", "target", "--limit", "1"]);
    let (exit, page) = invoke(&args, || false);
    assert_eq!(exit, EXIT_PARTIAL);
    assert!(!page.get("processing_complete").flag());
    assert!(!page.get("candidate_count_complete").flag());
    assert!(page.get("candidates").array().is_empty());
    assert_eq!(page.get("stats").get("refused_files").number(), 1);
    assert_eq!(page.get("notices").array()[0].get("reason").text(), "SYMBOL_COMPLEXITY_LIMIT");
}

#[test]
fn metadata_only_symbol_batches_keep_later_qualified_rows_and_count_the_source_once() {
    let fixture = Fixture::new();
    let mut source = format!("mod {} {{ mod mid {{\n", "x".repeat(4096));
    source.push_str(&"fn wanted() {}\n".repeat(4097));
    source.push_str("} }\nmod mid { fn wanted() {} }\n");
    fixture.file("source.rs", source.as_bytes());
    fixture.save();
    for mut args in [fixture.file_args("source.rs"), fixture.workspace_args(), fixture.saved_args()] {
        values(&mut args, &["--name", "mid::wanted", "--limit", "1"]);
        let (exit, page) = invoke(&args, || false);
        assert_eq!(exit, EXIT_PARTIAL);
        assert!(page.get("processing_complete").flag());
        assert!(page.get("candidate_count_complete").flag());
        assert!(page.get("listing_truncated").flag());
        let stats = page.get("stats");
        assert_eq!(stats.get("analyzed_files").number(), 1);
        assert_eq!(stats.get("matching_candidates_seen").number(), 4098);
        assert_eq!(stats.get("emitted_candidates").number(), 1);
        assert_eq!(stats.get("item_limited_files").number(), 0);
        assert_eq!(stats.get("refused_files").number(), 0);
        assert_eq!(stats.get("analysis_source_bytes").number(), source.len() as u64);
        assert_eq!(stats.get("member_payload_bytes_read").number(), source.len() as u64);
        let rows = page.get("candidates").array();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].get("candidate_id").number(), 4101);
        assert_eq!(rows[0].get("parent_candidate_id").number(), 4100);
        assert_eq!(rows[0].get("qualified_name").text(), "mid::wanted");
        let name = rows[0].get("name_range");
        let start = source.rfind("wanted").unwrap() as u64;
        assert_eq!(name.get("start").number(), start); assert_eq!(name.get("end").number(), start + 6);
        assert!(matches!(page.get("next_match_offset"), Json::Null));
        assert!(page.get("notices").array().iter().any(|notice|
            notice.get("reason").text() == "SYMBOL_QUALIFICATION_METADATA_LIMIT"));
    }
}
