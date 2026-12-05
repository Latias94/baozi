mod atlas;
pub use atlas::collapsed_or_flipped_uv_triangle;
mod graph;
mod m4;
pub use m4::{
    M4_FRAME_TIMES, M4Profile, m4_animation_probes, m4_elbow_pose, m4_scene, verify_m4_materials,
    verify_m4_spin,
};

use std::collections::BTreeMap;

use arbitrary::{Arbitrary, Unstructured};
use baozi::{ExportErrorKind, ExportMode, Exporter, ImportMode, Importer, Scene};
use baozi_core::{Image, ImageData, PixelFormat, Texture, TextureBinding, TextureRole};
use baozi_eval::quality::analyze_scene_quality;
use baozi_postprocess::{
    NarrowPositionsToF32, PackUvs, PassContext, PostProcessErrorKind, PostProcessPass,
    RemoveRedundantMaterials, UvPackDestination, UvPackScope,
};

use crate::{Coverage, SemanticGroundTruth, StructuredCase, assert_export_losses};

use self::graph::{MATERIALS, Part};

/// One bounded selector for a multi-material Recipe v1 solid and its delivery pipeline.
#[derive(Clone, Copy, Debug)]
pub struct StructuredM2Recipe {
    selector: u8,
}

impl<'a> Arbitrary<'a> for StructuredM2Recipe {
    fn arbitrary(input: &mut Unstructured<'a>) -> arbitrary::Result<Self> {
        Ok(Self {
            selector: input.bytes(1)?[0],
        })
    }

    fn size_hint(_: usize) -> (usize, Option<usize>) {
        (1, Some(1))
    }
}

impl StructuredCase for StructuredM2Recipe {
    fn verify(&self) -> Coverage {
        let part = Part::from_selector(self.selector);
        let compiled = part.compile();
        verify_materials(&compiled);
        part.verify_solid(&compiled);
        verify_sampled_set_rejected(&compiled);

        let mut packed = packed_scene(compiled);
        let truth = SemanticGroundTruth::from_scene(&packed).expect("packed model ground truth");
        part.verify_solid(&packed);
        verify_3mf(&packed, truth.clone());
        narrow_for_delivery(&mut packed);
        let imported = crate::verify_glb_roundtrip(&packed, &truth);
        part.verify_solid(&imported);
        Coverage {
            nonempty_csg: 1,
            ..Coverage::default()
        }
    }
}

pub(crate) fn cohort_scene() -> Scene {
    let part = Part::from_selector(0);
    let mut packed = packed_scene(part.compile());
    narrow_for_delivery(&mut packed);
    packed
}

fn verify_materials(scene: &Scene) {
    assert_eq!(scene.mesh_instances.len(), 1);
    assert_eq!(scene.meshes.len(), 1);
    let mut bound = BTreeMap::new();
    for primitive in &scene.meshes[0].primitives {
        let material = &scene[primitive.material.expect("every face has a bound material")];
        assert!(
            bound
                .insert(
                    material.name.as_deref().expect("named recipe material"),
                    material
                        .pbr_metallic_roughness
                        .expect("recipe PBR material")
                        .base_color,
                )
                .is_none(),
            "the model should lower each face material to one primitive"
        );
        assert!(!material.bindings.iter().any(|binding| binding.uv_set <= 1));
    }
    assert_eq!(bound, BTreeMap::from(MATERIALS));
}

fn pack() -> PackUvs {
    PackUvs::default()
        .with_scope(UvPackScope::PerMaterial)
        .with_destination(UvPackDestination::NewSet(1))
        .with_target_resolution(atlas::RESOLUTION)
        .with_padding_px(atlas::PADDING)
}

fn packed_scene(mut scene: Scene) -> Scene {
    let before = scene.clone();
    pack()
        .run(&mut scene, &mut PassContext::new())
        .expect("pack the complete model into UV1");
    atlas::verify_packing(&before, &scene);
    RemoveRedundantMaterials::default()
        .run(&mut scene, &mut PassContext::new())
        .expect("prune the unbound compiler default material");
    assert_eq!(scene.materials.len(), MATERIALS.len());
    scene.validate().expect("validate packed model");
    scene
}

fn narrow_for_delivery(scene: &mut Scene) {
    NarrowPositionsToF32
        .run(scene, &mut PassContext::new())
        .expect("narrow bounded recipe geometry for delivery");
}

fn verify_sampled_set_rejected(scene: &Scene) {
    let mut textured = scene.clone();
    let image = textured.add_image(Image::new(ImageData::Pixels {
        width: 1,
        height: 1,
        format: PixelFormat::Rgba8,
        bytes: vec![31, 71, 137, 255].into(),
    }));
    let texture = textured.add_texture(Texture::new(image));
    let material = textured.meshes[0].primitives[0]
        .material
        .expect("sampled recipe material");
    textured[material]
        .bindings
        .push(TextureBinding::new(TextureRole::BaseColor, texture));
    textured.validate().expect("valid textured recipe scene");

    let before = textured.clone();
    let error = pack()
        .with_destination(UvPackDestination::Replace(0))
        .run(&mut textured, &mut PassContext::new())
        .expect_err("replacing actively sampled UV0 must fail");
    assert!(matches!(error.kind(), PostProcessErrorKind::Invalid(_)));
    assert!(error.to_string().contains("texture binding"), "{error}");
    assert_eq!(textured, before, "rejected packing must be atomic");
}

fn verify_3mf(scene: &Scene, mut truth: SemanticGroundTruth) {
    let exporter = Exporter::default().with_mode(ExportMode::Lenient);
    let (bytes, report) = exporter
        .export_to_bytes("recipe.3mf", scene)
        .expect("export packed model to 3MF");
    let expected = ["3mf.normals", "3mf.uv_channels"].repeat(MATERIALS.len());
    assert_export_losses(&report, &expected);

    for face in truth
        .instances
        .iter_mut()
        .flat_map(|instance| &mut instance.oriented_faces)
    {
        for corner in &mut face.corners {
            corner.uv0 = None;
            corner.uv1 = None;
            corner.normal = None;
        }
    }
    let imported = Importer::default()
        .with_mode(ImportMode::Strict)
        .read_bytes("recipe.3mf", &bytes)
        .expect("reimport packed model from 3MF");
    truth
        .verify(&imported.scene)
        .unwrap_or_else(|error| panic!("3MF recipe roundtrip: {error}"));
    assert!(
        analyze_scene_quality(&imported.scene)
            .expect("reimported 3MF mesh quality")
            .is_watertight,
        "3MF roundtrip must preserve closed geometry"
    );

    let mut uv_only = scene.clone();
    for primitive in uv_only
        .meshes
        .iter_mut()
        .flat_map(|mesh| &mut mesh.primitives)
    {
        primitive.normals = None;
    }
    let error = exporter
        .with_mode(ExportMode::Strict)
        .export_to_bytes("recipe.3mf", &uv_only)
        .expect_err("strict 3MF export must reject dropping UVs");
    assert!(
        matches!(
            error.kind(),
            ExportErrorKind::UnsupportedFeature {
                code: "3mf.uv_channels",
                ..
            }
        ),
        "{error}"
    );
}
