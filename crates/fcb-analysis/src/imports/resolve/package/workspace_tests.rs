#![forbid(unsafe_code)]

use super::*;
use crate::imports::CapturedImports;
use fcb_core::{ArenaOwnerId, FileId, QueryGeneration, SourceRevision};

fn owner() -> ArenaOwnerId { ArenaOwnerId::new(80644).unwrap() }
fn resources() -> ResourceBudget { ResourceBudget::new(owner(), ByteLength::new(64 * 1024 * 1024)).unwrap() }
fn request(file: u64) -> CaptureRequest {
    CaptureRequest::new(FileId::new(owner(), file).unwrap(), SourceRevision::new(owner(), file).unwrap()).unwrap()
}
fn manifest(path: &[u8], source: &[u8], file: u64) -> CapturedPackageManifest {
    CapturedPackageManifest::build(path, source, request(file), &resources(),
        ResourceAllocationId::new(file).unwrap(), || false).unwrap()
}
fn imports<'source>(path: &[u8], source: &'source [u8]) -> CapturedImports<'source> {
    CapturedImports::build(source, request(1), QueryGeneration::new(owner(), 1).unwrap(),
        ImportLanguage::from_path(path).unwrap(), 32, &resources(),
        ResourceAllocationId::new(1).unwrap(), || false).unwrap()
}
fn resolve(source_path: &[u8], fact: &ImportFact, importer: &CapturedPackageManifest,
    workspace: &CapturedPackageManifest, dependency: &CapturedPackageManifest,
    catalog: &[&[u8]]) -> ImportResolution<usize> {
    resolve_package_workspace_import(source_path, fact, importer, workspace, dependency,
        |path| catalog.contains(&path), |path| catalog.iter().position(|candidate| *candidate == path))
}
fn assert_local(result: ImportResolution<usize>, target: usize, basis: &str) {
    assert_eq!(result.kind, ImportResolutionKind::Local);
    assert_eq!(result.target, Some(target)); assert_eq!(result.basis, basis);
}
fn assert_unresolved(result: ImportResolution<usize>, basis: &str) {
    assert_eq!(result.kind, ImportResolutionKind::Unresolved);
    assert_eq!(result.target, None); assert_eq!(result.basis, basis);
}

#[test]
fn explicit_workspace_protocols_reuse_export_conditions_and_typed_subpaths() {
    let paths: &[&[u8]] = &[b"package.json", b"packages/app/package.json", b"packages/app/main.ts",
        b"packages/core/package.json", b"packages/core/src/esm.ts", b"packages/core/src/cjs.cjs",
        b"packages/core/src/tool.ts"];
    let workspace = manifest(paths[0], br#"{"private":true,"workspaces":["packages/*"]}"#, 2);
    let target = manifest(paths[3], br#"{"name":"@acme/core","exports":{
        ".":{"import":"./src/esm.js","require":"./src/cjs.cjs"},"./tool/*":"./src/*.js"}}"#, 4);
    let captured = imports(paths[2], b"import '@acme/core'; require('@acme/core'); import('@acme/core/tool/tool');");
    assert_eq!(captured.facts().len(), 3);
    for protocol in ["workspace:*", "workspace:^", "workspace:~"] {
        let source = format!(r#"{{"name":"app","dependencies":{{"@acme/core":"{protocol}"}}}}"#);
        let importer = manifest(paths[1], source.as_bytes(), 3);
        assert_eq!(importer.workspace_dependency(paths[2], &captured.facts()[0]), Some("@acme/core"));
        for (fact, target_index) in captured.facts().iter().zip([4, 5, 6]) {
            assert_local(resolve(paths[2], fact, &importer, &workspace, &target, paths), target_index,
                "javascript-workspace-export-candidate");
        }
    }
    assert_eq!(target.package_name(), Some("@acme/core"));
}

#[test]
fn workspace_root_can_import_its_children_without_a_name_or_self_membership() {
    let paths: &[&[u8]] = &[b"package.json", b"main.js", b"packages/core/package.json", b"packages/core/index.js"];
    let root = manifest(paths[0], br#"{"private":true,"workspaces":["packages/core"],
        "dependencies":{"core":"workspace:*"}}"#, 2);
    let target = manifest(paths[2], br#"{"name":"core"}"#, 3);
    let captured = imports(paths[1], b"import 'core';");
    assert!(!root.workspace_member(root.path()));
    assert!(root.workspace_exact_members_present(|path| paths.contains(&path)));
    assert_local(resolve(paths[1], &captured.facts()[0], &root, &root, &target, paths), 3,
        "javascript-workspace-field-candidate");
    let replacement = manifest(paths[0], root.source_bytes(), 4);
    assert_unresolved(resolve(paths[1], &captured.facts()[0], &root, &replacement, &target, paths),
        "javascript-workspace-context-unavailable");
}

#[test]
fn member_matching_preserves_raw_paths_and_requires_whole_components() {
    let root = manifest(b"repo/\xff/package.json", br#"{"workspaces":["./packages/*","tools/cli","scopes/*/*"]}"#, 2);
    assert_eq!(root.workspace_status(), PackageWorkspaceStatus::Supported);
    for path in [b"repo/\xff/packages/app/package.json".as_slice(), b"repo/\xff/packages/\xfe/package.json",
        b"repo/\xff/tools/cli/package.json", b"repo/\xff/scopes/org/app/package.json"] {
        assert!(root.workspace_member(path), "{path:?}");
    }
    for path in [b"repo/\xff/package.json".as_slice(), b"repo/\xffother/packages/app/package.json",
        b"repo/\xff/packages/app/src/package.json", b"repo/\xff/packages/app/package.json.bak",
        b"repo/\xff/tools/cli2/package.json", b"repo/\xff/packages/NODE_MODULES/package.json",
        b"repo/\xff/packages/.hidden/package.json", b"repo/\xff/packages/../package.json",
        b"repo/\xff/scopes/org/package.json", b"elsewhere/packages/app/package.json"] {
        assert!(!root.workspace_member(path), "{path:?}");
    }
    let explicit = manifest(b"package.json", br#"{"workspaces":["packages/.hidden"]}"#, 2);
    assert!(explicit.workspace_member(b"packages/.hidden/package.json"));
}

#[test]
fn unsupported_declarations_cannot_silently_reduce_the_member_set() {
    assert_eq!(manifest(b"package.json", b"{}", 2).workspace_status(), PackageWorkspaceStatus::Absent);
    for value in [
        r#"{"packages":["packages/*"]}"#, r#"null"#, r#""packages/*""#,
        r#"["packages/*", "!packages/hidden"]"#, r#"["packages/**"]"#, r#"["packages/app*"]"#,
        r#"["{packages,apps}/*"]"#, r#"["packages/[ab]"]"#, r#"["packages/*", 1]"#,
        r#"["/packages/*"]"#, r#"["../packages/*"]"#, r#"["packages/./app"]"#,
        r#"["packages//app"]"#, r#"["packages/*/"]"#, r#"["packages/node_modules/*"]"#,
        r#"["packages/\u0061pp"]"#, r#"["packages\\app"]"#,
    ] {
        let source = format!(r#"{{"workspaces":{value},"name":"root"}}"#);
        let root = manifest(b"package.json", source.as_bytes(), 2);
        assert_eq!(root.workspace_status(), PackageWorkspaceStatus::Unsupported, "{value}");
        assert!(!root.workspace_member(b"packages/app/package.json"), "{value}");
        assert!(!root.workspace_exact_members_present(|_| true), "{value}");
        assert_eq!(root.package_name(), Some("root"));
    }
    let duplicate = br#"{"workspaces":["packages/*"],"workspaces":["apps/*"]}"#;
    assert!(matches!(CapturedPackageManifest::build(b"package.json", duplicate, request(2),
        &resources(), ResourceAllocationId::new(2).unwrap(), || false), Err(ImportError::InvalidEvidence)));
}

#[test]
fn workspace_discovery_ignores_semver_aliases_conflicts_and_existing_self_routes() {
    let captured = imports(b"app/main.ts", b"import 'core'; import '#core';");
    for protocol in ["^1.0.0", "workspace:^1.0.0", "workspace:../core", "workspace:alias@*", "file:../core"] {
        let source = format!(r#"{{"dependencies":{{"core":"{protocol}"}}}}"#);
        let importer = manifest(b"app/package.json", source.as_bytes(), 2);
        assert_eq!(importer.workspace_dependency(b"app/main.ts", &captured.facts()[0]), None);
    }
    for source in [
        br#"{"dependencies":{"core":"workspace:*"},"devDependencies":{"core":"file:../core"}}"#.as_slice(),
        br#"{"dependencies":{"core":"workspace:*"},"optionalDependencies":{"core":"workspace:^"}}"#,
        br#"{"name":"core","exports":"./index.js","dependencies":{"core":"workspace:*"}}"#,
        br#"{}"#,
    ] {
        assert_eq!(manifest(b"app/package.json", source, 2).workspace_dependency(b"app/main.ts", &captured.facts()[0]), None);
    }
    let importer = manifest(b"app/package.json", br##"{"dependencies":{"core":"workspace:*"},
        "devDependencies":{"core":"workspace:*"},"imports":{"#core":"./core.ts"}}"##, 2);
    assert_eq!(importer.workspace_dependency(b"app/main.ts", &captured.facts()[0]), Some("core"));
    assert_eq!(importer.workspace_dependency(b"app/main.ts", &captured.facts()[1]), None);
}

#[test]
fn missing_exact_member_and_pnpm_boundaries_preclude_a_false_unique_target() {
    let paths: &[&[u8]] = &[b"package.json", b"apps/web/package.json", b"apps/web/main.ts",
        b"packages/core/package.json", b"packages/core/index.ts"];
    let importer = manifest(paths[1], br#"{"dependencies":{"core":"workspace:*"}}"#, 3);
    let target = manifest(paths[3], br#"{"name":"core"}"#, 4);
    let captured = imports(paths[2], b"import 'core';");
    let fact = &captured.facts()[0];
    let missing = manifest(paths[0], br#"{"workspaces":["apps/*","packages/*","missing"]}"#, 2);
    assert!(!missing.workspace_exact_members_present(|path| paths.contains(&path)));
    assert_unresolved(resolve(paths[2], fact, &importer, &missing, &target, paths),
        "javascript-workspace-context-unavailable");
    let root = manifest(paths[0], br#"{"workspaces":["apps/*","packages/*"]}"#, 2);
    assert!(root.workspace_configuration_supported(importer.path(), |path| paths.contains(&path)));
    for boundary in [b"pnpm-workspace.yaml".as_slice(), b"apps/pnpm-workspace.yaml", b"apps/web/pnpm-workspace.yaml"] {
        let mut catalog = paths.to_vec(); catalog.push(boundary);
        assert!(!root.workspace_configuration_supported(importer.path(), |path| catalog.contains(&path)));
        assert_unresolved(resolve(paths[2], fact, &importer, &root, &target, &catalog),
            "javascript-workspace-unmodeled");
    }
    assert_local(resolve(paths[2], fact, &importer, &root, &target, paths), 4,
        "javascript-workspace-field-candidate");
}

#[test]
fn selection_checks_nearest_manifest_membership_names_and_capture_owner() {
    let paths: &[&[u8]] = &[b"package.json", b"packages/app/package.json", b"packages/app/main.js",
        b"packages/core/package.json", b"packages/core/index.js", b"outside/package.json"];
    let root = manifest(paths[0], br#"{"workspaces":["packages/*"]}"#, 2);
    let importer = manifest(paths[1], br#"{"name":"app","dependencies":{"core":"workspace:*"}}"#, 3);
    let target = manifest(paths[3], br#"{"name":"core"}"#, 4);
    let captured = imports(paths[2], b"import 'core';");
    let fact = &captured.facts()[0];
    for source in [br#"{"name":"wrong"}"#.as_slice(), br#"{}"#] {
        let wrong = manifest(paths[3], source, 4);
        assert_unresolved(resolve(paths[2], fact, &importer, &root, &wrong, paths),
            "javascript-workspace-context-unavailable");
    }
    let outside = manifest(paths[5], br#"{"name":"core"}"#, 5);
    assert_unresolved(resolve(paths[2], fact, &importer, &root, &outside, paths),
        "javascript-workspace-context-unavailable");
    let excluded = manifest(paths[0], br#"{"workspaces":["packages/core"]}"#, 2);
    assert_unresolved(resolve(paths[2], fact, &importer, &excluded, &target, paths),
        "javascript-workspace-context-unavailable");
    let mut nested = paths.to_vec(); nested.push(b"packages/app/src/package.json");
    assert_unresolved(resolve(b"packages/app/src/main.js", fact, &importer, &root, &target, &nested),
        "javascript-workspace-context-unavailable");
    let missing: Vec<_> = paths.iter().copied().filter(|path| *path != target.path()).collect();
    assert_unresolved(resolve(paths[2], fact, &importer, &root, &target, &missing),
        "javascript-workspace-context-unavailable");
    let other = ArenaOwnerId::new(80645).unwrap();
    let foreign_request = CaptureRequest::new(FileId::new(other, 4).unwrap(), SourceRevision::new(other, 4).unwrap()).unwrap();
    let foreign_budget = ResourceBudget::new(other, ByteLength::new(64 * 1024 * 1024)).unwrap();
    let foreign = CapturedPackageManifest::build(target.path(), target.source_bytes(), foreign_request,
        &foreign_budget, ResourceAllocationId::new(4).unwrap(), || false).unwrap();
    assert_unresolved(resolve(paths[2], fact, &importer, &root, &foreign, paths),
        "javascript-workspace-context-unavailable");
}

#[test]
fn parent_discovery_excludes_current_manifest_and_keeps_raw_parent_bytes() {
    let paths: &[&[u8]] = &[b"repo/\xff/packages/app/package.json", b"repo/\xff/packages/package.json",
        b"repo/\xff/package.json", b"package.json"];
    for (index, path) in paths.iter().enumerate().take(3) {
        let parent = find_parent_package_manifest(path, |candidate| paths.iter().position(|path| *path == candidate)).unwrap();
        assert_eq!(parent.target, index + 1); assert_eq!(parent.path(), paths[index + 1]);
    }
    assert!(find_parent_package_manifest(b"package.json", |_| Some(0usize)).is_none());
    assert!(find_parent_package_manifest(b"repo/other.json", |_| Some(0usize)).is_none());
}

#[test]
fn workspace_policy_retains_missing_ambiguous_blocked_and_subpath_outcomes() {
    let paths: &[&[u8]] = &[b"package.json", b"app/package.json", b"app/main.ts", b"core/package.json",
        b"core/tool.ts", b"core/index.ts", b"core/index.tsx"];
    let root = manifest(paths[0], br#"{"workspaces":["app","core"]}"#, 2);
    let importer = manifest(paths[1], br#"{"dependencies":{"core":"workspace:*"}}"#, 3);
    let captured = imports(paths[2], b"import 'core'; import 'core/tool.js';");
    let target = manifest(paths[3], br#"{"name":"core"}"#, 4);
    let ambiguous = resolve(paths[2], &captured.facts()[0], &importer, &root, &target, paths);
    assert_eq!(ambiguous.kind, ImportResolutionKind::Ambiguous);
    assert_eq!(ambiguous.basis, "javascript-workspace-field-candidate");
    assert_local(resolve(paths[2], &captured.facts()[1], &importer, &root, &target, paths), 4,
        "javascript-workspace-subpath-candidate");
    let target = manifest(paths[3], br#"{"name":"core","exports":{".":"./missing.js"},"main":"./index.ts"}"#, 4);
    let missing = resolve(paths[2], &captured.facts()[0], &importer, &root, &target, paths);
    assert_eq!(missing.kind, ImportResolutionKind::Missing);
    assert_eq!(missing.basis, "javascript-workspace-export-candidate");
    assert_unresolved(resolve(paths[2], &captured.facts()[1], &importer, &root, &target, paths),
        "javascript-workspace-export-blocked");
    let target = manifest(paths[3], br#"{"name":"core","exports":{"browser":"./tool.ts","default":"./index.ts"}}"#, 4);
    assert_unresolved(resolve(paths[2], &captured.facts()[0], &importer, &root, &target, paths),
        "javascript-workspace-unmodeled");
}

#[test]
fn workspace_pattern_admission_is_bounded_and_releases_failed_parser_leases() {
    let patterns = (0..MAX_WORKSPACE_PATTERNS + 1).map(|index| format!("\"packages/{index}\""))
        .collect::<Vec<_>>().join(",");
    let source = format!(r#"{{"workspaces":[{patterns}]}}"#);
    let budget = resources(); let allocation = ResourceAllocationId::new(2).unwrap();
    assert!(matches!(CapturedPackageManifest::build(b"package.json", source.as_bytes(), request(2),
        &budget, allocation, || false), Err(ImportError::SourceLimit)));
    let accepted = CapturedPackageManifest::build(b"package.json", br#"{"workspaces":["packages/*"]}"#,
        request(2), &budget, allocation, || false).unwrap();
    assert_eq!(accepted.workspace_status(), PackageWorkspaceStatus::Supported);
    drop(accepted);
    let mut checks = 0;
    assert!(matches!(CapturedPackageManifest::build(b"package.json", source.as_bytes(), request(2),
        &budget, allocation, || { checks += 1; checks == 8 }), Err(ImportError::Canceled)));
    assert!(CapturedPackageManifest::build(b"package.json", b"{}", request(2),
        &budget, allocation, || false).is_ok());
}
