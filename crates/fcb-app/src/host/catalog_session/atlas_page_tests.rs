use super::*;
use std::{ffi::OsString, os::unix::ffi::OsStringExt, path::PathBuf,
    sync::atomic::{AtomicU64, Ordering}};

static NEXT: AtomicU64 = AtomicU64::new(1);

fn root(label: &str) -> PathBuf {
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
    let root = std::env::temp_dir().join(format!("fcb-catalog-atlas-{label}-{}-{stamp}-{}",
        std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&root).unwrap();
    root
}

fn owner(value: u64) -> ArenaOwnerId { ArenaOwnerId::new(value).unwrap() }

fn open(root: &Path, value: u64) -> CatalogSession {
    CatalogSession::open_with_policy(owner(value), root, CatalogDiscoveryPolicy::IncludeExcluded, || false).unwrap()
}

fn geometry_rows(text: &str) -> &str {
    &text[text.rfind(",\"files\":").unwrap()..]
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn coordinate(row: &str, key: &str) -> f64 {
    let after = row.split_once(&format!("\"{key}\":")).unwrap().1;
    let end = after.find([',', '}']).unwrap();
    after[..end].parse().unwrap()
}

#[test]
fn replay_maps_the_same_rows_without_walking_or_rereading_files() {
    let root = root("replay");
    for index in 0..600 { fs::write(root.join(format!("file-{index:03}.rs")), b"x").unwrap(); }
    let mut session = open(&root, 72501);
    let latest = session.latest_page;
    let observed = session.catalogued_files;
    let paths: Vec<_> = session.pages[0].files.iter().map(|file|
        (file.id.get(), file.path.as_bytes().to_vec(), file.observed_bytes)).collect();
    let first = session.atlas_page(1, || false).unwrap();
    let text = first.as_str();
    assert!(text.contains("\"schema\":\"fcb.project-catalog-session/1\""));
    assert!(text.contains("\"command\":\"atlas-page\""));
    assert!(text.contains("\"owner\":\"72501\""));
    assert!(text.contains("\"page_id\":\"1\",\"after_page\":\"0\""));
    assert!(text.contains("\"atlas_is_full_scope\":false"));
    assert!(text.contains("\"source_payload_read\":false,\"payload_bytes_read\":\"0\",\"read_calls\":\"0\""));
    assert_eq!(text.matches(",\"x\":").count(), paths.len());
    for (file, path, bytes) in &paths {
        assert!(text.contains(&format!("\"file_id\":\"{file}\"")));
        assert!(text.contains(&format!("\"hex\":\"{}\"", hex(path))));
        assert!(text.contains(&format!("\"observed_bytes\":\"{bytes}\"")));
    }
    for row in geometry_rows(text).split("{\"file_id\":").skip(1) {
        let (x, y, width, height) = (coordinate(row, "x"), coordinate(row, "y"),
            coordinate(row, "w"), coordinate(row, "h"));
        assert!([x, y, width, height].iter().all(|value| value.is_finite() && *value >= 0.0));
        assert!(x + width <= 4096.0 + 1e-8 && y + height <= 4096.0 + 1e-8);
    }
    assert_eq!((session.latest_page, session.catalogued_files), (latest, observed));
    let first_path = OsString::from_vec(paths[0].1.clone());
    fs::write(root.join(first_path), b"changed live source is not captured by atlas metadata").unwrap();
    let second = session.atlas_page(1, || false).unwrap();
    assert_eq!(geometry_rows(first.as_str()), geometry_rows(second.as_str()));
    drop(session.advance(1, || false).unwrap());
    let replay = session.atlas_page(1, || false).unwrap();
    assert_eq!(geometry_rows(first.as_str()), geometry_rows(replay.as_str()));
    assert_eq!(session.latest_page, 2);
}

#[test]
fn atlas_continues_beyond_the_initial_twenty_thousand_file_map() {
    let root = root("beyond-initial-map");
    let file_count = super::super::super::atlas_session::MAX_ATLAS_SESSION_FILES + 17;
    for index in 0..file_count { fs::write(root.join(format!("file-{index:05}.rs")), b"").unwrap(); }
    let mut session = open(&root, 72502);
    let mut mapped = 0usize;
    let mut reached_later_file = false;
    loop {
        let page = session.latest_page;
        let retained = session.pages.back().unwrap();
        let count = retained.files.len();
        let later = retained.files.iter().any(|file| file.id.get() > 20_000);
        let response = session.atlas_page(page, || false).unwrap();
        assert!(response.as_str().contains(&format!("\"atlas_files\":\"{count}\"")));
        assert!(response.as_str().contains("\"atlas_is_full_scope\":false"));
        assert_eq!(response.as_str().matches(",\"x\":").count(), count);
        mapped += count;
        reached_later_file |= later;
        assert!(session.pages.len() <= MAX_CATALOG_RETAINED_PAGES);
        assert!(session.pages.iter().map(|page| page.files.len()).sum::<usize>() <= MAX_CATALOG_RETAINED_FILES);
        assert!(session.pages.iter().map(|page| page.path_bytes).sum::<usize>() <= MAX_CATALOG_RETAINED_PATH_BYTES);
        if session.discovery.is_none() { break; }
        drop(session.advance(page, || false).unwrap());
    }
    assert!(reached_later_file);
    assert_eq!(mapped, file_count);
    assert_eq!(session.catalogued_files, file_count as u64);
    assert!(session.complete);
    let last_page = session.latest_page;
    let last = session.atlas_page(last_page, || false).unwrap();
    assert!(last.as_str().contains("\"discovery_complete\":true"));
    assert!(last.as_str().contains("\"atlas_is_full_scope\":false"));
    assert!(session.pages.back().unwrap().files.len() < file_count);
    assert!(matches!(session.atlas_page(1, || false), Err(CatalogSessionError::StalePage)));
}

#[test]
fn empty_and_directory_only_pages_are_valid_but_never_full_scope_atlases() {
    let empty = root("empty");
    let mut session = open(&empty, 72503);
    let response = session.atlas_page(1, || false).unwrap();
    assert!(response.as_str().contains("\"discovery_complete\":true"));
    assert!(response.as_str().contains("\"atlas_is_full_scope\":false,\"atlas_files\":\"0\""));
    assert!(response.as_str().contains("\"files\":[]"));

    let folders = root("directory-progress");
    for index in 0..300 { fs::create_dir(folders.join(format!("folder-{index:03}"))).unwrap(); }
    let mut session = open(&folders, 72504);
    assert!(session.pages[0].files.is_empty());
    assert!(session.discovery.is_some());
    let response = session.atlas_page(1, || false).unwrap();
    assert!(response.as_str().contains("\"more\":true"));
    assert!(response.as_str().contains("\"atlas_files\":\"0\""));
    assert!(response.as_str().contains("\"files\":[]"));
    assert_eq!(session.latest_page, 1);
}

#[test]
fn folder_policy_and_native_path_bytes_survive_atlas_projection() {
    let root = root("scope");
    fs::write(root.join(".gitignore"), b"ignored.rs\n").unwrap();
    fs::write(root.join("outside.rs"), b"outside source").unwrap();
    let directory = b"deep\\zone";
    let folder = root.join(OsString::from_vec(directory.to_vec()));
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join("ignored.rs"), b"excluded source").unwrap();
    let raw_name = b"native-\xff.rs";
    fs::write(folder.join(OsString::from_vec(raw_name.to_vec())), b"source bytes").unwrap();
    let mut session = CatalogSession::open_directory_with_policy(owner(72505), &root, directory,
        CatalogDiscoveryPolicy::RepositoryRules, || false).unwrap();
    let response = session.atlas_page(1, || false).unwrap();
    let text = response.as_str();
    assert!(text.contains("\"discovery_scope\":\"directory\""));
    assert!(text.contains("\"path_basis\":\"project-root\""));
    assert!(text.contains("\"policy\":\"repository-rules-v1\""));
    assert!(text.contains("\"rule_files_enabled\":true"));
    let mut raw = directory.to_vec(); raw.push(b'/'); raw.extend_from_slice(raw_name);
    assert!(text.contains(&format!("\"hex\":\"{}\"", hex(&raw))));
    assert!(!geometry_rows(text).contains("outside.rs"));
    assert!(!geometry_rows(text).contains("ignored.rs"));
    assert_eq!(text.matches(",\"x\":").count(), 1);
    assert!(text.contains("\"observed_bytes\":\"12\""));

    let mut included = CatalogSession::open_directory_with_policy(owner(72506), &root, directory,
        CatalogDiscoveryPolicy::IncludeExcluded, || false).unwrap();
    let response = included.atlas_page(1, || false).unwrap();
    assert!(response.as_str().contains("\"rule_files_enabled\":false"));
    let mut ignored = directory.to_vec(); ignored.extend_from_slice(b"/ignored.rs");
    assert!(response.as_str().contains(&format!("\"hex\":\"{}\"", hex(&ignored))));
    assert_eq!(response.as_str().matches(",\"x\":").count(), 2);
}

#[test]
fn cancellation_and_admission_failure_preserve_the_page_for_retry() {
    let root = root("retry");
    fs::write(root.join("retained.rs"), b"x").unwrap();
    let mut session = open(&root, 72507);
    let held = session.budget.try_reserve_managed(session.owner(), allocation(90_000).unwrap(),
        ByteLength::new(MANAGED_BYTES - STATE_BYTES - size_of::<CatalogSession>() as u64)).unwrap();
    assert!(matches!(session.atlas_page(1, || false), Err(CatalogSessionError::App(AppError::Admission))));
    assert_eq!((session.latest_page, session.catalogued_files), (1, 1));
    drop(held);
    assert!(matches!(session.atlas_page(1, || true), Err(CatalogSessionError::Canceled)));
    let mut polls = 0;
    let error = session.atlas_page(1, || { polls += 1; polls > 4 }).err().unwrap();
    assert!(error.is_canceled());
    assert_eq!((session.latest_page, session.catalogued_files), (1, 1));
    let recovered = session.atlas_page(1, || false).unwrap();
    assert!(recovered.as_str().contains("\"file_id\":\"1\""));
    assert!(recovered.as_str().contains("\"atlas_files\":\"1\""));
}

#[test]
fn replaced_root_refuses_old_atlas_metadata() {
    let parent = root("root-replacement");
    let original = parent.join("project");
    fs::create_dir(&original).unwrap();
    fs::write(original.join("retained.rs"), b"x").unwrap();
    let mut session = open(&original, 72508);
    fs::rename(&original, parent.join("previous-project")).unwrap();
    fs::create_dir(&original).unwrap();
    assert!(matches!(session.atlas_page(1, || false),
        Err(CatalogSessionError::App(AppError::SourceChanged))));
    assert_eq!((session.latest_page, session.catalogued_files), (1, 1));
}
