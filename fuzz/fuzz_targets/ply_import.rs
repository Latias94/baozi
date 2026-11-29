#![no_main]
#![forbid(unsafe_code)]

use baozi_fuzz::support::{check_modes, read_ply};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    check_modes(data, read_ply);
});
