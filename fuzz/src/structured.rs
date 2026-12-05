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

    #[test]
    fn structured_format_seeds_run_the_oracles() {
        let seeds: [(&str, &[u8]); 5] = [
            (
                "OBJ",
                include_bytes!("../corpus/structured_formats_oracle/obj.bin"),
            ),
            (
                "PLY",
                include_bytes!("../corpus/structured_formats_oracle/ply.bin"),
            ),
            (
                "STL",
                include_bytes!("../corpus/structured_formats_oracle/stl.bin"),
            ),
            (
                "USDA",
                include_bytes!("../corpus/structured_formats_oracle/usda.bin"),
            ),
            (
                "3MF",
                include_bytes!("../corpus/structured_formats_oracle/threemf.bin"),
            ),
        ];
        for (format, bytes) in seeds {
            assert!(formats_oracle(bytes), "{format} seed did not decode");
        }
    }

    #[test]
    fn structured_model_seed_runs_the_oracle() {
        assert!(model_roundtrip(include_bytes!(
            "../corpus/structured_model_roundtrip/recipe.bin"
        )));
    }
}
