//! The C interface. Nothing unwinds into the caller.

use crate::{NewRun, Player};
use balatro_learn::Net;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::ffi::{CStr, CString, c_char, c_int};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::{null, null_mut};

/// Version of the JSON format.
pub const FORMAT: i32 = 1;

/// A player and its last answer.
pub struct Handle {
    player: Player,
    answer: CString,
}

thread_local! {
    static ERROR: RefCell<Option<CString>> = const { RefCell::new(None) };
}

fn text(message: impl Into<Vec<u8>>) -> CString {
    let mut bytes = message.into();
    bytes.retain(|byte| *byte != 0);
    CString::new(bytes).unwrap_or_default()
}

/// Runs `work`; a panic becomes an error.
fn guard<T>(work: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|panic| {
        let message = panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(|text| text.to_string()));
        // The value of a panic could itself panic when it is dropped.
        std::mem::forget(panic);
        Err(format!(
            "bug in the library: {}",
            message.unwrap_or_default()
        ))
    })
}

/// # Safety
/// `pointer` is null or a text that ends with 0.
unsafe fn read_text<'a>(pointer: *const c_char) -> Result<&'a str, String> {
    if pointer.is_null() {
        return Err(String::from("no text was given"));
    }
    let text = unsafe { CStr::from_ptr(pointer) };
    text.to_str()
        .map_err(|_| String::from("the text is not UTF-8"))
}

/// Answers with what `work` makes of the JSON text.
///
/// # Safety
/// `handle` comes from `balatro_load`; `input` is null or a text that ends with 0.
unsafe fn answer(
    handle: *mut Handle,
    input: *const c_char,
    work: impl FnOnce(&mut Player, &Value) -> Result<Value, String>,
) -> *const c_char {
    let Some(handle) = (unsafe { handle.as_mut() }) else {
        return c"{\"error\": \"no player was given\"}".as_ptr();
    };
    let player = &mut handle.player;
    let result = guard(|| {
        let input = unsafe { read_text(input) }?;
        let json = serde_json::from_str(input).map_err(|error| format!("no JSON: {error}"))?;
        work(player, &json)
    });
    let value = result.unwrap_or_else(|error| json!({ "error": error }));
    handle.answer = text(value.to_string());
    handle.answer.as_ptr()
}

#[unsafe(no_mangle)]
pub extern "C" fn balatro_format() -> c_int {
    FORMAT
}

/// Loads a network; null or an empty text for the engine alone. Null when it cannot be read.
///
/// # Safety
/// `network` is null or a text that ends with 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn balatro_load(network: *const c_char) -> *mut Handle {
    let result = guard(|| {
        let mut net = None;
        if !network.is_null() {
            let path = unsafe { read_text(network) }?;
            if !path.is_empty() {
                net = Some(Net::load(path).map_err(|error| format!("{path}: {error}"))?);
            }
        }
        Ok(Box::new(Handle {
            player: Player::new(net),
            answer: CString::default(),
        }))
    });
    match result {
        Ok(handle) => Box::into_raw(handle),
        Err(error) => {
            // Without the storage of a thread that ends there is nobody to tell.
            let _ = ERROR.try_with(|last| last.replace(Some(text(error))));
            null_mut()
        }
    }
}

/// Why the last `balatro_load` on this thread failed, null when none did.
#[unsafe(no_mangle)]
pub extern "C" fn balatro_error() -> *const c_char {
    let pointer = |last: &RefCell<Option<CString>>| last.borrow().as_ref().map(|e| e.as_ptr());
    ERROR.try_with(pointer).ok().flatten().unwrap_or(null())
}

/// # Safety
/// `player` comes from `balatro_load`; `options` is null or a text that ends with 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn balatro_new_run(
    player: *mut Handle,
    options: *const c_char,
) -> *const c_char {
    let begin = |player: &mut Player, options: &Value| {
        player.new_run(NewRun::read(options)?);
        Ok(json!({ "ok": true }))
    };
    unsafe { answer(player, options, begin) }
}

/// # Safety
/// `player` comes from `balatro_load`; `state` is null or a text that ends with 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn balatro_decide(
    player: *mut Handle,
    state: *const c_char,
) -> *const c_char {
    unsafe { answer(player, state, |player, state| player.decide(state)) }
}

/// # Safety
/// `player` is null or comes from `balatro_load` and is not used again.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn balatro_free(player: *mut Handle) {
    if !player.is_null() {
        let player = unsafe { Box::from_raw(player) };
        let _ = guard(|| {
            drop(player);
            Ok(())
        });
    }
}
