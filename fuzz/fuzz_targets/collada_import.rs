#![no_main]

use baozi_fuzz::support::{check_modes, read_collada};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    check_modes(data, read_collada);
});
