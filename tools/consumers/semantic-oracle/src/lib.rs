#![forbid(unsafe_code)]
//! Structured asset inputs and semantic assertions shared by tests and fuzz targets.

pub mod cohort;
pub mod generators;
mod truth;

use arbitrary::{Arbitrary, Unstructured};
use baozi::{AssetPath, ExportMode, ExportReport, Exporter, ImportError, ImportMode, ImportReport};
use baozi::{Importer, MemoryAssetIo, Scene};

pub use truth::{
    AnimationProbeTruth, CornerTruth, FaceMaterialTruth, InstanceGroundTruth, OracleCheck,
    OracleError, OrientedFaceTruth, SemanticGroundTruth, SkinnedVertexTruth,
};

/// Branches reached after verifying the generated asset and its roundtrips.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Coverage {
    pub sparse: u32,
    pub binary_big_endian: u32,
    pub mirrored: u32,
    pub point_instancer: u32,
    pub nonempty_csg: u32,
}

/// A bounded input whose successfully decoded cases must run their entire oracle.
pub trait StructuredCase: for<'a> Arbitrary<'a> {
    fn verify(&self) -> Coverage;
}

/// Uses the original byte stream so libFuzzer can minimize it directly.
/// Decode failures can be discarded. Semantic failures panic with the failing assertion.
pub fn run_case<T: StructuredCase>(bytes: &[u8]) -> arbitrary::Result<Coverage> {
    T::arbitrary(&mut Unstructured::new(bytes)).map(|case| case.verify())
}

/// A fixed SplitMix64 stream with little-endian output, independent of host and toolchain.
pub fn deterministic_bytes(seed: u64) -> Vec<u8> {
    let mut state = seed;
    let mut bytes = Vec::with_capacity(32);
    for _ in 0..4 {
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut value = state;
        value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        bytes.extend((value ^ (value >> 31)).to_le_bytes());
    }
    bytes
}

pub(crate) fn read_asset(
    importer: &Importer,
    name: &str,
    bytes: &[u8],
    sidecars: &[(&str, &[u8])],
) -> Result<ImportReport, ImportError> {
    if sidecars.is_empty() {
        return importer.read_bytes(name, bytes);
    }
    let primary = AssetPath::new(name).expect("generated primary path");
    let mut io = MemoryAssetIo::new();
    io.insert(primary.clone(), bytes.to_vec());
    for &(name, bytes) in sidecars {
        let path = primary
            .resolve_from_file(name)
            .expect("generated sidecar path");
        io.insert(path, bytes.to_vec());
    }
    importer.read_asset(&io, &primary)
}

/// Asserts the exact export diagnostic multiset and a non-truncated loss report.
pub fn assert_export_losses(report: &ExportReport, expected: &[&str]) {
    assert!(!report.diagnostics_truncated(), "{report:?}");
    let mut actual: Vec<_> = report
        .diagnostics
        .iter()
        .map(|diagnostic| diagnostic.code)
        .collect();
    actual.sort_unstable();
    let mut expected = expected.to_vec();
    expected.sort_unstable();
    assert_eq!(actual, expected, "{report:?}");
    assert_eq!(report.loss_occurred(), !expected.is_empty(), "{report:?}");
}

pub(crate) fn verify_glb_roundtrip(scene: &Scene, truth: &SemanticGroundTruth) -> Scene {
    let mode = if truth.expected_loss_codes.is_empty() {
        ExportMode::Strict
    } else {
        ExportMode::Lenient
    };
    let (bytes, export) = Exporter::default()
        .with_mode(mode)
        .export_to_bytes("oracle.glb", scene)
        .expect("structured GLB export");
    assert_export_losses(&export, &truth.expected_loss_codes);
    let imported = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("oracle.glb", &bytes)
        .expect("structured GLB reimport");
    assert!(
        imported.diagnostics.is_empty(),
        "{:?}",
        imported.diagnostics
    );
    truth
        .verify(&imported.scene)
        .unwrap_or_else(|error| panic!("GLB roundtrip: {error}"));
    imported.scene
}
