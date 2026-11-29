#![no_main]
#![forbid(unsafe_code)]

use baozi_fuzz::support::{check_modes, package_xml, read_3mf};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if data.starts_with(b"PK") {
        check_modes(data, read_3mf);
    } else if data.len() <= 8_192 {
        check_modes(&package_xml(data), read_3mf);
    }
});
