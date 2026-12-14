#![forbid(unsafe_code)]

use super::*;
use crate::imports::CapturedImports;
use fcb_core::{ArenaOwnerId, ByteOffset, ByteRange, FileId, QueryGeneration, SourceRevision};

fn owner() -> ArenaOwnerId { ArenaOwnerId::new(80642).unwrap() }
fn budget(bytes: u64) -> ResourceBudget { ResourceBudget::new(owner(), ByteLength::new(bytes)).unwrap() }
fn request(file: u64) -> CaptureRequest {
    CaptureRequest::new(FileId::new(owner(), file).unwrap(), SourceRevision::new(owner(), file).unwrap()).unwrap()
}
fn manifest(path: &[u8], text: &[u8], file: u64) -> Result<CapturedPackageManifest, ImportError> {
    CapturedPackageManifest::build(path, text, request(file), &budget(64 * 1024 * 1024),
        ResourceAllocationId::new(file).unwrap(), || false)
}
fn imports<'source>(source: &'source [u8], path: &[u8]) -> CapturedImports<'source> {
    CapturedImports::build(source, request(1), QueryGeneration::new(owner(), 1).unwrap(),
        ImportLanguage::from_path(path).unwrap(), 32, &budget(64 * 1024 * 1024),
        ResourceAllocationId::new(1).unwrap(), || false).unwrap()
}
fn resolve(source_path: &[u8], destination: &str, package: Option<(&[u8], &[u8])>,
    dependency: Option<(&[u8], &[u8])>, catalog: &[&[u8]]) -> ImportResolution<usize> {
    let statement = format!("import value from \"{destination}\";");
    let imports = imports(statement.as_bytes(), source_path);
    assert_eq!(imports.facts().len(), 1);
    let package = package.map(|(path, bytes)| manifest(path, bytes, 2).unwrap());
    let dependency = dependency.map(|(path, bytes)| manifest(path, bytes, 3).unwrap());
    resolve_package_import(source_path, &imports.facts()[0], package.as_ref(), dependency.as_ref(),
        |path| catalog.contains(&path), |path| catalog.iter().position(|candidate| *candidate == path))
}
fn local(result: ImportResolution<usize>, target: usize, basis: &str) {
    assert_eq!(result.kind, ImportResolutionKind::Local);
    assert_eq!(result.target, Some(target)); assert_eq!(result.basis, basis);
}
fn unresolved(result: ImportResolution<usize>, basis: &str) {
    assert_eq!(result.kind, ImportResolutionKind::Unresolved);
    assert_eq!(result.target, None); assert_eq!(result.basis, basis);
}

#[test]
fn local_scoped_packages_use_root_and_exact_subpath_exports() {
    let app = br#"{"dependencies":{"@acme/core":"file:../core"}}"#;
    let core = br#"{"name":"actual-name","exports":{".":"./src/index.js","./worker":"./src/worker.js"}}"#;
    let paths: &[&[u8]] = &[b"app/main.js", b"app/package.json", b"core/package.json",
        b"core/src/index.js", b"core/src/worker.js", b"core/secret.js"];
    local(resolve(paths[0], "@acme/core", Some((paths[1], app)), Some((paths[2], core)), paths), 3, TARGET);
    local(resolve(paths[0], "@acme/core/worker", Some((paths[1], app)), Some((paths[2], core)), paths), 4, TARGET);
    unresolved(resolve(paths[0], "@acme/core/secret", Some((paths[1], app)), Some((paths[2], core)), paths), BLOCKED);
    // Explicit dependency spelling is evidence; package-manager alias binding
    // and a match with the target's own name are not invented prerequisites.
    let captured = manifest(paths[1], app, 2).unwrap();
    let imports = imports(b"import '@acme/core/worker';", paths[0]);
    assert_eq!(captured.dependency(paths[0], &imports.facts()[0]).unwrap().path(), paths[2]);
}

#[test]
fn link_dependencies_and_ts_source_candidates_keep_raw_native_parents() {
    let app = br#"{"devDependencies":{"core":"link:../core"}}"#;
    let core = br#"{"exports":"./source/api.js"}"#;
    let paths: &[&[u8]] = &[b"packages/\xff/app/main.mts", b"packages/\xff/app/package.json",
        b"packages/\xff/core/package.json", b"packages/\xff/core/source/api.ts"];
    local(resolve(paths[0], "core", Some((paths[1], app)), Some((paths[2], core)), paths), 3, TARGET);
    let ambiguous: &[&[u8]] = &[paths[0], paths[1], paths[2], paths[3], b"packages/\xff/core/source/api.tsx"];
    assert_eq!(resolve(paths[0], "core", Some((paths[1], app)), Some((paths[2], core)), ambiguous).kind,
        ImportResolutionKind::Ambiguous);
    let emitted: &[&[u8]] = &[paths[0], paths[1], paths[2], paths[3], b"packages/\xff/core/source/api.js"];
    local(resolve(paths[0], "core", Some((paths[1], app)), Some((paths[2], core)), emitted), 4, TARGET);
}

#[test]
fn self_references_and_private_imports_follow_only_selected_literal_targets() {
    let package = br##"{"name":"@acme/app","exports":{".":"./src/index.ts","./worker":"./src/worker.ts"},
        "imports":{"#domain":"./src/domain.ts","#feature/*":"./src/*.ts","#blocked":null,
            "#conditional":{"import":"./src/index.ts"},"#external":"other-package"}}"##;
    let paths: &[&[u8]] = &[b"app/src/main.ts", b"app/package.json", b"app/src/index.ts",
        b"app/src/worker.ts", b"app/src/domain.ts", b"app/src/hidden.ts"];
    local(resolve(paths[0], "@acme/app", Some((paths[1], package)), None, paths), 2, TARGET);
    local(resolve(paths[0], "@acme/app/worker", Some((paths[1], package)), None, paths), 3, TARGET);
    local(resolve(paths[0], "#domain", Some((paths[1], package)), None, paths), 4, TARGET);
    unresolved(resolve(paths[0], "#blocked", Some((paths[1], package)), None, paths), BLOCKED);
    local(resolve(paths[0], "#conditional", Some((paths[1], package)), None, paths), 2, TARGET);
    unresolved(resolve(paths[0], "#external", Some((paths[1], package)), None, paths), UNMODELED);
    local(resolve(paths[0], "#feature/hidden", Some((paths[1], package)), None, paths), 5, TARGET);
    unresolved(resolve(paths[0], "@acme/app/hidden", Some((paths[1], package)), None, paths), BLOCKED);
    let no_exports = br#"{"name":"@acme/app","main":"./src/index.ts"}"#;
    assert_eq!(resolve(paths[0], "@acme/app", Some((paths[1], no_exports)), None, paths).kind,
        ImportResolutionKind::External);
}

#[test]
fn package_fields_are_candidates_without_a_compiler_or_runtime_priority() {
    let app = br#"{"optionalDependencies":{"core":"file:../core"}}"#;
    let fields = br#"{"main":"./main.js","module":"./module.js","types":"./types.d.ts"}"#;
    let paths: &[&[u8]] = &[b"app/main.js", b"app/package.json", b"core/package.json",
        b"core/main.js", b"core/module.js", b"core/types.d.ts"];
    let result = resolve(paths[0], "core", Some((paths[1], app)), Some((paths[2], fields)), paths);
    assert_eq!(result.kind, ImportResolutionKind::Ambiguous); assert_eq!(result.basis, FIELD);
    let duplicate = br#"{"main":"./main.js","module":"main.js"}"#;
    local(resolve(paths[0], "core", Some((paths[1], app)), Some((paths[2], duplicate)), paths), 3, FIELD);
    let same_source = br#"{"main":"./main.js","types":"./main.ts"}"#;
    let typed_paths: &[&[u8]] = &[b"app/main.ts", paths[1], paths[2], b"core/main.ts"];
    local(resolve(typed_paths[0], "core", Some((paths[1], app)), Some((paths[2], same_source)), typed_paths), 3, FIELD);
    let single: &[&[u8]] = &[paths[0], paths[1], paths[2], paths[5]];
    local(resolve(paths[0], "core", Some((paths[1], app)), Some((paths[2], fields)), single), 3, FIELD);
    let missing = br#"{"main":"./not-here.js"}"#;
    let with_index: &[&[u8]] = &[paths[0], paths[1], paths[2], b"core/index.js"];
    assert_eq!(resolve(paths[0], "core", Some((paths[1], app)), Some((paths[2], missing)), with_index).kind,
        ImportResolutionKind::Missing);
    local(resolve(paths[0], "core", Some((paths[1], app)), Some((paths[2], b"{}")), with_index), 3, FIELD);
}

#[test]
fn explicit_subpaths_without_exports_use_bounded_catalog_candidates() {
    let app = br#"{"dependencies":{"core":"file:../core"}}"#;
    let paths: &[&[u8]] = &[b"app/main.ts", b"app/package.json", b"core/package.json", b"core/util/index.ts"];
    local(resolve(paths[0], "core/util", Some((paths[1], app)), Some((paths[2], b"{}")), paths), 3, SUBPATH);
    let emitted: &[&[u8]] = &[paths[0], paths[1], paths[2], b"core/util.ts"];
    local(resolve(paths[0], "core/util.js", Some((paths[1], app)), Some((paths[2], b"{}")), emitted), 3, SUBPATH);
}

#[test]
fn exports_block_fallbacks_even_when_main_and_unselected_files_exist() {
    let app = br#"{"dependencies":{"core":"file:../core"}}"#;
    let paths: &[&[u8]] = &[b"app/main.js", b"app/package.json", b"core/package.json", b"core/index.js",
        b"core/hidden.js", b"core/allowed.js"];
    for core in [
        br#"{"exports":null,"main":"./index.js"}"#.as_slice(),
        br#"{"exports":{},"main":"./index.js"}"#,
        br#"{"exports":{"./allowed":"./allowed.js"},"main":"./index.js"}"#,
    ] {
        unresolved(resolve(paths[0], "core", Some((paths[1], app)), Some((paths[2], core)), paths), BLOCKED);
    }
    for core in [
        br#"{"exports":{"browser":"./hidden.js","default":"./index.js"},"main":"./index.js"}"#.as_slice(),
        br#"{"exports":["./index.js"],"main":"./index.js"}"#,
        br#"{"exports":"../outside.js","main":"./index.js"}"#,
        br#"{"exports":"./../outside.js","main":"./index.js"}"#,
        br#"{"exports":"./src/../index.js","main":"./index.js"}"#,
        br#"{"exports":"./node_modules/pkg/index.js","main":"./index.js"}"#,
    ] {
        unresolved(resolve(paths[0], "core", Some((paths[1], app)), Some((paths[2], core)), paths), UNMODELED);
    }
    let exact = br#"{"exports":{"./allowed":"./allowed.js","./*":"./*.js"}}"#;
    local(resolve(paths[0], "core/allowed", Some((paths[1], app)), Some((paths[2], exact)), paths), 5, TARGET);
    local(resolve(paths[0], "core/hidden", Some((paths[1], app)), Some((paths[2], exact)), paths), 4, TARGET);
}

#[test]
fn nearest_capture_and_explicit_dependency_capture_are_required_boundaries() {
    let outer = br#"{"dependencies":{"core":"file:./core"}}"#;
    let core = br#"{"exports":"./index.js"}"#;
    let paths: &[&[u8]] = &[b"nested/main.js", b"package.json", b"nested/package.json",
        b"core/package.json", b"core/index.js"];
    let found = find_package_manifest(paths[0], |path| paths.iter().position(|candidate| *candidate == path)).unwrap();
    assert_eq!(found.path(), paths[2]); assert_eq!(found.target, 2);
    unresolved(resolve(paths[0], "core", Some((paths[1], outer)), Some((paths[3], core)), paths), CONTEXT);
    unresolved(resolve(paths[0], "core", None, Some((paths[3], core)), paths), CONTEXT);
    let app = br#"{"dependencies":{"core":"file:../core"}}"#;
    unresolved(resolve(paths[0], "core", Some((paths[2], app)), None, paths), CONTEXT);
    unresolved(resolve(paths[0], "core", Some((paths[2], app)), Some((b"other/package.json", core)), paths), CONTEXT);
    let missing_manifest: &[&[u8]] = &[paths[0], paths[2], paths[4]];
    unresolved(resolve(paths[0], "core", Some((paths[2], app)), Some((paths[3], core)), missing_manifest), CONTEXT);
    assert_eq!(resolve(b"main.js", "core", None, None, &[b"main.js"]).kind, ImportResolutionKind::External);
    unresolved(resolve(b"main.js", "#private", None, None, &[b"main.js"]), CONTEXT);
}

#[test]
fn registry_workspace_and_conflicting_declarations_do_not_guess_local_packages() {
    let paths: &[&[u8]] = &[b"app/main.ts", b"app/package.json", b"core/package.json", b"core/index.ts"];
    for source in [
        br#"{"dependencies":{"core":"workspace:*"}}"#.as_slice(),
        br#"{"dependencies":{"core":"^1.0.0"}}"#,
        br#"{"dependencies":{"core":"git+https://example.test/core"}}"#,
        br#"{"dependencies":{"core":"file:../../outside"}}"#,
        br#"{"dependencies":{"core":"file:../core"},"devDependencies":{"core":"link:../other"}}"#,
    ] {
        unresolved(resolve(paths[0], "core", Some((paths[1], source)), Some((paths[2], b"{}")), paths), UNMODELED);
    }
    let same = br#"{"dependencies":{"core":"file:../core"},"devDependencies":{"core":"link:../core"}}"#;
    local(resolve(paths[0], "core", Some((paths[1], same)), Some((paths[2], b"{}")), paths), 3, FIELD);
}

#[test]
fn strict_metadata_parsing_accepts_escaped_unrelated_values_but_never_partial_json() {
    let ordinary = br#"{"name":"app","scripts":{"test":"printf \"hello\\n\""},
        "description":"Unicode \u263a","private":true,"version":"1.0.0","numbers":[-2,0,1.5e+3]}"#;
    let parsed = manifest(b"package.json", ordinary, 2).unwrap();
    assert_eq!(parsed.source_bytes(), ordinary); assert_eq!(parsed.source_len(), ordinary.len());
    for text in [
        r#"{"name":"app",}"#,
        r#"{/* comment */"name":"app"}"#,
        r#"{"name":"app"} // comment"#,
        r#"{"name":"app","name":"other"}"#,
        r#"{"exports":".","exports":"./index.js"}"#,
        r#"{"dependencies":{"core":"file:./core","core":"file:./other"}}"#,
        r#"{"exports":{".":"./index.js","default":"./other.js"}}"#,
        r#"{"imports":{"not-private":"./index.js"}}"#,
        r##"{"imports":{"#":"./index.js"}}"##,
        r##"{"imports":{"#/":"./index.js"}}"##,
        r#"{"\u006eame":"app"}"#,
        r#"{"name":"app","other":"\q"}"#,
        r#"{"name":"app","other":01}"#,
        r#"{"name":"app","other":[true false]}"#,
        r#"{"name":"app"} trailing"#,
        "{\"name\":\"app\",\"other\":\"unterminated}",
    ] { assert!(manifest(b"package.json", text.as_bytes(), 2).is_err(), "{text}"); }
}

#[test]
fn metadata_bounds_cancellation_and_complete_capture_are_enforced() {
    let source = br#"{"dependencies":{"core":"file:./core"}}"#;
    assert!(matches!(CapturedPackageManifest::build(b"package.json", source, request(2),
        &budget(1), ResourceAllocationId::new(2).unwrap(), || false), Err(ImportError::ResourceDenied)));
    assert!(matches!(CapturedPackageManifest::build(b"package.json", source, request(2),
        &budget(64 * 1024 * 1024), ResourceAllocationId::new(2).unwrap(), || true), Err(ImportError::Canceled)));
    let resources = budget(64 * 1024 * 1024);
    let allocation = ResourceAllocationId::new(3).unwrap();
    let mut checks = 0;
    assert!(matches!(CapturedPackageManifest::build(b"package.json", source, request(2),
        &resources, allocation, || { checks += 1; checks == 6 }), Err(ImportError::Canceled)));
    let recovered = CapturedPackageManifest::build(b"package.json", source, request(2),
        &resources, allocation, || false).unwrap();
    assert_eq!(recovered.request(), request(2)); drop(recovered);
    let too_large = vec![b' '; MAX_PACKAGE_MANIFEST_SOURCE_BYTES + 1];
    assert!(matches!(manifest(b"package.json", &too_large, 2), Err(ImportError::SourceLimit)));
    let too_deep = format!("{{\"other\":{}0{}}}", "[".repeat(40), "]".repeat(40));
    assert!(matches!(manifest(b"package.json", too_deep.as_bytes(), 2), Err(ImportError::InvalidEvidence)));
    let mappings = (0..MAX_MAPPINGS + 1).map(|i| format!("\"./a{i}\":\"./a{i}.js\"")).collect::<Vec<_>>().join(",");
    let too_many = format!("{{\"exports\":{{{mappings}}}}}");
    assert!(matches!(manifest(b"package.json", too_many.as_bytes(), 2), Err(ImportError::SourceLimit)));
    let dependencies = (0..MAX_DEPENDENCIES + 1).map(|i| format!("\"a{i}\":\"file:./a{i}\"")).collect::<Vec<_>>().join(",");
    let too_many = format!("{{\"dependencies\":{{{dependencies}}}}}");
    assert!(matches!(manifest(b"package.json", too_many.as_bytes(), 2), Err(ImportError::SourceLimit)));
    let range = ByteRange::new(ByteOffset::new(0), ByteOffset::new(source.len() as u64)).unwrap();
    assert!(matches!(CapturedPackageManifest::build(b"package.json", source, request(2).with_range(range).unwrap(),
        &budget(64 * 1024 * 1024), ResourceAllocationId::new(2).unwrap(), || false), Err(ImportError::InvalidEvidence)));
}

#[test]
fn utf16_import_evidence_is_not_rewritten_by_package_navigation() {
    let package = manifest(b"package.json", br##"{"imports":{"#domain":"./domain.ts"}}"##, 2).unwrap();
    let statement = "/* 💡 */ import value from \"#domain\";";
    for little in [true, false] {
        let mut bytes = if little { vec![0xff, 0xfe] } else { vec![0xfe, 0xff] };
        for unit in statement.encode_utf16() {
            bytes.extend_from_slice(&if little { unit.to_le_bytes() } else { unit.to_be_bytes() });
        }
        let captured = imports(&bytes, b"main.ts");
        assert_eq!(captured.facts().len(), 1);
        let fact = &captured.facts()[0];
        let catalog: &[&[u8]] = &[b"package.json", b"main.ts", b"domain.ts"];
        local(resolve_package_import(b"main.ts", fact, Some(&package), None,
            |path| catalog.contains(&path), |path| catalog.iter().position(|candidate| *candidate == path)), 2, TARGET);
        let start = 2 + statement[..statement.find("import").unwrap()].encode_utf16().count() * 2;
        assert_eq!(fact.original_range().start().get(), start as u64);
        assert_eq!(captured.source_bytes(fact.id()).unwrap(), &bytes[start..]);
    }
}

#[test]
fn target_manifest_cannot_cross_instance_owners() {
    let package = manifest(b"app/package.json", br#"{"dependencies":{"core":"file:../core"}}"#, 2).unwrap();
    let other = ArenaOwnerId::new(80643).unwrap();
    let other_request = CaptureRequest::new(FileId::new(other, 3).unwrap(), SourceRevision::new(other, 3).unwrap()).unwrap();
    let resources = ResourceBudget::new(other, ByteLength::new(64 * 1024 * 1024)).unwrap();
    let target = CapturedPackageManifest::build(b"core/package.json", br#"{"exports":"./index.js"}"#,
        other_request, &resources, ResourceAllocationId::new(3).unwrap(), || false).unwrap();
    let captured = imports(b"import 'core';", b"app/main.js");
    let paths: &[&[u8]] = &[b"app/main.js", b"app/package.json", b"core/package.json", b"core/index.js"];
    unresolved(resolve_package_import(paths[0], &captured.facts()[0], Some(&package), Some(&target),
        |path| paths.contains(&path), |path| paths.iter().position(|candidate| *candidate == path)), CONTEXT);
}

#[test]
fn every_candidate_path_is_admitted_before_partial_enumeration_can_claim_uniqueness() {
    let mut matches = Matches::new();
    let mut calls = 0;
    let too_long = vec![b'a'; MAX_IMPORT_RESOLUTION_PATH_BYTES - 4];
    assert!(candidates(copied_path(&too_long).unwrap(), false, true, &mut matches, &mut |path| {
        calls += 1; path.ends_with(b".ts").then_some(7usize)
    }).is_err());
    assert_eq!(calls, 1); // Only the higher-priority exact path was consulted.
    let admitted = vec![b'a'; MAX_IMPORT_RESOLUTION_PATH_BYTES - 10];
    let mut matches = Matches::new();
    candidates(copied_path(&admitted).unwrap(), false, true, &mut matches,
        &mut |path| path.ends_with(b".ts").then_some(7usize)).unwrap();
    // Both .ts and /index.ts exist in this deliberately ambiguous oracle.
    assert_eq!(matches.finish(FIELD).kind, ImportResolutionKind::Ambiguous);

    let mut too_long = vec![b'a'; MAX_IMPORT_RESOLUTION_PATH_BYTES - 3];
    too_long.extend_from_slice(b".js");
    let mut matches = Matches::new();
    let mut calls = 0;
    assert!(candidates(copied_path(&too_long).unwrap(), true, false, &mut matches, &mut |path| {
        calls += 1; path.ends_with(b".ts").then_some(7usize)
    }).is_err());
    assert_eq!(calls, 1);
    let mut admitted = vec![b'a'; MAX_IMPORT_RESOLUTION_PATH_BYTES - 5];
    admitted.extend_from_slice(b".js");
    let mut matches = Matches::new();
    candidates(copied_path(&admitted).unwrap(), true, false, &mut matches,
        &mut |path| (!path.ends_with(b".d.ts") && path.ends_with(b".ts")).then_some(7usize)).unwrap();
    local(matches.finish(TARGET), 7, TARGET);
}

#[test]
fn patterns_bind_the_most_specific_key_before_target_lookup() {
    let package = br##"{"name":"app","exports":{
        "./*":"./wide/*.js", "./tool/*.js":"./specific/*.js",
        "./tool/*":"./fallback/*.js", "./tool/private/*":null, "./tool/pin.js":"./pinned.js"
    },"imports":{"#pair/*":"./pairs/*/*.js","#constant/*":"./pinned.js"}}"##;
    let paths: &[&[u8]] = &[b"\xff/main.ts", b"\xff/package.json", b"\xff/specific/dir/run.ts",
        b"\xff/fallback/dir/run.js.js", b"\xff/wide/tool/private/x.js", b"\xff/pinned.js",
        b"\xff/pairs/dir/x/dir/x.js", b"\xff/wide/tool/missing.js.js"];
    let search = |name| resolve(paths[0], name, Some((paths[1], package)), None, paths);
    local(search("app/tool/dir/run.js"), 2, TARGET);
    local(search("app/tool/pin.js"), 5, TARGET);
    local(search("#pair/dir/x"), 6, TARGET);
    local(search("#constant/foo"), 5, TARGET);
    unresolved(search("app/tool/private/x"), BLOCKED);
    unresolved(search("#constant/NODE_MODULES"), UNMODELED);
    assert_eq!(search("app/tool/missing.js").kind, ImportResolutionKind::Missing);
}

#[test]
fn unsafe_or_oversize_expansion_never_becomes_a_catalog_lookup() {
    let pkg = br##"{"name":"a","exports":{"./*":"./safe*/*","./syntax":"./x*.js"}}"##;
    let paths: &[&[u8]] = &[b"main.js", b"package.json", b"safe/target.js"];
    unresolved(resolve(paths[0], "a/syntax", Some((paths[1], pkg)), None, paths), UNMODELED);
    // A substring assembled during expansion can itself become a forbidden component.
    let pkg = br##"{"name":"a","exports":{"./*":"./node_*/*.js"}}"##;
    unresolved(resolve(paths[0], "a/modules", Some((paths[1], pkg)), None, paths), UNMODELED);
    let long = format!("a/{}", "z".repeat(600));
    unresolved(resolve(paths[0], &long, Some((paths[1], pkg)), None, paths), UNMODELED);
}

#[test]
fn ordered_conditional_targets_use_the_written_import_form_and_never_guess_platforms() {
    let src = b"import 'app'; export { value } from 'app'; import('app'); require('app');";
    let statements = imports(src, b"src/start.ts");
    assert_eq!(statements.facts().len(), 4);
    let paths: &[&[u8]] = &[b"package.json", b"src/start.ts", b"lib/esm.ts", b"lib/cjs.cjs", b"default.js"];
    let check = |metadata: &[u8], expected: &[Option<usize>; 4], unresolved_basis| {
        let package = manifest(paths[0], metadata, 2).unwrap();
        for (fact, target) in statements.facts().iter().zip(expected) {
            let result = resolve_package_import(paths[1], fact, Some(&package), None,
                |path| paths.contains(&path), |path| paths.iter().position(|candidate| *candidate == path));
            if let Some(target) = target { local(result, *target, TARGET); }
            else { unresolved(result, unresolved_basis); }
        }
    };
    check(br#"{"name":"app","exports":{"require":"./lib/cjs.cjs","import":"./lib/esm.js"}}"#,
        &[Some(2), Some(2), Some(2), Some(3)], BLOCKED);
    check(br#"{"name":"app","exports":{".":{"default":"./default.js","import":"./lib/esm.js"}}}"#,
        &[Some(4); 4], BLOCKED);
    check(br#"{"name":"app","exports":{"import":{"require":"./lib/cjs.cjs"},"default":"./default.js"}}"#,
        &[Some(4); 4], BLOCKED);
    check(br#"{"name":"app","exports":{"require":null,"import":{"default":"./lib/esm.js"},"default":"./default.js"}}"#,
        &[Some(2), Some(2), Some(2), None], BLOCKED);
    check(br#"{"name":"app","exports":{"require":"./lib/cjs.cjs","browser":"./default.js","default":"./lib/esm.js"}}"#,
        &[None, None, None, Some(3)], UNMODELED);
    check(br#"{"name":"app","exports":{"import":["./default.js"],"require":"./lib/cjs.cjs"}}"#,
        &[None, None, None, Some(3)], UNMODELED);
}

#[test]
fn duplicate_integer_and_deep_condition_objects_refuse_partial_results() {
    for text in [
        r##"{"imports":{"#x":{"import":"./a","import":"./b"}}}"##,
        r##"{"imports":{"#x":{"default":"./a","0":"./b"}}}"##,
        r#"{"exports":{"0":"./a","default":"./b"}}"#,
    ] { assert!(manifest(b"package.json", text.as_bytes(), 2).is_err(), "{text}"); }
    let nested = format!("{{\"exports\":{{\".\":{}\"./a\"{}}}}}",
        "{\"default\":".repeat(40), "}".repeat(40));
    assert!(manifest(b"package.json", nested.as_bytes(), 2).is_err());
}
