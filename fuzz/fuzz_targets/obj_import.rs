#![no_main]

use baozi_fuzz::support::{assert_scene_reads, read_obj};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(report) = read_obj(data) {
        assert_scene_reads(&report.scene);
    }
});
