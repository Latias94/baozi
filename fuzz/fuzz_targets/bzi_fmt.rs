#![no_main]
#![forbid(unsafe_code)]

#[path = "../tests/bzi_support/format.rs"]
mod format;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = format::run(data);
});
