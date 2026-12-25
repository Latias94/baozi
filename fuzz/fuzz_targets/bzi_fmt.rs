#![no_main]
#![forbid(unsafe_code)]

#[path = "../tests/bzi_support/format.rs"]
mod format;
#[path = "../tests/bzi_support/input.rs"]
mod input;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = format::run(data);
});
