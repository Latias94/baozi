#![no_main]
#![forbid(unsafe_code)]

use baozi_fuzz::structured::model_roundtrip;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    model_roundtrip(data);
});
