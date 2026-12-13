//! Production routes, not a native responsiveness or cache durability claim.
use super::*;
use crate::source_cache_ffi as cache_api;
use std::{ffi::{CStr, CString}, fs, path::PathBuf, sync::atomic::{AtomicUsize, Ordering},
    time::{SystemTime, UNIX_EPOCH}};

struct Stop { polls: AtomicUsize, at: usize }
unsafe extern "C" fn poll(context: *mut c_void) -> i32 {
    let state = unsafe { &*context.cast::<Stop>() };
    i32::from(state.polls.fetch_add(1, Ordering::Relaxed) + 1 >= state.at)
}
fn context(state: &Stop) -> *mut c_void { std::ptr::from_ref(state).cast_mut().cast() }
fn fixture() -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let root = std::env::temp_dir().join(format!("fcb-project-ffi-{}-{}-{}", std::process::id(),
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos(), NEXT.fetch_add(1, Ordering::Relaxed)));
    fs::create_dir(&root).unwrap();
    fs::write(root.join("a.rs"), "\u{feff}fn main() { /* 😀 */ }\r\n").unwrap(); root
}
fn text(pointer: *mut c_char) -> Option<String> {
    if pointer.is_null() { return None; }
    let text = unsafe { CStr::from_ptr(pointer) }.to_str().unwrap().to_owned();
    unsafe { crate::fcb_free_string(pointer) }; Some(text)
}
fn native(path: &Path) -> CString { CString::new(path.to_str().unwrap()).unwrap() }

#[test]
fn project_previews_and_plain_text_share_the_scoped_open_even_on_a_warm_hit() {
    use std::os::unix::fs::symlink;
    let root = fixture();
    let member = Path::new("src/a.rs");
    let original = "\u{feff}fn main() { /* 😀 */ }\r\n";
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join(member), original).unwrap();
    let cache = native(&root.join("cache"));
    let handle = unsafe { cache_api::fcb_source_cache_open(cache.as_ptr()) };
    assert_ne!(handle, 0);
    let project = native(&root);
    let relative = native(member);
    let load = |id, key| text(unsafe {
        fcb_project_source_document_cancelable(id, project.as_ptr(), relative.as_ptr(), key,
            None, std::ptr::null_mut())
    });
    let plain = || text(unsafe {
        fcb_project_read_file_cancelable(project.as_ptr(), relative.as_ptr(), None, std::ptr::null_mut())
    });
    let expected = text(unsafe { crate::fcb_source_document(native(&root.join(member)).as_ptr()) }).unwrap();
    assert_eq!(plain().as_deref(), Some(original));
    assert_eq!(load(0, std::ptr::null_mut()).as_ref(), Some(&expected));
    let mut key = [0xa5; 32];
    assert_eq!(load(handle, key.as_mut_ptr()).as_ref(), Some(&expected));
    assert_ne!(key, [0xa5; 32]);
    let mut warm = [0; 32];
    assert_eq!(load(handle, warm.as_mut_ptr()).as_ref(), Some(&expected));
    assert_eq!(key, warm);
    assert!(load(handle, std::ptr::null_mut()).is_none());

    // Identical source outside the root must not pass by content identity.
    let other = fixture();
    fs::rename(root.join("src"), root.join("moved")).unwrap();
    symlink(&other, root.join("src")).unwrap();
    assert!(plain().is_none());
    assert!(load(0, std::ptr::null_mut()).is_none());
    let mut sentinel = [0xa5; 32];
    assert!(load(handle, sentinel.as_mut_ptr()).is_none());
    assert_eq!(sentinel, [0xa5; 32]);
    assert!(cache_api::fcb_source_cache_close(handle));
}

#[test]
fn project_source_rejects_nonmembers_and_stops_before_handoff() {
    let project = native(&fixture());
    let handle = unsafe { cache_api::fcb_source_cache_open(native(&fixture().join("cache")).as_ptr()) };
    assert_ne!(handle, 0);
    let mut key = [0xa5; 32];
    for invalid in ["", ".", "./a.rs", "../a.rs", "/a.rs", "src//a.rs", "a.rs/"] {
        let name = CString::new(invalid).unwrap();
        unsafe {
            assert!(fcb_project_read_file_cancelable(project.as_ptr(), name.as_ptr(),
                None, std::ptr::null_mut()).is_null());
            assert!(fcb_project_source_document_cancelable(handle, project.as_ptr(), name.as_ptr(),
                key.as_mut_ptr(), None, std::ptr::null_mut()).is_null());
        }
    }
    assert_eq!(key, [0xa5; 32]);
    for id in [0, handle] {
        let invoke = |stop: &Stop, out| text(unsafe {
            fcb_project_source_document_cancelable(id, project.as_ptr(), c"a.rs".as_ptr(),
                out, Some(poll), context(stop))
        });
        // Warm first so both the probe and final-poll test exercise a cache hit.
        let probe = Stop { polls: AtomicUsize::new(0), at: usize::MAX };
        assert!(invoke(&probe, key.as_mut_ptr()).is_some());
        probe.polls.store(0, Ordering::Relaxed);
        assert!(invoke(&probe, key.as_mut_ptr()).is_some());
        for at in [1, probe.polls.load(Ordering::Relaxed)] {
            key = [0xa5; 32];
            assert!(invoke(&Stop { polls: AtomicUsize::new(0), at }, key.as_mut_ptr()).is_none());
            assert_eq!(key, [0xa5; 32]);
        }
    }
    assert!(cache_api::fcb_source_cache_close(handle));
}

#[test]
fn discovery_uses_the_same_geometry_and_never_enables_source_profiles() {
    let root = fixture(); let path = native(&root);
    let stop = Stop { polls: AtomicUsize::new(0), at: usize::MAX };
    let result = text(unsafe { fcb_atlas_layout_cancelable(path.as_ptr(), Some(poll), context(&stop)) }).unwrap();
    assert_eq!(result, text(unsafe { crate::fcb_atlas_layout(path.as_ptr()) }).unwrap());
    assert!(result.contains("\"profile_state\":\"disabled\""));
    assert!(stop.polls.load(Ordering::Relaxed) > 1);
}
#[test]
fn source_document_preserves_exact_source_and_upstream_runs() {
    let root = fixture(); let path = native(&root.join("a.rs"));
    let stop = Stop { polls: AtomicUsize::new(0), at: usize::MAX };
    let result = text(unsafe { fcb_source_document_cancelable(path.as_ptr(), Some(poll), context(&stop)) }).unwrap();
    assert_eq!(result, text(unsafe { crate::fcb_source_document(path.as_ptr()) }).unwrap());
    assert!(result.contains("😀")); assert!(stop.polls.load(Ordering::Relaxed) > 1);
}
#[test]
fn pre_canceled_calls_do_not_open_missing_inputs_or_change_output_keys() {
    let missing = native(&fixture().join("missing"));
    let stop = Stop { polls: AtomicUsize::new(0), at: 1 }; let mut key = [0xa5; 32];
    unsafe {
        assert!(fcb_atlas_layout_cancelable(missing.as_ptr(), Some(poll), context(&stop)).is_null());
        assert!(fcb_source_document_cancelable(missing.as_ptr(), Some(poll), context(&stop)).is_null());
        assert!(fcb_source_document_cached_cancelable(0, missing.as_ptr(), key.as_mut_ptr(), Some(poll), context(&stop)).is_null());
    }
    assert_eq!(key, [0xa5; 32]);
}
#[test]
fn discovery_and_source_cancel_at_final_handoff_as_well_as_engine_work() {
    let root = fixture(); let root_name = native(&root); let file = native(&root.join("a.rs"));
    for catalog in [false, true] {
        let invoke = |stop: &Stop| unsafe {
            if catalog { fcb_atlas_layout_cancelable(root_name.as_ptr(), Some(poll), context(stop)) }
            else { fcb_source_document_cancelable(file.as_ptr(), Some(poll), context(stop)) }
        };
        let probe = Stop { polls: AtomicUsize::new(0), at: usize::MAX };
        assert!(text(invoke(&probe)).is_some()); let total = probe.polls.load(Ordering::Relaxed);
        for at in [1, 2, total] {
            assert!(text(invoke(&Stop { polls: AtomicUsize::new(0), at })).is_none());
        }
    }
}
#[test]
fn cached_callback_preserves_source_key_and_canceled_handoff_leaves_sentinel() {
    let root = fixture(); let directory = native(&root.join("cache")); let file = native(&root.join("a.rs"));
    let handle = unsafe { cache_api::fcb_source_cache_open(directory.as_ptr()) };
    assert_ne!(handle, 0);
    let mut key = [0; 32]; let mut old_key = [0; 32];
    let first = text(unsafe { cache_api::fcb_source_document_cached(handle, file.as_ptr(), old_key.as_mut_ptr()) }).unwrap();
    let probe = Stop { polls: AtomicUsize::new(0), at: usize::MAX };
    let second = text(unsafe { fcb_source_document_cached_cancelable(handle, file.as_ptr(), key.as_mut_ptr(), Some(poll), context(&probe)) }).unwrap();
    assert_eq!(first, second); assert_eq!(key, old_key);
    let stop = Stop { polls: AtomicUsize::new(0), at: probe.polls.load(Ordering::Relaxed) };
    key = [0xa5; 32];
    assert!(unsafe { fcb_source_document_cached_cancelable(handle, file.as_ptr(), key.as_mut_ptr(), Some(poll), context(&stop)) }.is_null());
    assert_eq!(key, [0xa5; 32]);
    assert!(cache_api::fcb_source_cache_close(handle));
}
#[test]
fn invalid_inputs_are_not_successful_empty_documents() {
    let bad = CString::new(vec![0xff]).unwrap(); let mut key = [1; 32];
    unsafe {
        assert!(fcb_atlas_layout_cancelable(std::ptr::null(), None, std::ptr::null_mut()).is_null());
        assert!(fcb_source_document_cancelable(bad.as_ptr(), None, std::ptr::null_mut()).is_null());
        assert!(fcb_source_document_cached_cancelable(u64::MAX, bad.as_ptr(), key.as_mut_ptr(), None, std::ptr::null_mut()).is_null());
    }
    assert_eq!(key, [1; 32]);
}
#[test]
fn two_native_workers_do_not_share_cancellation_state() {
    let root = fixture(); let file = root.join("a.rs");
    std::thread::scope(|scope| {
        let canceled = scope.spawn(|| {
            let path = native(&file); let stop = Stop { polls: AtomicUsize::new(0), at: 1 };
            text(unsafe { fcb_source_document_cancelable(path.as_ptr(), Some(poll), context(&stop)) })
        });
        let normal = scope.spawn(|| {
            let path = native(&file);
            text(unsafe { fcb_source_document_cancelable(path.as_ptr(), None, std::ptr::null_mut()) })
        });
        assert!(canceled.join().unwrap().is_none()); assert!(normal.join().unwrap().is_some());
    });
}


#[test]
fn catalog_policy_is_explicit_and_the_legacy_entrypoint_stays_rule_aware() {
    let root = fixture(); let path = native(&root);
    fs::write(root.join(".gitignore"), b"hidden.rs\n").unwrap();
    fs::write(root.join("hidden.rs"), b"SOURCE_PAYLOAD_NEVER_READ").unwrap();
    fs::create_dir(root.join("target")).unwrap();
    fs::write(root.join("target/generated.rs"), b"SOURCE_PAYLOAD_NEVER_READ").unwrap();
    let legacy = text(unsafe {
        fcb_project_catalog_cancelable(path.as_ptr(), 32, None, std::ptr::null_mut())
    }).unwrap();
    let rules = text(unsafe {
        fcb_project_catalog_with_policy_cancelable(path.as_ptr(), 32, 0, None, std::ptr::null_mut())
    }).unwrap();
    assert_eq!(legacy, rules);
    assert!(!rules.contains("\"display\":\"hidden.rs\""));
    assert!(!rules.contains("\"display\":\"target/generated.rs\""));
    let included = text(unsafe {
        fcb_project_catalog_with_policy_cancelable(path.as_ptr(), 32, 1, None, std::ptr::null_mut())
    }).unwrap();
    assert!(included.contains("\"policy\":\"all-regular-files/no-rule-files-v1\""), "{included}");
    assert!(included.contains("\"rule_files_enabled\":false,\"rule_policy\":null"));
    assert!(included.contains("\"display\":\"hidden.rs\""));
    assert!(included.contains("\"display\":\"target/generated.rs\""));
    assert!(included.contains("\"source_payload_read\":false,\"payload_bytes_read\":\"0\",\"read_calls\":\"0\""));
    assert!(!included.contains("SOURCE_PAYLOAD_NEVER_READ"));
}

#[test]
fn catalog_invalid_policy_refuses_before_polling_and_limits_remain_enforced() {
    let root = fixture(); let path = native(&root);
    let stop = Stop { polls: AtomicUsize::new(0), at: usize::MAX };
    for policy in [2, u64::MAX] {
        assert!(unsafe {
            fcb_project_catalog_with_policy_cancelable(std::ptr::null(), 32, policy,
                Some(poll), context(&stop))
        }.is_null());
    }
    assert_eq!(stop.polls.load(Ordering::Relaxed), 0);
    for policy in [0, 1] {
        for limit in [0, 20_001, u64::MAX] {
            assert!(unsafe {
                fcb_project_catalog_with_policy_cancelable(path.as_ptr(), limit, policy,
                    None, std::ptr::null_mut())
            }.is_null());
        }
    }
}

#[test]
fn catalog_policies_cancel_during_preparation_and_at_final_handoff() {
    let root = fixture(); let path = native(&root);
    for policy in [0, 1] {
        let invoke = |stop: &Stop| unsafe {
            fcb_project_catalog_with_policy_cancelable(path.as_ptr(), 32, policy,
                Some(poll), context(stop))
        };
        let probe = Stop { polls: AtomicUsize::new(0), at: usize::MAX };
        assert!(text(invoke(&probe)).is_some());
        let total = probe.polls.load(Ordering::Relaxed);
        assert!(total > 2);
        for at in [1, 2, total] {
            assert!(text(invoke(&Stop { polls: AtomicUsize::new(0), at })).is_none());
        }
    }
}
