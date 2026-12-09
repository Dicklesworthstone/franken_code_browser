//! Captured workspace membership must establish a bounded, unique package
//! candidate before any import can authorize a retained target reader.
use super::*;

const WORKSPACE: &[u8] = br#"{"workspaces":["packages/*"]}"#;
const IMPORTER: &[u8] = br#"{"dependencies":{"@local/core":"workspace:*"}}"#;
const DEPENDENCY: &[u8] = br#"{"name":"@local/core","exports":{"import":"./src/api.js","require":"./legacy.cjs"}}"#;
const TARGET: &[u8] = b"export const value = 7;\n";

#[test]
fn workspace_protocols_keep_utf16_evidence_and_captured_targets_after_live_changes() {
    for (ordinal, protocol) in ["workspace:*", "workspace:^", "workspace:~"].iter().enumerate() {
        // Both the importer and an unrelated member are deliberately unnamed.
        // Their fully parsed metadata cannot duplicate the requested name.
        let importer = format!(r#"{{"dependencies":{{"@local/core":"{protocol}"}}}}"#);
        let prefix = "// 🦀 original source\r\n";
        let statement = "import { value } from '@local/core';";
        let source: Vec<u8> = format!("\u{feff}{prefix}{statement}\r\n")
            .encode_utf16().flat_map(u16::to_le_bytes).collect();
        let start = 2 + prefix.encode_utf16().count() * 2;
        let end = start + statement.encode_utf16().count() * 2;
        let mut f = Fixture::new(&[("package.json", WORKSPACE),
            ("packages/app/package.json", importer.as_bytes()), ("packages/app/src/main.ts", &source),
            ("packages/core/package.json", DEPENDENCY), ("packages/core/src/api.ts", TARGET),
            ("packages/tools/package.json", b"{}")]);
        f.build(1);
        for path in ["package.json", "packages/app/package.json", "packages/core/package.json"] {
            fs::write(f.root.join(path), b"{}").unwrap();
        }
        fs::write(f.root.join("packages/app/src/main.ts"), b"import 'replacement';").unwrap();
        fs::write(f.root.join("packages/core/src/api.ts"), b"replacement target").unwrap();
        let page = f.prepare(1, 1);
        assert!(page.get("relationships_complete").flag());
        assert_eq!(page.get("resolver").text(), "fcb-closed-catalog-imports-v22");
        assert_eq!(page.get("parsed_module_bytes").number(),
            (2 * importer.len() + WORKSPACE.len() + 2 * DEPENDENCY.len() + 2) as u64);
        assert_eq!(page.get("source_bytes_read").number(), 0);
        let row = link(&page, b"packages/app/src/main.ts", "@local/core");
        assert_eq!(row.get("resolution").text(), "captured");
        assert_eq!(row.get("resolution_basis").text(), "javascript-workspace-export-candidate");
        assert_eq!(row.get("target_path").get("hex").text(), hex(b"packages/core/src/api.ts"));
        assert_eq!(row.get("target_sha256").text(), Sha256::digest(TARGET).to_hex());
        assert_eq!(row.get("evidence_range").get("start").number(), start as u64);
        assert_eq!(row.get("evidence_range").get("end").number(), end as u64);
        assert_eq!(range(row.get("evidence_range"), &source), &source[start..end]);
        let incoming = f.page(1, Direction::Incoming, Some(b"packages/core/src/api.ts"), 0, 64);
        assert_eq!(ids(&incoming), [row.get("link_id").number()]);
        assert_eq!(incoming.get("parsed_module_bytes"), page.get("parsed_module_bytes"));
        let id = row.get("link_id").number();
        let (evidence, receipt) = f.search.open_import_reader(&f.atlas, owner(76201 + ordinal as u64 * 2),
            1, id, Side::Evidence, || false).unwrap();
        assert_eq!(json(&receipt).get("relationship"), row);
        assert_eq!(json(&receipt).get("initial_original_offset").number(), start as u64);
        let (reader, receipt) = f.search.open_import_reader(&f.atlas, owner(76202 + ordinal as u64 * 2),
            1, id, Side::Target, || false).unwrap();
        assert!(!json(&receipt).get("source_reopened").flag());
        assert!(!json(&receipt).get("compiler_resolved").flag());
        f.search.clear_index(&f.atlas, 2, || false).unwrap();
        assert_eq!(evidence.capture().bytes(), source);
        assert_eq!(reader.capture().bytes(), TARGET);
    }
}

#[test]
fn workspace_census_distinguishes_missing_duplicates_and_unavailable_metadata() {
    let source = b"import '@local/core';\nimport './local';\n";
    let cases: &[(&[u8], &[u8], &str, &str)] = &[
        (WORKSPACE, br#"{"name":"@local/other"}"#, "captured", "javascript-workspace-export-candidate"),
        (WORKSPACE, br#"{"name":"@local/core"}"#, "ambiguous", "javascript-workspace-package-ambiguous"),
        (WORKSPACE, b"{", "unresolved", "javascript-workspace-context-unavailable"),
        (br#"{"workspaces":["packages/*","absent-member"]}"#, b"{}",
            "unresolved", "javascript-workspace-context-unavailable"),
        (br#"{"workspaces":{"packages":["packages/*"]}}"#, b"{}",
            "unresolved", "javascript-workspace-unmodeled"),
    ];
    for &(workspace, other, resolution, basis) in cases {
        let mut f = Fixture::new(&[("package.json", workspace), ("packages/app/package.json", IMPORTER),
            ("packages/app/main.ts", source), ("packages/app/local.ts", b""),
            ("packages/core/package.json", DEPENDENCY), ("packages/core/src/api.ts", TARGET),
            ("packages/other/package.json", other)]);
        f.build(1); let page = f.prepare(1, 1);
        let row = link(&page, b"packages/app/main.ts", "@local/core");
        assert_eq!(row.get("resolution").text(), resolution);
        assert_eq!(row.get("resolution_basis").text(), basis);
        assert_eq!(link(&page, b"packages/app/main.ts", "./local").get("resolution").text(), "captured");
        if resolution != "captured" {
            assert_eq!(row.get("target_file_id"), &Json::Null);
            assert!(f.search.open_import_reader(&f.atlas, owner(76210), 1,
                row.get("link_id").number(), Side::Target, || false).is_err());
        }
    }
    let mut absent = Fixture::new(&[("package.json", WORKSPACE),
        ("packages/app/package.json", IMPORTER), ("packages/app/main.ts", source),
        ("packages/app/local.ts", b"")]);
    absent.build(1); let page = absent.prepare(1, 1);
    let row = link(&page, b"packages/app/main.ts", "@local/core");
    assert_eq!(row.get("resolution").text(), "missing");
    assert_eq!(row.get("resolution_basis").text(), "javascript-workspace-package-missing");
    assert_eq!(row.get("target_file_id"), &Json::Null);
}

#[test]
fn unsupported_workspace_boundaries_precede_census_outcomes_and_preserve_local_imports() {
    let source = b"import '@local/core';\nimport './local';\n";
    for candidates in [0, 2] {
        let mut entries = vec![("package.json", WORKSPACE), ("pnpm-workspace.yaml", b"packages: ['packages/*']".as_slice()),
            ("packages/app/package.json", IMPORTER), ("packages/app/main.ts", source.as_slice()),
            ("packages/app/local.ts", b"".as_slice())];
        if candidates == 2 {
            entries.push(("packages/one/package.json", DEPENDENCY));
            entries.push(("packages/two/package.json", DEPENDENCY));
        }
        let mut f = Fixture::new(&entries); f.build(1); let page = f.prepare(1, 1);
        let row = link(&page, b"packages/app/main.ts", "@local/core");
        assert_eq!(row.get("resolution").text(), "unresolved");
        assert_eq!(row.get("resolution_basis").text(), "javascript-workspace-unmodeled");
        // Refuse before scanning member metadata, irrespective of its apparent
        // missing/ambiguous result under the unsupported package.json policy.
        assert_eq!(page.get("parsed_module_bytes").number(), (IMPORTER.len() + WORKSPACE.len()) as u64);
        assert_eq!(link(&page, b"packages/app/main.ts", "./local").get("resolution").text(), "captured");
    }
    let mut nested = Fixture::new(&[("package.json", WORKSPACE),
        ("packages/package.json", br#"{"workspaces":["**"]}"#),
        ("packages/app/package.json", IMPORTER), ("packages/app/main.ts", source),
        ("packages/app/local.ts", b""), ("packages/core/package.json", DEPENDENCY),
        ("packages/core/src/api.ts", TARGET)]);
    nested.build(1); let page = nested.prepare(1, 1);
    assert_eq!(link(&page, b"packages/app/main.ts", "@local/core").get("resolution_basis").text(),
        "javascript-workspace-unmodeled");
}

#[test]
fn workspace_metadata_limits_and_cancellation_do_not_discard_local_or_accepted_graphs() {
    let source = b"import '@local/core';\nimport './zlocal';\n";
    let mut f = Fixture::new(&[("package.json", WORKSPACE), ("packages/app/package.json", IMPORTER),
        ("packages/app/main.ts", source), ("packages/app/zlocal.ts", b""),
        ("packages/core/package.json", DEPENDENCY), ("packages/core/src/api.ts", TARGET)]);
    f.build(1);
    f.begin(1, 1, 64, (source.len() + IMPORTER.len()) as u64);
    let capped = f.finish(1);
    assert_eq!(link(&capped, b"packages/app/main.ts", "@local/core").get("resolution_basis").text(),
        "javascript-workspace-context-unavailable");
    assert_eq!(capped.get("parsed_module_bytes").number(), IMPORTER.len() as u64);
    assert_eq!(link(&capped, b"packages/app/main.ts", "./zlocal").get("resolution").text(), "captured");
    let accepted = f.prepare(2, 1);
    assert_eq!(link(&accepted, b"packages/app/main.ts", "@local/core").get("resolution").text(), "captured");
    f.begin(3, 1, 64, MAX_ATLAS_IMPORT_PARSE_BYTES);
    assert_eq!(f.search.step_imports(&f.atlas, 3, || true).err(), Some(Error::Canceled));
    assert_eq!(f.search.import_generation(), Some(2));
    assert_eq!(f.page(2, Direction::All, None, 0, 64).get("links"), accepted.get("links"));

    // A captured target is insufficient when another declared member's
    // metadata was too large for the accepted capture universe.
    let unavailable = b" ".repeat(1025);
    let mut f = Fixture::new(&[("package.json", WORKSPACE), ("packages/app/package.json", IMPORTER),
        ("packages/app/main.ts", source), ("packages/app/zlocal.ts", b""),
        ("packages/core/package.json", DEPENDENCY), ("packages/core/src/api.ts", TARGET),
        ("packages/unknown/package.json", &unavailable)]);
    f.search.prepare_index(&f.atlas, 1, AtlasIndexOptions { max_file_bytes: 1024, ..index_options() }, || false).unwrap();
    let page = f.prepare(1, 1);
    assert_eq!(link(&page, b"packages/app/main.ts", "@local/core").get("resolution_basis").text(),
        "javascript-workspace-context-unavailable");
}

#[test]
fn workspace_candidate_and_metadata_work_caps_never_claim_a_unique_selected_member() {
    for (count, padding) in [(256, 0), (20, 60 * 1024)] {
        let mut entries = vec![("package.json".to_string(), WORKSPACE.to_vec()),
            ("packages/app/package.json".to_string(), IMPORTER.to_vec()),
            ("packages/app/main.ts".to_string(), b"import '@local/core';".to_vec()),
            ("packages/core/package.json".to_string(), DEPENDENCY.to_vec()),
            ("packages/core/src/api.ts".to_string(), TARGET.to_vec())];
        for index in 0..count {
            entries.push((format!("packages/other{index:03}/package.json"),
                format!(r#"{{"name":"other-{index}","description":"{}"}}"#, "x".repeat(padding)).into_bytes()));
        }
        let borrowed: Vec<_> = entries.iter().map(|(name, bytes)| (name.as_str(), bytes.as_slice())).collect();
        let mut f = Fixture::new(&borrowed);
        f.search.prepare_index(&f.atlas, 1, AtlasIndexOptions { max_files: 300, ..index_options() }, || false).unwrap();
        let page = f.prepare(1, 1);
        let row = link(&page, b"packages/app/main.ts", "@local/core");
        assert_eq!(row.get("resolution_basis").text(), "javascript-workspace-context-unavailable");
        assert_eq!(row.get("target_file_id"), &Json::Null);
        assert!(page.get("parsed_module_bytes").number() <= 1024 * 1024);
        assert_eq!(page.get("source_bytes_read").number(), 0);
    }
}

#[test]
fn typescript_alias_selection_still_precedes_workspace_package_census() {
    let config = br#"{"compilerOptions":{"paths":{"@local/core":["missing.ts"]}}}"#;
    let mut f = Fixture::new(&[("package.json", WORKSPACE),
        ("packages/app/tsconfig.json", config), ("packages/app/package.json", IMPORTER),
        ("packages/app/main.ts", b"import '@local/core';"),
        ("packages/core/package.json", DEPENDENCY), ("packages/core/src/api.ts", TARGET)]);
    f.build(1); let page = f.prepare(1, 1);
    let row = link(&page, b"packages/app/main.ts", "@local/core");
    assert_eq!(row.get("resolution").text(), "missing");
    assert_eq!(row.get("resolution_basis").text(), "no-catalog-target");
    assert_eq!(page.get("parsed_module_bytes").number(), config.len() as u64);
    assert_eq!(row.get("target_file_id"), &Json::Null);
}
