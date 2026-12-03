use baozi_core::Scene;
use baozi_import::{
    DecodeBudget, FormatImporter, FormatInfo, FormatRegistry, ImportContext, ImportError,
    ImportErrorKind, Importer,
};

use crate::layer::{Layer, ListOp, Value, field};

use super::{
    Reader,
    structure::CrateVersion,
    values::{Rep, ValueArea},
};

// OpenUSD 25.11 (usd-core) starts at USD_WRITE_NEW_USDC_FILES_AS_VERSION=0.8.0.
// From fixtures/versions, using pathlib.Path and pxr.Plug/Sdf:
// Plug.Registry().RegisterPlugins(str(Path("plugInfo.json").resolve()))
// for source in Path.cwd().glob("crate-*.usda"):
//     Sdf.Layer.FindOrOpen(str(source)).Export(str(source.with_suffix(".usdc")))
const CRATE_08: &[u8] = include_bytes!("fixtures/versions/crate-08.usdc");
const CRATE_09: &[u8] = include_bytes!("fixtures/versions/crate-09.usdc");
const CRATE_10: &[u8] = include_bytes!("fixtures/versions/crate-10.usdc");
const CRATE_11: &[u8] = include_bytes!("fixtures/versions/crate-11.usdc");

struct LayerProbe<F>(F);

impl<F> FormatImporter for LayerProbe<F>
where
    F: Fn(&Layer<'_>) + Send + Sync + 'static,
{
    fn info(&self) -> FormatInfo {
        FormatInfo::new("usdc-versions-test", "USDC versions test", &["usdc"])
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let bytes = ctx.read_primary()?;
        let budget = DecodeBudget::new(*ctx.limits(), ctx.budget());
        let layer = super::read(&bytes, &budget, ctx, &|_| Ok(()))?;
        self.0(&layer);
        Ok(Scene::default())
    }
}

fn read_layer(
    bytes: &[u8],
    check: impl Fn(&Layer<'_>) + Send + Sync + 'static,
) -> Result<(), ImportError> {
    Importer::new(FormatRegistry::new())
        .with_format(LayerProbe(check))
        .read_bytes("versions.usdc", bytes)
        .map(|_| ())
}

#[test]
fn reads_time_codes_in_crate_09() {
    assert_eq!(&CRATE_09[8..11], &[0, 9, 0]);
    read_layer(CRATE_09, |layer| {
        let prim = &layer.prims[0];
        let exact = 1.0000000000000002;
        assert!(matches!(prim.value("clock"), Some(Value::Float(n)) if *n == exact));
        assert!(matches!(
            prim.value("clocks"),
            Some(Value::F64Array(values)) if values == &[exact, -4.5]
        ));
        assert_eq!(
            prim.value("emptyClocks").and_then(Value::as_f64_slice),
            Some(&[][..])
        );
        assert!(matches!(
            prim.value("clock.timeSamples"),
            Some(Value::Dictionary(samples)) if matches!(samples.as_slice(), [
                (Value::Float(1.0), Value::Float(-5.125)),
                (Value::Float(3.0), Value::Float(8.0)),
            ])
        ));
        assert!(matches!(
            field(&layer.fields, "customLayerData"),
            Some(Value::Dictionary(entries)) if matches!(entries.as_slice(),
                [(Value::Text(name), Value::Float(9.125))] if name == "layerClock"
            )
        ));
    })
    .unwrap();
}

#[test]
fn reads_path_expressions_in_crate_10() {
    assert_eq!(&CRATE_10[8..11], &[0, 10, 0]);
    read_layer(CRATE_10, |layer| {
        let prim = &layer.prims[0];
        assert_eq!(
            prim.value("pattern").and_then(Value::text),
            Some("/Root//Mesh")
        );
        assert!(matches!(
            prim.value("patterns").and_then(Value::sequence),
            Some([Value::Text(a), Value::Text(b), Value::Text(c)])
                if a == "/Root/*" && b.is_empty() && c == "/Elsewhere"
        ));
        assert!(matches!(
            prim.value("emptyPatterns").and_then(Value::sequence),
            Some([])
        ));
        assert!(matches!(
            prim.value("pattern.timeSamples"),
            Some(Value::Dictionary(samples)) if matches!(samples.as_slice(),
                [(Value::Float(1.0), Value::Text(pattern))] if pattern == "/Root/Child"
            )
        ));
    })
    .unwrap();
}

#[test]
fn reads_layer_relocates_in_crate_11() {
    assert_eq!(&CRATE_11[8..11], &[0, 11, 0]);
    read_layer(CRATE_11, |layer| {
        assert!(matches!(
            field(&layer.fields, "relocates"),
            Some(Value::Dictionary(entries)) if matches!(entries.as_slice(), [
                (Value::Path(retired), Value::Path(empty)),
                (Value::Path(old), Value::Path(new)),
            ] if retired == "/Root/Retired" && empty.is_empty()
                && old == "/Root/Old" && new == "/Root/New")
        ));
    })
    .unwrap();

    // The vector count is the first payload after the bootstrap in this fixture.
    let mut empty = CRATE_11.to_vec();
    empty[88..96].fill(0);
    read_layer(&empty, |layer| {
        assert!(matches!(
            field(&layer.fields, "relocates"),
            Some(Value::Dictionary(entries)) if entries.is_empty()
        ));
    })
    .unwrap();
}

#[test]
fn reads_numeric_list_operations_in_crate_08() {
    assert_eq!(&CRATE_08[8..11], &[0, 8, 0]);
    read_layer(CRATE_08, |layer| {
        let fields = &layer.prims[0].fields;
        assert_eq!(fields.len(), 5);
        let opinion = |name, operation| {
            &fields
                .iter()
                .find(|field| field.name == name && field.operation == operation)
                .unwrap()
                .value
        };
        assert_eq!(
            opinion("intlistop_single", None).as_i32_slice(),
            Some(&[i32::MIN, i32::MAX][..])
        );
        assert!(matches!(
            opinion("uintlistop_single", Some(ListOp::Prepend)).sequence(),
            Some([Value::Unsigned(0), Value::Unsigned(4_294_967_295)])
        ));
        assert!(matches!(
            opinion("uintlistop_single", Some(ListOp::Append)).sequence(),
            Some([Value::Unsigned(17)])
        ));
        assert!(matches!(
            opinion("uint64listop_single", Some(ListOp::Delete)).sequence(),
            Some([Value::Unsigned(u64::MAX)])
        ));
        assert!(matches!(
            opinion("uint64listop_single", Some(ListOp::Reorder)).sequence(),
            Some([
                Value::Unsigned(9_223_372_036_854_775_808),
                Value::Unsigned(42)
            ])
        ));
    })
    .unwrap();
}

#[test]
fn rejects_value_types_before_their_crate_version() {
    for (fixture, early_versions) in [
        (CRATE_09, &[8][..]),
        (CRATE_10, &[8, 9]),
        (CRATE_11, &[8, 9, 10]),
    ] {
        let mut bytes = fixture.to_vec();
        for &minor in early_versions {
            bytes[9] = minor;
            rejects(&bytes, "USDC value type");
        }
    }
}

#[test]
fn rejects_unsupported_crate_versions() {
    let mut bytes = CRATE_11.to_vec();
    for version in [[0, 7, 0], [0, 11, 1], [0, 12, 0], [1, 0, 0]] {
        bytes[8..11].copy_from_slice(&version);
        rejects(&bytes, "unsupported USDC version");
    }
}

#[test]
fn rejects_invalid_flags_for_new_value_types() {
    const ARRAY: u64 = 1 << 63;
    const INLINE: u64 = 1 << 62;
    const COMPRESSED: u64 = 1 << 61;
    let area = ValueArea {
        version: CrateVersion::V11,
        end: 104,
    };
    for (kind, flags) in [
        (56, INLINE),
        (57, INLINE),
        (58, INLINE),
        (56, ARRAY | COMPRESSED),
        (57, ARRAY | COMPRESSED),
        (58, ARRAY),
    ] {
        let rep = (flags | (kind << 48) | 88).to_le_bytes();
        assert!(Rep::read(&mut Reader::new(&rep), area).is_err());
    }
}

#[test]
fn rejects_out_of_bounds_relocates_count_and_index() {
    // This fixture starts with the relocate vector, directly after the bootstrap.
    let mut bytes = CRATE_11.to_vec();
    bytes[88..96].copy_from_slice(&(usize::MAX as u64).to_le_bytes());
    rejects(&bytes, "USDC byte count overflow");

    let mut bytes = CRATE_11.to_vec();
    bytes[96..100].copy_from_slice(&u32::MAX.to_le_bytes());
    rejects(&bytes, "USDC path index out of bounds");
}

fn rejects(bytes: &[u8], message: &str) {
    let error = read_layer(bytes, |_| {}).unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
    assert!(error.to_string().contains(message), "{error}");
}
