use baozi_core::{ColorInterpretation, Scene, TextureRole, Vec2};
use baozi_import::{
    AssetPath, DecodeBudget, FormatImporter, FormatInfo, FormatRegistry, ImportContext,
    ImportError, ImportErrorKind, ImportLimits, ImportMode, Importer, MemoryAssetIo,
    SharedByteBudget,
};

use crate::{
    UsdImporter,
    layer::{Layer, ListOp, Specifier, Value, field},
};

use super::{
    Reader, hash_bytes,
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
                let tables = Tables::read(sections, body, ctx, &|_| Ok(()))?;
                let values = Values::new(&tables, body.len(), budget, ctx);
                let double = (1u64 << 62) | (9 << 48) | u64::from(2.5f32.to_bits());
                let rep = Rep::read(&mut Reader::new(&double.to_le_bytes()), body.len())?;
                assert!(matches!(
                    values.attribute(rep, "timecode")?,
                    Value::Float(2.5)
                ));
                let array = (1u64 << 63) | (9 << 48);
                let rep = Rep::read(&mut Reader::new(&array.to_le_bytes()), body.len())?;
                assert_eq!(
                    values.attribute(rep, "timecode[]")?.as_f64_slice(),
                    Some(&[][..])
                );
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
        let items = prim.value("times").unwrap().as_f64_slice().unwrap();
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
fn usda_preserves_canonical_relationship_and_connection_edits() {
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
        assert!(binding.value.is_none());
        let [_, delete, prepend] = binding.fields.as_slice() else {
            panic!("expected metadata and separate path operations");
        };
        assert_eq!(delete.operation, Some(ListOp::Delete));
        assert_eq!(delete.value.text(), Some("/Old"));
        assert_eq!(prepend.operation, Some(ListOp::Prepend));
        assert!(matches!(
            prepend.value.sequence(),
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
        assert!(output.value.is_none());
        assert_eq!(output.fields[0].operation, Some(ListOp::Delete));
        assert_eq!(output.fields[0].value.text(), Some("/Old.outputs:surface"));
        assert_eq!(output.fields[1].operation, Some(ListOp::Prepend));
        assert_eq!(output.fields[1].value.text(), Some("/New.outputs:surface"));
        assert_eq!(
            prim.value("outputs:surface").and_then(Value::text),
            Some("fallback")
        );
        let replaced = prim.property("replaced").unwrap();
        assert!(replaced.value.is_none());
        assert_eq!(replaced.fields[0].value.text(), Some("/Kept"));
        assert_eq!(replaced.fields[0].operation, Some(ListOp::Append));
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
fn usda_path_edits_keep_authored_relative_and_absolute_targets() {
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
        let [prepend, append, reorder] = prim.property("target").unwrap().fields.as_slice() else {
            panic!("expected all three operations");
        };
        assert_eq!(prepend.operation, Some(ListOp::Prepend));
        assert!(matches!(
            prepend.value.sequence(),
            Some([Value::Path(looks), Value::Path(mesh)])
                if looks == "../Looks" && mesh == "Mesh"
        ));
        assert_eq!(append.operation, Some(ListOp::Append));
        assert_eq!(append.value.text(), Some("/World/Looks"));
        assert_eq!(reorder.operation, Some(ListOp::Reorder));
        let connections = &prim.property("outputs:test.connect").unwrap().fields;
        assert_eq!(connections[0].value.text(), Some(".outputs:local"));
        assert_eq!(
            connections[1].value.text(),
            Some("/World/Alias.outputs:local")
        );
    })
    .read_bytes("relative.usda", source)
    .unwrap();
}

#[test]
fn hash_budget_includes_the_next_bucket_class_and_control_bytes() {
    const RESOURCE: &str = "USDC unique tokens";
    let bytes = hash_bytes::<&str>(57).unwrap();
    let minimum = (128 * (size_of::<&str>() + 1)) as u64;
    let ledger = SharedByteBudget::new(minimum);
    let error = ledger.reserve(RESOURCE, bytes).unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded { resource: RESOURCE, actual, maximum }
            if *actual == bytes && *maximum == minimum
    ));
    assert_eq!(hash_bytes::<&str>(0).unwrap(), 0);
    assert!(hash_bytes::<&str>(usize::MAX).is_err());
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
        assert_eq!(
            mesh.value("faceVertexCounts")
                .unwrap()
                .as_i32_slice()
                .unwrap(),
            [4]
        );
        assert_eq!(
            mesh.value("faceVertexIndices")
                .unwrap()
                .as_i32_slice()
                .unwrap(),
            [0, 1, 2, 3]
        );
        assert_eq!(
            mesh.value("points").unwrap().as_vec3f_slice().unwrap(),
            [[0., 0., 0.], [2., 0., 0.], [2., 1., 0.], [0., 1., 0.]]
        );
        let uv = mesh.property("primvars:st").unwrap();
        assert_eq!(
            field(&uv.fields, "interpolation").and_then(Value::text),
            Some("faceVarying")
        );
        assert_eq!(
            uv.value.as_ref().unwrap().as_vec2f_slice().unwrap()[2],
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
        let bind = bind.value.as_ref().unwrap().as_mat4d_slice().unwrap();
        assert_eq!(bind.len(), 2);
        assert_eq!(bind[0][12..], [0., 0., 0., 1.]);
        assert_eq!(bind[1][12..], [1., 0., 0., 1.]);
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
        assert_eq!(first.as_vec3f_slice().unwrap()[0], [1., 0., 0.]);
        assert_eq!(last.as_vec3f_slice().unwrap()[0], [1., 0.75, 0.]);
        let rotations = motion.property("rotations").unwrap();
        assert_eq!(rotations.type_name, "quatf[]");
        assert_eq!(
            rotations.value.as_ref().unwrap().as_vec4f_slice().unwrap(),
            [[1., 0., 0., 0.]]
        );
        let scales = motion.property("scales").unwrap();
        assert_eq!(scales.type_name, "half3[]");
        assert_eq!(
            scales.value.as_ref().unwrap().as_vec3f_slice().unwrap(),
            [[1., 1., 1.]]
        );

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
            mesh.value("faceVertexIndices")
                .unwrap()
                .as_i32_slice()
                .unwrap(),
            [0, 2, 1]
        );
        let weights = mesh.property("primvars:skel:jointWeights").unwrap();
        assert_eq!(
            weights.value.as_ref().unwrap().as_f32_slice().unwrap(),
            [1.]
        );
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
        assert!(binding.value.is_none());
        assert_eq!(binding.fields[0].value.sequence().unwrap()[0].text(), Some("/World/Looks/Paint"));
        assert_eq!(binding.fields[0].operation, Some(ListOp::Prepend));
        let output = named("Paint").property("outputs:surface.connect").unwrap();
        assert!(output.value.is_none());
        let appended = output.fields.iter().find(|field| field.operation == Some(ListOp::Append)).unwrap();
        assert_eq!(appended.value.sequence().unwrap()[0].text(), Some("/World/Looks/Paint/Surface.outputs:surface"));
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
    assert!(binary.loaded_assets().eq([&path, &image]));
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
    assert!(report.loaded_assets().eq([&path, &binary, &text]));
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
    let limits = ImportLimits::default().with_max_total_bytes(STATIC.len() as u64 + 100);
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
fn rejects_invalid_indirect_offsets() {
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
fn keeps_local_preorder_and_authored_variant_metadata_in_both_encodings() {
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
                ("Zulu", Some(0)),
                ("Alpha", Some(0)),
                ("Conflicting", None),
                ("Local", Some(3))
            ]
        );
        let root = &layer.prims[0];
        assert!(root.value("xformOp:translate").is_none());
        assert!(root.value("authoredMatrix.timeSamples").is_none());
        let [look] = root.variant_sets.as_slice() else {
            panic!("missing look set");
        };
        assert_eq!(look.name, "look");
        let [red, blue] = look.variants.as_slice() else {
            panic!("missing look variants");
        };
        assert_eq!((&*red.selection, &*blue.selection), ("red", "blue"));
        let opinion = &red.layer.prims[0];
        assert_eq!(opinion.specifier, Specifier::Over);
        assert!(opinion.name.is_empty() && opinion.type_name.is_empty());
        assert_eq!(opinion.parent, None);
        assert_eq!(
            numbers(opinion.value("xformOp:translate").unwrap()),
            [1., 2., 3.]
        );
        let Value::Dictionary(matrices) = opinion.value("authoredMatrix.timeSamples").unwrap()
        else {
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
        for (variant, name, color) in [
            (red, "MeshRed", [1., 0., 0.]),
            (blue, "MeshBlue", [0., 0., 1.]),
        ] {
            let child = &variant.layer.prims[1];
            assert_eq!((&*child.name, child.parent), (name, Some(0)));
            assert_eq!(
                child
                    .value("primvars:displayColor")
                    .and_then(Value::as_vec3f_slice),
                Some(&[color][..])
            );
        }
        let targets = root.property("sampleTargets").unwrap();
        assert!(targets.value.is_none());
        assert_eq!(targets.fields.len(), 5);
        for (operation, paths) in [
            (ListOp::Delete, &["/A", "/Dead"][..]),
            (ListOp::Add, &["/Extra", "/A"][..]),
            (
                ListOp::Prepend,
                &["/Spare", "/A", "/FirstFollower", "/B", "/LastFollower"][..],
            ),
            (ListOp::Append, &["/Tail", "/Extra"][..]),
            (ListOp::Reorder, &["/B", "/A"][..]),
        ] {
            let edit = targets
                .fields
                .iter()
                .find(|field| field.operation == Some(operation))
                .unwrap();
            assert!(
                edit.value
                    .sequence()
                    .unwrap()
                    .iter()
                    .map(|value| value.text().unwrap())
                    .eq(paths.iter().copied())
            );
        }
        for prim in [root, &layer.prims[3]] {
            let sets = prim
                .fields
                .iter()
                .find(|field| field.name == "variantSets")
                .unwrap();
            assert_eq!(sets.operation, Some(ListOp::Prepend));
            assert!(
                matches!(&sets.value, Value::Text(name) if name == "look")
                    || matches!(&sets.value, Value::Array(names) if matches!(names.as_slice(), [Value::Text(name)] if name == "look"))
            );
        }
        let conflicting = &layer.prims[3];
        let variants = &conflicting.variant_sets[0].variants;
        let [_, local, variant_only] = variants[0].layer.prims.as_slice() else {
            panic!("missing conflicting variant subtree");
        };
        assert_eq!(variants[0].selection, "red");
        assert_eq!(
            (&*local.name, local.parent, local.specifier),
            ("Local", Some(0), Specifier::Over)
        );
        assert!(matches!(
            local.value("visibilityOpinion"),
            Some(Value::Bool(true))
        ));
        assert_eq!(
            (&*variant_only.name, variant_only.parent),
            ("VariantOnly", Some(0))
        );
    });
    importer.read_bytes("variants.usdc", VARIANTS).unwrap();
    importer
        .read_bytes("variants.usda", include_bytes!("fixtures/variants.usda"))
        .unwrap();
}

#[cfg(test)]
mod packed_arrays {
    use super::*;

    #[track_caller]
    fn check_crate_array(
        kind: u64,
        declared: &'static str,
        compressed: bool,
        count: u64,
        payload: Vec<u8>,
        check: impl Fn(&Value<'_>) + Send + Sync + 'static,
    ) {
        probe_crate_array(
            kind,
            declared,
            compressed,
            count,
            payload,
            move |value, _| {
                check(&value.unwrap());
            },
        );
    }

    #[track_caller]
    fn probe_crate_array(
        kind: u64,
        declared: &'static str,
        compressed: bool,
        count: u64,
        payload: Vec<u8>,
        check: impl Fn(Result<Value<'_>, ImportError>, u64) + Send + Sync + 'static,
    ) {
        Importer::new(FormatRegistry::new())
            .with_format(Probe(
                move |bytes: &[u8], budget: &DecodeBudget, ctx: &ImportContext<'_>| {
                    let (sections, body) = Sections::read(bytes, ctx)?;
                    let mut body = body.to_vec();
                    let offset = body.len() as u64;
                    body.extend_from_slice(&count.to_le_bytes());
                    body.extend_from_slice(&payload);
                    let tables = Tables::read(sections, &body, ctx, &|_| Ok(()))?;
                    let values = Values::new(&tables, body.len(), budget, ctx);
                    let bits = (1u64 << 63) | (u64::from(compressed) << 61) | (kind << 48) | offset;
                    let rep = Rep::read(&mut Reader::new(&bits.to_le_bytes()), body.len())?;
                    let before = ctx.budget().used();
                    let value = values.attribute(rep, declared);
                    check(value, ctx.budget().used() - before);
                    Ok(())
                },
            ))
            .read_bytes("array.usdc", STATIC)
            .unwrap();
    }

    fn compressed_rows<const N: usize>(first: [u8; N], second: [u8; N]) -> Vec<u8> {
        // Sixteen deltas. The first two are full-width, and the remaining fourteen use common zero.
        let mut literal = vec![0; N];
        literal.extend([0x0f, 0, 0, 0]);
        literal.extend(first);
        literal.extend(second);
        // TfFastCompression chunk count zero followed by the literal-only LZ4 block.
        let mut payload = ((literal.len() + 3) as u64).to_le_bytes().to_vec();
        payload.extend([0, 0xf0, u8::try_from(literal.len() - 15).unwrap()]);
        payload.extend(literal);
        payload
    }

    fn float_palette<const N: usize>(entries: [[u8; N]; 2]) -> Vec<u8> {
        let mut payload = vec![b't'];
        payload.extend(2u32.to_le_bytes());
        payload.extend(entries.into_iter().flatten());
        payload.extend(compressed_rows(1u32.to_le_bytes(), (-1i32).to_le_bytes()));
        payload
    }

    #[test]
    fn packed_crate_array_charges_only_successful_output() {
        let entries = [0.5f32, -0.25].map(f32::to_le_bytes);
        probe_crate_array(
            8,
            "float[]",
            true,
            16,
            float_palette(entries),
            |value, charged| {
                assert_eq!(value.unwrap().as_f32_slice().unwrap().len(), 16);
                assert_eq!(charged, (16 * size_of::<f32>()) as u64);
            },
        );

        // The second index is outside the one-entry palette, after one valid row.
        let mut invalid = vec![b't'];
        invalid.extend(1u32.to_le_bytes());
        invalid.extend(entries[0]);
        invalid.extend(compressed_rows(0u32.to_le_bytes(), 1u32.to_le_bytes()));
        probe_crate_array(8, "float[]", true, 16, invalid, |value, charged| {
            let error = value.unwrap_err();
            assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
            assert!(error.to_string().contains("palette index out of bounds"));
            assert_eq!(charged, 0);
        });
    }

    #[test]
    fn packed_crate_integers_preserve_signed_bits_in_raw_and_compressed_arrays() {
        let int = [i32::MIN, i32::MAX];
        let long = [i64::MIN, i64::MAX];
        check_crate_array(
            3,
            "int[]",
            true,
            2,
            int.map(i32::to_le_bytes).concat(),
            |value| {
                // Arrays below the compression threshold carry raw values even with the flag set.
                assert_eq!(value.as_i32_slice().unwrap(), [i32::MIN, i32::MAX]);
            },
        );
        check_crate_array(
            5,
            "int64[]",
            false,
            2,
            long.map(i64::to_le_bytes).concat(),
            |value| {
                assert_eq!(value.as_i64_slice().unwrap(), [i64::MIN, i64::MAX]);
            },
        );

        let data = compressed_rows(i32::MIN.to_le_bytes(), (-1i32).to_le_bytes());
        check_crate_array(3, "int[]", true, 16, data, |value| {
            let (first, rest) = value.as_i32_slice().unwrap().split_first().unwrap();
            assert_eq!((*first, rest), (i32::MIN, &[i32::MAX; 15][..]));
        });
        let data = compressed_rows(i64::MIN.to_le_bytes(), (-1i64).to_le_bytes());
        check_crate_array(5, "int64[]", true, 16, data, |value| {
            let (first, rest) = value.as_i64_slice().unwrap().split_first().unwrap();
            assert_eq!((*first, rest), (i64::MIN, &[i64::MAX; 15][..]));
        });
    }

    #[test]
    fn packed_crate_floats_keep_integer_precision_and_palette_values() {
        let mut integers = vec![b'i'];
        integers.extend(compressed_rows(
            i32::MIN.to_le_bytes(),
            (-1i32).to_le_bytes(),
        ));
        for (kind, declared) in [(7, "half[]"), (9, "double[]")] {
            check_crate_array(kind, declared, true, 16, integers.clone(), |value| {
                let (first, rest) = value.as_f64_slice().unwrap().split_first().unwrap();
                assert_eq!(
                    (*first, rest),
                    (-2_147_483_648.0, &[2_147_483_647.0; 15][..])
                );
            });
        }
        check_crate_array(8, "float[]", true, 16, integers, |value| {
            let (first, rest) = value.as_f32_slice().unwrap().split_first().unwrap();
            assert_eq!(
                (*first, rest),
                (-2_147_483_648.0, &[2_147_483_648.0; 15][..])
            );
        });

        let half = [0x8000u16, 0x0001].map(u16::to_le_bytes);
        let float = [-0.0f32, f32::INFINITY].map(|n| n.to_bits().to_le_bytes());
        let double = [-0.0f64, 1.0 + f64::EPSILON].map(|n| n.to_bits().to_le_bytes());
        for compressed in [false, true] {
            let count = if compressed { 16 } else { 2 };
            let first_index = usize::from(!compressed);
            let zero_index = usize::from(compressed);
            check_crate_array(
                7,
                "half[]",
                compressed,
                count,
                if compressed {
                    float_palette(half)
                } else {
                    half.concat()
                },
                move |value| {
                    let rows = value.as_f32_slice().unwrap();
                    assert_eq!(rows[zero_index].to_bits(), (-0.0f32).to_bits());
                    assert_eq!(rows[first_index], 1.0 / 16_777_216.0);
                },
            );
            check_crate_array(
                8,
                "float[]",
                compressed,
                count,
                if compressed {
                    float_palette(float)
                } else {
                    float.concat()
                },
                move |value| {
                    let rows = value.as_f32_slice().unwrap();
                    assert_eq!(rows[zero_index].to_bits(), (-0.0f32).to_bits());
                    assert_eq!(rows[first_index], f32::INFINITY);
                },
            );
            check_crate_array(
                9,
                "double[]",
                compressed,
                count,
                if compressed {
                    float_palette(double)
                } else {
                    double.concat()
                },
                move |value| {
                    let rows = value.as_f64_slice().unwrap();
                    assert_eq!(rows[zero_index].to_bits(), (-0.0f64).to_bits());
                    assert_eq!(rows[first_index], 1.0 + f64::EPSILON);
                },
            );
        }
    }

    #[test]
    fn packed_crate_vectors_and_quaternions_keep_lane_order() {
        let float = [1.0f32, -2.0, 3.0, -4.0]
            .map(|n| n.to_bits().to_le_bytes())
            .concat();
        let half = [0x3c00u16, 0xc000, 0x4200, 0xc400]
            .map(u16::to_le_bytes)
            .concat();
        let double = [1.0 + f64::EPSILON, 2.0, 3.0]
            .map(|n| n.to_bits().to_le_bytes())
            .concat();

        check_crate_array(28, "float4[]", false, 1, float.clone(), |value| {
            assert_eq!(value.as_vec4f_slice().unwrap(), [[1., -2., 3., -4.]]);
        });
        for (kind, declared, payload) in [(17, "quatf[]", float), (18, "quath[]", half)] {
            check_crate_array(kind, declared, false, 1, payload, |value| {
                assert_eq!(value.as_vec4f_slice().unwrap(), [[-4., 1., -2., 3.]]);
            });
        }
        check_crate_array(23, "double3[]", false, 1, double, |value| {
            assert_eq!(
                value.as_vec3d_slice().unwrap(),
                [[1. + f64::EPSILON, 2., 3.]]
            );
        });
    }
}

#[cfg(test)]
mod variant_specs {
    use super::*;

    #[test]
    fn retains_nested_variant_specs_and_list_edits_in_both_encodings() {
        let importer = importer(|layer| {
            let [layout] = layer.prims[0].variant_sets.as_slice() else {
                panic!("missing layout set");
            };
            assert_eq!(layout.name, "layout");
            let [simple, selected] = layout.variants.as_slice() else {
                panic!("missing layout variants");
            };
            assert_eq!(
                (&*simple.selection, &*selected.selection),
                ("simple", "withLocalReference")
            );
            assert_eq!(selected.layer.prims[1].name, "LocalReference");
            let [opinion] = simple.layer.prims.as_slice() else {
                panic!("missing simple opinion");
            };
            assert_eq!(
                field(&opinion.fields, "documentation").and_then(Value::text),
                Some("Branch metadata")
            );
            let Value::Dictionary(selections) = field(&opinion.fields, "variants").unwrap() else {
                panic!("missing variant selections");
            };
            assert_eq!(selections.len(), 2);
            for (name, value) in [("detail", "fine"), ("empty", "")] {
                assert!(selections.iter().any(|(key, selection)| {
                    (key.text(), selection.text()) == (Some(name), Some(value))
                }));
            }
            let edits: Vec<_> = opinion
                .fields
                .iter()
                .filter(|field| field.name == "variantSets")
                .collect();
            assert_eq!(edits.len(), 3);
            for (operation, names) in [
                (ListOp::Delete, &["retired"][..]),
                (ListOp::Prepend, &["detail", "empty"][..]),
                (ListOp::Append, &["optional"][..]),
            ] {
                let edit = edits
                    .iter()
                    .find(|field| field.operation == Some(operation))
                    .unwrap();
                assert!(
                    edit.value
                        .sequence()
                        .unwrap()
                        .iter()
                        .map(|value| value.text().unwrap())
                        .eq(names.iter().copied())
                );
            }

            let [detail, empty] = opinion.variant_sets.as_slice() else {
                panic!("missing nested variant sets");
            };
            assert_eq!(empty.name, "empty");
            assert!(empty.variants.is_empty());
            assert_eq!(detail.name, "detail");
            let [fine, coarse] = detail.variants.as_slice() else {
                panic!("missing detail variants");
            };
            assert_eq!((&*fine.selection, &*coarse.selection), ("fine", "coarse"));
            assert_eq!(coarse.layer.prims.len(), 1);
            let [root, group, child] = fine.layer.prims.as_slice() else {
                panic!("missing nested variant subtree");
            };
            assert_eq!(
                (&*root.name, &*root.type_name, root.parent, root.specifier),
                ("", "", None, Specifier::Over)
            );
            assert_eq!((&*group.name, group.parent), ("Group", Some(0)));
            assert_eq!((&*child.name, child.parent), ("Child", Some(1)));
            assert!(fine.layer.fields.is_empty());
            assert!(
                matches!(root.value("indices"), Some(Value::I32Array(indices)) if indices == &[1, 2, 3])
            );
            let target = root.property("target").unwrap();
            assert!(target.value.is_none());
            let prepended = target
                .fields
                .iter()
                .find(|field| field.operation == Some(ListOp::Prepend))
                .unwrap();
            assert!(
                matches!(prepended.value.sequence(), Some([Value::Path(path)])
                if path == "/World/Template" || path == "Template")
            );
            let appended = target
                .fields
                .iter()
                .find(|field| field.operation == Some(ListOp::Append))
                .unwrap();
            assert!(
                matches!(appended.value.text(), Some("/World/Template"))
                    || matches!(appended.value.sequence(), Some([Value::Path(path)]) if path == "/World/Template")
            );
        });
        importer.read_bytes("arcs.usdc", ARCS).unwrap();
        importer
            .read_bytes("arcs.usda", include_bytes!("fixtures/arcs.usda"))
            .unwrap();
    }

    #[test]
    fn enforces_crate_node_limit_across_variant_layers() {
        let limits = ImportLimits::default().with_max_nodes(10);
        let error = importer(|_| panic!("variant opinions bypassed the node limit"))
            .with_limits(limits)
            .read_bytes("variants.usdc", VARIANTS)
            .unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "USDC prims",
                maximum: 10,
                actual: 11,
            }
        ));
        importer(|_| {})
            .with_limits(limits.with_max_nodes(12))
            .read_bytes("variants.usdc", VARIANTS)
            .unwrap();
    }
}
