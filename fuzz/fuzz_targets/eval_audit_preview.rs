#![no_main]
#![forbid(unsafe_code)]

use baozi_fuzz::support::fuzz_eval_audit_preview;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    fuzz_eval_audit_preview(data);
});
