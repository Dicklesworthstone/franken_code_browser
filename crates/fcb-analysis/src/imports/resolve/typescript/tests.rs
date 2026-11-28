#![forbid(unsafe_code)]

use super::*;
use crate::imports::CapturedImports;
use fcb_core::{ArenaOwnerId, ByteOffset, ByteRange, FileId, QueryGeneration, SourceRevision};

fn owner() -> ArenaOwnerId { ArenaOwnerId::new(80641).unwrap() }
fn budget(bytes: u64) -> ResourceBudget { ResourceBudget::new(owner(), ByteLength::new(bytes)).unwrap() }
fn request(file: u64) -> CaptureRequest {
    CaptureRequest::new(FileId::new(owner(), file).unwrap(), SourceRevision::new(owner(), file).unwrap()).unwrap()
}
fn config(path: &[u8], text: &[u8]) -> Result<CapturedTypeScriptConfig, ImportError> {
    CapturedTypeScriptConfig::build(path, text, request(2), &budget(64 * 1024 * 1024),
        ResourceAllocationId::new(2).unwrap(), || false)
}
fn resolve(source_path: &[u8], destination: &str, config_path: &[u8], text: &[u8],
    catalog: &[&[u8]]) -> ImportResolution<usize> {
    let statement = format!("import value from \"{destination}\";");
    let language = ImportLanguage::from_path(source_path).unwrap();
    let imports = CapturedImports::build(statement.as_bytes(), request(1),
        QueryGeneration::new(owner(), 1).unwrap(), language, 32, &budget(64 * 1024 * 1024),
        ResourceAllocationId::new(1).unwrap(), || false).unwrap();
    assert_eq!(imports.facts().len(), 1);
    let config = config(config_path, text).unwrap();
    resolve_typescript_import(source_path, &imports.facts()[0], Some(&config),
        |path| catalog.iter().position(|candidate| *candidate == path))
}
fn local(result: ImportResolution<usize>, target: usize, basis: &str) {
    assert_eq!(result.kind, ImportResolutionKind::Local);
    assert_eq!(result.target, Some(target)); assert_eq!(result.basis, basis);
}

#[test]
fn exact_wildcard_aliases_base_url_and_typed_extensions_use_closed_catalog() {
    let text = br#"{
      // Captured settings, not an instruction to run a compiler.
      "compilerOptions": {"baseUrl": "./src", "paths": {
        "@app/*": ["app/*"], "model": ["domain/model.js"],
        "widget": ["widgets"], "decl": ["types/api"],
      }, "strict": true, "target": "es2022",},
      "include": ["src"], "arbitrary": {"numbers": [-2, 0, 1.5e+3], "nil": null},
    }"#;
    let paths: &[&[u8]] = &[b"tsconfig.json", b"src/main.ts", b"src/app/load.ts",
        b"src/domain/model.ts", b"src/widgets/index.tsx", b"src/types/api.d.ts", b"src/other.ts"];
    local(resolve(paths[1], "@app/load", paths[0], text, paths), 2, "typescript-config-path-candidate");
    local(resolve(paths[1], "model", paths[0], text, paths), 3, "typescript-config-path-candidate");
    local(resolve(paths[1], "widget", paths[0], text, paths), 4, "typescript-config-path-candidate");
    local(resolve(paths[1], "decl", paths[0], text, paths), 5, "typescript-config-path-candidate");
    local(resolve(paths[1], "other", paths[0], text, paths), 6, "typescript-base-url-candidate");
    assert_eq!(resolve(paths[1], "external-library", paths[0], text, paths).kind, ImportResolutionKind::External);
    assert_eq!(resolve(paths[1], "@app/missing", paths[0], text, paths).kind, ImportResolutionKind::Missing);
}

#[test]
fn paths_without_base_url_are_relative_to_the_exact_config_and_preserve_native_parents() {
    let text = br#"{"compilerOptions":{"paths":{"@app/*":["./source/*"],"shared":["../shared/load"]}}}"#;
    let paths: &[&[u8]] = &[b"packages/\xff/app/tsconfig.json", b"packages/\xff/app/source/main.tsx",
        b"packages/\xff/app/source/ui/view.tsx", b"packages/\xff/shared/load.ts"];
    local(resolve(paths[1], "@app/ui/view", paths[0], text, paths), 2, "typescript-config-path-candidate");
    local(resolve(paths[1], "shared", paths[0], text, paths), 3, "typescript-config-path-candidate");
    assert_eq!(resolve(paths[1], "ui/view", paths[0], text, paths).kind, ImportResolutionKind::External);
}

#[test]
fn pattern_specificity_does_not_fall_back_to_a_different_matching_alias() {
    let text = br#"{"compilerOptions":{"paths":{
        "*":["fallback/*"], "@app/*":["src/*"], "@app/special":["special/missing"]
    }}}"#;
    let paths: &[&[u8]] = &[b"tsconfig.json", b"main.ts", b"src/view.ts",
        b"fallback/@app/view.ts", b"src/special.ts", b"fallback/@app/special.ts"];
    local(resolve(paths[1], "@app/view", paths[0], text, paths), 2, "typescript-config-path-candidate");
    assert_eq!(resolve(paths[1], "@app/special", paths[0], text, paths).kind, ImportResolutionKind::Missing);
    let tied = br#"{"compilerOptions":{"paths":{"@*x":["left"],"@*yx":["right"]}}}"#;
    let paths: &[&[u8]] = &[b"tsconfig.json", b"main.ts", b"left.ts"];
    let result = resolve(paths[1], "@yx", paths[0], tied, paths);
    assert_eq!(result.kind, ImportResolutionKind::Ambiguous);
    assert_eq!(result.basis, "typescript-config-pattern-ambiguous");
}

#[test]
fn competing_mapping_alternatives_and_source_extensions_remain_ambiguous() {
    let text = br#"{"compilerOptions":{"paths":{"@app/*":["src/*","vendor/*"]}}}"#;
    let paths: &[&[u8]] = &[b"tsconfig.json", b"main.ts", b"src/api.ts", b"vendor/api.ts"];
    assert_eq!(resolve(paths[1], "@app/api", paths[0], text, paths).kind, ImportResolutionKind::Ambiguous);
    let paths: &[&[u8]] = &[b"tsconfig.json", b"main.ts", b"src/api.ts", b"src/api.tsx"];
    assert_eq!(resolve(paths[1], "@app/api", paths[0], text, paths).kind, ImportResolutionKind::Ambiguous);
    let paths: &[&[u8]] = &[b"tsconfig.json", b"main.ts", b"vendor/api.ts"];
    local(resolve(paths[1], "@app/api", paths[0], text, paths), 2, "typescript-config-path-candidate");
}

#[test]
fn nearest_config_boundary_must_match_the_supplied_capture() {
    let text = br#"{"compilerOptions":{"paths":{"@app/*":["src/*"]}}}"#;
    let paths: &[&[u8]] = &[b"tsconfig.json", b"nested/tsconfig.json", b"nested/main.ts", b"src/api.ts"];
    let result = resolve(paths[2], "@app/api", paths[0], text, paths);
    assert_eq!(result.kind, ImportResolutionKind::Unresolved);
    assert_eq!(result.basis, CONTEXT);
    let found = find_typescript_config(paths[2], |p| paths.iter().position(|path| *path == p)).unwrap();
    assert_eq!(found.path(), paths[1]); assert_eq!(found.target, 1);
}

#[test]
fn unsupported_or_malformed_metadata_never_publishes_partial_options() {
    for text in [
        r#"{"extends":"@scope/config","compilerOptions":{"baseUrl":"src"}}"#,
        r#"{"extends":["./base.json"]}"#,
        r#"{"extends":"./${configDir}/base.json"}"#,
        r#"{"extends":"./."}"#,
        r#"{"extends":"./base/.."}"#,
        r#"{"extends":"./base/"}"#,
        r#"{"extends":"../outside.json"}"#,
        r#"{"extends":"./base.json","extends":"./other.json"}"#,
        r#"{"compilerOptions":{"paths":{"a":["src/a"]},"paths":{}}}"#,
        r#"{"compilerOptions":{"baseUrl":".","baseUrl":"src"}}"#,
        r#"{"compilerOptions":{},"compilerOptions":{}}"#,
        r#"{"compilerOptions":{"paths":{"a":["src/a"],"a":["src/b"]}}}"#,
        r#"{"compilerOptions":{"paths":{"a":["src/a"],"bad":["/outside"]}}}"#,
        r#"{"compilerOptions":{"paths":{"a":["../outside"]}}}"#,
        r#"{"compilerOptions":{"paths":{"a**":["src/*"]}}}"#,
        r#"{"compilerOptions":{"paths":{"a":["src/*"]}}}"#,
        r#"{"compilerOptions":{"paths":{"a":[]}}}"#,
        r#"{"compilerOptions":{"paths":{"a":["src/a",42]}}}"#,
        r#"{"compilerOptions":{"baseUrl":"."},"other":"\u0061"}"#,
        r#"{"compilerOptions":{"moduleSuffixes":[".native",""],"baseUrl":"."}}"#,
        r#"{"compilerOptions":{"rootDirs":["src","generated"],"baseUrl":"."}}"#,
        r#"{"compilerOptions":{"baseUrl":"."},"invalid":01}"#,
        r#"{"compilerOptions":{"baseUrl":"."},"invalid":[true false]}"#,
        r#"{"compilerOptions":{"baseUrl":"."}} trailing"#,
        r#"{"compilerOptions":{"baseUrl":"."}} /* unterminated"#,
    ] {
        assert!(config(b"tsconfig.json", text.as_bytes()).is_err(), "{text}");
    }
    // These near-identical bounded JSONC inputs are actually accepted.
    assert!(config(b"tsconfig.json", br#"/* before */ {"compilerOptions":{"baseUrl":"."},} // after"#).is_ok());
    assert!(config(b"tsconfig.json", "\u{feff}{\"compilerOptions\":{\"baseUrl\":\".\"}}".as_bytes()).is_ok());
}

#[test]
fn bounded_parser_releases_admission_on_failure_and_honors_cancellation() {
    let source = br#"{"compilerOptions":{"paths":{"@app/*":["src/*"]}}}"#;
    assert!(matches!(CapturedTypeScriptConfig::build(b"tsconfig.json", source, request(2),
        &budget(1), ResourceAllocationId::new(2).unwrap(), || false), Err(ImportError::ResourceDenied)));
    assert!(matches!(CapturedTypeScriptConfig::build(b"tsconfig.json", source, request(2),
        &budget(64 * 1024 * 1024), ResourceAllocationId::new(2).unwrap(), || true), Err(ImportError::Canceled)));
    let resources = budget(64 * 1024 * 1024);
    let allocation = ResourceAllocationId::new(3).unwrap();
    let mut checks = 0;
    assert!(matches!(CapturedTypeScriptConfig::build(b"tsconfig.json", source, request(2),
        &resources, allocation, || { checks += 1; checks == 6 }), Err(ImportError::Canceled)));
    // Reusing the same allocation proves the failed build released its lease.
    let recovered = CapturedTypeScriptConfig::build(b"tsconfig.json", source, request(2),
        &resources, allocation, || false).unwrap();
    assert_eq!(recovered.request(), request(2));
    assert_eq!(recovered.source_bytes(), source);
    drop(recovered);
    let too_large = vec![b' '; MAX_TYPESCRIPT_CONFIG_SOURCE_BYTES + 1];
    assert!(matches!(config(b"tsconfig.json", &too_large), Err(ImportError::SourceLimit)));
    let too_deep = format!("{{\"other\":{}0{}}}", "[".repeat(40), "]".repeat(40));
    assert!(matches!(config(b"tsconfig.json", too_deep.as_bytes()), Err(ImportError::InvalidEvidence)));
    let mappings = (0..MAX_MAPPINGS + 1).map(|i| format!("\"a{i}\":[\"src/a{i}\"]")).collect::<Vec<_>>().join(",");
    let too_many = format!("{{\"compilerOptions\":{{\"paths\":{{{mappings}}}}}}}");
    assert!(matches!(config(b"tsconfig.json", too_many.as_bytes()), Err(ImportError::SourceLimit)));
    let targets = vec!["\"src/a\""; MAX_TARGETS + 1].join(",");
    let too_many = format!("{{\"compilerOptions\":{{\"paths\":{{\"a\":[{targets}]}}}}}}");
    assert!(matches!(config(b"tsconfig.json", too_many.as_bytes()), Err(ImportError::SourceLimit)));
    let range = ByteRange::new(ByteOffset::new(0), ByteOffset::new(source.len() as u64)).unwrap();
    assert!(matches!(CapturedTypeScriptConfig::build(b"tsconfig.json", source, request(2).with_range(range).unwrap(),
        &budget(64 * 1024 * 1024), ResourceAllocationId::new(2).unwrap(), || false), Err(ImportError::InvalidEvidence)));
}

#[test]
fn relative_imports_and_javascript_keep_the_existing_policy() {
    let text = br#"{"compilerOptions":{"paths":{"*":["somewhere/*"]},"baseUrl":"src"}}"#;
    let paths: &[&[u8]] = &[b"tsconfig.json", b"main.ts", b"neighbor.ts", b"src/api.ts"];
    local(resolve(paths[1], "./neighbor", paths[0], text, paths), 2, "unique-relative-module-candidate");
    assert_eq!(resolve(b"main.js", "api", paths[0], text, paths).kind, ImportResolutionKind::External);
}

#[test]
fn utf16_import_evidence_and_mts_cts_sources_keep_original_byte_ranges() {
    let text = br#"{"compilerOptions":{"paths":{"@app/*":["src/*"]}}}"#;
    let metadata = config(b"tsconfig.json", text).unwrap();
    let statement = "/* 💡 */ import value from \"@app/view\";";
    for little in [true, false] {
        let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
        for unit in statement.encode_utf16() {
            bytes.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() });
        }
        for source_path in [b"main.ts".as_slice(), b"main.tsx", b"main.mts", b"main.cts"] {
            let imports = CapturedImports::build(&bytes, request(1), QueryGeneration::new(owner(), 1).unwrap(),
                ImportLanguage::from_path(source_path).unwrap(), 32, &budget(64 * 1024 * 1024),
                ResourceAllocationId::new(1).unwrap(), || false).unwrap();
            assert_eq!(imports.facts().len(), 1);
            let fact = &imports.facts()[0];
            let paths: &[&[u8]] = &[b"tsconfig.json", source_path, b"src/view.tsx"];
            local(resolve_typescript_import(source_path, fact, Some(&metadata),
                |p| paths.iter().position(|path| *path == p)), 2, "typescript-config-path-candidate");
            let start = 2 + statement[..statement.find("import").unwrap()].encode_utf16().count() * 2;
            assert_eq!(fact.original_range().start().get(), start as u64);
            assert_eq!(imports.source_bytes(fact.id()).unwrap(), &bytes[start..]);
            assert_eq!(resolve_typescript_import(source_path, fact, None,
                |p| paths.iter().position(|path| *path == p)).basis, CONTEXT);
        }
    }
}
