#![forbid(unsafe_code)]
#![cfg(unix)]

//! Inherent target lookup through actual file, workspace and saved CLI routes.
mod support;
use std::{ffi::OsString, fs, io, sync::atomic::{AtomicU64, Ordering}};
use fcb_app::{run, EXIT_OK};
use support::{parse, Json};

fn invoke(args: &[OsString]) -> Json {
    let mut output = Vec::new(); let mut errors = Vec::new();
    let exit = run(args, &mut io::empty(), &mut output, &mut errors, || false);
    assert_eq!(exit, EXIT_OK, "{}", String::from_utf8_lossy(&errors));
    assert!(errors.is_empty());
    parse(&output).unwrap()
}
fn encoded(text: &str, encoding: u8) -> Vec<u8> {
    match encoding {
        0 => text.as_bytes().to_vec(),
        1 => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        2 => text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
        _ => unreachable!(),
    }
}

#[test]
fn generic_inherent_methods_remain_exact_through_live_and_offline_cli_searches() {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let text = "// 🦀\r\nmod api { struct Service<T>(T); impl<T> Service<T> where T: Clone { fn run(&self) {} } struct Other; impl Other { fn run(&self) {} } }\r\n";
    for encoding in 0..3 {
        let directory = std::env::temp_dir().join(format!("fcb-inherent-cli-{}-{}-{}",
            std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)));
        let root = directory.join("root"); fs::create_dir_all(&root).unwrap();
        let path = root.join("source.rs"); let archive = directory.join("source.fcbs");
        let mut bytes = match encoding { 0 => vec![0xef, 0xbb, 0xbf], 1 => vec![0xff, 0xfe], _ => vec![0xfe, 0xff] };
        bytes.extend_from_slice(&encoded(text, encoding)); fs::write(&path, &bytes).unwrap();
        invoke(&["snapshot".into(), "save".into(), root.clone().into_os_string(),
            "--output".into(), archive.clone().into_os_string(), "--json".into()]);
        let queries = [vec!["symbols".into(), path.clone().into_os_string()],
            vec!["symbols".into(), root.into_os_string(), "--workspace".into()],
            vec!["symbols".into(), archive.into_os_string(), "--snapshot".into()]];
        for (route, mut args) in queries.into_iter().enumerate() {
            if route == 2 { fs::write(&path, b"fn replaced() {}\n").unwrap(); }
            args.extend(["--name", "api::Service::run", "--json"].map(OsString::from));
            let reply = invoke(&args);
            assert!(reply.get("processing_complete").flag());
            assert!(!reply.get("compiler_resolved").flag());
            let rows = reply.get("candidates").array(); assert_eq!(rows.len(), 1);
            let row = &rows[0];
            assert_eq!(row.get("name").text(), "run");
            assert_eq!(row.get("kind").text(), "method");
            assert_eq!(row.get("qualified_name").text(), "api::Service::run");
            let range = row.get("name_range");
            assert_eq!(&bytes[range.get("start").number() as usize..range.get("end").number() as usize],
                encoded("run", encoding));
        }
    }
}
