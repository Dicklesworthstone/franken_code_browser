#![forbid(unsafe_code)]

use super::*;
use crate::imports::CapturedImports;
use fcb_core::{ArenaOwnerId, FileId, QueryGeneration, SourceRevision};

fn owner() -> ArenaOwnerId { ArenaOwnerId::new(80642).unwrap() }
fn budget() -> ResourceBudget { ResourceBudget::new(owner(), ByteLength::new(64 * 1024 * 1024)).unwrap() }
fn request(file: u64) -> CaptureRequest {
    CaptureRequest::new(FileId::new(owner(), file).unwrap(), SourceRevision::new(owner(), file).unwrap()).unwrap()
}
fn config(path: &[u8], text: &[u8]) -> CapturedTypeScriptConfig {
    CapturedTypeScriptConfig::build(path, text, request(2), &budget(),
        ResourceAllocationId::new(2).unwrap(), || false).unwrap()
}
fn resolve(source: &[u8], destination: &str, config: &CapturedTypeScriptConfig,
    catalog: &[&[u8]]) -> ImportResolution<usize> {
    let statement = format!("import value from \"{destination}\";");
    let imports = CapturedImports::build(statement.as_bytes(), request(1), QueryGeneration::new(owner(), 1).unwrap(),
        ImportLanguage::from_path(source).unwrap(), 32, &budget(), ResourceAllocationId::new(1).unwrap(), || false).unwrap();
    assert_eq!(imports.facts().len(), 1);
    resolve_typescript_import(source, &imports.facts()[0], Some(config),
        |path| catalog.iter().position(|candidate| *candidate == path))
}
fn local(result: ImportResolution<usize>, target: usize) {
    assert_eq!(result.kind, ImportResolutionKind::Local);
    assert_eq!(result.target, Some(target));
    assert_eq!(result.basis, "typescript-config-path-candidate");
}

#[test]
fn inherited_paths_keep_the_declaring_config_directory_and_native_parent_bytes() {
    let base_text = br#"{"compilerOptions":{"paths":{"@lib/*":["../lib/*"]}}}"#;
    let child_text = br#"{"extends":"../config/base"}"#;
    let base = config(b"workspace/\xff/config/base.json", base_text);
    let child = config(b"workspace/\xff/app/tsconfig.json", child_text).with_base(base, || false).unwrap();
    let paths: &[&[u8]] = &[b"workspace/\xff/app/tsconfig.json", b"workspace/\xff/config/base.json",
        b"workspace/\xff/lib/tool.ts", b"workspace/\xff/app/lib/tool.ts"];
    local(resolve(b"workspace/\xff/app/main.ts", "@lib/tool", &child, paths), 2);
    assert_eq!(child.source_bytes(), child_text);
    assert_eq!(child.base().unwrap().source_bytes(), base_text);
    assert_eq!(child.base().unwrap().request(), request(2));
    assert_eq!(child.chain_files(), 2);
    assert_eq!(child.chain_source_bytes(), child_text.len() + base_text.len());
}

#[test]
fn inherited_base_url_keeps_its_origin_and_child_base_url_overrides_inherited_paths() {
    let base_text = br#"{"compilerOptions":{"baseUrl":"../shared","paths":{"@tool":["tool.js"]}}}"#;
    let paths: &[&[u8]] = &[b"app/tsconfig.json", b"config/base.json", b"shared/tool.ts", b"app/src/tool.ts"];
    let child = config(paths[0], br#"{"extends":"../config/base.json"}"#)
        .with_base(config(paths[1], base_text), || false).unwrap();
    local(resolve(b"app/main.ts", "@tool", &child, paths), 2);
    let bare = resolve(b"app/main.ts", "tool", &child, paths);
    assert_eq!(bare.target, Some(2)); assert_eq!(bare.basis, "typescript-base-url-candidate");
    let override_url = config(paths[0], br#"{"extends":"../config/base.json","compilerOptions":{"baseUrl":"src"}}"#)
        .with_base(config(paths[1], base_text), || false).unwrap();
    local(resolve(b"app/main.ts", "@tool", &override_url, paths), 3);
}

#[test]
fn child_paths_replace_the_whole_inherited_table_including_an_empty_table() {
    let base_text = br#"{"compilerOptions":{"paths":{"@tool":["../shared/tool"],"@base":["../shared/tool"]}}}"#;
    let paths: &[&[u8]] = &[b"app/tsconfig.json", b"config/base.json", b"shared/tool.ts", b"app/local/tool.ts"];
    let child = config(paths[0], br#"{"extends":"../config/base.json","compilerOptions":{"paths":{"@tool":["local/tool"]}}}"#)
        .with_base(config(paths[1], base_text), || false).unwrap();
    local(resolve(b"app/main.ts", "@tool", &child, paths), 3);
    assert_eq!(resolve(b"app/main.ts", "@base", &child, paths).kind, ImportResolutionKind::External);
    let empty = config(paths[0], br#"{"extends":"../config/base.json","compilerOptions":{"paths":{}}}"#)
        .with_base(config(paths[1], base_text), || false).unwrap();
    assert_eq!(resolve(b"app/main.ts", "@tool", &empty, paths).kind, ImportResolutionKind::External);

    // Replacing paths does not clear an independently inherited baseUrl.
    let base = config(paths[1], br#"{"compilerOptions":{"baseUrl":"../shared","paths":{"@base":["tool"]}}}"#);
    let child = config(paths[0], br#"{"extends":"../config/base.json","compilerOptions":{"paths":{"@tool":["tool"]}}}"#)
        .with_base(base, || false).unwrap();
    local(resolve(b"app/main.ts", "@tool", &child, paths), 2);
    assert_eq!(resolve(b"app/main.ts", "@base", &child, paths).kind, ImportResolutionKind::External);
}

#[test]
fn incomplete_ancestry_and_an_exact_unavailable_parent_cannot_authorize_aliases() {
    let child_text = br#"{"extends":"./config/base","compilerOptions":{"paths":{"@tool":["src/tool"]}}}"#;
    let paths: &[&[u8]] = &[b"tsconfig.json", b"config/base", b"config/base.json", b"src/tool.ts"];
    let child = config(paths[0], child_text);
    let pending = resolve(b"main.ts", "@tool", &child, paths);
    assert_eq!(pending.kind, ImportResolutionKind::Unresolved); assert_eq!(pending.basis, CONTEXT);
    let found = child.find_base(|path| paths.iter().position(|candidate| *candidate == path)).unwrap();
    assert_eq!(found.path(), b"config/base"); assert_eq!(found.target, 1);
    // Even a caller supplying .json bytes cannot bypass the exact catalogued
    // filename. An unavailable capture is represented by that catalog entry.
    let child = child.with_base(config(b"config/base.json", b"{}"), || false).unwrap();
    assert_eq!(resolve(b"main.ts", "@tool", &child, paths).basis, CONTEXT);
    let suffix_only: &[&[u8]] = &[paths[0], paths[2], paths[3]];
    local(resolve(b"main.ts", "@tool", &child, suffix_only), 2);
    assert_eq!(resolve(b"main.ts", "@tool", &child, &[paths[0], paths[3]]).basis, CONTEXT);
}

#[test]
fn alias_targets_are_validated_against_the_complete_effective_base_url() {
    let child = config(b"tsconfig.json", br#"{"extends":"./config/base.json","compilerOptions":{"paths":{"@tool":["../tool"]}}}"#);
    let child = child.with_base(config(b"config/base.json", br#"{"compilerOptions":{"baseUrl":"src"}}"#), || false).unwrap();
    let paths: &[&[u8]] = &[b"tsconfig.json", b"config/base.json", b"config/tool.ts"];
    local(resolve(b"main.ts", "@tool", &child, paths), 2);
    let child = config(b"tsconfig.json", br#"{"extends":"./config/base.json","compilerOptions":{"paths":{"@tool":["../../outside"]}}}"#);
    assert!(matches!(child.with_base(config(b"config/base.json", b"{}"), || false), Err(ImportError::InvalidEvidence)));
}

#[test]
fn wrong_owners_wrong_parent_paths_and_cycles_are_rejected() {
    let text = br#"{"extends":"./base.json"}"#;
    assert!(matches!(config(b"tsconfig.json", text).with_base(config(b"other.json", b"{}"), || false),
        Err(ImportError::InvalidEvidence)));
    let foreign_owner = ArenaOwnerId::new(80643).unwrap();
    let foreign_request = CaptureRequest::new(FileId::new(foreign_owner, 2).unwrap(), SourceRevision::new(foreign_owner, 2).unwrap()).unwrap();
    let foreign_budget = ResourceBudget::new(foreign_owner, ByteLength::new(64 * 1024 * 1024)).unwrap();
    let foreign = CapturedTypeScriptConfig::build(b"base.json", b"{}", foreign_request, &foreign_budget,
        ResourceAllocationId::new(2).unwrap(), || false).unwrap();
    assert!(matches!(config(b"tsconfig.json", text).with_base(foreign, || false), Err(ImportError::InvalidEvidence)));
    let incomplete = config(b"base.json", br#"{"extends":"./more.json"}"#);
    assert!(matches!(config(b"tsconfig.json", text).with_base(incomplete, || false), Err(ImportError::InvalidEvidence)));
    let base = config(b"base.json", br#"{"extends":"./tsconfig.json"}"#)
        .with_base(config(b"tsconfig.json", b"{}"), || false).unwrap();
    assert!(matches!(config(b"tsconfig.json", text).with_base(base, || false), Err(ImportError::InvalidEvidence)));
}

#[test]
fn chain_depth_and_total_retained_source_bytes_have_independent_limits() {
    let last = MAX_TYPESCRIPT_CONFIG_CHAIN_FILES - 1;
    let mut chain = config(format!("base{last}.json").as_bytes(), b"{}");
    for index in (0..last).rev() {
        let text = format!("{{\"extends\":\"./base{}.json\"}}", index + 1);
        chain = config(format!("base{index}.json").as_bytes(), text.as_bytes()).with_base(chain, || false).unwrap();
    }
    assert_eq!(chain.chain_files(), MAX_TYPESCRIPT_CONFIG_CHAIN_FILES);
    assert!(matches!(config(b"tsconfig.json", br#"{"extends":"./base0.json"}"#).with_base(chain, || false), Err(ImportError::SourceLimit)));

    fn padded(text: &[u8]) -> Vec<u8> {
        let mut bytes = text.to_vec(); bytes.resize(MAX_TYPESCRIPT_CONFIG_SOURCE_BYTES, b' '); bytes
    }
    let layers = MAX_TYPESCRIPT_CONFIG_CHAIN_BYTES / MAX_TYPESCRIPT_CONFIG_SOURCE_BYTES;
    let mut chain = config(format!("base{}.json", layers - 1).as_bytes(), &padded(b"{}"));
    for index in (0..layers - 1).rev() {
        let text = format!("{{\"extends\":\"./base{}.json\"}}", index + 1);
        chain = config(format!("base{index}.json").as_bytes(), &padded(text.as_bytes())).with_base(chain, || false).unwrap();
    }
    assert_eq!(chain.chain_source_bytes(), MAX_TYPESCRIPT_CONFIG_CHAIN_BYTES);
    assert!(chain.chain_files() < MAX_TYPESCRIPT_CONFIG_CHAIN_FILES);
    assert!(matches!(config(b"tsconfig.json", br#"{"extends":"./base0.json"}"#).with_base(chain, || false), Err(ImportError::SourceLimit)));
}

#[test]
fn canceled_attachment_releases_both_retained_metadata_leases() {
    let resources = budget();
    let first = ResourceAllocationId::new(1).unwrap();
    let second = ResourceAllocationId::new(2).unwrap();
    let text = br#"{"extends":"./base.json"}"#;
    let child = CapturedTypeScriptConfig::build(b"tsconfig.json", text, request(1), &resources, first, || false).unwrap();
    let base = CapturedTypeScriptConfig::build(b"base.json", b"{}", request(2), &resources, second, || false).unwrap();
    assert!(matches!(child.with_base(base, || true), Err(ImportError::Canceled)));
    let child = CapturedTypeScriptConfig::build(b"tsconfig.json", text, request(1), &resources, first, || false).unwrap();
    let base = CapturedTypeScriptConfig::build(b"base.json", b"{}", request(2), &resources, second, || false).unwrap();
    let child = child.with_base(base, || false).unwrap();
    assert_eq!(child.request(), request(1)); assert_eq!(child.base().unwrap().request(), request(2));
}
