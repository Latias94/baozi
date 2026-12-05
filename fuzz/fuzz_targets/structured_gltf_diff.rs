#![no_main]
#![forbid(unsafe_code)]

use baozi_fuzz::structured::gltf_diff;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    gltf_diff(data);
});
