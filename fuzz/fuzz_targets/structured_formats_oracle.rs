#![no_main]
#![forbid(unsafe_code)]

use baozi_fuzz::structured::formats_oracle;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    formats_oracle(data);
});
