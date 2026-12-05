#![forbid(unsafe_code)]
#![deny(missing_docs)]
//! Configure the native extension's platform-specific linking.

fn main() {
    if cfg!(feature = "extension-module") {
        pyo3_build_config::add_extension_module_link_args();
    }
}
