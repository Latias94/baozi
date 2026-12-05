//! Shared entry points for the structured fuzz targets and seed regressions.

use semantic_oracle::{
    generators::{
        Structured3mf, StructuredGltf, StructuredM2Recipe, StructuredObj, StructuredPly,
        StructuredStl, StructuredUsda,
    },
    run_case,
};

/// Runs the glTF oracle and returns whether the input decoded into a case.
pub fn gltf_diff(data: &[u8]) -> bool {
    run_case::<StructuredGltf>(data).is_ok()
}

/// Dispatches the first byte modulo five and passes the remaining bytes to its oracle.
pub fn formats_oracle(data: &[u8]) -> bool {
    let Some((&selector, bytes)) = data.split_first() else {
        return false;
    };
    match selector % 5 {
        0 => run_case::<StructuredObj>(bytes),
        1 => run_case::<StructuredPly>(bytes),
        2 => run_case::<StructuredStl>(bytes),
        3 => run_case::<StructuredUsda>(bytes),
        _ => run_case::<Structured3mf>(bytes),
    }
    .is_ok()
}

/// Runs the M2 recipe oracle and returns whether the input decoded into a case.
pub fn model_roundtrip(data: &[u8]) -> bool {
    run_case::<StructuredM2Recipe>(data).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structured_gltf_seed_runs_the_oracle() {
        assert!(gltf_diff(include_bytes!(
            "../corpus/structured_gltf_diff/gltf.bin"
        )));
    }

    fn assert_format_seed(bytes: &[u8], expected_selector: u8) {
        assert_eq!(bytes.first(), Some(&expected_selector));
        assert!(formats_oracle(bytes));
    }

    #[test]
    fn structured_obj_seed_uses_obj_selector() {
        assert_format_seed(
            include_bytes!("../corpus/structured_formats_oracle/obj.bin"),
            0,
        );
    }

    #[test]
    fn structured_ply_seed_uses_ply_selector() {
        assert_format_seed(
            include_bytes!("../corpus/structured_formats_oracle/ply.bin"),
            1,
        );
    }

    #[test]
    fn structured_stl_seed_uses_stl_selector() {
        assert_format_seed(
            include_bytes!("../corpus/structured_formats_oracle/stl.bin"),
            2,
        );
    }

    #[test]
    fn structured_usda_seed_uses_usda_selector() {
        assert_format_seed(
            include_bytes!("../corpus/structured_formats_oracle/usda.bin"),
            3,
        );
    }

    #[test]
    fn structured_3mf_seed_uses_3mf_selector() {
        assert_format_seed(
            include_bytes!("../corpus/structured_formats_oracle/threemf.bin"),
            4,
        );
    }

    #[test]
    fn structured_model_seed_runs_the_oracle() {
        assert!(model_roundtrip(include_bytes!(
            "../corpus/structured_model_roundtrip/recipe.bin"
        )));
    }
}
