use baozi_core::{ColorInterpretation, Scene, TextureRole, Vec2};
use baozi_import::{
    AssetPath, DecodeBudget, FormatImporter, FormatInfo, FormatRegistry, ImportContext,
    ImportError, ImportErrorKind, ImportLimits, ImportMode, Importer, MemoryAssetIo,
};

use crate::{
    UsdImporter,
    layer::{Layer, ListOp, Specifier, Value, field},
};

use super::{
    Reader,
    structure::{Sections, Tables},
    values::{Rep, Values},
};

// Apple USD Tools 0.25.11: USD_WRITE_NEW_USDC_FILES_AS_VERSION=0.8.0
// usdcat runtime-slice.usda -o runtime-slice.usdc
const STATIC: &[u8] = include_bytes!("fixtures/runtime-slice.usdc");
const PREVIEW: &[u8] = include_bytes!("fixtures/preview.usdc");
const ARCS: &[u8] = include_bytes!("fixtures/arcs.usdc");
const VARIANTS: &[u8] = include_bytes!("fixtures/variants.usdc");
// Apple USD Tools 0.25.11: USD_WRITE_NEW_USDC_FILES_AS_VERSION=0.8.0
// usdcat asset-array.usda -o asset-array.usdc
const ASSET_ARRAY: &[u8] = include_bytes!("fixtures/asset-array.usdc");
const SKIN_USDC: &[u8] = include_bytes!("../../tests/fixtures/animated_skin.usdc");

struct Probe<F>(F);

impl<F> FormatImporter for Probe<F>
where
    F: Fn(&[u8], &DecodeBudget, &ImportContext<'_>) -> Result<(), ImportError>
        + Send
        + Sync
        + 'static,
{
    fn info(&self) -> FormatInfo {
        FormatInfo::new("usdc-reader-test", "USDC reader test", &["usda", "usdc"])
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let bytes = ctx.read_primary()?;
        let budget = DecodeBudget::new(*ctx.limits(), ctx.budget());
        self.0(&bytes, &budget, ctx)?;
        Ok(Scene::default())
    }
}

fn importer(check: impl Fn(&Layer<'_>) + Send + Sync + 'static) -> Importer {
    Importer::new(FormatRegistry::new()).with_format(Probe(
        move |bytes: &[u8], budget: &DecodeBudget, ctx: &ImportContext<'_>| {
            check(&crate::decode(bytes, ctx.source_path(), budget, ctx)?);
            Ok(())
        },
    ))
}

fn numbers(value: &Value<'_>) -> Vec<f64> {
    value
        .sequence()
        .unwrap()
        .iter()
        .map(|item| item.number().unwrap())
        .collect()
}

#[test]
fn pixar_asset_arrays_preserve_path_strings_and_scalar_assets() {
    let importer = importer(|layer| {
        let prim = &layer.prims[0];
        let assets = prim.property("assets").unwrap();
        assert_eq!(assets.type_name, "asset[]");
        assert!(matches!(
            assets.value.as_ref().and_then(Value::sequence),
            Some([Value::Asset(base), Value::Asset(normal), Value::Asset(empty)])
                if base == "textures/base color.png" && normal == "./normal.png" && empty.is_empty()
        ));
        assert!(
            matches!(prim.value("scalar"), Some(Value::Asset(path)) if path == "./roughness.png")
        );
        assert!(matches!(
            prim.value("strings").and_then(Value::sequence),
            Some([Value::Text(a), Value::Text(b)]) if a == "unrelated string" && b == "another string"
        ));
        assert!(matches!(
            prim.value("tokens").and_then(Value::sequence),
            Some([Value::Text(a), Value::Text(b)]) if a == "unrelatedToken" && b == "anotherToken"
        ));
    });
    importer.read_bytes("assets.usdc", ASSET_ARRAY).unwrap();
    importer
        .read_bytes("assets.usda", include_bytes!("fixtures/asset-array.usda"))
        .unwrap();
}

#[test]
fn reads_double_backed_timecode_values_in_crate_08() {
    // Native SdfTimeCode uses Crate 0.9. These reps exercise the 0.8 double representation.
    Importer::new(FormatRegistry::new())
        .with_format(Probe(
            |bytes: &[u8], budget: &DecodeBudget, ctx: &ImportContext<'_>| {
                let (sections, body) = Sections::read(bytes, ctx)?;
                let tables = Tables::read(sections, body, ctx)?;
                let values = Values::new(&tables, body.len(), budget, ctx);
                let double = (1u64 << 62) | (9 << 48) | u64::from(2.5f32.to_bits());
                let rep = Rep::read(&mut Reader::new(&double.to_le_bytes()), body.len())?;
                assert!(matches!(values.attribute(rep, "timecode")?, Value::Float(2.5)));
                let array = (1u64 << 63) | (9 << 48);
                let rep = Rep::read(&mut Reader::new(&array.to_le_bytes()), body.len())?;
                assert!(matches!(values.attribute(rep, "timecode[]")?, Value::Array(items) if items.is_empty()));
                assert!(values.attribute(rep, "timecode").is_err());
                Ok(())
            },
        ))
        .read_bytes("static.usdc", STATIC)
        .unwrap();
}

#[test]
fn usda_accepts_signed_numbers_and_special_values() {
    let source = br#"#usda 1.0
def "Values" {
    int count = +1
    timecode clock = +1.0
    timecode[] times = [+.5, +1e+2, +inf, -nan, -0]
    timecode clock.timeSamples = {+1: +2.0}
}
"#;
    importer(|layer| {
        let prim = &layer.prims[0];
        assert!(matches!(prim.value("count"), Some(Value::Integer(1))));
        assert!(matches!(prim.value("clock"), Some(Value::Float(1.0))));
        let items = numbers(prim.value("times").unwrap());
        assert_eq!(&items[..3], &[0.5, 100.0, f64::INFINITY]);
        assert!(items[3].is_nan() && items[3].is_sign_negative());
        assert_eq!(items[4].to_bits(), (-0.0f64).to_bits());
        assert!(matches!(
            prim.value("clock.timeSamples"),
            Some(Value::Dictionary(samples)) if matches!(samples.as_slice(), [(Value::Float(1.0), Value::Float(2.0))])
        ));
    })
    .read_bytes("numbers.usda", source)
    .unwrap();

    let out_of_range = b"#usda 1.0\ndef \"Values\" { int count = +9223372036854775808 }\n";
    let error = importer(|_| panic!("out-of-range integer parsed as a float"))
        .read_bytes("overflow.usda", out_of_range)
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("outside the signed 64-bit layer range")
    );
}

#[test]
fn usda_combines_canonical_relationships_and_connections() {
    let source = br#"#usda 1.0
def "Root" {
    rel material:binding (
        bindMaterialAs = "strongerThanDescendants"
    )
    delete rel material:binding = </Old>
    prepend rel material:binding = [</New>]
    rel metadataOnly (documentation = "declared")
    delete rel deleted = </Old>
    reorder rel reordered = </Old>

    delete token outputs:surface.connect = </Old.outputs:surface>
    token outputs:surface = "fallback"
    prepend token outputs:surface.connect = </New.outputs:surface>
    delete token outputs:old.connect = </Old.outputs:surface>

    prepend rel replaced = </Earlier>
    rel replaced = </Explicit>
    append rel replaced = </Replaced>
    append rel replaced = </Kept>
    prepend rel cleared = </Earlier>
    rel cleared = None
}
"#;
    importer(|layer| {
        let prim = &layer.prims[0];
        let binding = prim.property("material:binding").unwrap();
        assert_eq!(binding.type_name, "rel");
        assert_eq!(
            field(&binding.fields, "bindMaterialAs").and_then(Value::text),
            Some("strongerThanDescendants")
        );
        assert!(field(&binding.fields, "targetPaths").is_none());
        assert!(matches!(
            binding.value.as_ref().and_then(Value::sequence),
            Some([Value::Path(path)]) if path == "/New"
        ));
        let metadata = prim.property("metadataOnly").unwrap();
        assert!(metadata.value.is_none());
        assert_eq!(
            field(&metadata.fields, "documentation").and_then(Value::text),
            Some("declared")
        );

        for (name, field_name, operation) in [
            ("deleted", "targetPaths", ListOp::Delete),
            ("reordered", "targetPaths", ListOp::Reorder),
            ("outputs:old.connect", "connectionPaths", ListOp::Delete),
        ] {
            let single = prim.property(name).unwrap();
            assert_eq!(
                (&*single.fields[0].name, single.fields[0].operation),
                (field_name, Some(operation))
            );
        }
        let output = prim.property("outputs:surface.connect").unwrap();
        assert!(field(&output.fields, "connectionPaths").is_none());
        assert!(matches!(
            output.value.as_ref().and_then(Value::sequence),
            Some([Value::Path(path)]) if path == "/New.outputs:surface"
        ));
        assert_eq!(
            prim.value("outputs:surface").and_then(Value::text),
            Some("fallback")
        );
        assert_eq!(prim.value("replaced").and_then(Value::text), Some("/Kept"));
        assert_eq!(
            prim.property("replaced").unwrap().fields[0].operation,
            Some(ListOp::Append)
        );
        assert!(matches!(prim.value("cleared"), Some(Value::None)));
        for name in [
            "material:binding",
            "outputs:surface.connect",
            "replaced",
            "cleared",
        ] {
            assert_eq!(
                prim.properties
                    .iter()
                    .filter(|prop| prop.name == name)
                    .count(),
                1
            );
        }
    })
    .read_bytes("list-ops.usda", source)
    .unwrap();
}

#[test]
fn usda_path_edits_compare_relative_and_absolute_targets() {
    let source = br#"#usda 1.0
def "World" {
    def "Alias" {
        prepend rel target = [<../Looks>, <Mesh>]
        append rel target = </World/Looks>
        reorder rel target = [<../Looks>, </World/Alias/Mesh>]
        prepend token outputs:test.connect = <.outputs:local>
        append token outputs:test.connect = </World/Alias.outputs:local>
    }
}
"#;
    importer(|layer| {
        let prim = &layer.prims[1];
        assert!(matches!(
            prim.value("target").and_then(Value::sequence),
            Some([Value::Path(looks), Value::Path(mesh)])
                if looks == "/World/Looks" && mesh == "/World/Alias/Mesh"
        ));
        assert!(matches!(
            prim.value("outputs:test.connect").and_then(Value::sequence),
            Some([Value::Path(path)]) if path == "/World/Alias.outputs:local"
        ));
    })
    .read_bytes("relative.usda", source)
    .unwrap();
}

#[test]
fn pixar_static_mesh_preserves_the_namespace_and_typed_values() {
    importer(|layer| {
        assert_eq!(
            field(&layer.fields, "upAxis").and_then(Value::text),
            Some("Z")
        );
        assert_eq!(
            field(&layer.fields, "metersPerUnit").and_then(Value::number),
            Some(0.5)
        );
        assert_eq!(layer.prims.len(), 2);
        let root = &layer.prims[0];
        assert_eq!(
            (&*root.name, &*root.type_name, root.parent, root.specifier),
            ("Root", "Xform", None, Specifier::Def)
        );
        assert_eq!(
            numbers(root.value("xformOp:translate").unwrap()),
            [1., 2., 3.]
        );
        let mesh = &layer.prims[1];
        assert_eq!(
            (&*mesh.name, &*mesh.type_name, mesh.parent),
            ("Quad", "Mesh", Some(0))
        );
        assert_eq!(numbers(mesh.value("faceVertexCounts").unwrap()), [4.]);
        assert_eq!(
            numbers(mesh.value("faceVertexIndices").unwrap()),
            [0., 1., 2., 3.]
        );
        let points = mesh.value("points").unwrap().sequence().unwrap();
        assert_eq!(
            points.iter().map(numbers).collect::<Vec<_>>(),
            [[0., 0., 0.], [2., 0., 0.], [2., 1., 0.], [0., 1., 0.]]
        );
        let uv = mesh.property("primvars:st").unwrap();
        assert_eq!(
            field(&uv.fields, "interpolation").and_then(Value::text),
            Some("faceVarying")
        );
        assert_eq!(
            numbers(&uv.value.as_ref().unwrap().sequence().unwrap()[2]),
            [1., 1.]
        );
    })
    .read_bytes("static.usdc", STATIC)
    .unwrap();
}

#[test]
fn authored_skin_keeps_typed_bind_matrices_joint_array_and_motion() {
    let importer = importer(|layer| {
        let named = |name| layer.prims.iter().find(|prim| prim.name == name).unwrap();
        let skeleton = named("Skeleton");
        assert_eq!(skeleton.type_name, "Skeleton");
        let bind = skeleton.property("bindTransforms").unwrap();
        assert_eq!(bind.type_name, "matrix4d[]");
        let bind = bind.value.as_ref().unwrap().sequence().unwrap();
        assert_eq!(bind.len(), 2);
        assert_eq!(numbers(&bind[0].sequence().unwrap()[3]), [0., 0., 0., 1.]);
        assert_eq!(numbers(&bind[1].sequence().unwrap()[3]), [1., 0., 0., 1.]);
        assert!(matches!(
            skeleton.value("joints").and_then(Value::sequence),
            Some([Value::Text(root), Value::Text(child)]) if root == "Root" && child == "Root/Child"
        ));

        let motion = named("Motion");
        assert_eq!(motion.type_name, "SkelAnimation");
        let Value::Dictionary(samples) = motion.value("translations.timeSamples").unwrap() else {
            panic!("missing translation samples");
        };
        let [(start, first), (end, last)] = samples.as_slice() else {
            panic!("expected two motion samples");
        };
        assert_eq!((start.number(), end.number()), (Some(10.), Some(30.)));
        assert_eq!(numbers(&first.sequence().unwrap()[0]), [1., 0., 0.]);
        assert_eq!(numbers(&last.sequence().unwrap()[0]), [1., 0.75, 0.]);
        for (attribute, type_name, expected) in [
            ("rotations", "quatf[]", &[1., 0., 0., 0.][..]),
            ("scales", "half3[]", &[1., 1., 1.][..]),
        ] {
            let property = motion.property(attribute).unwrap();
            assert_eq!(property.type_name, type_name);
            let [value] = property.value.as_ref().unwrap().sequence().unwrap() else {
                panic!("expected one authored {attribute} value");
            };
            assert_eq!(numbers(value), expected);
        }

        let skeleton_binding = named("Rig").property("skel:skeleton").unwrap();
        assert_eq!(skeleton_binding.type_name, "rel");
        let target = skeleton_binding.value.as_ref().unwrap();
        assert!(
            matches!(
                target,
                Value::Path(path) if path == "/Rig/Skeleton"
            ) || matches!(
                target.sequence(),
                Some([Value::Path(path)]) if path == "/Rig/Skeleton"
            ),
            "{target:?}"
        );
        let mesh = named("Panel");
        assert_eq!(
            numbers(mesh.value("faceVertexIndices").unwrap()),
            [0., 2., 1.]
        );
        let weights = mesh.property("primvars:skel:jointWeights").unwrap();
        assert_eq!(numbers(weights.value.as_ref().unwrap()), [1.]);
        assert_eq!(
            field(&weights.fields, "elementSize").and_then(Value::number),
            Some(1.)
        );
        assert_eq!(
            field(&weights.fields, "interpolation").and_then(Value::text),
            Some("constant")
        );
    });
    importer
        .read_bytes(
            "skin.usda",
            include_bytes!("../../tests/fixtures/animated_skin.usda"),
        )
        .unwrap();
    importer.read_bytes("skin.usdc", SKIN_USDC).unwrap();
}

#[test]
fn preview_surface_connections_and_assets_are_typed() {
    importer(|layer| {
        let named = |name| layer.prims.iter().find(|prim| prim.name == name).unwrap();
        let shader = named("Surface");
        assert_eq!(shader.value("info:id").and_then(Value::text), Some("UsdPreviewSurface"));
        assert_eq!(shader.value("inputs:roughness").and_then(Value::number), Some(0.25));
        let target = &shader.value("inputs:diffuseColor.connect").unwrap().sequence().unwrap()[0];
        assert!(matches!(target, Value::Path(path) if path == "/World/Looks/Paint/Texture.outputs:rgb"));
        assert!(matches!(named("Texture").value("inputs:file"), Some(Value::Asset(path)) if path == "./textures/checker.png"));
        assert_eq!(numbers(named("Place").value("inputs:scale").unwrap()), [2., 3.]);
        let binding = named("Triangle").property("material:binding").unwrap();
        assert_eq!(binding.type_name, "rel");
        assert_eq!(binding.value.as_ref().unwrap().sequence().unwrap()[0].text(), Some("/World/Looks/Paint"));
        assert_eq!(binding.fields[0].operation, Some(ListOp::Prepend));
        let output = named("Paint").value("outputs:surface.connect").unwrap();
        assert_eq!(output.sequence().unwrap()[0].text(), Some("/World/Looks/Paint/Surface.outputs:surface"));
        let input = named("Place").property("inputs:in.connect").unwrap();
        assert_eq!(input.fields[0].operation, Some(ListOp::Append));
        assert!(matches!(field(&layer.fields, "customLayerData"), Some(Value::Dictionary(rows)) if rows.len() == 2));
    }).read_bytes("preview.usdc", PREVIEW).unwrap();
}

#[test]
fn strict_crate_import_projects_the_same_textured_preview_surface_as_usda() {
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\x0dIDAT\x78\x9c\x63\x50\x75\x68\x38\0\0\x03\x19\x01\xa6\xbe\xad\x8e\xd3\0\0\0\0IEND\xae\x42\x60\x82";
    let importer = Importer::default()
        .with_format(UsdImporter)
        .with_mode(ImportMode::Strict);
    let path = AssetPath::new("library/preview.usd").unwrap();
    let image = AssetPath::new("library/textures/checker.png").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(image.clone(), PNG);
    io.insert(path.clone(), PREVIEW);
    let dependencies = importer.list_dependencies_asset(&io, &path).unwrap();
    assert_eq!(dependencies.len(), 1);
    assert_eq!(dependencies[0].resolved.as_ref(), Some(&image));
    let binary = importer.read_asset(&io, &path).unwrap();
    assert!(binary.diagnostics.is_empty());
    assert_eq!(binary.loaded_assets, [path.clone(), image]);
    io.insert(path.clone(), &include_bytes!("fixtures/preview.usda")[..]);
    let text = importer.read_asset(&io, &path).unwrap();
    assert_eq!(binary.scene, text.scene);
    let scene = binary.scene;
    scene.validate().unwrap();
    let material = scene.meshes[0].primitives[0].material.unwrap();
    let color = scene[material].binding(TextureRole::BaseColor).unwrap();
    assert_eq!(color.color_interpretation, ColorInterpretation::SrgbColor);
    assert_eq!(color.uv_set, 0);
    let uv = color.transform.apply(Vec2::new(0.5, 0.));
    let diagonal = std::f32::consts::FRAC_1_SQRT_2;
    assert!((uv - Vec2::new(0.25 + diagonal, 0.5 + diagonal)).length() < 1e-6);
}

#[test]
fn strict_crate_import_resolves_one_local_or_external_arc_per_prim() {
    let importer = Importer::default()
        .with_format(UsdImporter)
        .with_mode(ImportMode::Strict);
    let path = AssetPath::new("assembly/arcs.usd").unwrap();
    let binary = AssetPath::new("assembly/parts/panel.usdc").unwrap();
    let text = AssetPath::new("assembly/parts/panel.usda").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(path.clone(), ARCS);
    io.insert(binary.clone(), STATIC);
    io.insert(
        text.clone(),
        &include_bytes!("fixtures/runtime-slice.usda")[..],
    );
    let dependencies = importer.list_dependencies_asset(&io, &path).unwrap();
    assert_eq!(dependencies.len(), 2);
    assert!(
        dependencies
            .iter()
            .any(|entry| entry.resolved.as_ref() == Some(&binary))
    );
    assert!(
        dependencies
            .iter()
            .any(|entry| entry.resolved.as_ref() == Some(&text))
    );
    let report = importer.read_asset(&io, &path).unwrap();
    assert!(report.diagnostics.is_empty());
    assert_eq!(report.loaded_assets, [path.clone(), binary, text]);
    io.insert(path.clone(), &include_bytes!("fixtures/arcs.usda")[..]);
    let text = importer.read_asset(&io, &path).unwrap();
    assert_eq!(report.scene, text.scene);
    let scene = report.scene;
    scene.validate().unwrap();
    let worlds = scene.compute_world_transforms();
    let translations: Vec<_> = scene
        .mesh_instances
        .iter()
        .map(|instance| worlds[instance.node.index()].transform_point3_f64([0.; 3]))
        .collect();
    assert_eq!(
        translations,
        [
            [10., 0., 0.],
            [0., 0., 0.],
            [1., 2., 3.],
            [0., 10., 0.],
            [0., 0., 10.]
        ]
    );
}

#[test]
fn rejects_invalid_toc_ranges_and_quota_shortfalls() {
    let mut archive = STATIC.to_vec();
    let toc = u64::from_le_bytes(archive[16..24].try_into().unwrap()) as usize;
    archive[toc + 24..toc + 32].copy_from_slice(&16u64.to_le_bytes());
    assert!(matches!(
        importer(|_| panic!("invalid TOC parsed"))
            .read_bytes("bad.usdc", &archive)
            .unwrap_err()
            .kind(),
        ImportErrorKind::InvalidData { .. }
    ));
    let limits = ImportLimits {
        max_total_bytes: STATIC.len() as u64 + 100,
        ..ImportLimits::default()
    };
    assert!(matches!(
        importer(|_| panic!("budget was bypassed"))
            .with_limits(limits)
            .read_bytes("static.usdc", STATIC)
            .unwrap_err()
            .kind(),
        ImportErrorKind::LimitExceeded { .. }
    ));
}

#[test]
fn rejects_other_versions_and_invalid_indirect_offsets() {
    let mut archive = STATIC.to_vec();
    archive[9] = 9;
    let error = importer(|_| panic!("unknown version parsed"))
        .read_bytes("version.usdc", &archive)
        .unwrap_err();
    assert!(error.to_string().contains("expected 0.8.0"));

    let mut archive = SKIN_USDC.to_vec();
    let translation_samples_offset = 0x36c;
    archive[translation_samples_offset..translation_samples_offset + size_of::<u64>()]
        .copy_from_slice(&u64::MAX.to_le_bytes());
    assert!(matches!(
        importer(|_| panic!("indirect offset accepted"))
            .read_bytes("offset.usdc", &archive)
            .unwrap_err()
            .kind(),
        ImportErrorKind::InvalidData { .. }
    ));
}

#[test]
fn disjoint_authored_variant_precedes_local_opinions_and_overlap_stays_visible() {
    let importer = importer(|layer| {
        let Value::Array(sublayers) = field(&layer.fields, "subLayers").unwrap() else {
            panic!("missing sublayers");
        };
        let [Value::Reference(sublayer)] = sublayers.as_slice() else {
            panic!("missing sublayer reference");
        };
        assert_eq!(
            (sublayer.asset.as_deref(), sublayer.offset, sublayer.scale),
            (Some("./worldstatic.usda"), 7., 0.25)
        );
        assert_eq!(
            layer
                .prims
                .iter()
                .map(|prim| (&*prim.name, prim.parent))
                .collect::<Vec<_>>(),
            [
                ("Root", None),
                ("MeshRed", Some(0)),
                ("Zulu", Some(0)),
                ("Alpha", Some(0)),
                ("Conflicting", None),
                ("Local", Some(4))
            ]
        );
        let root = &layer.prims[0];
        assert_eq!(
            numbers(root.value("xformOp:translate").unwrap()),
            [1., 2., 3.]
        );
        let Value::Dictionary(matrices) = root.value("authoredMatrix.timeSamples").unwrap() else {
            panic!("missing sampled matrix4d");
        };
        assert_eq!(
            [matrices[0].0.number(), matrices[1].0.number()],
            [Some(3.), Some(7.)]
        );
        assert_eq!(
            numbers(&matrices[1].1.sequence().unwrap()[3]),
            [4., 5., 6., 1.]
        );
        let targets = root.value("sampleTargets").unwrap().sequence().unwrap();
        assert_eq!(
            targets
                .iter()
                .map(|value| value.text().unwrap())
                .collect::<Vec<_>>(),
            [
                "/Spare",
                "/B",
                "/LastFollower",
                "/Tail",
                "/Extra",
                "/A",
                "/FirstFollower"
            ]
        );
        for name in ["variantSet", "variantSets", "variants"] {
            assert!(field(&root.fields, name).is_none());
        }
        let conflicting = &layer.prims[4];
        assert_eq!(
            field(&conflicting.fields, "variantSet").and_then(Value::text),
            Some("look")
        );
        let Value::Dictionary(selections) = field(&conflicting.fields, "variants").unwrap() else {
            panic!("missing variant selection");
        };
        assert_eq!(
            (selections[0].0.text(), selections[0].1.text()),
            (Some("look"), Some("red"))
        );
    });
    importer.read_bytes("variants.usdc", VARIANTS).unwrap();
    importer
        .read_bytes("variants.usda", include_bytes!("fixtures/variants.usda"))
        .unwrap();
}
