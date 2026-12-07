#![forbid(unsafe_code)]
#![cfg(any(target_os = "macos", all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]

use fcb::ArenaOwnerId;
use fcb_app::host::reader::ReaderSession;
use std::{fs, os::unix::fs::symlink, time::{SystemTime, UNIX_EPOCH}};

#[test]
fn scoped_member_uses_native_names_and_refuses_replaced_directories() {
    let fixture = std::env::temp_dir().join(format!("fcb-scoped-reader-{}-{}", std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos()));
    let project = fixture.join("project");
    let nested = project.join("guides");
    let elsewhere = fixture.join("elsewhere");
    fs::create_dir_all(&nested).unwrap();
    fs::create_dir_all(&elsewhere).unwrap();
    let name = "café\\draft.md";
    let member = format!("guides/{name}");
    fs::write(nested.join(name), b"# Original\r\n").unwrap();
    fs::write(elsewhere.join(name), b"# Other").unwrap();
    let owner = ArenaOwnerId::new(7201).unwrap();
    let open = |path: &[u8]| ReaderSession::open_project_file(owner, &project, path, 4096, || false);
    fs::write(project.join("README.md"), b"top level").unwrap();
    let direct_child = open(b"README.md").unwrap();
    assert_eq!(direct_child.capture().bytes(), b"top level");
    let accepted = open(member.as_bytes()).unwrap();
    assert_eq!(accepted.capture().bytes(), b"# Original\r\n");
    assert!(open(b"guides/../guides/name").is_err());
    assert!(open(b"/guides/file").is_err());
    assert!(open(b"guides//name").is_err());
    // An alias above the selected root is part of the user's choice of root.
    // Both that path spelling and the normal one reach the same captured bytes.
    symlink(&fixture, fixture.join("parent-alias")).unwrap();
    let aliased_root = fixture.join("parent-alias/project");
    let aliased = ReaderSession::open_project_file(owner, &aliased_root, member.as_bytes(), 4096, || false).unwrap();
    assert_eq!(aliased.capture().bytes(), accepted.capture().bytes());

    fs::rename(&nested, project.join("original-guides")).unwrap();
    symlink(&elsewhere, &nested).unwrap();
    assert!(open(member.as_bytes()).is_err());
    symlink(elsewhere.join(name), project.join("alias")).unwrap();
    assert!(open(b"alias").is_err());
    assert_eq!(accepted.capture().bytes(), b"# Original\r\n");

    symlink(&project, fixture.join("root-alias")).unwrap();
    assert!(ReaderSession::open_project_file(owner, &fixture.join("root-alias"), b"README.md",
        4096, || false).is_err());
    assert!(ReaderSession::open_project_file(owner, &fixture.join("root-alias"),
        format!("original-guides/{name}").as_bytes(), 4096, || false).is_err());
    assert!(ReaderSession::open_project_file(owner, &project,
        format!("original-guides/{name}").as_bytes(), 2, || false).is_err());
    assert!(ReaderSession::open_project_file(owner, &project,
        format!("original-guides/{name}").as_bytes(), 4096, || true).is_err());
}
