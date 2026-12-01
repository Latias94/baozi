use baozi_core::{
    ColorInterpretation, DiffuseTransmissionFactors, Image, ImageData, ImageId, Material, Scene,
    SceneSpace, Texture, TextureBinding, TextureChannelSwizzle as Swizzle, TextureId, TextureRole,
    VolumeFactors,
};
use baozi_export::{ExportMode, ExportRegistry, Exporter};
use baozi_export_gltf::GltfExporter;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};

const PNG_1X1: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP43+AAAARBAcAM0e2RAAAAAElFTkSuQmCC";

fn exporter() -> Exporter {
    let mut registry = ExportRegistry::new();
    registry.register(GltfExporter).unwrap();
    Exporter::new(registry)
}

#[test]
fn dispersion_and_diffuse_transmission_export_and_skip_dummy_transmission_for_volume() {
    let mut scene = Scene::new();
    scene.space = SceneSpace::GLTF;
    scene.images.push(Image::new(ImageData::Encoded {
        bytes: STANDARD.decode(PNG_1X1).unwrap().into(),
        media_type: Some("image/png".into()),
        uri: None,
    }));
    scene.textures.push(Texture::new(ImageId(0)));

    let mut material = Material::default();
    material.dispersion = Some(0.125);
    material.diffuse_transmission = Some(DiffuseTransmissionFactors::new(0.5, [0.25, 0.75, 0.5]));
    material.volume = Some(VolumeFactors {
        thickness: 0.25,
        ..VolumeFactors::default()
    });
    material.bindings = vec![
        {
            let mut binding = TextureBinding::new(TextureRole::DiffuseTransmission, TextureId(0));
            binding.swizzle = Swizzle::ALPHA;
            binding.color_interpretation = ColorInterpretation::Data;
            binding
        },
        {
            let mut binding =
                TextureBinding::new(TextureRole::DiffuseTransmissionColor, TextureId(0));
            binding.swizzle = Swizzle::RGB;
            binding.color_interpretation = ColorInterpretation::SrgbColor;
            binding
        },
    ];
    scene.materials.push(material);
    scene.validate().unwrap();

    let (bytes, report) = exporter()
        .with_mode(ExportMode::Strict)
        .export_to_bytes("modern.gltf", &scene)
        .unwrap();
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    let doc: Value = serde_json::from_slice(&bytes).unwrap();
    let extensions = &doc["materials"][0]["extensions"];
    assert_eq!(extensions["KHR_materials_dispersion"]["dispersion"], 0.125);
    assert_eq!(
        extensions["KHR_materials_diffuse_transmission"]["diffuseTransmissionFactor"],
        0.5
    );
    assert_eq!(
        extensions["KHR_materials_diffuse_transmission"]["diffuseTransmissionColorFactor"],
        json!([0.25, 0.75, 0.5])
    );
    assert_eq!(
        extensions["KHR_materials_diffuse_transmission"]["diffuseTransmissionTexture"]["index"],
        0
    );
    assert_eq!(
        extensions["KHR_materials_diffuse_transmission"]["diffuseTransmissionColorTexture"]["index"],
        0
    );
    assert_eq!(extensions["KHR_materials_volume"]["thicknessFactor"], 0.25);
    assert!(
        extensions.get("KHR_materials_transmission").is_none(),
        "volume paired with diffuse transmission must not synthesize empty KHR_materials_transmission"
    );
}
