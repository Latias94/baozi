//! The release train, feature profiles, and evenly distributed CI shards.

#![forbid(unsafe_code)]

use std::str::FromStr;

pub const LOCKSTEP_CRATES: &[&str] = &[
    "baozi-core",
    "baozi-eval-derive",
    "baozi-eval",
    "baozi-binary-derive",
    "baozi-import",
    "baozi-postprocess",
    "baozi-format-mesh",
    "baozi-format-gltf",
    "baozi-draco",
    "baozi-format-3mf",
    "baozi-format-fbx",
    "baozi-format-collada",
    "baozi-format-usd",
    "baozi-format-bvh",
    "baozi-format-robotics",
    "baozi-export",
    "baozi-export-gltf",
    "baozi-export-usd",
    "baozi-export-3mf",
    "baozi-image-codec",
    "baozi-model",
    "baozi-session",
    "baozi",
    "baozi-cli",
];

pub const FACADE_FEATURES: &[&str] = &[
    "format-stl",
    "format-obj",
    "format-ply",
    "format-gltf",
    "draco",
    "format-3mf",
    "format-fbx",
    "format-collada",
    "format-usd",
    "format-bvh",
    "format-urdf",
    "format-mjcf",
    "format-vrm",
    "archive",
    "fs",
    "postprocess",
    "fingerprint",
    "parallel",
    "export",
    "export-gltf",
    "export-stl",
    "export-obj",
    "export-ply",
    "export-3mf",
    "export-usd",
    "eval",
    "eval-derive",
    "binary-derive",
    "image-codec",
    "model",
    "model-csg",
    "tracing",
    "mint",
    "glam",
    "bytemuck",
    "serde",
    "format-usd,export",
    "format-fbx,parallel",
    "format-gltf,parallel",
    "format-usd,parallel",
    "image-codec,parallel",
    "session",
    "export-urdf",
    "export-mjcf",
];

pub const FUZZ_TARGETS: &[&str] = &[
    "stl_import",
    "obj_import",
    "gltf_import",
    "ply_import",
    "threemf_import",
    "fbx_import",
    "collada_import",
    "usd_import",
    "bvh_import",
    "urdf_import",
    "mjcf_import",
    "registry_detection",
    "edit_lifecycle",
    "export_roundtrip",
    "draco_decode",
    "image_codec_transcode",
    "model_recipe_compile",
    "eval_audit_preview",
    "structured_gltf_diff",
    "structured_formats_oracle",
    "structured_model_roundtrip",
    "bzi_check",
    "bzi_fmt",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Shard {
    index: usize,
    total: usize,
}

impl FromStr for Shard {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let parse = || {
            let (index, total) = value.split_once('/')?;
            let index = index.parse().ok()?;
            let total = total.parse().ok()?;
            (index >= 1 && index <= total).then_some(Self { index, total })
        };
        parse().ok_or_else(|| format!("invalid shard {value:?}, expected K/N with 1 <= K <= N"))
    }
}

impl Shard {
    pub fn is_first(self) -> bool {
        self.index == 1
    }
}

/// Keep the same shard assignment regardless of a subsequent feature filter.
pub fn select(
    values: &'static [&'static str],
    shard: Option<Shard>,
) -> impl Iterator<Item = &'static str> {
    values
        .iter()
        .copied()
        .enumerate()
        .filter(move |(index, _)| shard.is_none_or(|shard| index % shard.total == shard.index - 1))
        .map(|(_, value)| value)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn assert_four_shards(values: &'static [&'static str], count: usize, sizes: [usize; 4]) {
        let mut union = BTreeSet::new();
        for (index, expected) in sizes.into_iter().enumerate() {
            let shard = format!("{}/4", index + 1).parse().unwrap();
            let selected: Vec<_> = select(values, Some(shard)).collect();
            assert_eq!(selected.len(), expected);
            for value in selected {
                assert!(union.insert(value), "duplicate: {value}");
            }
        }
        assert_eq!(union.len(), count);
        assert_eq!(union, values.iter().copied().collect());
    }

    #[test]
    fn four_feature_shards_cover_all_44_profiles() {
        assert_four_shards(FACADE_FEATURES, 44, [11, 11, 11, 11]);
        let workflow = include_str!("../../../.github/workflows/validation-jobs.yml");
        let (_, isolated) = workflow.split_once("\n  isolated-features:\n").unwrap();
        let job: Vec<_> = isolated
            .lines()
            .take_while(|line| line.trim().is_empty() || line.starts_with("    "))
            .map(str::trim)
            .collect();
        assert!(job.contains(&r#"shard: ["1/4", "2/4", "3/4", "4/4"]"#));
        assert!(job.windows(2).any(|lines| lines
            == [
                "SHARD: ${{ matrix.shard }}",
                r#"run: cargo run --locked -p ci -- features --shard "$SHARD""#,
            ]));

        let facade = include_str!("../../../crates/baozi/Cargo.toml");
        let table = facade.split_once("[features]").unwrap().1;
        let singles: BTreeSet<_> = table
            .lines()
            .take_while(|line| !line.starts_with('['))
            .filter_map(|line| line.split_once(" = ").map(|(name, _)| name))
            .filter(|name| !matches!(*name, "default" | "all-formats"))
            .collect();
        assert_eq!(
            singles,
            FACADE_FEATURES
                .iter()
                .copied()
                .filter(|feature| !feature.contains(','))
                .collect()
        );
        for combination in [
            "format-usd,export",
            "format-fbx,parallel",
            "format-gltf,parallel",
            "format-usd,parallel",
            "image-codec,parallel",
        ] {
            assert!(FACADE_FEATURES.contains(&combination));
        }
    }

    #[test]
    fn four_fuzz_shards_cover_every_executable_in_the_fuzz_manifest() {
        assert_four_shards(FUZZ_TARGETS, 23, [6, 6, 6, 5]);
        let manifest = include_str!("../../../fuzz/Cargo.toml");
        let targets: Vec<_> = manifest
            .split("[[bin]]")
            .skip(1)
            .map(|bin| {
                bin.lines()
                    .find_map(|line| line.strip_prefix("name = \"")?.strip_suffix('"'))
                    .unwrap()
            })
            .collect();
        assert_eq!(targets, FUZZ_TARGETS);
    }

    #[test]
    fn scheduled_fuzz_targets_match_ci_matrix() {
        let workflow = include_str!("../../../.github/workflows/fuzz.yml");
        let (_, matrix) = workflow
            .split_once("      matrix:\n        target:\n")
            .unwrap();
        let (targets, _) = matrix.split_once("        include:\n").unwrap();
        let targets: Vec<_> = targets
            .lines()
            .map(|line| line.trim().strip_prefix("- ").unwrap())
            .collect();
        assert_eq!(targets, FUZZ_TARGETS);
    }

    #[test]
    fn every_fuzz_target_has_a_non_empty_corpus_directory() {
        let corpus_root =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/corpus");
        for target in FUZZ_TARGETS {
            let dir = corpus_root.join(target);
            assert!(
                dir.is_dir(),
                "missing fuzz corpus directory {}",
                dir.display()
            );
            assert!(
                std::fs::read_dir(&dir).unwrap().next().is_some(),
                "fuzz corpus directory {} is empty",
                dir.display()
            );
        }
    }

    #[test]
    fn package_train_matches_the_registry_script_in_order() {
        let source = include_str!("../../../scripts/check_registry_state.py");
        let (_, order) = source.split_once("PUBLISH_ORDER = (").unwrap();
        let names: Vec<_> = order
            .split_once(')')
            .unwrap()
            .0
            .split('"')
            .skip(1)
            .step_by(2)
            .collect();
        assert_eq!(names.len(), 24);
        assert_eq!(names, LOCKSTEP_CRATES);
    }
}
