#![no_main]

use baozi_fuzz::export_roundtrip;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    export_roundtrip::run(data);
});
