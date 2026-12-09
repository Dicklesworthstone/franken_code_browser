#![forbid(unsafe_code)]
#![cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]

//! Production saved-archive import extraction, reverse navigation and exact
//! reader ownership. Authored code-first; independent batch verification owns
//! execution. No Python/JavaScript/Rust project execution supplies the oracle.
mod support;
#[path = "support/saved_desk.rs"] mod fixture;
use fixture::{Fixture, owner, entry};
use support::{Json, parse};
use std::{fs::{self, OpenOptions}, io::{Seek, SeekFrom, Write}};
use fcb::search::{imports::MAX_IMPORT_SOURCE_BYTES, snapshot::{SnapshotData, SnapshotEntry, SnapshotLimits}};
use fcb::store::Sha256;
use fcb_app::{EXIT_OK, EXIT_PARTIAL};
use fcb_app::host::{HostResponse, reader::ReaderSession, saved_repository::{SavedRepositorySession,
    imports::{SavedImportDirection as Direction, SavedImportSide as Side, SavedImportError as Error,
        MAX_SAVED_IMPORTS, MAX_SAVED_IMPORT_SOURCE_BYTES},
    relationships::RelationshipDirection}};

fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|b| format!("{b:02x}")).collect() }
fn reads(saved: &mut SavedRepositorySession) -> (u64, u64) {
    let info = json(&saved.info(|| false).unwrap());
    (info.get("member_bytes_read").number(), info.get("member_read_calls").number())
}
fn prepare(saved: &mut SavedRepositorySession, generation: u64) -> Json {
    json(&saved.prepare_imports(generation, 64, 1024 * 1024, || false).unwrap())
}
fn copy_all(reader: &mut ReaderSession) -> Json {
    json(&reader.copy_range(0, reader.capture().bytes().len() as u64, || false).unwrap())
}
fn range<'a>(bytes: &'a [u8], value: &Json) -> &'a [u8] {
    &bytes[value.get("start").number() as usize..value.get("end").number() as usize]
}
fn link<'a>(page: &'a Json, path: &[u8], destination: &str) -> &'a Json {
    let path = hex(path);
    page.get("links").array().iter().find(|link| link.get("source_path").get("hex").text() == path
        && link.get("destination").text() == destination).unwrap()
}
fn utf16(text: &str, big: bool) -> Vec<u8> {
    let mut bytes = if big { vec![0xfe, 0xff] } else { vec![0xff, 0xfe] };
    for word in text.encode_utf16() { bytes.extend_from_slice(&if big { word.to_be_bytes() } else { word.to_le_bytes() }); }
    bytes
}




#[test]
fn saved_workspace_dependencies_keep_utf16_evidence_and_offline_raw_paths() {
    let workspace = b"[workspace]\nmembers = [\"app\", \"dep\"]\n[workspace.dependencies]\ndep_alias = { package = \"real-dep\", path = \"dep\" }\n";
    let manifest = b"[package]\nname = \"app\"\n[dependencies.dep_alias]\nworkspace = true\n";
    let dependency = b"[package]\nname = \"real-dep\"\n[lib]\npath = \"code/root.rs\"\n";
    let statement = "use dep_alias::model::Thing;";
    let target = b"pub struct Thing;\n";
    let root = b"pub struct Root;\n";
    for big in [false, true] {
        let source = utf16(&format!("// saved workspace\r\n{statement}\r\n"), big);
        let f = Fixture::new(&[entry(b"workspace/\xff/Cargo.toml", workspace),
            entry(b"workspace/\xff/app/Cargo.toml", manifest),
            entry(b"workspace/\xff/app/src/main.rs", &source),
            entry(b"workspace/\xff/dep/Cargo.toml", dependency),
            entry(b"workspace/\xff/dep/code/root.rs", root),
            entry(b"workspace/\xff/dep/code/model.rs", target)], true);
        let mut saved = f.open(58340 + u64::from(big) * 10);
        let page = prepare(&mut saved, 1);
        assert!(page.get("imports_complete").flag());
        assert_eq!(page.get("resolver").text(), "fcb-closed-catalog-imports-v22");
        assert_eq!(page.get("member_bytes_read").number(),
            (source.len() + manifest.len() + workspace.len() + dependency.len() + root.len() + target.len()) as u64);
        assert_eq!(page.get("peak_source_bytes").number(),
            (source.len() + manifest.len() + workspace.len() + dependency.len()) as u64);
        let row = link(&page, b"workspace/\xff/app/src/main.rs", "dep_alias::model::Thing");
        assert_eq!(row.get("resolution").text(), "captured");
        assert_eq!(row.get("resolution_basis").text(), "rust-path-dependency-prefix-candidate");
        assert_eq!(row.get("target_path").get("hex").text(), hex(b"workspace/\xff/dep/code/model.rs"));
        assert_eq!(range(&source, row.get("evidence_range")), &utf16(statement, big)[2..]);
        let before = reads(&mut saved);
        let incoming = json(&saved.import_page(1, Some(row.get("target_member").number().try_into().unwrap()),
            Direction::Incoming, 0, 64, || false).unwrap());
        assert_eq!(incoming.get("matching_links").number(), 1);
        assert_eq!(reads(&mut saved), before);
        let (mut reader, receipt) = saved.open_import_reader(owner(58341 + u64::from(big) * 10),
            1, row.get("link_id").number(), Side::Target, || false).unwrap();
        assert!(!json(&receipt).get("live_source_reopened").flag());
        saved.clear_imports(2, || false).unwrap(); drop(saved);
        fs::rename(&f.path, f.root.join("moved-workspace.fcbs")).unwrap();
        assert_eq!(copy_all(&mut reader).get("original_hex").text(), hex(target));
    }
}

#[test]
fn saved_missing_workspace_evidence_cannot_authorize_an_inherited_target() {
    let source = b"use dep::Root;\n";
    let manifest = b"[package]\nname = \"app\"\n[dependencies]\ndep.workspace = true\n";
    let f = Fixture::new(&[
        SnapshotEntry { path: b"Cargo.toml", observed_bytes: 64, data: SnapshotData::Unavailable("READ_DENIED") },
        entry(b"app/Cargo.toml", manifest), entry(b"app/src/main.rs", source),
        entry(b"dep/Cargo.toml", b"[package]\nname = \"dep\"\n"),
        entry(b"dep/src/lib.rs", b"pub struct Root;\n")], true);
    let mut saved = f.open(58360);
    let page = prepare(&mut saved, 1);
    let row = link(&page, b"app/src/main.rs", "dep::Root");
    assert_eq!(row.get("resolution_basis").text(), "rust-dependency-context-unavailable");
    assert_eq!(row.get("target_member"), &Json::Null);
    assert!(saved.open_import_reader(owner(58361), 1, row.get("link_id").number(),
        Side::Target, || false).is_err());
}

#[test]
fn saved_workspace_budget_and_corruption_preserve_previous_import_inventory() {
    let workspace = b"[workspace]\nmembers = [\"app\", \"dep\"]\n[workspace.dependencies]\ndep = { path = \"dep\" }\n";
    let manifest = b"[package]\nname = \"app\"\n[dependencies]\ndep.workspace = true\n";
    let dependency = b"[package]\nname = \"dep\"\n";
    let source = b"use dep::Root;\n";
    let target = b"pub struct Root;\n";
    let f = Fixture::new(&[entry(b"Cargo.toml", workspace), entry(b"app/Cargo.toml", manifest),
        entry(b"app/src/main.rs", source), entry(b"dep/Cargo.toml", dependency),
        entry(b"dep/src/lib.rs", target)], true);
    let mut saved = f.open(58370);
    let capped = json(&saved.prepare_imports(1, 64, (source.len() + manifest.len()) as u64, || false).unwrap());
    assert_eq!(capped.get("member_bytes_read").number(), (source.len() + manifest.len()) as u64);
    assert_eq!(link(&capped, b"app/src/main.rs", "dep::Root").get("target_member"), &Json::Null);
    let complete = json(&saved.prepare_imports(2, 64,
        (source.len() + manifest.len() + workspace.len() + dependency.len() + target.len()) as u64, || false).unwrap());
    assert!(complete.get("imports_complete").flag());
    let row = link(&complete, b"app/src/main.rs", "dep::Root");
    let (mut retained, _) = saved.open_import_reader(owner(58371), 2,
        row.get("link_id").number(), Side::Target, || false).unwrap();
    let accepted = json(&saved.import_page(2, None, Direction::All, 0, 64, || false).unwrap());
    let at = f.bytes.windows(workspace.len()).position(|bytes| bytes == workspace).unwrap();
    let mut writer = OpenOptions::new().write(true).open(&f.path).unwrap();
    writer.seek(SeekFrom::Start(at as u64)).unwrap(); writer.write_all(b"X").unwrap(); writer.flush().unwrap();
    assert!(saved.prepare_imports(3, 64, 1024 * 1024, || false).is_err());
    assert_eq!(saved.import_generation(), Some(2));
    assert_eq!(json(&saved.import_page(2, None, Direction::All, 0, 64, || false).unwrap()), accepted);
    assert_eq!(copy_all(&mut retained).get("original_hex").text(), hex(target));
}

#[test]
fn saved_cargo_dependencies_keep_utf16_evidence_raw_paths_and_independent_readers() {
    let manifest = b"[package]\nname = \"app\"\n[dependencies.dep_alias]\npackage = \"real-dep\"\npath = \"../dep\"\n";
    let dependency = b"[package]\nname = \"real-dep\"\n[lib]\npath = \"code/root.rs\"\n";
    let statement = "use dep_alias::model::Thing;";
    let target = b"pub struct Thing;\n";
    let root = b"pub struct Root;\n";
    for big in [false, true] {
        let source = utf16(&format!("// \u{1f980} saved dependency\r\nuse dep_alias::model;\r\n{statement}\r\n"), big);
        let f = Fixture::new(&[entry(b"workspace/\xff/app/Cargo.toml", manifest),
            entry(b"workspace/\xff/app/src/main.rs", &source), entry(b"workspace/\xff/dep/Cargo.toml", dependency),
            entry(b"workspace/\xff/dep/code/root.rs", root), entry(b"workspace/\xff/dep/code/model.rs", target)], true);
        let mut saved = f.open(58240 + u64::from(big) * 10);
        let page = prepare(&mut saved, 1);
        assert!(page.get("imports_complete").flag());
        assert_eq!(page.get("member_bytes_read").number(),
            (source.len() + manifest.len() + 2 * dependency.len() + root.len() + target.len()) as u64);
        assert_eq!(page.get("peak_source_bytes").number(), (source.len() + manifest.len() + dependency.len()) as u64);
        let row = link(&page, b"workspace/\xff/app/src/main.rs", "dep_alias::model::Thing");
        assert_eq!(row.get("resolution").text(), "captured");
        assert_eq!(row.get("resolution_basis").text(), "rust-path-dependency-prefix-candidate");
        assert_eq!(row.get("target_path").get("hex").text(), hex(b"workspace/\xff/dep/code/model.rs"));
        assert_eq!(range(&source, row.get("evidence_range")), &utf16(statement, big)[2..]);
        assert_eq!(range(&source, row.get("specifier_range")), &utf16("dep_alias::model::Thing", big)[2..]);
        assert_eq!(link(&page, b"workspace/\xff/app/src/main.rs", "dep_alias::model").get("resolution_basis").text(),
            "rust-path-dependency-file-candidate");
        let before = reads(&mut saved);
        let incoming = json(&saved.import_page(1, Some(row.get("target_member").number().try_into().unwrap()),
            Direction::Incoming, 0, 64, || false).unwrap());
        assert_eq!(incoming.get("matching_links").number(), 2);
        assert_eq!(reads(&mut saved), before);
        let id = row.get("link_id").number();
        let (mut evidence, receipt) = saved.open_import_reader(owner(58241 + u64::from(big) * 10),
            1, id, Side::Evidence, || false).unwrap();
        assert_eq!(json(&receipt).get("selection"), row.get("evidence_range"));
        let (mut reader, receipt) = saved.open_import_reader(owner(58242 + u64::from(big) * 10),
            1, id, Side::Target, || false).unwrap();
        assert_eq!(json(&receipt).get("source_digest").text(), Sha256::digest(target).to_hex());
        assert!(!json(&receipt).get("live_source_reopened").flag());
        saved.clear_imports(2, || false).unwrap(); drop(saved);
        fs::rename(&f.path, f.root.join("moved-cargo.fcbs")).unwrap();
        assert_eq!(copy_all(&mut evidence).get("original_hex").text(), hex(&source));
        assert_eq!(copy_all(&mut reader).get("original_hex").text(), hex(target));
    }
}

#[test]
fn saved_cargo_metadata_limits_and_corruption_preserve_accepted_imports() {
    let source = b"use dep_alias::Root;\n";
    let manifest = b"[package]\nname = \"app\"\n[dependencies]\ndep_alias = { package = \"real-dep\", path = \"../dep\" }\n";
    let dependency = b"[package]\nname = \"real-dep\"\n";
    let target = b"pub struct Root;\n";
    let f = Fixture::new(&[entry(b"app/Cargo.toml", manifest), entry(b"app/src/main.rs", source),
        entry(b"dep/Cargo.toml", dependency), entry(b"dep/src/lib.rs", target)], true);
    let mut saved = f.open(58260);
    let capped = json(&saved.prepare_imports(1, 64, (source.len() + manifest.len()) as u64, || false).unwrap());
    assert_eq!(capped.get("member_bytes_read").number(), (source.len() + manifest.len()) as u64);
    assert_eq!(capped.get("source_limited_members").number(), 1);
    let unresolved = link(&capped, b"app/src/main.rs", "dep_alias::Root");
    assert_eq!(unresolved.get("resolution_basis").text(), "rust-dependency-context-unavailable");
    assert_eq!(unresolved.get("target_member"), &Json::Null);
    let exact = json(&saved.prepare_imports(2, 64,
        (source.len() + manifest.len() + dependency.len() + target.len()) as u64, || false).unwrap());
    assert!(exact.get("imports_complete").flag());
    let row = link(&exact, b"app/src/main.rs", "dep_alias::Root");
    assert_eq!(row.get("resolution").text(), "captured");
    let (mut retained, _) = saved.open_import_reader(owner(58261), 2, row.get("link_id").number(), Side::Target, || false).unwrap();
    let accepted = json(&saved.import_page(2, None, Direction::All, 0, 64, || false).unwrap());
    let at = f.bytes.windows(dependency.len()).position(|bytes| bytes == dependency).unwrap();
    let mut writer = OpenOptions::new().write(true).open(&f.path).unwrap();
    writer.seek(SeekFrom::Start(at as u64)).unwrap(); writer.write_all(b"X").unwrap(); writer.flush().unwrap();
    assert!(saved.prepare_imports(3, 64, 1024, || false).is_err());
    assert_eq!(saved.import_generation(), Some(2));
    assert_eq!(json(&saved.import_page(2, None, Direction::All, 0, 64, || false).unwrap()), accepted);
    assert_eq!(copy_all(&mut retained).get("original_hex").text(), hex(target));
}

#[test]
fn saved_cargo_ambiguous_unavailable_and_missing_metadata_never_grant_target_readers() {
    let source = b"use dep::model;\nuse absent_meta::Root;\nuse unavailable::Root;\n";
    let manifest = b"[package]\nname = \"app\"\n[dependencies]\ndep = { path = \"../dep\" }\nabsent_meta = { path = \"../absent_meta\" }\nunavailable = { path = \"../unavailable\" }\n";
    let f = Fixture::new(&[entry(b"app/Cargo.toml", manifest), entry(b"app/src/main.rs", source),
        entry(b"dep/Cargo.toml", b"[package]\nname = \"dep\"\n"), entry(b"dep/src/lib.rs", b"pub struct Root;\n"),
        entry(b"dep/src/model.rs", b"pub struct Thing;\n"), entry(b"dep/src/model/mod.rs", b"pub struct Thing;\n"),
        SnapshotEntry { path: b"absent_meta/Cargo.toml", observed_bytes: 64, data: SnapshotData::Unavailable("READ_DENIED") },
        entry(b"absent_meta/src/lib.rs", b"pub struct Root;\n"),
        entry(b"unavailable/Cargo.toml", b"[package]\nname = \"unavailable\"\n"),
        SnapshotEntry { path: b"unavailable/src/lib.rs", observed_bytes: 64, data: SnapshotData::Unavailable("READ_DENIED") }], true);
    let mut saved = f.open(58270);
    let page = prepare(&mut saved, 1);
    for (destination, resolution, basis) in [
        ("dep::model", "ambiguous", "ambiguous-catalog-target"),
        ("absent_meta::Root", "unresolved", "rust-dependency-context-unavailable"),
        ("unavailable::Root", "unavailable", "rust-path-dependency-prefix-candidate"),
    ] {
        let row = link(&page, b"app/src/main.rs", destination);
        assert_eq!(row.get("resolution").text(), resolution);
        assert_eq!(row.get("resolution_basis").text(), basis);
        assert!(saved.open_import_reader(owner(58271), 1, row.get("link_id").number(), Side::Target, || false).is_err());
    }
}

#[test]
fn saved_inline_rust_modules_keep_exact_nested_evidence_and_offline_targets() {
    let statement = "mod outer { mod child; use self::child::Thing; mod inner { use super::child::Thing; } }";
    let source = utf16(&format!("// \u{1f980} retained module\r\n{statement}\r\n"), false);
    let target = b"pub struct Thing;\n";
    let f = Fixture::new(&[entry(b"src/lib.rs", &source), entry(b"src/outer/child.rs", target),
        entry(b"src/child.rs", b"pub struct WrongModule;\n")], true);
    let mut saved = f.open(58200);
    let page = prepare(&mut saved, 1);
    assert!(page.get("imports_complete").flag());
    assert_eq!(page.get("links_seen").number(), 3);
    assert_eq!(page.get("extractor").text(), "franken-markdown-d6fbd1d5/import-statements-v10");
    assert_eq!(page.get("resolver").text(), "fcb-closed-catalog-imports-v22");
    for (destination, statement, kind, basis) in [
        ("child", "mod child;", "rust-module", "rust-module-file-candidate"),
        ("self::child::Thing", "use self::child::Thing;", "rust-use", "rust-use-module-prefix-candidate"),
        ("super::child::Thing", "use super::child::Thing;", "rust-use", "rust-use-module-prefix-candidate"),
    ] {
        let row = link(&page, b"src/lib.rs", destination);
        assert_eq!(row.get("lexical_import_kind").text(), kind);
        assert_eq!(row.get("resolution").text(), "captured");
        assert_eq!(row.get("resolution_basis").text(), basis);
        assert_eq!(row.get("source_digest").text(), Sha256::digest(&source).to_hex());
        assert_eq!(range(&source, row.get("evidence_range")), &utf16(statement, false)[2..]);
        assert_eq!(range(&source, row.get("specifier_range")), &utf16(destination, false)[2..]);
        assert_eq!(row.get("target_path").get("hex").text(), hex(b"src/outer/child.rs"));
        assert_eq!(row.get("target_digest").text(), Sha256::digest(target).to_hex());
    }
    let row = link(&page, b"src/lib.rs", "super::child::Thing");
    let before = reads(&mut saved);
    let incoming = json(&saved.import_page(1, Some(row.get("target_member").number().try_into().unwrap()), Direction::Incoming, 0, 64, || false).unwrap());
    assert_eq!(incoming.get("links").array(), page.get("links").array());
    assert_eq!(reads(&mut saved), before);
    fs::rename(&f.path, f.root.join("held-inline.fcbs")).unwrap();
    fs::write(&f.path, b"replacement is not an archive").unwrap();
    let id = row.get("link_id").number();
    let (mut evidence, receipt) = saved.open_import_reader(owner(58201), 1, id, Side::Evidence, || false).unwrap();
    assert_eq!(json(&receipt).get("selection"), row.get("evidence_range"));
    let (mut reader, receipt) = saved.open_import_reader(owner(58202), 1, id, Side::Target, || false).unwrap();
    assert_eq!(json(&receipt).get("source_digest").text(), Sha256::digest(target).to_hex());
    assert!(!json(&receipt).get("live_source_reopened").flag());
    saved.clear_imports(2, || false).unwrap(); drop(saved);
    assert_eq!(copy_all(&mut evidence).get("original_hex").text(), hex(&source));
    assert_eq!(copy_all(&mut reader).get("original_hex").text(), hex(target));
}

#[test]
fn saved_rust_path_modules_preserve_utf16_attribute_evidence_and_offline_readers() {
    let statement = "#[path = \"platform/custom.rs\"] pub(crate) mod child;";
    let target = b"pub const VALUE: usize = 7;\n";
    for big in [false, true] {
        let source = utf16(&format!("// \u{1f980} captured Rust\r\n{statement}\r\n"), big);
        let f = Fixture::new(&[entry(b"src/parent.rs", &source), entry(b"src/platform/custom.rs", target)], true);
        let mut saved = f.open(58140 + u64::from(big) * 10);
        let page = prepare(&mut saved, 1);
        assert!(page.get("imports_complete").flag());
        let row = link(&page, b"src/parent.rs", "platform/custom.rs");
        assert_eq!(row.get("lexical_import_kind").text(), "rust-path-module");
        assert_eq!(row.get("resolution_basis").text(), "rust-path-attribute-candidate");
        assert_eq!(range(&source, row.get("evidence_range")), &utf16(statement, big)[2..]);
        assert_eq!(range(&source, row.get("specifier_range")), &utf16("platform/custom.rs", big)[2..]);
        assert_eq!(row.get("target_path").get("hex").text(), hex(b"src/platform/custom.rs"));
        let before = reads(&mut saved);
        let incoming = json(&saved.import_page(1, Some(row.get("target_member").number().try_into().unwrap()),
            Direction::Incoming, 0, 64, || false).unwrap());
        assert_eq!(incoming.get("links").array(), page.get("links").array());
        assert_eq!(reads(&mut saved), before);
        let id = row.get("link_id").number();
        let (mut evidence, receipt) = saved.open_import_reader(owner(58141 + u64::from(big) * 10),
            1, id, Side::Evidence, || false).unwrap();
        assert_eq!(json(&receipt).get("selection"), row.get("evidence_range"));
        let (mut reader, receipt) = saved.open_import_reader(owner(58142 + u64::from(big) * 10),
            1, id, Side::Target, || false).unwrap();
        assert_eq!(json(&receipt).get("source_digest").text(), Sha256::digest(target).to_hex());
        assert!(!json(&receipt).get("live_source_reopened").flag());
        saved.clear_imports(2, || false).unwrap(); drop(saved);
        fs::rename(&f.path, f.root.join("moved-rust-path.fcbs")).unwrap();
        assert_eq!(copy_all(&mut evidence).get("original_hex").text(), hex(&source));
        assert_eq!(copy_all(&mut reader).get("original_hex").text(), hex(target));
    }
}

#[test]
fn saved_rust_path_targets_preserve_unavailable_and_missing_evidence() {
    let source = b"#[path = \"unavailable.rs\"] mod unavailable;\n#[path = \"missing.rs\"] mod missing;\n";
    let f = Fixture::new(&[entry(b"main.rs", source), SnapshotEntry { path: b"unavailable.rs", observed_bytes: 50,
        data: SnapshotData::Unavailable("READ_DENIED") }], true);
    let mut saved = f.open(58160);
    let page = prepare(&mut saved, 1);
    for (destination, resolution, basis) in [("unavailable.rs", "unavailable", "rust-path-attribute-candidate"),
        ("missing.rs", "missing", "no-catalog-target")] {
        let row = link(&page, b"main.rs", destination);
        assert_eq!(row.get("resolution").text(), resolution);
        assert_eq!(row.get("resolution_basis").text(), basis);
        assert!(saved.open_import_reader(owner(58161), 1, row.get("link_id").number(), Side::Target, || false).is_err());
    }
}

#[test]
fn saved_typescript_extension_candidates_keep_utf16_evidence_and_offline_readers() {
    let statement = "import { value } from './child.js';";
    let target = b"export const value: number = 7;\n";
    for big in [false, true] {
        let source = utf16(&format!("// \u{1f980} captured TypeScript\r\n{statement}\r\n"), big);
        let f = Fixture::new(&[entry(b"src/main.ts", &source), entry(b"src/child.ts", target)], true);
        let mut saved = f.open(58100 + u64::from(big) * 10);
        let page = prepare(&mut saved, 1);
        assert!(page.get("imports_complete").flag());
        let row = link(&page, b"src/main.ts", "./child.js");
        assert_eq!(row.get("resolution_basis").text(), "typescript-source-extension-candidate");
        assert_eq!(row.get("target_path").get("hex").text(), hex(b"src/child.ts"));
        assert_eq!(range(&source, row.get("evidence_range")), &utf16(statement, big)[2..]);
        assert_eq!(range(&source, row.get("specifier_range")), &utf16("./child.js", big)[2..]);
        let before = reads(&mut saved);
        let incoming = json(&saved.import_page(1, Some(row.get("target_member").number().try_into().unwrap()),
            Direction::Incoming, 0, 64, || false).unwrap());
        assert_eq!(incoming.get("links").array(), page.get("links").array());
        assert_eq!(reads(&mut saved), before);
        let id = row.get("link_id").number();
        let (mut evidence, receipt) = saved.open_import_reader(owner(58101 + u64::from(big) * 10),
            1, id, Side::Evidence, || false).unwrap();
        assert_eq!(json(&receipt).get("selection"), row.get("evidence_range"));
        let (mut reader, receipt) = saved.open_import_reader(owner(58102 + u64::from(big) * 10),
            1, id, Side::Target, || false).unwrap();
        assert_eq!(json(&receipt).get("source_digest").text(), Sha256::digest(target).to_hex());
        assert!(!json(&receipt).get("live_source_reopened").flag());
        saved.clear_imports(2, || false).unwrap(); drop(saved);
        fs::rename(&f.path, f.root.join("moved-typescript.fcbs")).unwrap();
        assert_eq!(copy_all(&mut evidence).get("original_hex").text(), hex(&source));
        assert_eq!(copy_all(&mut reader).get("original_hex").text(), hex(target));
    }
}

#[test]
fn saved_typescript_ambiguous_and_unavailable_candidates_cannot_open_targets() {
    let source = b"import './same.js'; import './absent.cjs';";
    let f = Fixture::new(&[entry(b"main.ts", source), entry(b"same.ts", b"export {};"),
        entry(b"same.d.ts", b"export {};"), SnapshotEntry { path: b"absent.cts", observed_bytes: 50,
            data: SnapshotData::Unavailable("READ_DENIED") }], true);
    let mut saved = f.open(58120);
    let page = prepare(&mut saved, 1);
    for (destination, resolution, basis) in [("./same.js", "ambiguous", "ambiguous-catalog-target"),
        ("./absent.cjs", "unavailable", "typescript-source-extension-candidate")] {
        let row = link(&page, b"main.ts", destination);
        assert_eq!(row.get("resolution").text(), resolution);
        assert_eq!(row.get("resolution_basis").text(), basis);
        assert!(saved.open_import_reader(owner(58121), 1, row.get("link_id").number(), Side::Target, || false).is_err());
    }
}

#[test]
fn saved_java_imports_preserve_utf16_evidence_and_offline_source_readers() {
    let statement = "import example.Tool;";
    let target = b"package example; public class Tool { public static final int VALUE = 7; }\n";
    for big in [false, true] {
        let source = utf16(&format!("// \u{1f980} archived Java\r\npackage app;\r\n{statement}\r\nimport static example.Tool.VALUE;\r\nimport example.*;\r\nclass Main {{}}\r\n"), big);
        let f = Fixture::new(&[entry(b"src/main/java/app/Main.java", &source),
            entry(b"src/main/java/example/Tool.java", target)], true);
        let mut saved = f.open(58040 + u64::from(big) * 10);
        let page = prepare(&mut saved, 1);
        assert!(page.get("imports_complete").flag());
        assert_eq!(page.get("source_members").number(), 2);
        assert_eq!(page.get("links_seen").number(), 3);
        let row = link(&page, b"src/main/java/app/Main.java", "example.Tool");
        assert_eq!(row.get("language").text(), "java");
        assert_eq!(row.get("lexical_import_kind").text(), "java-import");
        assert_eq!(row.get("resolution_basis").text(), "java-source-file-candidate");
        assert_eq!(range(&source, row.get("evidence_range")), &utf16(statement, big)[2..]);
        assert_eq!(range(&source, row.get("specifier_range")), &utf16("example.Tool", big)[2..]);
        assert_eq!(row.get("target_path").get("hex").text(), hex(b"src/main/java/example/Tool.java"));
        let wildcard = link(&page, b"src/main/java/app/Main.java", "example.*");
        assert_eq!(wildcard.get("resolution_basis").text(), "unresolved-java-wildcard");
        assert_eq!(wildcard.get("target_member"), &Json::Null);
        let before = reads(&mut saved);
        let incoming = json(&saved.import_page(1, Some(row.get("target_member").number().try_into().unwrap()),
            Direction::Incoming, 0, 64, || false).unwrap());
        assert_eq!(incoming.get("matching_links").number(), 2);
        assert_eq!(reads(&mut saved), before);
        let id = row.get("link_id").number();
        let (mut evidence, receipt) = saved.open_import_reader(owner(58041 + u64::from(big) * 10),
            1, id, Side::Evidence, || false).unwrap();
        assert_eq!(json(&receipt).get("selection"), row.get("evidence_range"));
        let (mut reader, receipt) = saved.open_import_reader(owner(58042 + u64::from(big) * 10),
            1, id, Side::Target, || false).unwrap();
        assert_eq!(json(&receipt).get("source_digest").text(), Sha256::digest(target).to_hex());
        assert!(!json(&receipt).get("live_source_reopened").flag());
        saved.clear_imports(2, || false).unwrap(); drop(saved);
        fs::rename(&f.path, f.root.join("moved-java.fcbs")).unwrap();
        assert_eq!(copy_all(&mut evidence).get("original_hex").text(), hex(&source));
        assert_eq!(copy_all(&mut reader).get("original_hex").text(), hex(target));
    }
}

#[test]
fn saved_java_unavailable_and_ambiguous_targets_never_acquire_reader_authority() {
    let source = b"import absent.Tool;\nimport duplicate.Tool;\nclass Main {}\n";
    let target = b"package duplicate; class Tool {}\n";
    let f = Fixture::new(&[entry(b"src/main/java/app/Main.java", source),
        SnapshotEntry { path: b"src/main/java/absent/Tool.java", observed_bytes: 50,
            data: SnapshotData::Unavailable("READ_DENIED") },
        entry(b"duplicate/Tool.java", target), entry(b"src/main/java/duplicate/Tool.java", target)], true);
    let mut saved = f.open(58060);
    let page = prepare(&mut saved, 1);
    assert!(!page.get("imports_complete").flag());
    for (destination, resolution, basis) in [("absent.Tool", "unavailable", "java-source-file-candidate"),
        ("duplicate.Tool", "ambiguous", "ambiguous-catalog-target")] {
        let row = link(&page, b"src/main/java/app/Main.java", destination);
        assert_eq!(row.get("resolution").text(), resolution);
        assert_eq!(row.get("resolution_basis").text(), basis);
        assert!(saved.open_import_reader(owner(58061), 1, row.get("link_id").number(), Side::Target, || false).is_err());
    }
}

#[test]
fn saved_go_imports_keep_utf16_evidence_module_candidates_and_offline_readers() {
    let module = b"module example.local/project\n";
    let statement = "import alias \"example.local/project/pkg\"";
    let target = b"package pkg\nconst Value = 7\n";
    for big in [false, true] {
        let source = utf16(&format!("package main\r\n{statement}\r\n"), big);
        let f = Fixture::new(&[entry(b"go.mod", module), entry(b"main.go", &source),
            entry(b"pkg/a.go", target), entry(b"pkg/z.go", b"package pkg\n")], true);
        let mut saved = f.open(57980 + u64::from(big) * 10);
        let result = prepare(&mut saved, 1);
        assert!(result.get("imports_complete").flag());
        assert_eq!(result.get("source_members").number(), 3);
        assert_eq!(result.get("member_bytes_read").number(),
            (source.len() + module.len() + target.len() + b"package pkg\n".len()) as u64);
        assert_eq!(result.get("peak_source_bytes").number(), (source.len() + module.len()) as u64);
        let row = link(&result, b"main.go", "example.local/project/pkg");
        let id = row.get("link_id").number();
        assert_eq!(row.get("resolution_basis").text(), "go-module-package-file-candidate");
        assert_eq!(row.get("target_path").get("hex").text(), hex(b"pkg/a.go"));
        assert_eq!(range(&source, row.get("evidence_range")), &utf16(statement, big)[2..]);
        assert_eq!(range(&source, row.get("specifier_range")), &utf16("example.local/project/pkg", big)[2..]);
        let before = reads(&mut saved);
        let incoming = json(&saved.import_page(1, Some(row.get("target_member").number().try_into().unwrap()),
            Direction::Incoming, 0, 64, || false).unwrap());
        assert_eq!(incoming.get("matching_links").number(), 1);
        assert_eq!(&incoming.get("links").array()[0], row);
        assert_eq!(reads(&mut saved), before);
        let (mut evidence, receipt) = saved.open_import_reader(owner(57981 + u64::from(big) * 10),
            1, id, Side::Evidence, || false).unwrap();
        assert_eq!(json(&receipt).get("selection"), row.get("evidence_range"));
        let (mut reader, receipt) = saved.open_import_reader(owner(57982 + u64::from(big) * 10),
            1, id, Side::Target, || false).unwrap();
        assert_eq!(json(&receipt).get("source_digest").text(), Sha256::digest(target).to_hex());
        assert!(!json(&receipt).get("live_source_reopened").flag());
        saved.clear_imports(2, || false).unwrap(); drop(saved);
        fs::rename(&f.path, f.root.join("moved.fcbs")).unwrap();
        assert_eq!(copy_all(&mut evidence).get("original_hex").text(), hex(&source));
        assert_eq!(copy_all(&mut reader).get("original_hex").text(), hex(target));
    }
}

#[test]
fn saved_go_missing_metadata_nested_boundaries_and_byte_limits_do_not_guess_targets() {
    let module = b"module example.local/project\n";
    let source = b"package main\nimport \"example.local/project/pkg\"\n";
    let target = b"package pkg\n";
    let f = Fixture::new(&[entry(b"go.mod", module), entry(b"main.go", source), entry(b"pkg/a.go", target)], true);
    let mut saved = f.open(58001);
    let capped = json(&saved.prepare_imports(1, 64, source.len() as u64, || false).unwrap());
    assert_eq!(capped.get("member_bytes_read").number(), source.len() as u64);
    assert_eq!(capped.get("source_limited_members").number(), 1);
    assert_eq!(link(&capped, b"main.go", "example.local/project/pkg").get("resolution_basis").text(),
        "go-module-context-unavailable");
    let exact = json(&saved.prepare_imports(2, 64, (module.len() + source.len() + target.len()) as u64, || false).unwrap());
    assert!(exact.get("imports_complete").flag());
    assert_eq!(link(&exact, b"main.go", "example.local/project/pkg").get("resolution").text(), "captured");
    let parent = b"package parent\nimport \"example.local/project/nested/pkg\"\n";
    let nested = Fixture::new(&[entry(b"go.mod", module), entry(b"main.go", parent),
        SnapshotEntry { path: b"nested/go.mod", observed_bytes: 50, data: SnapshotData::Unavailable("READ_DENIED") },
        entry(b"nested/main.go", source), entry(b"nested/pkg/a.go", target), entry(b"pkg/a.go", target)], true);
    let mut saved = nested.open(58002);
    let result = prepare(&mut saved, 1);
    assert_eq!(link(&result, b"main.go", "example.local/project/nested/pkg").get("resolution_basis").text(),
        "go-nested-module-boundary");
    let inner = link(&result, b"nested/main.go", "example.local/project/pkg");
    assert_eq!(inner.get("resolution_basis").text(), "go-module-context-unavailable");
    assert_eq!(inner.get("target_member"), &Json::Null);
}

#[test]
fn corrupt_go_module_cannot_replace_accepted_archive_imports() {
    let module = b"module example.local/project\n";
    let source = b"package main\nimport \"example.local/project/pkg\"\n";
    let target = b"package pkg\n";
    let f = Fixture::new(&[entry(b"go.mod", module), entry(b"main.go", source), entry(b"pkg/a.go", target)], true);
    let mut saved = f.open(58011);
    prepare(&mut saved, 1);
    let old = json(&saved.import_page(1, None, Direction::All, 0, 64, || false).unwrap());
    let (mut retained, _) = saved.open_import_reader(owner(58012), 1, 1, Side::Target, || false).unwrap();
    let at = f.bytes.windows(module.len()).position(|bytes| bytes == module).unwrap();
    let mut writer = OpenOptions::new().write(true).open(&f.path).unwrap();
    writer.seek(SeekFrom::Start(at as u64)).unwrap(); writer.write_all(b"X").unwrap(); writer.flush().unwrap();
    assert!(saved.prepare_imports(2, 64, 1024, || false).is_err());
    assert_eq!(saved.import_generation(), Some(1));
    assert_eq!(json(&saved.import_page(1, None, Direction::All, 0, 64, || false).unwrap()), old);
    assert_eq!(copy_all(&mut retained).get("original_hex").text(), hex(target));
}

#[test]
fn saved_cpp_angle_candidates_keep_exact_utf16_evidence_and_offline_target_readers() {
    let statement = "# include <project/café.hpp>";
    let header = b"#pragma once\nstruct Saved {};\n";
    let root_header = b"#pragma once\nstruct Root {};\n";
    for big in [false, true] {
        let source = utf16(&format!("// saved \u{1f980}\r\n{statement}\r\n#include <root.h>\r\n"), big);
        let f = Fixture::new(&[entry("include/project/café.hpp".as_bytes(), header),
            entry(b"root.h", root_header), entry(b"src/\xff/main.cpp", &source)], true);
        let mut saved = f.open(58400 + u64::from(big) * 10);
        let page = prepare(&mut saved, 1);
        assert!(page.get("imports_complete").flag());
        assert_eq!(page.get("links_seen").number(), 2);
        assert_eq!(page.get("resolver").text(), "fcb-closed-catalog-imports-v22");
        assert_eq!(page.get("cpp_angle_include_policy").text(), "project-root-and-include-exact-candidates-v1");
        assert!(!page.get("compiler_resolved").flag());
        let row = link(&page, b"src/\xff/main.cpp", "project/café.hpp");
        let id = row.get("link_id").number();
        assert_eq!(row.get("resolution").text(), "captured");
        assert_eq!(row.get("lexical_import_kind").text(), "cpp-angle-include");
        assert_eq!(row.get("resolution_basis").text(), "cpp-project-include-candidate");
        assert_eq!(row.get("target_path").get("hex").text(), hex("include/project/café.hpp".as_bytes()));
        assert_eq!(row.get("target_digest").text(), Sha256::digest(header).to_hex());
        assert_eq!(range(&source, row.get("evidence_range")), &utf16(statement, big)[2..]);
        assert_eq!(range(&source, row.get("specifier_range")), &utf16("project/café.hpp", big)[2..]);
        let root = link(&page, b"src/\xff/main.cpp", "root.h");
        assert_eq!(root.get("resolution").text(), "captured");
        assert_eq!(root.get("target_path").get("hex").text(), hex(b"root.h"));
        let before = reads(&mut saved);
        let incoming = json(&saved.import_page(1, Some(row.get("target_member").number().try_into().unwrap()),
            Direction::Incoming, 0, 64, || false).unwrap());
        assert_eq!(incoming.get("matching_links").number(), 1);
        assert_eq!(&incoming.get("links").array()[0], row);
        assert_eq!(reads(&mut saved), before);
        let (mut evidence, receipt) = saved.open_import_reader(owner(58401 + u64::from(big) * 10),
            1, id, Side::Evidence, || false).unwrap();
        assert_eq!(json(&receipt).get("selection"), row.get("evidence_range"));
        let (mut target, receipt) = saved.open_import_reader(owner(58402 + u64::from(big) * 10),
            1, id, Side::Target, || false).unwrap();
        let receipt = json(&receipt);
        assert_eq!(receipt.get("resolver").text(), "fcb-closed-catalog-imports-v22");
        assert_eq!(receipt.get("cpp_angle_include_policy").text(), "project-root-and-include-exact-candidates-v1");
        assert_eq!(receipt.get("source_digest").text(), Sha256::digest(header).to_hex());
        assert!(!receipt.get("live_source_reopened").flag());
        assert!(!receipt.get("compiler_resolved").flag());
        saved.clear_imports(2, || false).unwrap(); drop(saved);
        fs::rename(&f.path, f.root.join("moved-cpp-angle.fcbs")).unwrap();
        assert_eq!(copy_all(&mut evidence).get("original_hex").text(), hex(&source));
        assert_eq!(copy_all(&mut target).get("original_hex").text(), hex(header));
        assert!(!f.root.join("include").exists(), "saved navigation cannot materialize project files");
    }
}

#[test]
fn saved_cpp_angle_candidates_distinguish_ambiguity_unavailable_and_external_targets() {
    let source = b"#include <conflict.h>\n#include <blocked.h>\n#include <missing.h>\n#include <vector>\n#include <./escape.h>\n";
    let f = Fixture::new(&[entry(b"conflict.h", b""), entry(b"include/conflict.h", b""),
        SnapshotEntry { path: b"include/blocked.h", observed_bytes: 77, data: SnapshotData::Unavailable("READ_DENIED") },
        entry(b"main.cpp", source), entry(b"vector", b"")], true);
    let mut saved = f.open(58420);
    let page = prepare(&mut saved, 1);
    assert!(!page.get("imports_complete").flag());
    assert_eq!(page.get("unavailable_source_members").number(), 1);
    assert_eq!(page.get("links_seen").number(), 5);
    for (destination, resolution, basis) in [
        ("conflict.h", "ambiguous", "ambiguous-catalog-target"),
        ("blocked.h", "unavailable", "cpp-project-include-candidate"),
        ("missing.h", "external", "external-specifier"),
        ("vector", "external", "external-specifier"),
        ("./escape.h", "unresolved", "unsupported-specifier"),
    ] {
        let row = link(&page, b"main.cpp", destination);
        assert_eq!(row.get("resolution").text(), resolution);
        assert_eq!(row.get("resolution_basis").text(), basis);
        let before = reads(&mut saved);
        let expected = if resolution == "unavailable" { Error::TargetUnavailable } else { Error::UnresolvedTarget };
        assert_eq!(saved.open_import_reader(owner(58421), 1, row.get("link_id").number(), Side::Target, || false).err(),
            Some(expected));
        assert_eq!(reads(&mut saved), before);
        if resolution != "unavailable" {
            assert_eq!(row.get("target_member"), &Json::Null);
            assert_eq!(row.get("target_path"), &Json::Null);
        }
    }
    let blocked = link(&page, b"main.cpp", "blocked.h");
    assert_eq!(blocked.get("target_path").get("hex").text(), hex(b"include/blocked.h"));
    assert_eq!(blocked.get("target_digest"), &Json::Null);
    let before = reads(&mut saved);
    let incoming = json(&saved.import_page(1, Some(blocked.get("target_member").number().try_into().unwrap()),
        Direction::Incoming, 0, 64, || false).unwrap());
    assert_eq!(incoming.get("matching_links").number(), 1);
    assert_eq!(&incoming.get("links").array()[0], blocked);
    assert_eq!(reads(&mut saved), before);
}

#[test]
fn saved_cpp_includes_preserve_utf16_evidence_and_independent_offline_readers() {
    let prefix = "// \u{1f980} saved source\r\n";
    let statement = "# include \"detail/café.h\"";
    for big in [false, true] {
        let source = utf16(&format!("{prefix}{statement}\r\n#include <vector>\r\n#include HEADER\r\n"), big);
        let header = b"#pragma once\nstruct Saved {};\n";
        let f = Fixture::new(&[entry("src/detail/café.h".as_bytes(), header), entry(b"src/main.cxx", &source)], true);
        let mut saved = f.open(57950 + u64::from(big) * 10);
        let result = prepare(&mut saved, 1);
        assert!(result.get("imports_complete").flag());
        assert_eq!(result.get("links_seen").number(), 3);
        let row = link(&result, b"src/main.cxx", "detail/café.h");
        let id = row.get("link_id").number();
        assert_eq!(row.get("language").text(), "cpp");
        assert_eq!(row.get("lexical_import_kind").text(), "cpp-quoted-include");
        assert_eq!(row.get("resolution_basis").text(), "cpp-source-relative-include-candidate");
        assert_eq!(row.get("target_path").get("hex").text(), hex("src/detail/café.h".as_bytes()));
        assert_eq!(row.get("evidence_range").get("start").number(), 2 + prefix.encode_utf16().count() as u64 * 2);
        assert_eq!(range(&source, row.get("evidence_range")), &utf16(statement, big)[2..]);
        assert_eq!(range(&source, row.get("specifier_range")), &utf16("detail/café.h", big)[2..]);
        let before = reads(&mut saved);
        let incoming = json(&saved.import_page(1, Some(row.get("target_member").number().try_into().unwrap()), Direction::Incoming, 0, 64, || false).unwrap());
        assert_eq!(incoming.get("matching_links").number(), 1);
        assert_eq!(&incoming.get("links").array()[0], row);
        assert_eq!(reads(&mut saved), before);
        for (destination, resolution, basis) in [("vector", "external", "external-specifier"),
            ("HEADER", "unresolved", "unresolved-cpp-include")] {
            let edge = link(&result, b"src/main.cxx", destination);
            assert_eq!(edge.get("resolution").text(), resolution);
            assert_eq!(edge.get("resolution_basis").text(), basis);
            assert_eq!(edge.get("target_member"), &Json::Null);
        }
        let (mut evidence, receipt) = saved.open_import_reader(owner(57951 + u64::from(big) * 10), 1, id, Side::Evidence, || false).unwrap();
        let receipt = json(&receipt);
        assert_eq!(receipt.get("selection"), row.get("evidence_range"));
        assert_eq!(receipt.get("source_digest").text(), Sha256::digest(&source).to_hex());
        assert!(!receipt.get("live_source_reopened").flag());
        let (mut target, receipt) = saved.open_import_reader(owner(57952 + u64::from(big) * 10), 1, id, Side::Target, || false).unwrap();
        assert_eq!(json(&receipt).get("source_digest").text(), Sha256::digest(header).to_hex());
        saved.clear_imports(2, || false).unwrap();
        drop(saved);
        fs::rename(&f.path, f.root.join("moved.fcbs")).unwrap();
        assert_eq!(copy_all(&mut evidence).get("original_hex").text(), hex(&source));
        assert_eq!(copy_all(&mut target).get("original_hex").text(), hex(header));
    }
}

#[test]
fn saved_cpp_unsupported_lexical_context_is_counted_and_never_reported_complete() {
    let continued = b"// continued comment \\\r\n#include \"false.h\"\r\n";
    let f = Fixture::new(&[entry(b"bad.cpp", continued), entry(b"good.c", b"#include \"header.h\"\n"),
        entry(b"header.h", b"#pragma once\n")], true);
    let mut saved = f.open(57970);
    let response = saved.prepare_imports(1, 64, 1024 * 1024, || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_PARTIAL);
    let result = json(&response);
    assert!(!result.get("imports_complete").flag());
    assert_eq!(result.get("source_members").number(), 3);
    assert_eq!(result.get("unsupported_source_members").number(), 1);
    assert_eq!(result.get("scanned_source_members").number(), 2);
    assert_eq!(result.get("links_seen").number(), 1);
    assert_eq!(link(&result, b"good.c", "header.h").get("resolution").text(), "captured");
}

#[test]
fn saved_rust_use_tree_pages_preserve_leaf_identity_and_original_utf16_evidence() {
    let statement = "use crate::shared::{self, Thing as Alias, nested::{Alpha, Beta}, *};";
    for big in [false, true] {
        let source = utf16(statement, big);
        let shared = b"pub struct Thing;";
        let nested = b"pub struct Alpha; pub struct Beta;";
        let f = Fixture::new(&[entry(b"src/lib.rs", &source), entry(b"src/shared.rs", shared),
            entry(b"src/shared/nested.rs", nested)], true);
        let mut saved = f.open(57801 + u64::from(big));
        let result = prepare(&mut saved, 1);
        assert!(result.get("imports_complete").flag());
        assert_eq!(result.get("links_seen").number(), 5);
        assert_eq!(result.get("resolver").text(), "fcb-closed-catalog-imports-v22");
        let rows = result.get("links").array();
        for (index, (destination, spelling)) in [
            ("crate::shared", "self"), ("crate::shared::Thing", "Thing"),
            ("crate::shared::nested::Alpha", "Alpha"), ("crate::shared::nested::Beta", "Beta"),
            ("crate::shared::*", "*"),
        ].into_iter().enumerate() {
            let row = &rows[index];
            assert_eq!(row.get("destination").text(), destination);
            assert_eq!(row.get("source_link_id").number(), index as u64 + 1);
            assert_eq!(range(&source, row.get("evidence_range")), &source[2..]);
            assert_eq!(range(&source, row.get("specifier_range")), &utf16(spelling, big)[2..]);
            let (member, path, bytes) = if matches!(index, 2 | 3) {
                (2, b"src/shared/nested.rs".as_slice(), nested.as_slice())
            } else { (1, b"src/shared.rs".as_slice(), shared.as_slice()) };
            assert_eq!(row.get("resolution").text(), "captured");
            assert_eq!(row.get("resolution_basis").text(), if matches!(index, 0 | 4) {
                "rust-use-module-file-candidate"
            } else { "rust-use-module-prefix-candidate" });
            assert_eq!(row.get("target_member").number(), member);
            assert_eq!(row.get("target_file_id").number(), member + 1);
            assert_eq!(row.get("target_revision").number(), member + 1);
            assert_eq!(row.get("target_path").get("hex").text(), hex(path));
            assert_eq!(row.get("target_digest").text(), Sha256::digest(bytes).to_hex());
            assert_eq!(row.get("target_bytes").number(), bytes.len() as u64);
        }
        let before = reads(&mut saved);
        let page = json(&saved.import_page(1, Some(0), Direction::Outgoing, 2, 2, || false).unwrap());
        assert_eq!(page.get("matching_links").number(), 5);
        assert_eq!(page.get("next_offset").number(), 4);
        assert_eq!(page.get("links").array()[0], rows[2]);
        assert_eq!(page.get("links").array()[1], rows[3]);
        let incoming = json(&saved.import_page(1, Some(1), Direction::Incoming, 0, 2, || false).unwrap());
        assert_eq!(incoming.get("matching_links").number(), 3);
        assert_eq!(incoming.get("links").array(), &rows[..2]);
        assert_eq!(incoming.get("next_offset").number(), 2);
        let tail = json(&saved.import_page(1, Some(1), Direction::Incoming, 2, 2, || false).unwrap());
        assert_eq!(tail.get("links").array(), &rows[4..]);
        assert_eq!(tail.get("next_offset"), &Json::Null);
        let nested_page = json(&saved.import_page(1, Some(2), Direction::Incoming, 0, 64, || false).unwrap());
        assert_eq!(nested_page.get("links").array(), &rows[2..4]);
        assert_eq!(reads(&mut saved), before, "paging use leaves must not reread archive members");

        let reader_owner = owner(57810 + u64::from(big));
        let (mut target, receipt) = saved.open_import_reader(reader_owner, 1, 2, Side::Target, || false).unwrap();
        let receipt = json(&receipt);
        assert_eq!(receipt.get("relationship"), &rows[1]);
        assert_eq!(receipt.get("selection"), &Json::Null, "a containing module is not an item definition");
        assert_eq!(receipt.get("offset").number(), 0);
        assert_eq!(receipt.get("source_digest").text(), Sha256::digest(shared).to_hex());
        assert_eq!(receipt.get("member_bytes_read").number(), shared.len() as u64);
        assert!(!receipt.get("live_source_reopened").flag());
        assert!(!receipt.get("compiler_resolved").flag());
        prepare(&mut saved, 2);
        let before = reads(&mut saved);
        assert_eq!(saved.open_import_reader(reader_owner, 1, 2, Side::Target, || false).err(),
            Some(Error::StaleGeneration));
        assert_eq!(reads(&mut saved), before, "stale selections fail before archive I/O");
        drop(saved);
        fs::rename(&f.path, f.root.join("retired.fcbs")).unwrap();
        assert_eq!(copy_all(&mut target).get("original_hex").text(), hex(shared));
    }
}

#[test]
fn shared_language_extractors_publish_exact_occurrences_and_metadata_only_reverse_pages() {
    let js = b"import item from './util';\nexport { item } from './util';\n";
    let python = b"from . import helper as kept\nfrom .helper import Value\n";
    let rust = b"mod worker;\nuse crate::worker::Thing;\n";
    let util = b"export const item = 1;\n";
    let helper = b"Value = 1\n";
    let worker = b"pub struct Thing;\n";
    let f = Fixture::new(&[entry(b"js/main.ts", js), entry(b"js/util.ts", util),
        entry(b"pkg/helper.py", helper), entry(b"pkg/main.py", python),
        entry(b"rust/lib.rs", rust), entry(b"rust/worker.rs", worker)], true);
    let mut saved = f.open(57401);
    let response = saved.prepare_imports(7, 64, 1024 * 1024, || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_OK);
    let result = json(&response);
    assert_eq!(result.get("command").text(), "imports-prepare");
    assert_eq!(result.get("import_generation").number(), 7);
    assert_eq!(result.get("projection").text(), "lexical-source-imports");
    assert_eq!(result.get("evidence_precision").text(), "exact-import-source-range");
    assert_eq!(result.get("resolver").text(), "fcb-closed-catalog-imports-v22");
    assert_eq!(result.get("extraction_policy").text(), "rust-inline-modules-file-includes-use-tree-js-literal-loads-python-cpp-go-java-v10");
    assert_eq!(result.get("completeness_scope").text(), "parsed-source-imports-in-saved-manifest");
    assert!(!result.get("compiler_resolved").flag());
    assert!(!result.get("semantic_complete").flag());
    assert!(result.get("imports_complete").flag());
    assert_eq!(result.get("source_members").number(), 6);
    assert_eq!(result.get("scanned_source_members").number(), 6);
    assert_eq!(result.get("retained_links").number(), 6);
    assert_eq!(result.get("links_seen").number(), 6);
    assert_eq!(result.get("member_bytes_read").number(), (js.len() + python.len() + rust.len() + util.len() + helper.len() + worker.len()) as u64);
    assert_eq!(result.get("peak_source_bytes").number(), js.len().max(python.len()).max(rust.len()) as u64);
    assert_eq!(result.get("retained_source_payload_bytes").number(), 0);
    let links = result.get("links").array();
    for (index, link) in links.iter().enumerate() {
        assert_eq!(link.get("link_id").number(), index as u64 + 1);
        assert_eq!(link.get("source_link_id").number(), (index % 2 + 1) as u64);
        assert_eq!(link.get("source_file_id").number(), link.get("source_member").number() + 1);
        assert_eq!(link.get("source_revision"), link.get("source_file_id"));
        let source = match index { 0 | 1 => js.as_slice(), 2 | 3 => python.as_slice(), _ => rust.as_slice() };
        assert_eq!(link.get("source_digest").text(), Sha256::digest(source).to_hex());
        assert_eq!(link.get("source_bytes").number(), source.len() as u64);
        let evidence = link.get("evidence_range");
        let specifier = link.get("specifier_range");
        assert!(specifier.get("start").number() >= evidence.get("start").number());
        assert!(specifier.get("end").number() <= evidence.get("end").number());
        assert!(!range(source, evidence).is_empty());
    }
    assert_eq!(range(js, links[0].get("evidence_range")), b"import item from './util';");
    assert_eq!(range(python, links[2].get("evidence_range")), b"from . import helper as kept");
    assert_eq!(range(python, links[2].get("specifier_range")), b"helper");
    assert_eq!(links[2].get("destination").text(), ".helper");
    assert_eq!(range(rust, links[4].get("evidence_range")), b"mod worker;");
    assert_eq!(links[0].get("resolution").text(), "captured");
    assert_eq!(links[0].get("target_member").number(), 1);
    assert_eq!(links[2].get("target_member").number(), 2);
    assert_eq!(links[4].get("target_member").number(), 5);
    assert_eq!(links[5].get("resolution").text(), "captured");
    assert_eq!(links[5].get("resolution_basis").text(), "rust-use-module-prefix-candidate");
    assert_eq!(links[5].get("target_member").number(), 5);
    assert_eq!(links[5].get("target_digest").text(), Sha256::digest(worker).to_hex());

    let before = reads(&mut saved);
    let first = json(&saved.import_page(7, Some(2), Direction::Incoming, 0, 1, || false).unwrap());
    assert_eq!(first.get("matching_links").number(), 2);
    assert_eq!(first.get("links").array()[0].get("link_id").number(), 3);
    assert_eq!(first.get("next_offset").number(), 1);
    let last = json(&saved.import_page(7, Some(2), Direction::Incoming, 1, 1, || false).unwrap());
    assert_eq!(last.get("links").array()[0].get("link_id").number(), 4);
    assert_eq!(last.get("next_offset"), &Json::Null);
    let outgoing = json(&saved.import_page(7, Some(3), Direction::Outgoing, 0, 64, || false).unwrap());
    assert_eq!(outgoing.get("matching_links").number(), 2);
    assert_eq!(outgoing.get("links").array()[0].get("link_id").number(), 3);
    let either = json(&saved.import_page(7, Some(5), Direction::All, 0, 64, || false).unwrap());
    assert_eq!(either.get("matching_links").number(), 2);
    assert_eq!(either.get("links").array(), &links[4..]);
    assert_eq!(reads(&mut saved), before, "pages must not load or reparse any source");
}

#[test]
fn saved_rust_root_and_module_ambiguity_keep_evidence_without_target_authority() {
    let root = b"use crate::choice::Item;\nuse crate::missing;\nuse external::Thing;\n";
    let consumer = b"use crate::choice;";
    let nested = b"mod inner { use super::choice; }";
    let conditional = b"#[cfg(test)] mod inner { use super::choice; }";
    let local = b"fn helper() { use super::choice; }";
    let overridden = b"#[path = \"actual.rs\"] mod moved; use crate::choice;";
    let f = Fixture::new(&[entry(b"src/bin/tool.rs", consumer),
        entry(b"src/choice.rs", b"pub struct Item;"), entry(b"src/choice/mod.rs", b"pub struct Item;"),
        entry(b"src/conditional.rs", conditional), entry(b"src/consumer.rs", consumer),
        entry(b"src/lib.rs", root), entry(b"src/local.rs", local), entry(b"src/main.rs", b""),
        entry(b"src/nested.rs", nested), entry(b"src/overridden.rs", overridden)], true);
    let mut saved = f.open(57820);
    let page = prepare(&mut saved, 1);
    assert!(page.get("imports_complete").flag(), "unresolved navigation is distinct from incomplete extraction");
    let cases: &[(&[u8], &[u8], &str, &str, &str)] = &[
        (b"src/lib.rs", root, "crate::choice::Item", "ambiguous", "ambiguous-catalog-target"),
        (b"src/lib.rs", root, "crate::missing", "missing", "no-catalog-target"),
        (b"src/lib.rs", root, "external::Thing", "unresolved", "rust-dependency-context-unavailable"),
        (b"src/consumer.rs", consumer, "crate::choice", "ambiguous", "ambiguous-rust-crate-root"),
        (b"src/nested.rs", nested, "super::choice", "ambiguous", "ambiguous-rust-crate-root"),
        (b"src/conditional.rs", conditional, "super::choice", "unresolved", "unresolved-rust-use"),
        (b"src/local.rs", local, "super::choice", "unresolved", "unresolved-rust-use"),
        (b"src/overridden.rs", overridden, "crate::choice", "unresolved", "unresolved-rust-use"),
        (b"src/bin/tool.rs", consumer, "crate::choice", "unresolved", "unresolved-rust-use"),
    ];
    for (index, &(path, source, destination, resolution, basis)) in cases.iter().enumerate() {
        let row = link(&page, path, destination);
        assert_eq!(row.get("resolution").text(), resolution);
        assert_eq!(row.get("resolution_basis").text(), basis);
        for field in ["target_member", "target_file_id", "target_path", "target_revision", "target_digest", "target_bytes"] {
            assert_eq!(row.get(field), &Json::Null);
        }
        assert_eq!(range(source, row.get("evidence_range")), format!("use {destination};").as_bytes());
        assert_eq!(range(source, row.get("specifier_range")), destination.as_bytes());
        let id = row.get("link_id").number();
        let before = reads(&mut saved);
        assert_eq!(saved.open_import_reader(owner(57830 + index as u64), 1, id, Side::Target, || false).err(),
            Some(Error::UnresolvedTarget));
        assert_eq!(reads(&mut saved), before, "unknown targets fail before archive I/O");
        let (reader, receipt) = saved.open_import_reader(owner(57840 + index as u64),
            1, id, Side::Evidence, || false).unwrap();
        assert_eq!(reader.capture().bytes(), source);
        let receipt = json(&receipt);
        assert_eq!(receipt.get("relationship"), row);
        assert_eq!(receipt.get("selection"), row.get("evidence_range"));
    }
    let before = reads(&mut saved);
    for member in [1, 2] {
        let incoming = json(&saved.import_page(1, Some(member), Direction::Incoming, 0, 64, || false).unwrap());
        assert_eq!(incoming.get("matching_links").number(), 0);
        assert!(incoming.get("links").array().is_empty(), "ambiguous files must not acquire reverse links");
    }
    assert_eq!(reads(&mut saved), before);
}

#[test]
fn saved_python_absolute_imports_keep_utf16_evidence_and_raw_package_roots() {
    let statement = "from project.worker import Task";
    let target = b"class Task:\n    pass\n";
    for big in [false, true] {
        let source = utf16(&format!("# \u{1f40d} archived Python\r\n{statement}\r\n"), big);
        let f = Fixture::new(&[entry(b"packages/\xff/project/__init__.py", b""),
            entry(b"packages/\xff/project/main.py", &source),
            entry(b"packages/\xff/project/worker.py", target)], true);
        let mut saved = f.open(58070 + u64::from(big) * 10);
        let page = prepare(&mut saved, 1);
        assert!(page.get("imports_complete").flag());
        assert_eq!(page.get("links_seen").number(), 1);
        let row = link(&page, b"packages/\xff/project/main.py", "project.worker");
        assert_eq!(row.get("language").text(), "python");
        assert_eq!(row.get("resolution").text(), "captured");
        assert_eq!(row.get("resolution_basis").text(), "python-absolute-module-candidate");
        assert_eq!(range(&source, row.get("evidence_range")), &utf16(statement, big)[2..]);
        assert_eq!(range(&source, row.get("specifier_range")), &utf16("project.worker", big)[2..]);
        assert_eq!(row.get("target_path").get("hex").text(), hex(b"packages/\xff/project/worker.py"));
        let before = reads(&mut saved);
        let incoming = json(&saved.import_page(1, Some(row.get("target_member").number().try_into().unwrap()),
            Direction::Incoming, 0, 64, || false).unwrap());
        assert_eq!(incoming.get("links").array().len(), 1);
        assert_eq!(&incoming.get("links").array()[0], row);
        assert_eq!(reads(&mut saved), before);
        let id = row.get("link_id").number();
        let (mut evidence, receipt) = saved.open_import_reader(owner(58071 + u64::from(big) * 10),
            1, id, Side::Evidence, || false).unwrap();
        assert_eq!(json(&receipt).get("selection"), row.get("evidence_range"));
        let (mut reader, receipt) = saved.open_import_reader(owner(58072 + u64::from(big) * 10),
            1, id, Side::Target, || false).unwrap();
        assert_eq!(json(&receipt).get("source_digest").text(), Sha256::digest(target).to_hex());
        assert!(!json(&receipt).get("live_source_reopened").flag());
        saved.clear_imports(2, || false).unwrap(); drop(saved);
        fs::rename(&f.path, f.root.join("moved-python.fcbs")).unwrap();
        assert_eq!(copy_all(&mut evidence).get("original_hex").text(), hex(&source));
        assert_eq!(copy_all(&mut reader).get("original_hex").text(), hex(target));
        assert!(!f.root.join("packages").exists(), "saved navigation must not materialize live source paths");
    }
}

#[test]
fn saved_python_absolute_candidates_keep_ambiguity_unavailability_and_external_separate() {
    let source = b"import ambiguous\nimport blocked\nfrom local.worker import Task\nimport external.library\n";
    let f = Fixture::new(&[entry(b"ambiguous.py", b""),
        SnapshotEntry { path: b"blocked.py", observed_bytes: 77, data: SnapshotData::Unavailable("READ_DENIED") },
        entry(b"main.py", source), entry(b"src/ambiguous/__init__.py", b""),
        entry(b"src/local/worker.py", b"class Task: pass\n")], true);
    let mut saved = f.open(58090);
    let page = prepare(&mut saved, 1);
    assert!(!page.get("imports_complete").flag());
    assert_eq!(page.get("unavailable_source_members").number(), 1);
    for (destination, resolution, basis) in [
        ("ambiguous", "ambiguous", "ambiguous-catalog-target"),
        ("blocked", "unavailable", "python-absolute-module-candidate"),
        ("local.worker", "captured", "python-absolute-module-candidate"),
        ("external.library", "external", "external-specifier"),
    ] {
        let row = link(&page, b"main.py", destination);
        assert_eq!(row.get("resolution").text(), resolution);
        assert_eq!(row.get("resolution_basis").text(), basis);
        if resolution == "captured" { continue; }
        let before = reads(&mut saved);
        let expected = if resolution == "unavailable" { Error::TargetUnavailable } else { Error::UnresolvedTarget };
        assert_eq!(saved.open_import_reader(owner(58091), 1, row.get("link_id").number(), Side::Target, || false).err(),
            Some(expected));
        assert_eq!(reads(&mut saved), before);
    }
    let blocked = link(&page, b"main.py", "blocked");
    assert_eq!(blocked.get("target_member").number(), 1);
    let incoming = json(&saved.import_page(1, Some(1), Direction::Incoming, 0, 64, || false).unwrap());
    assert_eq!(incoming.get("matching_links").number(), 1);
    assert_eq!(&incoming.get("links").array()[0], blocked);
    for member in [0, 3] {
        assert_eq!(json(&saved.import_page(1, Some(member), Direction::Incoming, 0, 64, || false).unwrap())
            .get("matching_links").number(), 0);
    }
}

#[test]
fn target_outcomes_keep_ambiguity_unavailable_missing_external_and_unsupported_distinct() {
    let source = b"from .ambiguous import Thing\nfrom .blocked import Thing\nfrom .missing import Thing\nimport os\nfrom ...outside import Thing\n";
    let f = Fixture::new(&[entry(b"pkg/ambiguous.py", b""), entry(b"pkg/ambiguous/__init__.py", b""),
        SnapshotEntry { path: b"pkg/blocked.py", observed_bytes: 77, data: SnapshotData::Unavailable("READ_DENIED") },
        entry(b"pkg/main.py", source)], true);
    let mut saved = f.open(57410);
    let result = prepare(&mut saved, 1);
    let links = result.get("links").array();
    assert_eq!(links.len(), 5);
    for (link, expected) in links.iter().zip(["ambiguous", "unavailable", "missing", "external", "unresolved"]) {
        assert_eq!(link.get("resolution").text(), expected);
        assert_eq!(link.get("target_digest"), &Json::Null);
        assert_eq!(link.get("target_revision"), &Json::Null);
        assert_eq!(link.get("target_bytes"), &Json::Null);
    }
    assert_eq!(links[1].get("target_member").number(), 2);
    assert_eq!(links[1].get("target_file_id").number(), 3);
    assert_eq!(links[1].get("target_path").get("hex").text(), hex(b"pkg/blocked.py"));
    for index in [0, 2, 3, 4] { assert_eq!(links[index].get("target_member"), &Json::Null); }
    assert!(!result.get("imports_complete").flag(), "an unavailable supported source may contain imports");
    assert_eq!(result.get("unavailable_source_members").number(), 1);
    let before = reads(&mut saved);
    for (id, error) in [(1, Error::UnresolvedTarget), (2, Error::TargetUnavailable),
        (3, Error::UnresolvedTarget), (4, Error::UnresolvedTarget), (5, Error::UnresolvedTarget)] {
        assert_eq!(saved.open_import_reader(owner(57411), 1, id, Side::Target, || false).err(), Some(error));
    }
    assert_eq!(reads(&mut saved), before, "unresolved activation must fail before archive I/O");
    let incoming = json(&saved.import_page(1, Some(2), Direction::Incoming, 0, 10, || false).unwrap());
    assert_eq!(incoming.get("matching_links").number(), 1, "an unavailable target still has catalog identity");
    assert_eq!(incoming.get("links").array()[0].get("link_id").number(), 2);
}

#[test]
fn utf16_original_ranges_raw_parent_names_and_independent_readers_survive_archive_detachment() {
    for big in [false, true] {
        let source = utf16("# \u{1f600}\r\nfrom . import helper as chosen\r\n", big);
        let target = b"Value = 1\r\n";
        let f = Fixture::new(&[entry(b"pkg/\xff/helper.py", target), entry(b"pkg/\xff/main.pyi", &source)], true);
        let base = 57420 + u64::from(big) * 10;
        let mut saved = f.open(base);
        let result = prepare(&mut saved, 1);
        let link = &result.get("links").array()[0];
        assert_eq!(link.get("source_path").get("hex").text(), hex(b"pkg/\xff/main.pyi"));
        assert_eq!(link.get("evidence_range").get("start").number(), 14);
        assert_eq!(link.get("evidence_range").get("end").number(), 74);
        assert_eq!(link.get("specifier_range").get("start").number(), 42);
        assert_eq!(link.get("specifier_range").get("end").number(), 54);
        assert_eq!(link.get("resolution").text(), "captured");
        assert_eq!(link.get("resolution_basis").text(), "python-relative-module-candidate");
        let (mut evidence, response) = saved.open_import_reader(owner(base + 1), 1, 1, Side::Evidence, || false).unwrap();
        let receipt = json(&response);
        assert_eq!(receipt.get("command").text(), "imports-open-reader");
        assert_eq!(receipt.get("relationship"), link);
        assert_eq!(receipt.get("selection"), link.get("evidence_range"));
        assert_eq!(receipt.get("offset").number(), 14);
        assert_eq!(receipt.get("source_digest").text(), Sha256::digest(&source).to_hex());
        assert_eq!(receipt.get("reader_owner").number(), base + 1);
        assert_eq!(receipt.get("reader").get("owner").number(), base + 1);
        assert_eq!(receipt.get("reader").get("capture_origin").text(), "host-supplied");
        assert!(!receipt.get("live_source_reopened").flag());
        assert_eq!(receipt.get("member_bytes_read").number(), source.len() as u64);
        let (mut reader, response) = saved.open_import_reader(owner(base + 2), 1, 1, Side::Target, || false).unwrap();
        let receipt = json(&response);
        assert_eq!(receipt.get("member").number(), 0);
        assert_eq!(receipt.get("source_digest").text(), Sha256::digest(target).to_hex());
        assert_eq!(receipt.get("selection"), &Json::Null);
        assert_eq!(receipt.get("offset").number(), 0);
        assert_eq!(receipt.get("member_bytes_read").number(), target.len() as u64);
        saved.clear_imports(2, || false).unwrap();
        drop(saved);
        fs::rename(&f.path, f.root.join("moved.fcbs")).unwrap();
        assert_eq!(copy_all(&mut evidence).get("original_hex").text(), hex(&source));
        assert_eq!(json(&evidence.copy_range(42, 54, || false).unwrap()).get("original_hex").text(), hex(&utf16("helper", big)[2..]));
        assert_eq!(copy_all(&mut reader).get("original_hex").text(), hex(target));
        assert!(!f.root.join("pkg").exists(), "archive member labels never become live-path grants");
    }
}

#[test]
fn explicit_javascript_targets_preserve_binary_bytes_and_opened_archive_identity() {
    let source = b"import data from '../raw.bin';\n";
    let target = b"\0\xffcaptured\r\nbytes";
    let f = Fixture::new(&[entry(b"pkg/main.ts", source), entry(b"raw.bin", target)], true);
    let replacement = Fixture::new(&[entry(b"pkg/main.ts", b"import data from '../other.bin';\n"),
        entry(b"raw.bin", b"replacement")], true);
    let mut saved = f.open(57441);
    prepare(&mut saved, 1);
    fs::rename(&f.path, f.root.join("retained.fcbs")).unwrap();
    fs::write(&f.path, &replacement.bytes).unwrap();
    let (mut reader, response) = saved.open_import_reader(owner(57442), 1, 1, Side::Target, || false).unwrap();
    let receipt = json(&response);
    assert_eq!(receipt.get("source_digest").text(), Sha256::digest(target).to_hex());
    assert_eq!(receipt.get("relationship").get("resolution_basis").text(), "exact-relative-path");
    assert_eq!(receipt.get("path").get("hex").text(), hex(b"raw.bin"));
    drop(saved);
    assert_eq!(copy_all(&mut reader).get("original_hex").text(), hex(target));
}

#[test]
fn unavailable_unsupported_and_source_limited_members_partition_coverage_without_payload_retention() {
    let source = b"from .b import Value\n";
    let oversized = vec![b' '; MAX_IMPORT_SOURCE_BYTES + 1];
    let limits = SnapshotLimits { max_file_bytes: 2 * 1024 * 1024, ..SnapshotLimits::default() };
    let f = Fixture::with_limits(&[entry(b"a.py", source), entry(b"b.py", b""), entry(b"c.py", &[0xff, 0, 1]),
        entry(b"d.py", &oversized),
        SnapshotEntry { path: b"e.py", observed_bytes: 50, data: SnapshotData::Unavailable("READ_DENIED") },
        entry(b"f.PYI", b""), entry(b"g.txt", b"import not_python")], true, limits);
    // The ordinary archive limit still refuses this member. Open with the same
    // explicit archive bounds used to encode it so the smaller import-source
    // limit, rather than archive admission, is the behavior under examination.
    assert_eq!(SavedRepositorySession::open(owner(57450), &f.path, SnapshotLimits::default(), || false).err(),
        Some(fcb_app::host::saved_repository::SavedRepositoryError::Archive(
            fcb::search::paged_snapshot::PagedSnapshotError::Limits)));
    let mut saved = SavedRepositorySession::open(owner(57451), &f.path, limits, || false).unwrap();
    let response = saved.prepare_imports(1, 20, 1024 * 1024, || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_PARTIAL);
    let result = json(&response);
    assert_eq!(result.get("source_members").number(), 6);
    assert_eq!(result.get("scanned_source_members").number(), 3);
    assert_eq!(result.get("unsupported_source_members").number(), 1);
    assert_eq!(result.get("source_limited_members").number(), 1);
    assert_eq!(result.get("unavailable_source_members").number(), 1);
    assert_eq!(result.get("member_bytes_read").number(), source.len() as u64 + 3);
    assert_eq!(result.get("retained_source_payload_bytes").number(), 0);
    assert!(!result.get("imports_complete").flag());
    let probe = json(&saved.prepare_imports(2, 20, 0, || false).unwrap());
    assert_eq!(probe.get("member_bytes_read").number(), 0);
    assert_eq!(probe.get("retained_links").number(), 0);
    assert_eq!(probe.get("scanned_source_members").number(), 2, "empty captured sources remain verifiable");
    assert_eq!(probe.get("source_limited_members").number(), 3);
    assert_eq!(probe.get("unavailable_source_members").number(), 1);
    assert!(!probe.get("imports_complete").flag());
}

#[test]
fn retained_cap_keeps_seen_counts_and_parser_or_discovery_gaps_cannot_claim_complete_absence() {
    let f = Fixture::new(&[entry(b"a.py", b"import a, b, c\n"), entry(b"b.py", b"from .a import Thing\n")], false);
    let mut saved = f.open(57461);
    let result = json(&saved.prepare_imports(1, 1, 1024, || false).unwrap());
    assert_eq!(result.get("links_seen").number(), 4, "other admitted sources are still examined after the display cap");
    assert_eq!(result.get("retained_links").number(), 1);
    assert!(result.get("truncated").flag());
    assert!(!result.get("imports_complete").flag());
    let page = json(&saved.import_page(1, None, Direction::All, 1, 64, || false).unwrap());
    assert!(page.get("links").array().is_empty());
    assert_eq!(page.get("next_offset"), &Json::Null);
    let complete_rows = prepare(&mut saved, 2);
    assert_eq!(complete_rows.get("retained_links").number(), 4);
    assert!(!complete_rows.get("truncated").flag());
    assert!(!complete_rows.get("imports_complete").flag(), "partial discovery remains independent of extraction");
    let malformed = Fixture::new(&[entry(b"a.py", b"import good,\n")], true);
    let mut saved = malformed.open(57462);
    let result = prepare(&mut saved, 1);
    assert_eq!(result.get("retained_links").number(), 0);
    assert_eq!(result.get("scanned_source_members").number(), 1);
    assert_eq!(result.get("diagnostic_source_members").number(), 1);
    assert_eq!(result.get("parser_diagnostics").number(), 1);
    assert!(!result.get("imports_complete").flag(), "unsupported statement coverage is not a complete empty inventory");
}

#[test]
fn invalid_identity_filters_and_limits_fail_before_archive_reads() {
    let f = Fixture::new(&[entry(b"a.py", b"from .b import Value\n"), entry(b"b.py", b"Value = 1\n")], true);
    let mut saved = f.open(57471);
    assert_eq!(saved.import_page(1, None, Direction::All, 0, 64, || false).err(), Some(Error::MissingImports));
    prepare(&mut saved, 1);
    let before = reads(&mut saved);
    for (generation, id, side, expected) in [(2, 1, Side::Evidence, Error::StaleGeneration),
        (1, 0, Side::Evidence, Error::MissingImport), (1, 2, Side::Target, Error::MissingImport)] {
        assert_eq!(saved.open_import_reader(owner(57472), generation, id, side, || false).err(), Some(expected));
    }
    assert_eq!(saved.open_import_reader(owner(57471), 1, 1, Side::Target, || false).err(), Some(Error::OwnerMismatch));
    assert!(saved.open_import_reader(owner(57472), 1, 1, Side::Target, || true).err().unwrap().is_canceled());
    for (member, direction, start, limit) in [(None, Direction::Incoming, 0, 10),
        (Some(99), Direction::Outgoing, 0, 10), (None, Direction::All, 2, 10),
        (None, Direction::All, 0, 0), (None, Direction::All, 0, 129)] {
        assert_eq!(saved.import_page(1, member, direction, start, limit, || false).err(), Some(Error::InvalidLimits));
    }
    for (generation, limit, bytes) in [(2, 0, 1024), (3, MAX_SAVED_IMPORTS + 1, 1024),
        (4, 20, MAX_SAVED_IMPORT_SOURCE_BYTES + 1)] {
        assert_eq!(saved.prepare_imports(generation, limit, bytes, || false).err(), Some(Error::InvalidLimits));
    }
    assert_eq!(saved.import_generation(), Some(1));
    assert_eq!(saved.last_import_attempt(), 4);
    assert_eq!(reads(&mut saved), before);
}

#[test]
fn failed_and_final_checkpoint_canceled_replacements_preserve_imports_and_other_projections() {
    let source = b"from .b import Value\n";
    let f = Fixture::new(&[entry(b"README.md", b"[code](a.py)"), entry(b"a.py", source), entry(b"b.py", b"Value = 1\n")], true);
    let mut probe = f.open(57482);
    prepare(&mut probe, 1);
    let mut polls = 0;
    probe.prepare_imports(2, 64, 1024 * 1024, || { polls += 1; false }).unwrap();
    assert!(polls > 1);
    let mut saved = f.open(57481);
    saved.search(1, "Value", 20, || false).unwrap();
    saved.prepare_relationships(1, 20, 1024, || false).unwrap();
    prepare(&mut saved, 1);
    let old = json(&saved.import_page(1, None, Direction::All, 0, 64, || false).unwrap());
    let mut seen = 0;
    let canceled = saved.prepare_imports(2, 64, 1024 * 1024, || { seen += 1; seen == polls });
    assert!(matches!(canceled, Err(error) if error.is_canceled()));
    assert_eq!(saved.import_generation(), Some(1));
    assert_eq!(json(&saved.import_page(1, None, Direction::All, 0, 64, || false).unwrap()), old);
    assert_eq!(saved.prepare_imports(2, 64, 1024, || false).err(), Some(Error::StaleGeneration));
    assert_eq!(saved.prepare_imports(3, 0, 1024, || false).err(), Some(Error::InvalidLimits));
    assert!(saved.clear_imports(4, || true).err().unwrap().is_canceled());
    assert_eq!(saved.import_generation(), Some(1));
    assert_eq!(saved.accepted_generation(), Some(1));
    assert_eq!(saved.relationship_generation(), Some(1));
    saved.results(1, 0, 20, || false).unwrap();
    saved.relationship_page(1, None, RelationshipDirection::All, 0, 20, || false).unwrap();
    let info = json(&saved.info(|| false).unwrap());
    assert_eq!(info.get("accepted_import_generation").number(), 1);
    assert_eq!(info.get("last_import_attempt").number(), 4);
    let clear = json(&saved.clear_imports(5, || false).unwrap());
    assert_eq!(clear.get("accepted_import_generation"), &Json::Null);
    assert_eq!(clear.get("last_import_attempt").number(), 5);
    assert_eq!(saved.import_generation(), None);
    assert_eq!(saved.relationship_generation(), Some(1));
    assert_eq!(saved.accepted_generation(), Some(1));
    assert_eq!(saved.import_page(1, None, Direction::All, 0, 20, || false).err(), Some(Error::MissingImports));
}

#[test]
fn corrupt_archive_members_cannot_replace_accepted_metadata_or_reopen_retained_targets() {
    let source = b"from .helper import Value\n";
    let target = b"captured original target\n";
    let f = Fixture::new(&[entry(b"pkg/helper.py", target), entry(b"pkg/main.py", source)], true);
    let mut saved = f.open(57491);
    prepare(&mut saved, 1);
    let old = json(&saved.import_page(1, None, Direction::All, 0, 64, || false).unwrap());
    let (mut retained, _) = saved.open_import_reader(owner(57492), 1, 1, Side::Target, || false).unwrap();
    let at = f.bytes.windows(target.len()).position(|bytes| bytes == target).unwrap();
    let mut writer = OpenOptions::new().write(true).open(&f.path).unwrap();
    writer.seek(SeekFrom::Start(at as u64)).unwrap();
    writer.write_all(b"X").unwrap(); writer.flush().unwrap();
    assert!(saved.prepare_imports(2, 64, 1024, || false).is_err());
    assert_eq!(saved.import_generation(), Some(1));
    assert_eq!(json(&saved.import_page(1, None, Direction::All, 0, 64, || false).unwrap()), old);
    assert!(saved.open_import_reader(owner(57493), 1, 1, Side::Target, || false).is_err());
    assert_eq!(copy_all(&mut retained).get("original_hex").text(), hex(target));
}

#[test]
fn owner_qualified_archives_with_equal_generations_never_share_import_authority() {
    let first = Fixture::new(&[entry(b"a.py", b"from .b import Value\n"), entry(b"b.py", b"Value = 1\n")], true);
    let second = Fixture::new(&[entry(b"a.py", b"from .c import Value\n"), entry(b"c.py", b"Value = 2\n")], true);
    let mut left = first.open(57501); let mut right = second.open(57502);
    let l = prepare(&mut left, 1); let r = prepare(&mut right, 1);
    assert_eq!(l.get("import_generation"), r.get("import_generation"));
    assert_eq!(l.get("links").array()[0].get("link_id"), r.get("links").array()[0].get("link_id"));
    assert_ne!(l.get("owner"), r.get("owner"));
    assert_ne!(l.get("archive_digest"), r.get("archive_digest"));
    let (mut left_reader, left_receipt) = left.open_import_reader(owner(57503), 1, 1, Side::Target, || false).unwrap();
    let (mut right_reader, right_receipt) = right.open_import_reader(owner(57504), 1, 1, Side::Target, || false).unwrap();
    assert_eq!(json(&left_receipt).get("owner").number(), 57501);
    assert_eq!(json(&right_receipt).get("owner").number(), 57502);
    assert_eq!(copy_all(&mut left_reader).get("original_hex").text(), hex(b"Value = 1\n"));
    assert_eq!(copy_all(&mut right_reader).get("original_hex").text(), hex(b"Value = 2\n"));
}


#[test]
fn saved_javascript_loads_keep_utf16_calls_and_independent_offline_targets() {
    for big in [false, true] {
        let text = "// 😀\r\nconst one = require('./child');\r\nimport('./child');";
        let source = utf16(text, big);
        let child = b"module.exports = { saved: true };\n";
        let f = Fixture::new(&[entry(b"src/child.cjs", child), entry(b"src/main.cts", &source)], true);
        let mut saved = f.open(57980 + u64::from(big) * 10);
        let result = prepare(&mut saved, 1);
        assert!(result.get("imports_complete").flag());
        assert_eq!(result.get("links_seen").number(), 2);
        let rows = result.get("links").array();
        for (i, (kind, expression)) in [
            ("javascript-require", "require('./child')"), ("javascript-dynamic-import", "import('./child')"),
        ].into_iter().enumerate() {
            let row = &rows[i];
            assert_eq!(row.get("language").text(), "typescript");
            assert_eq!(row.get("lexical_import_kind").text(), kind);
            assert_eq!(range(&source, row.get("evidence_range")), &utf16(expression, big)[2..]);
            assert_eq!(range(&source, row.get("specifier_range")), &utf16("./child", big)[2..]);
            assert_eq!(row.get("target_path").get("hex").text(), hex(b"src/child.cjs"));
            assert_eq!(row.get("resolution_basis").text(), "unique-relative-module-candidate");
        }
        let before = reads(&mut saved);
        let incoming = json(&saved.import_page(1, Some(0), Direction::Incoming, 0, 64, || false).unwrap());
        assert_eq!(incoming.get("links").array(), rows); assert_eq!(reads(&mut saved), before);
        let (mut evidence, receipt) = saved.open_import_reader(owner(57981 + u64::from(big) * 10),
            1, 2, Side::Evidence, || false).unwrap();
        let receipt = json(&receipt);
        assert_eq!(receipt.get("relationship"), &rows[1]);
        assert_eq!(receipt.get("selection"), rows[1].get("evidence_range"));
        assert!(!receipt.get("compiler_resolved").flag());
        let (mut target, receipt) = saved.open_import_reader(owner(57982 + u64::from(big) * 10),
            1, 2, Side::Target, || false).unwrap();
        assert_eq!(json(&receipt).get("source_digest").text(), Sha256::digest(child).to_hex());
        saved.clear_imports(2, || false).unwrap(); drop(saved);
        fs::rename(&f.path, f.root.join("literal-loads-retired.fcbs")).unwrap();
        assert_eq!(copy_all(&mut evidence).get("original_hex").text(), hex(&source));
        assert_eq!(copy_all(&mut target).get("original_hex").text(), hex(child));
    }
}

#[test]
fn saved_computed_loads_remain_partial_without_hiding_literal_candidates() {
    let source = b"require(variable); import('./child'); import('./prefix' + suffix);";
    let f = Fixture::new(&[entry(b"child.mjs", b"export {};"), entry(b"main.mjs", source),
        entry(b"regex.mjs", b"if (ready) /import('fake-package')/.test(text);")], true);
    let mut saved = f.open(58001);
    let response = saved.prepare_imports(1, 64, 1024 * 1024, || false).unwrap();
    assert_eq!(response.exit_code(), EXIT_PARTIAL);
    let result = json(&response);
    assert!(!result.get("imports_complete").flag());
    assert_eq!(result.get("parser_diagnostics").number(), 2);
    assert_eq!(result.get("diagnostic_source_members").number(), 1);
    assert_eq!(result.get("unsupported_source_members").number(), 1);
    assert_eq!(result.get("links_seen").number(), 1);
    let row = &result.get("links").array()[0];
    assert_eq!(row.get("lexical_import_kind").text(), "javascript-dynamic-import");
    assert_eq!(row.get("resolution").text(), "captured");
    assert_eq!(range(source, row.get("evidence_range")), b"import('./child')");
}

#[test]
fn rust_include_bytes_opens_exact_binary_from_the_retained_archive() {
    let source = b"const BYTES: &[u8] = include_bytes!(\"../data.bin\");";
    let target = b"\0\xffcaptured";
    let f = Fixture::new(&[entry(b"data.bin", target), entry(b"src/lib.rs", source)], true);
    let mut saved = f.open(58170);
    let page = prepare(&mut saved, 1);
    assert_eq!(page.get("links_seen").number(), 1);
    let row = &page.get("links").array()[0];
    assert_eq!(row.get("lexical_import_kind").text(), "rust-include-bytes");
    assert_eq!(row.get("resolution_basis").text(), "rust-include-file-candidate");
    let incoming = json(&saved.import_page(1, Some(0), Direction::Incoming, 0, 64, || false).unwrap());
    assert_eq!(incoming.get("links").array(), page.get("links").array());
    let (mut reader, receipt) = saved.open_import_reader(owner(58171), 1, row.get("link_id").number(),
        Side::Target, || false).unwrap();
    assert!(!json(&receipt).get("live_source_reopened").flag());
    drop(saved);
    assert_eq!(copy_all(&mut reader).get("original_hex").text(), hex(target));
}


#[test]
fn large_saved_imports_keep_exact_utf16_evidence_after_cancel_and_archive_detachment() {
    let prefix = "# retained import source \u{1f980}\r\n".repeat(6000);
    let statement = "from .helper import run as chosen";
    for big in [false, true] {
        let source = utf16(&format!("{prefix}{statement}\r\n"), big);
        assert!(source.len() > 128 * 1024 && source.len() <= MAX_IMPORT_SOURCE_BYTES);
        let target = b"def run():\n    return 7\n";
        let f = Fixture::new(&[entry(b"pkg/helper.py", target), entry(b"pkg/main.py", &source)], true);
        let mut saved = f.open(58400 + u64::from(big) * 10);
        let page = prepare(&mut saved, 1);
        assert!(page.get("imports_complete").flag());
        assert_eq!(page.get("source_limited_members").number(), 0);
        assert_eq!(page.get("max_member_source_bytes").number(), MAX_IMPORT_SOURCE_BYTES as u64);
        assert_eq!(page.get("peak_source_bytes").number(), source.len() as u64);
        assert_eq!(page.get("retained_source_payload_bytes").number(), 0);
        let row = link(&page, b"pkg/main.py", ".helper");
        let id = row.get("link_id").number();
        let expected_start = utf16(&prefix, big).len();
        let expected = utf16(statement, big);
        assert_eq!(row.get("evidence_range").get("start").number(), expected_start as u64);
        assert_eq!(range(&source, row.get("evidence_range")), &expected[2..]);
        let before = reads(&mut saved);
        let incoming = json(&saved.import_page(1, Some(row.get("target_member").number().try_into().unwrap()),
            Direction::Incoming, 0, 64, || false).unwrap());
        assert_eq!(incoming.get("links"), page.get("links"));
        assert_eq!(reads(&mut saved), before);
        let mut polls = 0;
        assert!(saved.prepare_imports(2, 64, 1024 * 1024, || {
            polls += 1; polls == 16
        }).err().unwrap().is_canceled());
        assert_eq!(saved.import_generation(), Some(1));
        assert_eq!(json(&saved.import_page(1, None, Direction::All, 0, 64, || false).unwrap())
            .get("links"), page.get("links"));
        fs::rename(&f.path, f.root.join("detached-large-imports.fcbs")).unwrap();
        let (mut evidence, receipt) = saved.open_import_reader(owner(58401 + u64::from(big) * 10),
            1, id, Side::Evidence, || false).unwrap();
        assert!(!json(&receipt).get("live_source_reopened").flag());
        let (mut reader, _) = saved.open_import_reader(owner(58402 + u64::from(big) * 10),
            1, id, Side::Target, || false).unwrap();
        saved.clear_imports(3, || false).unwrap(); drop(saved);
        assert_eq!(json(&evidence.copy_range(expected_start as u64,
            (expected_start + expected.len() - 2) as u64, || false).unwrap())
            .get("original_hex").text(), hex(&expected[2..]));
        assert_eq!(copy_all(&mut reader).get("original_hex").text(), hex(target));
    }
}

#[test]
fn maximum_utf16_import_source_keeps_decoded_expansion_in_saved_repository_budget() {
    let limit = MAX_IMPORT_SOURCE_BYTES;
    let tail = "*/\nimport './target';\n";
    let mut text = String::from("/*");
    let padding_units = (limit - 2) / 2 - text.encode_utf16().count() - tail.encode_utf16().count();
    text.push_str(&"\u{4e2d}".repeat(padding_units));
    text.push_str(tail);
    // Each BMP comment scalar takes two original bytes and three decoded bytes.
    assert!(text.len() > limit);
    let source = utf16(&text, false);
    assert_eq!(source.len(), limit);
    let f = Fixture::new(&[entry(b"main.ts", &source), entry(b"target.ts", b"")], true);
    let mut saved = f.open(58430);
    let page = prepare(&mut saved, 1);
    assert!(page.get("imports_complete").flag());
    assert_eq!(page.get("peak_source_bytes").number(), limit as u64);
    let row = link(&page, b"main.ts", "./target");
    assert_eq!(range(&source, row.get("evidence_range")), &utf16("import './target';", false)[2..]);
    assert_eq!(row.get("resolution").text(), "captured");
}


#[test]
fn saved_typescript_inheritance_keeps_native_paths_utf16_evidence_and_offline_readers() {
    let config = br#"{"extends":"../config/base"}"#;
    let base = br#"{"compilerOptions":{"paths":{"@tool":["../lib/tool.js"]}}}"#;
    let statement = "import { tool } from '@tool';";
    let target = b"export const tool = 7;\n";
    for big in [false, true] {
        let source = utf16(&format!("// saved \u{1f980}\r\n{statement}\r\n"), big);
        let f = Fixture::new(&[entry(b"workspace/\xff/app/tsconfig.json", config),
            entry(b"workspace/\xff/config/base.json", base), entry(b"workspace/\xff/app/main.ts", &source),
            entry(b"workspace/\xff/lib/tool.ts", target)], true);
        let mut saved = f.open(58540 + u64::from(big) * 10);
        let page = prepare(&mut saved, 1);
        assert!(page.get("imports_complete").flag());
        assert_eq!(page.get("member_bytes_read").number(), (source.len() + config.len() + base.len() + target.len()) as u64);
        assert_eq!(page.get("peak_source_bytes").number(), (source.len() + config.len() + base.len()) as u64);
        let row = link(&page, b"workspace/\xff/app/main.ts", "@tool");
        assert_eq!(row.get("resolution").text(), "captured");
        assert_eq!(row.get("resolution_basis").text(), "typescript-config-path-candidate");
        assert_eq!(row.get("target_path").get("hex").text(), hex(b"workspace/\xff/lib/tool.ts"));
        assert_eq!(range(&source, row.get("evidence_range")), &utf16(statement, big)[2..]);
        assert_eq!(range(&source, row.get("specifier_range")), &utf16("@tool", big)[2..]);
        let before = reads(&mut saved);
        let incoming = json(&saved.import_page(1, Some(row.get("target_member").number().try_into().unwrap()),
            Direction::Incoming, 0, 64, || false).unwrap());
        assert_eq!(incoming.get("matching_links").number(), 1);
        assert_eq!(reads(&mut saved), before);
        let (mut evidence, _) = saved.open_import_reader(owner(58541 + u64::from(big) * 10), 1,
            row.get("link_id").number(), Side::Evidence, || false).unwrap();
        let (mut reader, receipt) = saved.open_import_reader(owner(58542 + u64::from(big) * 10), 1,
            row.get("link_id").number(), Side::Target, || false).unwrap();
        assert!(!json(&receipt).get("live_source_reopened").flag());
        assert!(!json(&receipt).get("compiler_resolved").flag());
        saved.clear_imports(2, || false).unwrap(); drop(saved);
        fs::rename(&f.path, f.root.join("moved-typescript-inheritance.fcbs")).unwrap();
        assert_eq!(copy_all(&mut evidence).get("original_hex").text(), hex(&source));
        assert_eq!(copy_all(&mut reader).get("original_hex").text(), hex(target));
    }
}

#[test]
fn saved_typescript_unavailable_exact_parent_blocks_json_fallback_and_child_aliases() {
    let config = br#"{"extends":"./config/base","compilerOptions":{"paths":{"@tool":["z"]}}}"#;
    let base = br#"{"compilerOptions":{"paths":{"@tool":["../z"]}}}"#;
    let source = b"import '@tool';\nimport './z';\n";
    let target = b"export const tool = 7;\n";
    let f = Fixture::new(&[entry(b"tsconfig.json", config),
        SnapshotEntry { path: b"config/base", observed_bytes: 64, data: SnapshotData::Unavailable("READ_DENIED") },
        entry(b"config/base.json", base), entry(b"main.ts", source), entry(b"z.ts", target)], true);
    let mut saved = f.open(58560);
    let page = prepare(&mut saved, 1);
    let row = link(&page, b"main.ts", "@tool");
    assert_eq!(row.get("resolution_basis").text(), "typescript-config-context-unavailable");
    assert_eq!(row.get("target_member"), &Json::Null);
    assert_eq!(page.get("member_bytes_read").number(), (source.len() + config.len() + target.len()) as u64);
    assert_eq!(link(&page, b"main.ts", "./z").get("resolution").text(), "captured");
    assert!(saved.open_import_reader(owner(58561), 1, row.get("link_id").number(), Side::Target, || false).is_err());
}

#[test]
fn saved_typescript_parent_quota_and_corruption_preserve_accepted_navigation() {
    let config = br#"{"extends":"./config/base"}"#;
    let base = br#"{"compilerOptions":{"paths":{"@tool":["../z"]}}}"#;
    let source = b"import '@tool';\nimport './z';\n";
    let target = b"export const tool = 7;\n";
    let f = Fixture::new(&[entry(b"tsconfig.json", config), entry(b"config/base.json", base),
        entry(b"main.ts", source), entry(b"z.ts", target)], true);
    let mut saved = f.open(58570);
    let capped = json(&saved.prepare_imports(1, 64, (source.len() + config.len()) as u64, || false).unwrap());
    assert_eq!(capped.get("member_bytes_read").number(), (source.len() + config.len()) as u64);
    assert_eq!(link(&capped, b"main.ts", "@tool").get("target_member"), &Json::Null);
    assert_eq!(link(&capped, b"main.ts", "./z").get("resolution").text(), "captured");
    let complete = json(&saved.prepare_imports(2, 64,
        (source.len() + config.len() + base.len() + target.len()) as u64, || false).unwrap());
    assert!(complete.get("imports_complete").flag());
    let row = link(&complete, b"main.ts", "@tool");
    assert_eq!(row.get("resolution").text(), "captured");
    let (mut retained, _) = saved.open_import_reader(owner(58571), 2,
        row.get("link_id").number(), Side::Target, || false).unwrap();
    let accepted = json(&saved.import_page(2, None, Direction::All, 0, 64, || false).unwrap());
    assert!(matches!(saved.prepare_imports(3, 64, 4096, || true), Err(error) if error.is_canceled()));
    assert_eq!(saved.import_generation(), Some(2));
    let at = f.bytes.windows(base.len()).position(|bytes| bytes == base).unwrap();
    let mut writer = OpenOptions::new().write(true).open(&f.path).unwrap();
    writer.seek(SeekFrom::Start(at as u64)).unwrap(); writer.write_all(b"X").unwrap(); writer.flush().unwrap();
    assert!(saved.prepare_imports(4, 64, 4096, || false).is_err());
    assert_eq!(saved.import_generation(), Some(2));
    assert_eq!(json(&saved.import_page(2, None, Direction::All, 0, 64, || false).unwrap()), accepted);
    assert_eq!(copy_all(&mut retained).get("original_hex").text(), hex(target));
}

#[test]
fn saved_typescript_cycles_stop_before_rereading_a_member() {
    let config = br#"{"extends":"./config/base.json"}"#;
    let base = br#"{"extends":"../tsconfig.json"}"#;
    let source = b"import '@tool';\nimport './z';\n";
    let target = b"export const tool = 7;\n";
    let f = Fixture::new(&[entry(b"tsconfig.json", config), entry(b"config/base.json", base),
        entry(b"main.ts", source), entry(b"z.ts", target)], true);
    let mut saved = f.open(58580);
    let page = prepare(&mut saved, 1);
    assert_eq!(page.get("member_bytes_read").number(), (source.len() + config.len() + base.len() + target.len()) as u64);
    assert_eq!(link(&page, b"main.ts", "@tool").get("resolution_basis").text(), "typescript-config-context-unavailable");
    assert_eq!(link(&page, b"main.ts", "./z").get("resolution").text(), "captured");
}

#[test]
fn saved_typescript_inheritance_depth_limit_stops_before_a_ninth_capture() {
    use fcb::search::imports::MAX_TYPESCRIPT_CONFIG_CHAIN_FILES;
    for layers in [MAX_TYPESCRIPT_CONFIG_CHAIN_FILES, MAX_TYPESCRIPT_CONFIG_CHAIN_FILES + 1] {
        let source = b"import '@tool';\nimport './z';\n";
        let target = b"export const tool = 7;\n";
        let mut files = vec![(b"main.ts".to_vec(), source.to_vec()), (b"z.ts".to_vec(), target.to_vec())];
        let mut expected_metadata = 0usize;
        for index in 0..layers {
            let path = if index == 0 { b"tsconfig.json".to_vec() } else { format!("config{index}.json").into_bytes() };
            let bytes = if index + 1 == layers { br#"{"compilerOptions":{"paths":{"@tool":["z"]}}}"#.to_vec() }
                else { format!("{{\"extends\":\"./config{}.json\"}}", index + 1).into_bytes() };
            if index < MAX_TYPESCRIPT_CONFIG_CHAIN_FILES { expected_metadata += bytes.len(); }
            files.push((path, bytes));
        }
        let entries: Vec<_> = files.iter().map(|(path, bytes)| entry(path, bytes)).collect();
        let f = Fixture::new(&entries, true);
        let mut saved = f.open(58590 + layers as u64);
        let page = prepare(&mut saved, 1);
        assert_eq!(page.get("member_bytes_read").number(), (source.len() + expected_metadata + target.len()) as u64);
        assert_eq!(page.get("peak_source_bytes").number(), (source.len() + expected_metadata) as u64);
        let row = link(&page, b"main.ts", "@tool");
        if layers == MAX_TYPESCRIPT_CONFIG_CHAIN_FILES {
            assert_eq!(row.get("resolution").text(), "captured");
            assert_eq!(row.get("target_path").get("hex").text(), hex(b"z.ts"));
        } else {
            assert_eq!(row.get("resolution_basis").text(), "typescript-config-context-unavailable");
            assert_eq!(row.get("target_member"), &Json::Null);
        }
        assert_eq!(link(&page, b"main.ts", "./z").get("resolution").text(), "captured");
    }
}

#[test]
fn saved_typescript_config_aliases_keep_utf16_ranges_raw_paths_and_offline_readers() {
    let config = br#"{"compilerOptions":{"baseUrl":".","paths":{"@tool":["lib/tool"]}}}"#;
    let statement = "import { tool } from '@tool';";
    let target = b"export const tool = 7;\n";
    for big in [false, true] {
        let source = utf16(&format!("// saved \u{1f980}\r\n{statement}\r\n"), big);
        let f = Fixture::new(&[entry(b"workspace/\xff/tsconfig.json", config),
            entry(b"workspace/\xff/main.ts", &source), entry(b"workspace/\xff/lib/tool.ts", target)], true);
        let mut saved = f.open(58500 + u64::from(big) * 10);
        let page = prepare(&mut saved, 1);
        assert!(page.get("imports_complete").flag());
        assert_eq!(page.get("member_bytes_read").number(), (source.len() + config.len() + target.len()) as u64);
        assert_eq!(page.get("peak_source_bytes").number(), (source.len() + config.len()) as u64);
        let row = link(&page, b"workspace/\xff/main.ts", "@tool");
        assert_eq!(row.get("resolution").text(), "captured");
        assert_eq!(row.get("resolution_basis").text(), "typescript-config-path-candidate");
        assert_eq!(row.get("target_path").get("hex").text(), hex(b"workspace/\xff/lib/tool.ts"));
        assert_eq!(row.get("target_digest").text(), Sha256::digest(target).to_hex());
        assert_eq!(range(&source, row.get("evidence_range")), &utf16(statement, big)[2..]);
        assert_eq!(range(&source, row.get("specifier_range")), &utf16("@tool", big)[2..]);
        let before = reads(&mut saved);
        let incoming = json(&saved.import_page(1, Some(row.get("target_member").number().try_into().unwrap()),
            Direction::Incoming, 0, 64, || false).unwrap());
        assert_eq!(incoming.get("matching_links").number(), 1);
        assert_eq!(&incoming.get("links").array()[0], row);
        assert_eq!(reads(&mut saved), before);
        let (mut evidence, _) = saved.open_import_reader(owner(58501 + u64::from(big) * 10),
            1, row.get("link_id").number(), Side::Evidence, || false).unwrap();
        let (mut reader, receipt) = saved.open_import_reader(owner(58502 + u64::from(big) * 10),
            1, row.get("link_id").number(), Side::Target, || false).unwrap();
        assert!(!json(&receipt).get("live_source_reopened").flag());
        assert!(!json(&receipt).get("compiler_resolved").flag());
        saved.clear_imports(2, || false).unwrap();
        drop(saved);
        fs::rename(&f.path, f.root.join("moved-typescript.fcbs")).unwrap();
        assert_eq!(copy_all(&mut evidence).get("original_hex").text(), hex(&source));
        assert_eq!(copy_all(&mut reader).get("original_hex").text(), hex(target));
        assert!(!f.root.join("workspace").exists());
    }
}

#[test]
fn saved_typescript_config_quota_cancellation_and_corruption_preserve_accepted_navigation() {
    let config = br#"{"compilerOptions":{"paths":{"@tool":["z.ts"]}}}"#;
    let source = b"import { tool } from '@tool';\nimport './z';\n";
    let target = b"export const tool = 7;\n";
    let f = Fixture::new(&[entry(b"tsconfig.json", config), entry(b"main.ts", source), entry(b"z.ts", target)], true);
    let mut saved = f.open(58520);
    let capped = json(&saved.prepare_imports(1, 64, source.len() as u64, || false).unwrap());
    assert_eq!(capped.get("member_bytes_read").number(), source.len() as u64);
    assert_eq!(capped.get("source_limited_members").number(), 1);
    let unresolved = link(&capped, b"main.ts", "@tool");
    assert_eq!(unresolved.get("resolution_basis").text(), "typescript-config-context-unavailable");
    assert_eq!(unresolved.get("target_member"), &Json::Null);
    assert_eq!(link(&capped, b"main.ts", "./z").get("resolution").text(), "captured");
    let exact = json(&saved.prepare_imports(2, 64,
        (source.len() + config.len() + target.len()) as u64, || false).unwrap());
    assert!(exact.get("imports_complete").flag());
    assert_eq!(exact.get("member_bytes_read").number(), (source.len() + config.len() + target.len()) as u64);
    let row = link(&exact, b"main.ts", "@tool");
    assert_eq!(row.get("resolution").text(), "captured");
    let (mut retained, _) = saved.open_import_reader(owner(58521), 2,
        row.get("link_id").number(), Side::Target, || false).unwrap();
    let accepted = json(&saved.import_page(2, None, Direction::All, 0, 64, || false).unwrap());
    assert!(matches!(saved.prepare_imports(3, 64, 4096, || true), Err(error) if error.is_canceled()));
    assert_eq!(saved.import_generation(), Some(2));
    assert_eq!(json(&saved.import_page(2, None, Direction::All, 0, 64, || false).unwrap()), accepted);
    let at = f.bytes.windows(config.len()).position(|bytes| bytes == config).unwrap();
    let mut writer = OpenOptions::new().write(true).open(&f.path).unwrap();
    writer.seek(SeekFrom::Start(at as u64)).unwrap();
    writer.write_all(b"X").unwrap();
    writer.flush().unwrap();
    assert!(saved.prepare_imports(4, 64, 4096, || false).is_err());
    assert_eq!(saved.import_generation(), Some(2));
    assert_eq!(json(&saved.import_page(2, None, Direction::All, 0, 64, || false).unwrap()), accepted);
    assert_eq!(copy_all(&mut retained).get("original_hex").text(), hex(target));
}

#[test]
fn saved_typescript_nearest_unavailable_config_and_unavailable_targets_keep_distinct_evidence() {
    let config = br#"{"compilerOptions":{"paths":{"@tool":["lib/tool.ts"]}}}"#;
    let source = b"import '@tool';\nimport './local';\n";
    let target = b"export const tool = 7;\n";
    let f = Fixture::new(&[entry(b"tsconfig.json", config), entry(b"lib/tool.ts", target),
        SnapshotEntry { path: b"nested/tsconfig.json", observed_bytes: 50,
            data: SnapshotData::Unavailable("READ_DENIED") },
        entry(b"nested/main.ts", source), entry(b"nested/local.ts", target)], true);
    let mut saved = f.open(58530);
    let page = prepare(&mut saved, 1);
    let row = link(&page, b"nested/main.ts", "@tool");
    assert_eq!(row.get("resolution").text(), "unresolved");
    assert_eq!(row.get("resolution_basis").text(), "typescript-config-context-unavailable");
    assert_eq!(row.get("target_member"), &Json::Null);
    assert_eq!(link(&page, b"nested/main.ts", "./local").get("resolution").text(), "captured");
    assert!(saved.open_import_reader(owner(58531), 1, row.get("link_id").number(), Side::Target, || false).is_err());

    let f = Fixture::new(&[entry(b"tsconfig.json", config), entry(b"main.ts", b"import '@tool';\n"),
        SnapshotEntry { path: b"lib/tool.ts", observed_bytes: 50, data: SnapshotData::Unavailable("READ_DENIED") }], true);
    let mut saved = f.open(58532);
    let page = prepare(&mut saved, 1);
    let row = link(&page, b"main.ts", "@tool");
    assert_eq!(row.get("resolution").text(), "unavailable");
    assert_eq!(row.get("resolution_basis").text(), "typescript-config-path-candidate");
    assert_ne!(row.get("target_member"), &Json::Null);
    assert!(matches!(saved.open_import_reader(owner(58533), 1,
        row.get("link_id").number(), Side::Target, || false), Err(Error::TargetUnavailable)));
    let (mut reader, _) = saved.open_import_reader(owner(58534), 1,
        row.get("link_id").number(), Side::Evidence, || false).unwrap();
    assert_eq!(copy_all(&mut reader).get("original_hex").text(), hex(b"import '@tool';\n"));
}

#[test]
fn saved_package_exports_keep_utf16_evidence_raw_paths_and_offline_readers() {
    let manifest = br#"{"dependencies":{"@local/core":"file:../core"}}"#;
    let dependency = br#"{"name":"@local/core","exports":{"./api":"./src/api.js"}}"#;
    let statement = "import { value } from '@local/core/api';";
    let target = b"export const value = 7;\n";
    for big in [false, true] {
        let source = utf16(&format!("// captured package \u{1f980}\r\n{statement}\r\n"), big);
        let f = Fixture::new(&[entry(b"workspace/\xff/app/package.json", manifest),
            entry(b"workspace/\xff/app/main.ts", &source),
            entry(b"workspace/\xff/core/package.json", dependency),
            entry(b"workspace/\xff/core/src/api.ts", target)], true);
        let mut saved = f.open(58800 + u64::from(big) * 10);
        let page = prepare(&mut saved, 1);
        assert!(page.get("imports_complete").flag());
        assert_eq!(page.get("resolver").text(), "fcb-closed-catalog-imports-v22");
        assert_eq!(page.get("member_bytes_read").number(),
            (source.len() + manifest.len() + dependency.len() + target.len()) as u64);
        assert_eq!(page.get("peak_source_bytes").number(),
            (source.len() + manifest.len() + dependency.len()) as u64);
        let row = link(&page, b"workspace/\xff/app/main.ts", "@local/core/api");
        assert_eq!(row.get("resolution").text(), "captured");
        assert_eq!(row.get("resolution_basis").text(), "javascript-package-target");
        assert_eq!(row.get("target_path").get("hex").text(), hex(b"workspace/\xff/core/src/api.ts"));
        assert_eq!(row.get("target_digest").text(), Sha256::digest(target).to_hex());
        assert_eq!(range(&source, row.get("evidence_range")), &utf16(statement, big)[2..]);
        assert_eq!(range(&source, row.get("specifier_range")), &utf16("@local/core/api", big)[2..]);
        let before = reads(&mut saved);
        let incoming = json(&saved.import_page(1, Some(row.get("target_member").number().try_into().unwrap()),
            Direction::Incoming, 0, 64, || false).unwrap());
        assert_eq!(incoming.get("matching_links").number(), 1);
        assert_eq!(reads(&mut saved), before);
        let (mut evidence, _) = saved.open_import_reader(owner(58801 + u64::from(big) * 10), 1,
            row.get("link_id").number(), Side::Evidence, || false).unwrap();
        let (mut reader, receipt) = saved.open_import_reader(owner(58802 + u64::from(big) * 10), 1,
            row.get("link_id").number(), Side::Target, || false).unwrap();
        assert!(!json(&receipt).get("live_source_reopened").flag());
        assert!(!json(&receipt).get("compiler_resolved").flag());
        saved.clear_imports(2, || false).unwrap(); drop(saved);
        fs::rename(&f.path, f.root.join("moved-package-navigation.fcbs")).unwrap();
        assert_eq!(copy_all(&mut evidence).get("original_hex").text(), hex(&source));
        assert_eq!(copy_all(&mut reader).get("original_hex").text(), hex(target));
        assert!(!f.root.join("workspace").exists());
    }
}

#[test]
fn saved_typescript_alias_precedence_does_not_consume_unneeded_package_metadata() {
    let manifest = br#"{"dependencies":{"@local/core":"file:../core"}}"#;
    let dependency = br#"{"name":"@local/core","exports":"./index.ts"}"#;
    let source = b"import '@local/core';\n";
    let target = b"export const value = 7;\n";
    let cases: &[(&[u8], &str, &str, bool)] = &[
        (br#"{"compilerOptions":{"paths":{"@local/core":["missing.ts"]}}}"#,
            "missing", "no-catalog-target", false),
        (br#"{"compilerOptions":{"paths":{"@local/core":["one.ts","two.ts"]}}}"#,
            "ambiguous", "ambiguous-catalog-target", false),
        (br#"{"extends":"@unavailable/config"}"#,
            "unresolved", "typescript-config-context-unavailable", false),
        (br#"{"compilerOptions":{"paths":{"unrelated":["missing.ts"]}}}"#,
            "captured", "javascript-package-target", true),
    ];
    for (ordinal, &(config, resolution, basis, package_parsed)) in cases.iter().enumerate() {
        let f = Fixture::new(&[entry(b"app/tsconfig.json", config), entry(b"app/package.json", manifest),
            entry(b"app/main.ts", source), entry(b"app/one.ts", b""), entry(b"app/two.ts", b""),
            entry(b"core/package.json", dependency), entry(b"core/index.ts", target)], true);
        let mut saved = f.open(58830 + ordinal as u64);
        let page = prepare(&mut saved, 1);
        let row = link(&page, b"app/main.ts", "@local/core");
        assert_eq!(row.get("resolution").text(), resolution);
        assert_eq!(row.get("resolution_basis").text(), basis);
        assert_eq!(page.get("member_bytes_read").number(), (source.len() + config.len() + target.len()
            + if package_parsed { manifest.len() + dependency.len() } else { 0 }) as u64);
        if package_parsed {
            assert_eq!(row.get("target_path").get("hex").text(), hex(b"core/index.ts"));
        } else {
            assert_eq!(row.get("target_member"), &Json::Null);
            assert!(saved.open_import_reader(owner(58840 + ordinal as u64), 1,
                row.get("link_id").number(), Side::Target, || false).is_err());
        }
    }
}

#[test]
fn saved_package_quota_cancellation_and_corruption_preserve_accepted_navigation() {
    let manifest = br#"{"dependencies":{"@local/core":"link:../core"}}"#;
    let dependency = br#"{"name":"@local/core","exports":"./index.ts"}"#;
    let source = b"import '@local/core';\nimport './zlocal';\n";
    let target = b"export const value = 7;\n";
    let f = Fixture::new(&[entry(b"app/package.json", manifest), entry(b"app/main.ts", source),
        entry(b"app/zlocal.ts", b""), entry(b"core/package.json", dependency), entry(b"core/index.ts", target)], true);
    let mut saved = f.open(58850);
    let capped = json(&saved.prepare_imports(1, 64, (source.len() + manifest.len()) as u64, || false).unwrap());
    assert_eq!(capped.get("member_bytes_read").number(), (source.len() + manifest.len()) as u64);
    assert_eq!(link(&capped, b"app/main.ts", "@local/core").get("resolution_basis").text(),
        "javascript-package-context-unavailable");
    assert_eq!(link(&capped, b"app/main.ts", "./zlocal").get("resolution").text(), "captured");
    let complete = json(&saved.prepare_imports(2, 64,
        (source.len() + manifest.len() + dependency.len() + target.len()) as u64, || false).unwrap());
    assert!(complete.get("imports_complete").flag());
    let row = link(&complete, b"app/main.ts", "@local/core");
    assert_eq!(row.get("resolution").text(), "captured");
    let (mut retained, _) = saved.open_import_reader(owner(58851), 2,
        row.get("link_id").number(), Side::Target, || false).unwrap();
    let accepted = json(&saved.import_page(2, None, Direction::All, 0, 64, || false).unwrap());
    assert!(matches!(saved.prepare_imports(3, 64, 4096, || true), Err(error) if error.is_canceled()));
    assert_eq!(saved.import_generation(), Some(2));
    let at = f.bytes.windows(dependency.len()).position(|bytes| bytes == dependency).unwrap();
    let mut writer = OpenOptions::new().write(true).open(&f.path).unwrap();
    writer.seek(SeekFrom::Start(at as u64)).unwrap(); writer.write_all(b"X").unwrap(); writer.flush().unwrap();
    assert!(saved.prepare_imports(4, 64, 4096, || false).is_err());
    assert_eq!(saved.import_generation(), Some(2));
    assert_eq!(json(&saved.import_page(2, None, Direction::All, 0, 64, || false).unwrap()), accepted);
    assert_eq!(copy_all(&mut retained).get("original_hex").text(), hex(target));
}

#[test]
fn saved_nearest_package_boundary_and_unavailable_target_never_borrow_live_authority() {
    let manifest = br#"{"dependencies":{"@local/core":"file:./core"}}"#;
    let dependency = br#"{"name":"@local/core","exports":"./index.js"}"#;
    let source = b"import '@local/core';\nimport './zlocal.js';\n";
    let target = b"export const value = 7;\n";
    let f = Fixture::new(&[entry(b"package.json", manifest),
        SnapshotEntry { path: b"nested/package.json", observed_bytes: 64, data: SnapshotData::Unavailable("READ_DENIED") },
        entry(b"nested/main.js", source), entry(b"nested/zlocal.js", b""),
        entry(b"core/package.json", dependency), entry(b"core/index.js", target)], true);
    let mut saved = f.open(58860);
    let page = prepare(&mut saved, 1);
    let row = link(&page, b"nested/main.js", "@local/core");
    assert_eq!(row.get("resolution").text(), "unresolved");
    assert_eq!(row.get("resolution_basis").text(), "javascript-package-context-unavailable");
    assert_eq!(row.get("target_member"), &Json::Null);
    assert_eq!(page.get("member_bytes_read").number(), (source.len() + target.len()) as u64);
    assert_eq!(link(&page, b"nested/main.js", "./zlocal.js").get("resolution").text(), "captured");

    let f = Fixture::new(&[entry(b"package.json", manifest), entry(b"main.js", b"import '@local/core';\n"),
        entry(b"core/package.json", dependency),
        SnapshotEntry { path: b"core/index.js", observed_bytes: 64, data: SnapshotData::Unavailable("READ_DENIED") }], true);
    let mut saved = f.open(58861);
    let page = prepare(&mut saved, 1);
    let row = link(&page, b"main.js", "@local/core");
    assert_eq!(row.get("resolution").text(), "unavailable");
    assert_eq!(row.get("resolution_basis").text(), "javascript-package-target");
    assert_ne!(row.get("target_member"), &Json::Null);
    assert!(matches!(saved.open_import_reader(owner(58862), 1,
        row.get("link_id").number(), Side::Target, || false), Err(Error::TargetUnavailable)));
    let (mut evidence, _) = saved.open_import_reader(owner(58863), 1,
        row.get("link_id").number(), Side::Evidence, || false).unwrap();
    assert_eq!(copy_all(&mut evidence).get("original_hex").text(), hex(b"import '@local/core';\n"));
}

#[test]
fn saved_package_overlap_counts_the_entire_inherited_typescript_chain() {
    let config = br#"{"extends":"./base.json"}"#;
    let base = br#"{"compilerOptions":{"paths":{"unrelated":["missing.ts"]}}}"#;
    let manifest = br#"{"dependencies":{"@local/core":"file:../core"}}"#;
    let dependency = br#"{"name":"@local/core","exports":"./index.ts"}"#;
    let target = b"export const value = 7;\n";
    for overflow in [0usize, 1] {
        let metadata_bytes = config.len() + base.len() + manifest.len() + dependency.len();
        let source_len = MAX_IMPORT_SOURCE_BYTES - metadata_bytes + overflow;
        let tail = b"*/\nimport '@local/core';\n";
        let mut source = b"/*".to_vec();
        source.resize(source_len - tail.len(), b'x'); source.extend_from_slice(tail);
        let f = Fixture::new(&[entry(b"app/tsconfig.json", config), entry(b"app/base.json", base),
            entry(b"app/package.json", manifest), entry(b"app/main.ts", &source),
            entry(b"core/package.json", dependency), entry(b"core/index.ts", target)], true);
        let mut saved = f.open(58870 + overflow as u64);
        let page = json(&saved.prepare_imports(1, 64, MAX_SAVED_IMPORT_SOURCE_BYTES, || false).unwrap());
        let row = link(&page, b"app/main.ts", "@local/core");
        assert_eq!(row.get("resolution").text(), if overflow == 0 { "captured" } else { "unresolved" });
        assert_eq!(row.get("resolution_basis").text(), if overflow == 0 {
            "javascript-package-target"
        } else { "javascript-package-context-unavailable" });
        let retained_metadata = config.len() + base.len() + manifest.len()
            + if overflow == 0 { dependency.len() } else { 0 };
        assert_eq!(page.get("peak_source_bytes").number(), (source.len() + retained_metadata) as u64);
        assert!(page.get("peak_source_bytes").number() <= MAX_IMPORT_SOURCE_BYTES as u64);
        assert_eq!(page.get("member_bytes_read").number(), (source.len() + retained_metadata + target.len()) as u64);
    }
}

#[test]
fn saved_conditional_pattern_targets_open_the_selected_esm_or_commonjs_capture() {
    let manifest = br##"{"imports":{"#api/*":{"import":"./esm/*.js","require":"./cjs/*.cjs"}}}"##;
    let f = Fixture::new(&[entry(b"package.json", manifest),
        entry(b"client.mts", &utf16("import '#api/codec';", false)),
        entry(b"server.cjs", b"require('#api/codec');"), entry(b"esm/codec.ts", b"export const esm = 1;"),
        entry(b"cjs/codec.cjs", b"module.exports = 2;")], true);
    let mut saved = f.open(58986);
    let page = prepare(&mut saved, 1);
    for (index, (source, path, bytes)) in [
        (b"client.mts".as_slice(), b"esm/codec.ts".as_slice(), b"export const esm = 1;".as_slice()),
        (b"server.cjs", b"cjs/codec.cjs", b"module.exports = 2;"),
    ].into_iter().enumerate() {
        let row = link(&page, source, "#api/codec");
        assert_eq!(row.get("target_path").get("hex").text(), hex(path));
        assert_eq!(row.get("target_digest").text(), Sha256::digest(bytes).to_hex());
        let (mut reader, receipt) = saved.open_import_reader(owner(58987 + index as u64), 1,
            row.get("link_id").number(), Side::Target, || false).unwrap();
        assert!(!json(&receipt).get("live_source_reopened").flag());
        assert_eq!(copy_all(&mut reader).get("original_hex").text(), hex(bytes));
    }
}

#[test]
fn integration_test_can_open_its_own_renamed_library_member_offline() {
    let cargo = b"[package]\nname='example-pkg'\nedition='2021'\n[lib]\nname='example_api'\npath='code/root.rs'\n";
    let source = utf16("use example_api::model::Event;", true);
    let model = b"pub struct Event;";
    let f = Fixture::new(&[entry(b"w/\xff/Cargo.toml", cargo), entry(b"w/\xff/tests/usage.rs", &source),
        entry(b"w/\xff/code/root.rs", b"pub mod model;"), entry(b"w/\xff/code/model.rs", model)], true);
    let mut saved = f.open(58996);
    let page = prepare(&mut saved, 1);
    let row = link(&page, b"w/\xff/tests/usage.rs", "example_api::model::Event");
    assert_eq!(row.get("resolution_basis").text(), "rust-package-library-prefix-candidate");
    assert_eq!(row.get("target_path").get("hex").text(), hex(b"w/\xff/code/model.rs"));
    let incoming = json(&saved.import_page(1, Some(row.get("target_member").number().try_into().unwrap()),
        Direction::Incoming, 0, 64, || false).unwrap());
    assert!(incoming.get("links").array().iter().any(|hit| hit.get("link_id") == row.get("link_id")));
    let (mut reader, receipt) = saved.open_import_reader(owner(58997), 1, row.get("link_id").number(),
        Side::Target, || false).unwrap();
    assert!(!json(&receipt).get("live_source_reopened").flag());
    assert_eq!(copy_all(&mut reader).get("original_hex").text(), hex(model));
}

#[test]
fn saved_go_local_replacement_follows_archive_directory_and_opens_frozen_target() {
    let manifest = b"module app.example\nrequire lib.example/tools v1.2.0\nreplace lib.example/tools => ../tools\n";
    let source = b"package main\nimport \"lib.example/tools/widget\"\n";
    let target = b"package widget\nconst Value = 42\n";
    let f = Fixture::new(&[entry(b"app/go.mod", manifest), entry(b"app/main.go", source),
        entry(b"tools/go.mod", b"module lib.example/tools\n"), entry(b"tools/widget/widget.go", target)], true);
    let mut saved = f.open(58357);
    let result = prepare(&mut saved, 1);
    let row = link(&result, b"app/main.go", "lib.example/tools/widget");
    assert_eq!(row.get("resolution_basis").text(), "go-local-replacement-package-candidate");
    assert_eq!(row.get("target_path").get("hex").text(), hex(b"tools/widget/widget.go"));
    let (mut reader, receipt) = saved.open_import_reader(owner(58358), 1, row.get("link_id").number(),
        Side::Target, || false).unwrap();
    assert_eq!(json(&receipt).get("source_digest").text(), Sha256::digest(target).to_hex());
    drop(saved);
    fs::rename(&f.path, f.root.join("moved-go.fcbs")).unwrap();
    assert_eq!(copy_all(&mut reader).get("original_hex").text(), hex(target));
}

#[test]
fn saved_javascript_workspace_exports_keep_utf16_raw_paths_and_detached_archive_readers() {
    use std::os::unix::ffi::OsStrExt;
    let workspace = br#"{"private":true,"workspaces":["packages/*"]}"#;
    let manifest = br#"{"private":true,"dependencies":{"@local/core":"workspace:^"}}"#;
    let dependency = br#"{"name":"@local/core","exports":{"./api":"./src/api.js"}}"#;
    let unrelated = br#"{"private":true}"#;
    let statement = "import { value } from '@local/core/api';";
    let target = b"export const value = 73;\n";
    for big in [false, true] {
        let source = utf16(&format!("// saved workspace \u{1f980}\r\n{statement}\r\n"), big);
        let f = Fixture::new(&[entry(b"workspace/\xff/package.json", workspace),
            entry(b"workspace/\xff/packages/app/package.json", manifest),
            entry(b"workspace/\xff/packages/app/main.ts", &source),
            entry(b"workspace/\xff/packages/core/package.json", dependency),
            entry(b"workspace/\xff/packages/core/src/api.ts", target),
            entry(b"workspace/\xff/packages/private/package.json", unrelated)], true);
        let mut saved = f.open(59500 + u64::from(big) * 10);
        let page = prepare(&mut saved, 1);
        assert!(page.get("imports_complete").flag());
        assert_eq!(page.get("resolver").text(), "fcb-closed-catalog-imports-v22");
        assert_eq!(page.get("member_bytes_read").number(),
            (source.len() + 2 * manifest.len() + workspace.len() + 2 * dependency.len()
                + unrelated.len() + target.len()) as u64);
        let member_bytes = manifest.len().max(dependency.len()).max(unrelated.len());
        assert_eq!(page.get("peak_source_bytes").number(),
            (source.len() + manifest.len() + workspace.len() + member_bytes) as u64);
        let row = link(&page, b"workspace/\xff/packages/app/main.ts", "@local/core/api");
        assert_eq!(row.get("resolution").text(), "captured");
        assert_eq!(row.get("resolution_basis").text(), "javascript-workspace-export-candidate");
        assert_eq!(row.get("target_path").get("hex").text(), hex(b"workspace/\xff/packages/core/src/api.ts"));
        assert_eq!(row.get("target_digest").text(), Sha256::digest(target).to_hex());
        assert_eq!(range(&source, row.get("evidence_range")), &utf16(statement, big)[2..]);
        assert_eq!(range(&source, row.get("specifier_range")), &utf16("@local/core/api", big)[2..]);
        let before = reads(&mut saved);
        let incoming = json(&saved.import_page(1, Some(row.get("target_member").number().try_into().unwrap()),
            Direction::Incoming, 0, 64, || false).unwrap());
        assert_eq!(incoming.get("matching_links").number(), 1);
        assert_eq!(reads(&mut saved), before);

        // Archive member paths are labels. Replacing both the original FCBS
        // pathname and a same-spelled live source cannot replace its evidence.
        fs::rename(&f.path, f.root.join("detached-js-workspace.fcbs")).unwrap();
        fs::write(&f.path, b"replacement pathname is not the retained archive").unwrap();
        let live = f.root.join("workspace").join(std::ffi::OsStr::from_bytes(b"\xff"))
            .join("packages/core/src");
        fs::create_dir_all(&live).unwrap();
        fs::write(live.join("api.ts"), b"throw new Error('changed live source');\n").unwrap();
        let (mut evidence, evidence_receipt) = saved.open_import_reader(owner(59501 + u64::from(big) * 10),
            1, row.get("link_id").number(), Side::Evidence, || false).unwrap();
        assert_eq!(json(&evidence_receipt).get("selection"), row.get("evidence_range"));
        let (mut reader, receipt) = saved.open_import_reader(owner(59502 + u64::from(big) * 10),
            1, row.get("link_id").number(), Side::Target, || false).unwrap();
        assert!(!json(&receipt).get("live_source_reopened").flag());
        assert!(!json(&receipt).get("compiler_resolved").flag());
        saved.clear_imports(2, || false).unwrap(); drop(saved);
        assert_eq!(copy_all(&mut evidence).get("original_hex").text(), hex(&source));
        assert_eq!(copy_all(&mut reader).get("original_hex").text(), hex(target));
    }
}

#[test]
fn saved_nameless_workspace_root_imports_explicit_star_caret_and_tilde_dependencies() {
    let dependency = br#"{"name":"core","exports":"./index.js"}"#;
    let target = b"export const value = 73;\n";
    for (ordinal, protocol) in ["workspace:*", "workspace:^", "workspace:~"].into_iter().enumerate() {
        let root = format!(r#"{{"private":true,"workspaces":["packages/*"],"dependencies":{{"core":"{protocol}"}}}}"#);
        let f = Fixture::new(&[entry(b"package.json", root.as_bytes()), entry(b"main.js", b"import 'core';\n"),
            entry(b"packages/core/package.json", dependency), entry(b"packages/core/index.js", target),
            entry(b"packages/private/package.json", br#"{"private":true}"#)], true);
        let mut saved = f.open(59530 + ordinal as u64 * 2);
        let page = prepare(&mut saved, 1);
        let row = link(&page, b"main.js", "core");
        assert_eq!(row.get("resolution").text(), "captured");
        assert_eq!(row.get("resolution_basis").text(), "javascript-workspace-export-candidate");
        assert_eq!(row.get("target_path").get("hex").text(), hex(b"packages/core/index.js"));
        let (mut reader, _) = saved.open_import_reader(owner(59531 + ordinal as u64 * 2), 1,
            row.get("link_id").number(), Side::Target, || false).unwrap();
        assert_eq!(copy_all(&mut reader).get("original_hex").text(), hex(target));
    }
}

#[test]
fn saved_workspace_member_census_distinguishes_missing_ambiguous_and_unavailable_context() {
    let workspace = br#"{"workspaces":["packages/*"]}"#;
    let manifest = br#"{"dependencies":{"core":"workspace:*"}}"#;
    let source = b"import 'core';\n";
    let dependency = br#"{"name":"core","exports":"./index.js"}"#;
    for case in 0..7 {
        let workspace: &[u8] = if case == 3 { br#"{"workspaces":["packages/*","required"]}"# } else { workspace };
        let dependency: &[u8] = match case {
            4 => br#"{"name":"other","exports":"./index.js"}"#,
            5 => br#"{"private":true}"#,
            _ => dependency,
        };
        let mut entries = vec![entry(b"package.json", workspace), entry(b"packages/app/package.json", manifest),
            entry(b"packages/app/main.js", source), entry(b"packages/core/package.json", dependency),
            entry(b"packages/core/index.js", b"export const value = 73;\n"),
            // Same-name packages outside declared membership cannot supply or
            // conflict with a workspace target.
            entry(b"outside/package.json", br#"{"name":"core","exports":"./index.js"}"#)];
        let (resolution, basis) = match case {
            0 => {
                entries.push(entry(b"packages/duplicate/package.json", br#"{"name":"core"}"#));
                ("ambiguous", "javascript-workspace-package-ambiguous")
            }
            1 => {
                entries.push(SnapshotEntry { path: b"packages/zz-unknown/package.json", observed_bytes: 64,
                    data: SnapshotData::Unavailable("READ_DENIED") });
                ("unresolved", "javascript-workspace-context-unavailable")
            }
            2 => {
                entries.push(entry(b"packages/zz-malformed/package.json", b"{broken metadata"));
                ("unresolved", "javascript-workspace-context-unavailable")
            }
            3 => ("unresolved", "javascript-workspace-context-unavailable"),
            4 | 5 => ("missing", "javascript-workspace-package-missing"),
            6 => {
                entries.push(SnapshotEntry { path: b"packages/package.json", observed_bytes: 64,
                    data: SnapshotData::Unavailable("READ_DENIED") });
                ("unresolved", "javascript-workspace-context-unavailable")
            }
            _ => unreachable!(),
        };
        let f = Fixture::new(&entries, true);
        let mut saved = f.open(59550 + case * 2);
        let page = prepare(&mut saved, 1);
        let row = link(&page, b"packages/app/main.js", "core");
        assert_eq!(row.get("resolution").text(), resolution, "case {case}");
        assert_eq!(row.get("resolution_basis").text(), basis, "case {case}");
        assert_eq!(row.get("target_member"), &Json::Null);
        assert!(saved.open_import_reader(owner(59551 + case * 2), 1,
            row.get("link_id").number(), Side::Target, || false).is_err());
    }
}

#[test]
fn saved_pnpm_boundaries_precede_missing_or_duplicate_workspace_package_outcomes() {
    let workspace = br#"{"workspaces":["packages/*"]}"#;
    let manifest = br#"{"dependencies":{"core":"workspace:*"}}"#;
    let source = b"import 'core';\n";
    for (ordinal, boundary) in [b"pnpm-workspace.yaml".as_slice(), b"packages/pnpm-workspace.yaml",
        b"packages/app/pnpm-workspace.yaml"].into_iter().enumerate() {
        for duplicate in [false, true] {
            let dependency: &[u8] = if duplicate { br#"{"name":"core"}"# } else { br#"{"name":"other"}"# };
            let mut entries = vec![entry(b"package.json", workspace), entry(b"packages/app/package.json", manifest),
                entry(b"packages/app/main.js", source), entry(b"packages/core/package.json", dependency),
                SnapshotEntry { path: boundary, observed_bytes: 64, data: SnapshotData::Unavailable("READ_DENIED") }];
            if duplicate { entries.push(entry(b"packages/duplicate/package.json", br#"{"name":"core"}"#)); }
            let f = Fixture::new(&entries, true);
            let mut saved = f.open(59580 + ordinal as u64 * 4 + u64::from(duplicate) * 2);
            let page = prepare(&mut saved, 1);
            let row = link(&page, b"packages/app/main.js", "core");
            assert_eq!(row.get("resolution").text(), "unresolved");
            assert_eq!(row.get("resolution_basis").text(), "javascript-workspace-unmodeled");
            assert_eq!(row.get("target_member"), &Json::Null);
            assert_eq!(page.get("member_bytes_read").number(),
                (source.len() + manifest.len() + workspace.len()) as u64,
                "unsupported workspace policy must stop before member metadata is read");
        }
    }
}

#[test]
fn saved_workspace_global_quota_cancellation_and_corruption_preserve_accepted_navigation() {
    let workspace = br#"{"workspaces":["packages/*"]}"#;
    let manifest = br#"{"dependencies":{"core":"workspace:*"}}"#;
    let dependency = br#"{"name":"core","exports":"./index.js"}"#;
    let source = b"import 'core';\nimport './zlocal';\n";
    let target = b"export const value = 73;\n";
    let f = Fixture::new(&[entry(b"package.json", workspace), entry(b"packages/app/package.json", manifest),
        entry(b"packages/app/main.js", source), entry(b"packages/app/zlocal.js", b""),
        entry(b"packages/core/package.json", dependency), entry(b"packages/core/index.js", target)], true);
    let mut saved = f.open(59600);
    let capped = json(&saved.prepare_imports(1, 64, (source.len() + manifest.len()) as u64, || false).unwrap());
    assert_eq!(capped.get("member_bytes_read").number(), (source.len() + manifest.len()) as u64);
    assert_eq!(link(&capped, b"packages/app/main.js", "core").get("resolution_basis").text(),
        "javascript-workspace-context-unavailable");
    assert_eq!(link(&capped, b"packages/app/main.js", "./zlocal").get("resolution").text(), "captured");
    let complete = json(&saved.prepare_imports(2, 64,
        (source.len() + 2 * manifest.len() + workspace.len() + 2 * dependency.len() + target.len()) as u64,
        || false).unwrap());
    assert!(complete.get("imports_complete").flag());
    let row = link(&complete, b"packages/app/main.js", "core");
    assert_eq!(row.get("resolution").text(), "captured");
    let (mut retained, _) = saved.open_import_reader(owner(59601), 2,
        row.get("link_id").number(), Side::Target, || false).unwrap();
    let accepted = json(&saved.import_page(2, None, Direction::All, 0, 64, || false).unwrap());
    let mut polls = 0;
    assert!(saved.prepare_imports(3, 64, 1024 * 1024, || {
        polls += 1; polls == 32
    }).err().unwrap().is_canceled());
    assert_eq!(saved.import_generation(), Some(2));
    assert_eq!(json(&saved.import_page(2, None, Direction::All, 0, 64, || false).unwrap()), accepted);
    let at = f.bytes.windows(workspace.len()).position(|bytes| bytes == workspace).unwrap();
    let mut writer = OpenOptions::new().write(true).open(&f.path).unwrap();
    writer.seek(SeekFrom::Start(at as u64)).unwrap(); writer.write_all(b"X").unwrap(); writer.flush().unwrap();
    assert!(saved.prepare_imports(4, 64, 1024 * 1024, || false).is_err());
    assert_eq!(saved.import_generation(), Some(2));
    assert_eq!(json(&saved.import_page(2, None, Direction::All, 0, 64, || false).unwrap()), accepted);
    assert_eq!(copy_all(&mut retained).get("original_hex").text(), hex(target));
}

#[test]
fn saved_workspace_candidate_cap_cannot_publish_a_unique_name_from_a_partial_census() {
    use fcb::search::imports::MAX_PACKAGE_WORKSPACE_CANDIDATES;
    for overflow in [false, true] {
        let mut members = vec![
            (b"package.json".to_vec(), br#"{"workspaces":["packages/*"]}"#.to_vec()),
            (b"packages/app/package.json".to_vec(), br#"{"dependencies":{"core":"workspace:*"}}"#.to_vec()),
            (b"packages/app/main.js".to_vec(), b"import 'core';\n".to_vec()),
            (b"packages/000-core/package.json".to_vec(), br#"{"name":"core","exports":"./index.js"}"#.to_vec()),
            (b"packages/000-core/index.js".to_vec(), b"export const value = 73;\n".to_vec()),
        ];
        // Importer and selected package consume two census positions. The
        // candidate appears first; the last admitted member decides whether
        // the name can actually be published as unique.
        for ordinal in 0..MAX_PACKAGE_WORKSPACE_CANDIDATES - 2 + usize::from(overflow) {
            members.push((format!("packages/z{ordinal:03}/package.json").into_bytes(), b"{}".to_vec()));
        }
        let entries: Vec<_> = members.iter().map(|(path, bytes)| entry(path, bytes)).collect();
        let f = Fixture::new(&entries, true);
        let mut saved = f.open(59610 + u64::from(overflow));
        let page = prepare(&mut saved, 1);
        let row = link(&page, b"packages/app/main.js", "core");
        if overflow {
            assert_eq!(row.get("resolution_basis").text(), "javascript-workspace-context-unavailable");
            assert_eq!(row.get("target_member"), &Json::Null);
        } else {
            assert_eq!(row.get("resolution").text(), "captured");
            assert_eq!(row.get("resolution_basis").text(), "javascript-workspace-export-candidate");
            assert_eq!(row.get("target_path").get("hex").text(), hex(b"packages/000-core/index.js"));
        }
    }
}

#[test]
fn saved_workspace_metadata_byte_cap_stops_before_reading_an_omitted_member() {
    use fcb::search::imports::{MAX_PACKAGE_MANIFEST_SOURCE_BYTES, MAX_PACKAGE_WORKSPACE_BYTES};
    let prefix = r#"{"private":true,"description":""#;
    let suffix = r#""}"#;
    let metadata = format!("{prefix}{}{suffix}",
        "x".repeat(MAX_PACKAGE_MANIFEST_SOURCE_BYTES - prefix.len() - suffix.len()));
    assert_eq!(metadata.len(), MAX_PACKAGE_MANIFEST_SOURCE_BYTES);
    let source = b"import 'core';\n";
    let target = b"export const value = 73;\n";
    for overflow in [false, true] {
        let mut members = vec![
            (b"package.json".to_vec(), br#"{"workspaces":["packages/*"]}"#.to_vec()),
            (b"packages/app/package.json".to_vec(), br#"{"dependencies":{"core":"workspace:*"}}"#.to_vec()),
            (b"packages/app/main.js".to_vec(), source.to_vec()),
            (b"packages/000-core/package.json".to_vec(), br#"{"name":"core","exports":"./index.js"}"#.to_vec()),
            (b"packages/000-core/index.js".to_vec(), target.to_vec()),
        ];
        let ordinary_members = MAX_PACKAGE_WORKSPACE_BYTES / MAX_PACKAGE_MANIFEST_SOURCE_BYTES - 1;
        for ordinal in 0..ordinary_members + usize::from(overflow) {
            members.push((format!("packages/z{ordinal:03}/package.json").into_bytes(), metadata.as_bytes().to_vec()));
        }
        let entries: Vec<_> = members.iter().map(|(path, bytes)| entry(path, bytes)).collect();
        let f = Fixture::new(&entries, true);
        let mut saved = f.open(59620 + u64::from(overflow));
        let page = json(&saved.prepare_imports(1, 64, 4 * MAX_PACKAGE_WORKSPACE_BYTES as u64, || false).unwrap());
        assert_eq!(page.get("source_limited_members").number(), 0,
            "the workspace census limit is independent of the global source quota");
        assert!(page.get("member_bytes_read").number()
            <= (MAX_PACKAGE_WORKSPACE_BYTES + source.len() + target.len()) as u64);
        let row = link(&page, b"packages/app/main.js", "core");
        if overflow {
            assert_eq!(row.get("resolution_basis").text(), "javascript-workspace-context-unavailable");
            assert_eq!(row.get("target_member"), &Json::Null);
        } else {
            assert_eq!(row.get("resolution").text(), "captured");
            assert_eq!(row.get("resolution_basis").text(), "javascript-workspace-export-candidate");
        }
    }
}
