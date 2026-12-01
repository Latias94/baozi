#![no_main]
#![forbid(unsafe_code)]

use baozi_fuzz::{motion_import::read_urdf, support::check_modes};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| check_modes(data, read_urdf));
