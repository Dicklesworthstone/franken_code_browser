#![forbid(unsafe_code)]
#![cfg(unix)]

//! Independent scoped discovery -> exact capture -> both relationship
//! projections -> paths and retained readers. A selected folder/file gets its
//! own catalog before source quotas; it is never a filter of a global prefix.
mod support;

use std::{ffi::OsStr, fs, os::unix::ffi::OsStrExt, path::PathBuf,
    sync::atomic::{AtomicU64, Ordering}};
use fcb::ArenaOwnerId;
use fcb::store::Sha256;
use fcb_app::{EXIT_OK, EXIT_PARTIAL};
use fcb_app::host::{HostResponse,
    atlas_session::{AtlasSession, AtlasSessionOptions, directory_path, file_path},
    catalog_session::CatalogDiscoveryPolicy as Policy,
    atlas_search::{RetainedAtlasSearch, AtlasIndexOptions, AtlasSearchScope,
        AtlasSearchPathKind as PathKind, AtlasSearchError as Error,
        AtlasImportDirection as ImportDirection, AtlasImportSide as ImportSide,
        AtlasRelationshipDirection as DocDirection, AtlasRelationshipSide as DocSide,
        MAX_ATLAS_IMPORTS, MAX_ATLAS_IMPORT_PARSE_BYTES,
        MAX_ATLAS_RELATIONSHIPS, MAX_ATLAS_RELATIONSHIP_PARSE_BYTES}};
use support::{Json, parse};

const ENTRY: &[u8] = b"import './b';\n";
const MIDDLE: &[u8] = b"import './c';\n";
const LEAF: &[u8] = b"export const captured = 42;\n";
const README: &[u8] = b"# Overview\n\n[entry](a.ts)\n";

fn next_owner() -> ArenaOwnerId {
    static NEXT: AtomicU64 = AtomicU64::new(75401);
    ArenaOwnerId::new(NEXT.fetch_add(1, Ordering::Relaxed)).unwrap()
}
struct Project { root: PathBuf }
impl Project {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("fcb-relationship-scope-{}-{}-{}",
            std::process::id(), next_owner().get(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }
    fn write(&self, path: &[u8], bytes: &[u8]) {
        let path = self.root.join(OsStr::from_bytes(path));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }
    fn chain(&self, directory: &[u8]) {
        for (name, bytes) in [(b"a.ts".as_slice(), ENTRY), (b"b.ts", MIDDLE),
            (b"c.ts", LEAF), (b"README.md", README)] {
            self.write(&child(directory, name), bytes);
        }
    }
    fn open(&self, kind: PathKind, path: &[u8], max_files: usize, policy: Policy) -> AtlasSession {
        let options = AtlasSessionOptions { max_files, ..AtlasSessionOptions::default() };
        match kind {
            PathKind::Workspace => AtlasSession::open_with_policy(next_owner(), &self.root, options, policy, || false),
            PathKind::Directory => AtlasSession::open_directory_with_policy(next_owner(), &self.root,
                directory_path(path).unwrap(), options, policy, || false),
            PathKind::File => AtlasSession::open_file_with_policy(next_owner(), &self.root,
                file_path(path).unwrap(), options, policy, || false),
            PathKind::Visible => unreachable!("this fixture exercises independent catalog scopes"),
        }.unwrap()
    }
}
// Leave source fixtures intact for diagnosis; replacing source bytes is enough
// to prove that relationship activation does not reopen the current pathname.
fn child(parent: &[u8], name: &[u8]) -> Vec<u8> { [parent, b"/", name].concat() }
fn json(response: &HostResponse) -> Json { parse(response.as_str().as_bytes()).unwrap() }
fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }
fn has_file(atlas: &AtlasSession, path: &[u8]) -> bool {
    atlas.atlas().catalog().entries().iter().any(|entry| entry.path().raw().as_bytes() == path)
}
fn capture(atlas: &AtlasSession, kind: PathKind, path: &[u8], max_files: usize)
    -> (RetainedAtlasSearch, Json) {
    let mut search = RetainedAtlasSearch::new(atlas).unwrap();
    let scope = AtlasSearchScope::all().with_raw_path(kind, path).unwrap();
    search.prepare_index_scoped(atlas, 1, scope,
        AtlasIndexOptions { max_files, max_file_bytes: 4096, max_source_bytes: 65_536,
            max_index_grams: 0 }, || false).unwrap();
    let basis = json(&search.index_info(atlas, || false).unwrap());
    assert_eq!(basis.get("capture_scope_path_kind").text(), kind.name());
    assert_eq!(basis.get("capture_scope_path_hex").text(), hex(path));
    assert_eq!(basis.get("capture_search_scope").text(), "all");
    assert_eq!(basis.get("capture_excluded_files").number(), 0);
    (search, basis)
}
fn catalog_receipt(receipt: &Json, basis: &Json) {
    for field in ["owner", "source_manifest", "layout_revision", "catalogued_files",
        "discovery_policy", "rule_files_enabled", "rule_policy", "discovery_scope",
        "discovery_directory", "discovery_file", "path_basis", "discovery_excluded_entries",
        "discovery_unavailable_entries", "discovery_symlinks_not_followed", "discovery_special_objects"] {
        assert_eq!(receipt.get(field), basis.get(field), "changed frozen catalog field: {field}");
    }
    for field in ["index_generation", "capture_manifest"] {
        assert_eq!(receipt.get(field), basis.get(field), "changed captured identity: {field}");
    }
}
fn inventory_receipt(receipt: &Json, basis: &Json) {
    catalog_receipt(receipt, basis);
    for field in ["capture_search_scope", "capture_scope_extensions", "capture_scope_filenames",
        "capture_scope_path_kind", "capture_scope_path", "capture_scope_path_hex",
        "capture_case_sensitive", "capture_eligible_files", "capture_excluded_files",
        "discovery_complete"] {
        assert_eq!(receipt.get(field), basis.get(field), "changed frozen capture field: {field}");
    }
    assert_eq!(receipt.get("source_bytes_read").number(), 0);
    assert_eq!(receipt.get("read_calls").number(), 0);
}
fn imports(search: &mut RetainedAtlasSearch, atlas: &AtlasSession, basis: &Json) -> Json {
    let begin = json(&search.begin_imports(atlas, 1, 1,
        MAX_ATLAS_IMPORTS, MAX_ATLAS_IMPORT_PARSE_BYTES, || false).unwrap());
    inventory_receipt(&begin, basis);
    for _ in 0..32 {
        let response = search.step_imports(atlas, 1, || false).unwrap();
        let page = json(&response);
        inventory_receipt(&page, basis);
        assert!(page.get("last_step_files").number() <= 1);
        if !page.get("relationships_in_progress").flag() {
            assert_eq!(response.exit_code(),
                if page.get("relationships_complete").flag() { EXIT_OK } else { EXIT_PARTIAL });
            return page;
        }
    }
    panic!("small import fixture did not terminate");
}
fn documentation(search: &mut RetainedAtlasSearch, atlas: &AtlasSession, basis: &Json) -> Json {
    let begin = json(&search.begin_relationships(atlas, 1, 1,
        MAX_ATLAS_RELATIONSHIPS, MAX_ATLAS_RELATIONSHIP_PARSE_BYTES, || false).unwrap());
    inventory_receipt(&begin, basis);
    for _ in 0..32 {
        let response = search.step_relationships(atlas, 1, || false).unwrap();
        let page = json(&response);
        inventory_receipt(&page, basis);
        assert!(page.get("last_step_files").number() <= 1);
        if !page.get("relationships_in_progress").flag() {
            assert_eq!(response.exit_code(),
                if page.get("relationships_complete").flag() { EXIT_OK } else { EXIT_PARTIAL });
            return page;
        }
    }
    panic!("small documentation fixture did not terminate");
}
fn link<'a>(page: &'a Json, source: &[u8], destination: &str) -> &'a Json {
    page.get("links").array().iter().find(|row|
        row.get("source_path").get("hex").text() == hex(source)
        && row.get("destination").text() == destination).unwrap()
}
fn retained_reader(receipt: &Json, basis: &Json, path: &[u8], bytes: &[u8]) {
    catalog_receipt(receipt, basis);
    assert_eq!(receipt.get("path").get("hex").text(), hex(path));
    assert_eq!(receipt.get("source_sha256").text(), Sha256::digest(bytes).to_hex());
    assert_eq!(receipt.get("source_bytes").number(), bytes.len() as u64);
    assert!(!receipt.get("source_reopened").flag());
    assert_eq!(receipt.get("additional_source_bytes_read").number(), 0);
}

#[test]
fn an_omitted_folder_supplies_both_inventories_paths_and_exact_readers() {
    let project = Project::new();
    project.write(b".gitignore", b"unrelated.ts\n");
    let candidates = [b"first".as_slice(), b"second".as_slice()];
    for directory in candidates { project.chain(directory); }
    let global = project.open(PathKind::Workspace, b"", 1, Policy::RepositoryRules);
    assert_eq!(global.atlas().file_count(), 1);
    assert!(!global.atlas().discovery_complete());
    let selected = candidates.into_iter().find(|directory|
        !global.atlas().catalog().entries().iter().any(|entry| {
            let path = entry.path().raw().as_bytes();
            path.starts_with(directory) && path.get(directory.len()) == Some(&b'/')
        })).expect("one global catalog entry cannot include both folders");
    let atlas = project.open(PathKind::Directory, selected, 4, Policy::RepositoryRules);
    assert_eq!(atlas.atlas().file_count(), 4);
    assert!(atlas.atlas().discovery_complete());
    let (mut search, basis) = capture(&atlas, PathKind::Directory, selected, 4);
    assert!(basis.get("capture_complete").flag());
    assert_eq!(basis.get("discovery_scope").text(), "directory");
    assert_eq!(basis.get("discovery_directory").get("hex").text(), hex(selected));
    assert_eq!(basis.get("capture_eligible_files").number(), 4);
    let a = child(selected, b"a.ts");
    let b = child(selected, b"b.ts");
    let c = child(selected, b"c.ts");
    let readme = child(selected, b"README.md");

    // Frozen policy and exact source captures must survive current-tree edits.
    project.write(b".gitignore", b"first/\nsecond/\n");
    project.write(&a, b"import './replacement';\n");
    project.write(&c, b"export const replacement = true;\n");
    project.write(&readme, b"no current links\n");
    let import_page = imports(&mut search, &atlas, &basis);
    let docs = documentation(&mut search, &atlas, &basis);
    assert!(import_page.get("relationships_complete").flag());
    assert!(docs.get("relationships_complete").flag());
    assert_eq!(import_page.get("retained_links").number(), 2);
    assert_eq!(docs.get("retained_links").number(), 1);
    assert_eq!(link(&import_page, &a, "./b").get("target_path").get("hex").text(), hex(&b));
    let doc_row = link(&docs, &readme, "a.ts");
    assert_eq!(doc_row.get("resolution").text(), "captured");
    assert_eq!(doc_row.get("target_path").get("hex").text(), hex(&a));

    let graph = json(&search.imports_page(&atlas, 1, ImportDirection::Dependencies,
        Some(&a), 0, 64, || false).unwrap());
    inventory_receipt(&graph, &basis);
    assert_eq!(graph.get("graph_reachable_files").number(), 2);
    let path = json(&search.imports_path(&atlas, 1, &a, &c, 0, 1, || false).unwrap());
    inventory_receipt(&path, &basis);
    assert!(path.get("path_found").flag());
    assert_eq!(path.get("path_hops").number(), 2);
    assert_eq!(path.get("next_offset").number(), 1);
    assert_eq!(&path.get("links").array()[0], link(&import_page, &a, "./b"));
    let last = json(&search.imports_path(&atlas, 1, &a, &c, 1, 1, || false).unwrap());
    inventory_receipt(&last, &basis);
    assert_eq!(&last.get("links").array()[0], link(&import_page, &b, "./c"));
    assert_eq!(last.get("next_offset"), &Json::Null);
    let incoming = json(&search.relationships_page(&atlas, 1, DocDirection::Incoming,
        Some(&a), 0, 64, || false).unwrap());
    inventory_receipt(&incoming, &basis);
    assert_eq!(incoming.get("matching_links").number(), 1);

    let (mut evidence, receipt) = search.open_import_reader(&atlas, next_owner(), 1,
        path.get("links").array()[0].get("link_id").number(), ImportSide::Evidence, || false).unwrap();
    retained_reader(&json(&receipt), &basis, &a, ENTRY);
    let (mut target, receipt) = search.open_import_reader(&atlas, next_owner(), 1,
        last.get("links").array()[0].get("link_id").number(), ImportSide::Target, || false).unwrap();
    retained_reader(&json(&receipt), &basis, &c, LEAF);
    let (mut doc_evidence, receipt) = search.open_relationship_reader(&atlas, next_owner(), 1,
        doc_row.get("link_id").number(), DocSide::Evidence, || false).unwrap();
    retained_reader(&json(&receipt), &basis, &readme, README);
    let (mut doc_target, receipt) = search.open_relationship_reader(&atlas, next_owner(), 1,
        doc_row.get("link_id").number(), DocSide::Target, || false).unwrap();
    retained_reader(&json(&receipt), &basis, &a, ENTRY);
    search.clear_index(&atlas, 2, || false).unwrap();
    drop(search);
    drop(atlas);
    for (reader, original) in [(&mut evidence, ENTRY), (&mut target, LEAF),
        (&mut doc_evidence, README), (&mut doc_target, ENTRY)] {
        let copied = json(&reader.copy_range(0, original.len() as u64, || false).unwrap());
        assert_eq!(copied.get("original_hex").text(), hex(original));
    }
}

#[test]
fn exact_members_beyond_root_and_parent_caps_never_borrow_sibling_targets() {
    let project = Project::new();
    let sources: Vec<_> = (0..8).map(|n| format!("crowded/source-{n}.ts")).collect();
    let documents: Vec<_> = (0..8).map(|n| format!("crowded/guide-{n}.md")).collect();
    for (n, source) in sources.iter().enumerate() {
        project.write(source.as_bytes(), format!("import './source-{n}';\nimport './outside';\n").as_bytes());
    }
    let guide = b"# Overview\n\n[self](#overview)\n\n[outside](outside.ts)\n";
    for document in &documents { project.write(document.as_bytes(), guide); }
    project.write(b"crowded/outside.ts", LEAF);
    let global = project.open(PathKind::Workspace, b"", 1, Policy::RepositoryRules);
    let parent = project.open(PathKind::Directory, b"crowded", 1, Policy::RepositoryRules);
    assert!(!global.atlas().discovery_complete());
    assert!(!parent.atlas().discovery_complete());
    let (number, selected) = sources.iter().enumerate().find(|(_, path)|
        !has_file(&global, path.as_bytes()) && !has_file(&parent, path.as_bytes())).unwrap();
    let atlas = project.open(PathKind::File, selected.as_bytes(), 1, Policy::RepositoryRules);
    let (mut search, basis) = capture(&atlas, PathKind::File, selected.as_bytes(), 1);
    assert_eq!(basis.get("catalogued_files").number(), 1);
    assert_eq!(basis.get("discovery_file").get("hex").text(), hex(selected.as_bytes()));
    assert!(basis.get("capture_complete").flag());
    let page = imports(&mut search, &atlas, &basis);
    assert!(page.get("relationships_complete").flag());
    let self_link = link(&page, selected.as_bytes(), &format!("./source-{number}"));
    assert_eq!(self_link.get("resolution").text(), "captured");
    assert_eq!(self_link.get("source_file_id"), self_link.get("target_file_id"));
    let outside = link(&page, selected.as_bytes(), "./outside");
    assert_eq!(outside.get("resolution").text(), "missing");
    assert_eq!(outside.get("target_file_id"), &Json::Null);
    assert_eq!(search.open_import_reader(&atlas, next_owner(), 1,
        outside.get("link_id").number(), ImportSide::Target, || false).err(),
        Some(Error::ImportTargetUnavailable));
    assert_eq!(search.imports_path(&atlas, 1, selected.as_bytes(), b"crowded/outside.ts", 0, 64,
        || false).err(), Some(Error::MissingImportPath));
    let self_path = json(&search.imports_path(&atlas, 1, selected.as_bytes(), selected.as_bytes(),
        0, 64, || false).unwrap());
    inventory_receipt(&self_path, &basis);
    assert!(self_path.get("path_found").flag());
    assert_eq!(self_path.get("path_hops").number(), 0);
    let original = format!("import './source-{number}';\nimport './outside';\n");
    project.write(selected.as_bytes(), b"current replacement\n");
    let (reader, receipt) = search.open_import_reader(&atlas, next_owner(), 1,
        self_link.get("link_id").number(), ImportSide::Target, || false).unwrap();
    retained_reader(&json(&receipt), &basis, selected.as_bytes(), original.as_bytes());
    assert_eq!(reader.capture().bytes(), original.as_bytes());

    let selected = documents.iter().find(|path|
        !has_file(&global, path.as_bytes()) && !has_file(&parent, path.as_bytes())).unwrap();
    let atlas = project.open(PathKind::File, selected.as_bytes(), 1, Policy::RepositoryRules);
    let (mut search, basis) = capture(&atlas, PathKind::File, selected.as_bytes(), 1);
    let page = documentation(&mut search, &atlas, &basis);
    assert!(page.get("relationships_complete").flag());
    let self_link = link(&page, selected.as_bytes(), "#overview");
    assert_eq!(self_link.get("resolution").text(), "captured");
    assert_eq!(link(&page, selected.as_bytes(), "outside.ts").get("resolution").text(), "missing");
    let (reader, receipt) = search.open_relationship_reader(&atlas, next_owner(), 1,
        self_link.get("link_id").number(), DocSide::Target, || false).unwrap();
    retained_reader(&json(&receipt), &basis, selected.as_bytes(), guide);
    assert_eq!(reader.capture().bytes(), guide);
    assert!(search.open_relationship_reader(&atlas, next_owner(), 1,
        link(&page, selected.as_bytes(), "outside.ts").get("link_id").number(),
        DocSide::Target, || false).is_err());
}

#[test]
fn scoped_inventories_preserve_ancestor_rules_and_the_include_excluded_choice() {
    let project = Project::new();
    project.write(b".gitignore", b"ignored/\n");
    project.chain(b"ignored/selected");
    let blocked = project.open(PathKind::Directory, b"ignored/selected", 8, Policy::RepositoryRules);
    let (mut search, basis) = capture(&blocked, PathKind::Directory, b"ignored/selected", 8);
    assert_eq!(basis.get("catalogued_files").number(), 0);
    assert!(!basis.get("discovery_complete").flag());
    assert!(basis.get("rule_files_enabled").flag());
    for page in [imports(&mut search, &blocked, &basis), documentation(&mut search, &blocked, &basis)] {
        assert!(!page.get("relationships_complete").flag());
        assert_eq!(page.get("retained_links").number(), 0);
    }
    let included = project.open(PathKind::Directory, b"ignored/selected", 8, Policy::IncludeExcluded);
    let (mut search, basis) = capture(&included, PathKind::Directory, b"ignored/selected", 8);
    assert_eq!(basis.get("catalogued_files").number(), 4);
    assert_eq!(basis.get("discovery_policy").text(), Policy::IncludeExcluded.name());
    assert!(!basis.get("rule_files_enabled").flag());
    assert_eq!(basis.get("rule_policy"), &Json::Null);
    assert!(imports(&mut search, &included, &basis).get("relationships_complete").flag());
    assert!(documentation(&mut search, &included, &basis).get("relationships_complete").flag());
    let route = json(&search.imports_path(&included, 1,
        b"ignored/selected/a.ts", b"ignored/selected/c.ts", 0, 64, || false).unwrap());
    inventory_receipt(&route, &basis);
    assert!(route.get("path_found").flag());

    // A directory's own rules still narrow its independent catalog. Explicit
    // IncludeExcluded changes the catalog, without opening an outside target.
    project.chain(b"visible");
    project.write(b"visible/.gitignore", b"b.ts\n");
    project.write(b"visible/README.md", b"[middle](b.ts)\n");
    for (policy, resolution) in [(Policy::RepositoryRules, "missing"), (Policy::IncludeExcluded, "captured")] {
        let atlas = project.open(PathKind::Directory, b"visible", 8, policy);
        let (mut search, basis) = capture(&atlas, PathKind::Directory, b"visible", 8);
        assert_eq!(basis.get("discovery_policy").text(), atlas.atlas().catalog().policy_name());
        let page = imports(&mut search, &atlas, &basis);
        let docs = documentation(&mut search, &atlas, &basis);
        assert!(page.get("relationships_complete").flag());
        assert!(docs.get("relationships_complete").flag());
        assert_eq!(link(&page, b"visible/a.ts", "./b").get("resolution").text(), resolution);
        assert_eq!(link(&docs, b"visible/README.md", "b.ts").get("resolution").text(), resolution);
    }
}

#[test]
fn raw_scopes_keep_import_paths_exact_and_report_unsupported_document_paths() {
    let project = Project::new();
    let directory = b"raw-\xff";
    project.chain(directory);
    let atlas = project.open(PathKind::Directory, directory, 8, Policy::IncludeExcluded);
    let (mut search, basis) = capture(&atlas, PathKind::Directory, directory, 8);
    assert_eq!(basis.get("capture_scope_path"), &Json::Null);
    let page = imports(&mut search, &atlas, &basis);
    let docs = documentation(&mut search, &atlas, &basis);
    let a = child(directory, b"a.ts");
    let c = child(directory, b"c.ts");
    // The existing documentation resolver requires a UTF-8 source path. Its
    // limitation must stay explicit rather than relabeling a lossy filename.
    assert_eq!(docs.get("unsupported_markdown_files").number(), 1);
    assert!(!docs.get("relationships_complete").flag());
    assert!(docs.get("links").array().is_empty());
    let path = json(&search.imports_path(&atlas, 1, &a, &c, 0, 64, || false).unwrap());
    inventory_receipt(&path, &basis);
    assert!(path.get("path_found").flag());
    assert_eq!(path.get("path_hops").number(), 2);
    let selected = link(&page, &child(directory, b"b.ts"), "./c");
    let (reader, receipt) = search.open_import_reader(&atlas, next_owner(), 1,
        selected.get("link_id").number(), ImportSide::Target, || false).unwrap();
    retained_reader(&json(&receipt), &basis, &c, LEAF);
    assert_eq!(reader.capture().bytes(), LEAF);

    let exact = child(directory, b"guide\xfe.md");
    let bytes = b"# Overview\n\n[self](#overview)\n";
    project.write(&exact, bytes);
    let atlas = project.open(PathKind::File, &exact, 1, Policy::IncludeExcluded);
    let (mut search, basis) = capture(&atlas, PathKind::File, &exact, 1);
    assert_eq!(basis.get("capture_scope_path"), &Json::Null);
    let docs = documentation(&mut search, &atlas, &basis);
    assert_eq!(basis.get("discovery_file").get("hex").text(), hex(&exact));
    assert_eq!(docs.get("captured_markdown_files").number(), 1);
    assert_eq!(docs.get("unsupported_markdown_files").number(), 1);
    assert!(!docs.get("relationships_complete").flag());
    assert!(docs.get("links").array().is_empty());
    assert_eq!(search.open_relationship_reader(&atlas, next_owner(), 1,
        1, DocSide::Target, || false).err(), Some(Error::MissingRelationship));
}

#[test]
fn scoped_capture_limits_stay_partial_without_borrowing_uncaptured_neighbors() {
    let project = Project::new();
    project.chain(b"selected");
    let atlas = project.open(PathKind::Directory, b"selected", 8, Policy::RepositoryRules);
    let (mut search, basis) = capture(&atlas, PathKind::Directory, b"selected", 1);
    assert_eq!(basis.get("captured_files").number(), 1);
    assert_eq!(basis.get("pending_files").number(), 3);
    assert!(!basis.get("capture_complete").flag());
    // Capture order is the sorted catalog order, so README is the one admitted
    // source. Discovery is complete; only the separately bounded capture is not.
    assert!(basis.get("discovery_complete").flag());
    let page = imports(&mut search, &atlas, &basis);
    assert_eq!(page.get("captured_source_files").number(), 0);
    assert_eq!(page.get("uncaptured_source_files").number(), 3);
    assert!(!page.get("relationships_complete").flag());
    let docs = documentation(&mut search, &atlas, &basis);
    assert_eq!(docs.get("captured_markdown_files").number(), 1);
    let selected = link(&docs, b"selected/README.md", "a.ts");
    assert_eq!(selected.get("resolution").text(), "uncaptured");
    assert!(search.open_relationship_reader(&atlas, next_owner(), 1,
        selected.get("link_id").number(), DocSide::Target, || false).is_err());
    let (reader, receipt) = search.open_relationship_reader(&atlas, next_owner(), 1,
        selected.get("link_id").number(), DocSide::Evidence, || false).unwrap();
    retained_reader(&json(&receipt), &basis, b"selected/README.md", README);
    assert_eq!(reader.capture().bytes(), README);
    let path = json(&search.imports_path(&atlas, 1, b"selected/a.ts", b"selected/c.ts",
        0, 64, || false).unwrap());
    inventory_receipt(&path, &basis);
    assert!(!path.get("path_found").flag());
    assert_eq!(path.get("path_hops"), &Json::Null);
    assert!(!path.get("relationships_complete").flag());
}
