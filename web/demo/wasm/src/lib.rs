#![forbid(unsafe_code)]
//! Pure-Rust WebAssembly bridge for the Baozi interactive browser workbench.

pub mod engine;

#[cfg(target_arch = "wasm32")]
mod wasm_api;

// Keep the JS boundary in f64 until validation, before any wasm32 integer coercion.
#[cfg(any(target_arch = "wasm32", test))]
fn meshlet_limit(name: &str, value: f64) -> Result<usize, String> {
    if !value.is_finite() || value < 0.0 || value.fract() != 0.0 || value > f64::from(u32::MAX) {
        return Err(format!(
            "{name} must be a nonnegative safe integer fitting in wasm32"
        ));
    }
    Ok(value as usize)
}

#[test]
fn meshlet_limits_reject_lossy_js_conversions() {
    for value in [
        -1.0,
        1.9,
        f64::NAN,
        f64::INFINITY,
        4294967296.0,
        9007199254740992.0,
    ] {
        assert!(
            meshlet_limit("max_vertices", value)
                .unwrap_err()
                .contains("max_vertices")
        );
    }
    for value in [0, 64, u32::MAX] {
        assert_eq!(
            meshlet_limit("max_triangles", f64::from(value)),
            Ok(value as usize)
        );
    }
}
