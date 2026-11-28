use baozi_core::{ColorInterpretation, Scene, TextureRole, Vec2};
use baozi_import::{
    AssetPath, DecodeBudget, FormatImporter, FormatInfo, FormatRegistry, ImportContext,
    ImportError, ImportErrorKind, ImportLimits, ImportMode, Importer, MemoryAssetIo,
};

use crate::{
    UsdImporter,
    layer::{Layer, ListOp, Specifier, Value, field},
};

use super::read;

// Apple USD Tools 0.25.11: USD_WRITE_NEW_USDC_FILES_AS_VERSION=0.8.0
// usdcat runtime-slice.usda -o runtime-slice.usdc
const STATIC: &[u8] = include_bytes!("fixtures/runtime-slice.usdc");
const PREVIEW: &[u8] = include_bytes!("fixtures/preview.usdc");
const ARCS: &[u8] = include_bytes!("fixtures/arcs.usdc");
const VARIANTS: &[u8] = include_bytes!("fixtures/variants.usdc");

// Exported with usd-core 25.11 (same version setting as above), from the Pixar skinning test inputs:
// https://github.com/PixarAnimationStudios/OpenUSD/blob/363a7c8da8d1937072a5f0989e91faf72eb1fa76/pxr/usd/usdSkel/testenv/testUsdSkelBakeSkinning/lbs.usda
// Crate SHA-256: 7e0460aa86dbfeee395cceb3fcc6644c4bcb5c854e545601a639e5331929f4bc.
const SKIN: &[u8] = include_bytes!("fixtures/pixar-lbs-0.8.usdc");

struct Probe<F>(F);

impl<F> FormatImporter for Probe<F>
where
    F: Fn(&Layer<'_>) + Send + Sync + 'static,
{
    fn info(&self) -> FormatInfo {
        FormatInfo {
            id: "usdc-reader-test",
            name: "USDC reader test",
            extensions: &["usdc"],
        }
    }

    fn import(&self, ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        let bytes = ctx.read_primary()?;
        let budget = DecodeBudget::new(*ctx.limits(), ctx.budget());
        let layer = read(&bytes, &budget, ctx)?;
        self.0(&layer);
        Ok(Scene::default())
    }
}

fn importer(check: impl Fn(&Layer<'_>) + Send + Sync + 'static) -> Importer {
    Importer::new(FormatRegistry::new()).with_format(Probe(check))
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
fn pixar_skin_keeps_bind_matrices_joint_array_and_timed_quaternions() {
    importer(|layer| {
        let skeleton = layer
            .prims
            .iter()
            .find(|prim| prim.name == "Skeleton")
            .unwrap();
        assert_eq!(skeleton.type_name, "Skeleton");
        let bind = skeleton
            .value("bindTransforms")
            .unwrap()
            .sequence()
            .unwrap();
        assert_eq!(bind.len(), 3);
        assert_eq!(numbers(&bind[0].sequence().unwrap()[3]), [0., 0., 0., 1.]);
        assert_eq!(numbers(&bind[2].sequence().unwrap()[3]), [2., 0., 0., 1.]);
        assert_eq!(
            skeleton.value("joints").unwrap().sequence().unwrap()[2].text(),
            Some("joint1/joint2/joint3")
        );
        let animation = layer
            .prims
            .iter()
            .find(|prim| prim.type_name == "SkelAnimation")
            .unwrap();
        let Value::Dictionary(samples) = animation.value("rotations.timeSamples").unwrap() else {
            panic!("missing typed samples");
        };
        assert_eq!(samples.len(), 30);
        assert_eq!(samples[0].0.number(), Some(1.));
        assert_eq!(samples[29].0.number(), Some(30.));
        let Value::Dictionary(scales) = animation.value("scales.timeSamples").unwrap() else {
            panic!("missing half3 scale samples");
        };
        assert_eq!(scales.len(), 30);
        assert_eq!(numbers(&scales[0].1.sequence().unwrap()[0]), [1., 1., 1.]);
        assert_eq!(
            numbers(&samples[0].1.sequence().unwrap()[1]),
            [1., 0., 0., 0.]
        );
        assert_eq!(
            numbers(&samples[0].1.sequence().unwrap()[2]),
            [0.5, -0.5, -0.5, -0.5]
        );
        let root = &layer.prims[0];
        let skeleton_binding = root.property("skel:skeleton").unwrap();
        assert_eq!(skeleton_binding.type_name, "rel");
        assert_eq!(
            skeleton_binding.value.as_ref().unwrap().sequence().unwrap()[0].text(),
            Some("/Root/Skeleton")
        );
        let mesh = layer.prims.iter().find(|prim| prim.name == "Mesh").unwrap();
        let indices = numbers(mesh.value("faceVertexIndices").unwrap());
        assert_eq!(indices.len(), 40);
        assert_eq!(&indices[36..], &[36., 37., 38., 39.]);
        let weights = numbers(mesh.value("primvars:skel:jointWeights").unwrap());
        assert_eq!(weights.len(), 120);
        assert_eq!(&weights[..9], &[1., 0., 0., 1., 0., 0., 0.5, 0.5, 0.]);
    })
    .read_bytes("skin.usdc", SKIN)
    .unwrap();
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

    // The rotations timeSamples value in the pinned fixture starts at 0x1b10.
    let mut archive = SKIN.to_vec();
    archive[0x1b10..0x1b18].copy_from_slice(&u64::MAX.to_le_bytes());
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
    importer(|layer| {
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
    })
    .read_bytes("variants.usdc", VARIANTS)
    .unwrap();
}
