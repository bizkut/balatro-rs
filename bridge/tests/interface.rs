//! The C interface as LuaJIT uses it.

mod common;

use balatro::ffi::*;
use balatro_exact::{Options, Run};
use serde_json::Value;
use std::ffi::{CStr, CString, c_char};
use std::ptr::null;

fn read(answer: *const c_char) -> Value {
    let text = unsafe { CStr::from_ptr(answer) };
    serde_json::from_slice(text.to_bytes()).expect("JSON")
}

#[test]
fn answers_from_another_thread() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../learn/tests/data/net.bin");
    for path in ["", path] {
        let path = CString::new(path).expect("a path");
        let player = unsafe { balatro_load(path.as_ptr()) };
        assert!(!player.is_null());
        let address = player as usize;
        let played = std::thread::spawn(move || {
            let player = address as *mut Handle;
            let ask = |state: &str| {
                let state = CString::new(state).expect("a text");
                read(unsafe { balatro_decide(player, state.as_ptr()) })
            };
            let options =
                c"{\"player_seed\": 7, \"locks\": {\"jokers\": [\"j_blueprint\"], \"tags\": {}}}";
            assert_eq!(
                read(unsafe { balatro_new_run(player, options.as_ptr()) })["ok"],
                true
            );
            let bad = c"{\"locks\": {\"jokers\": [\"j_nothing\"]}}";
            let error = read(unsafe { balatro_new_run(player, bad.as_ptr()) });
            assert!(
                error["error"]
                    .as_str()
                    .expect("an error")
                    .contains("locks.jokers[1]")
            );
            assert!(ask("{").get("error").is_some());
            assert_eq!(
                ask("{}")["error"],
                "format is missing (a whole number of this kind)"
            );
            assert!(
                read(unsafe { balatro_decide(player, null()) })
                    .get("error")
                    .is_some()
            );
            let state = common::export(&Run::new("FFI", &Options::default()));
            ask(&state.to_string())["action"]["act"].clone()
        });
        assert!(played.join().expect("no panic").is_string());
        unsafe { balatro_free(player) };
    }
}

#[test]
fn tells_why_a_network_cannot_be_read() {
    for path in [
        "/nowhere",
        concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"),
    ] {
        let text = CString::new(path).expect("a path");
        assert!(unsafe { balatro_load(text.as_ptr()) }.is_null());
        let error = unsafe { CStr::from_ptr(balatro_error()) }.to_string_lossy();
        assert!(error.contains(path), "{error}");
    }
    assert!(
        read(unsafe { balatro_decide(std::ptr::null_mut(), null()) })
            .get("error")
            .is_some()
    );
}
