#![no_main]
#![forbid(unsafe_code)]

use baozi_fuzz::support::fuzz_model_recipe_compile;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    fuzz_model_recipe_compile(data);
});
