#![no_main]

use baozi_fuzz::support::{assert_scene_reads, read_gltf};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(report) = read_gltf(data) {
        assert_scene_reads(&report.scene);
    }
});
