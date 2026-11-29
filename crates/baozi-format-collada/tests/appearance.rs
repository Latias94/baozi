use std::io::{Error, ErrorKind};

use baozi_core::{
    AlphaMode, Axis, BlendMode, CameraProjection, ImageData, LegacyAttenuation, LightKind,
    Material, MetadataValue, ShadingModel, TextureAddressMode, TextureChannelSwizzle, TextureRole,
};
use baozi_format_collada::ColladaImporter;
use baozi_import::{
    AssetHandle, AssetIo, AssetPath, CustomPropertiesOptions, DependencyKind, ImportErrorKind,
    ImportLimits, ImportMode, ImportOptions, ImportReport, Importer, IoError, MemoryAssetIo,
    PathError,
};

fn document(version: &str, libraries: &str, nodes: &str) -> String {
    let namespace = if version.starts_with("1.5") {
        "http://www.collada.org/2008/03/COLLADASchema"
    } else {
        "http://www.collada.org/2005/11/COLLADASchema"
    };
    format!(
        r##"<COLLADA xmlns="{namespace}" version="{version}">
          <asset><unit meter="0.01"/><up_axis>Y_UP</up_axis></asset>
          {libraries}
          <library_visual_scenes><visual_scene id="Scene">{nodes}</visual_scene></library_visual_scenes>
          <scene><instance_visual_scene url="#Scene"/></scene>
        </COLLADA>"##
    )
}

fn importer(mode: ImportMode) -> Importer {
    Importer::default()
        .with_format(ColladaImporter)
        .with_mode(mode)
}

fn close(actual: f32, expected: f32) {
    assert!((actual - expected).abs() < 1e-6, "{actual} != {expected}");
}

#[test]
fn common_shaders_preserve_legacy_factors_and_collada_opacity() {
    let source = document(
        "1.4.1",
        r##"
          <library_effects>
            <effect id="glossFx"><profile_COMMON><technique sid="common"><phong>
              <emission><color>0.25 0.5 1 1</color></emission>
              <ambient><color>0.125 0.25 0.5 1</color></ambient>
              <diffuse><color>0.5 0.75 1 1</color></diffuse>
              <specular><color>1 0.5 0.25 1</color></specular>
              <shininess><float>32</float></shininess>
              <transparent opaque="A_ONE"><color>1 0 0 0.8</color></transparent>
              <transparency><float>0.5</float></transparency>
              <index_of_refraction><float>1.25</float></index_of_refraction>
            </phong></technique></profile_COMMON></effect>
            <effect id="blinnFx"><profile_COMMON><technique sid="common"><blinn>
              <specular><color>1 0.5 0.25 1</color></specular>
              <shininess><float>12</float></shininess>
            </blinn></technique></profile_COMMON></effect>
            <effect id="matteFx"><profile_COMMON><technique sid="common"><lambert>
              <diffuse><color>0.5 0.25 0.125 1</color></diffuse>
              <transparent opaque="RGB_ZERO"><color>1 0 0 1</color></transparent>
              <transparency><float>0.5</float></transparency>
            </lambert></technique></profile_COMMON></effect>
            <effect id="flatFx"><profile_COMMON><technique sid="common"><constant>
              <emission><color>0.125 0.25 0.5 1</color></emission>
            </constant></technique></profile_COMMON></effect>
          </library_effects>
          <library_materials>
            <material id="gloss" name="Gloss"><instance_effect url="#glossFx"/></material>
            <material id="blinn" name="Blinn"><instance_effect url="#blinnFx"/></material>
            <material id="matte" name="Matte"><instance_effect url="#matteFx"/></material>
            <material id="flat" name="Flat"><instance_effect url="#flatFx"/></material>
          </library_materials>"##,
        r#"<node id="root"/>"#,
    );
    let report = importer(ImportMode::Strict)
        .read_bytes("common.dae", source.as_bytes())
        .unwrap();
    let scene = report.scene;
    scene.validate().unwrap();
    let material = |name: &str| {
        scene
            .materials
            .iter()
            .find(|material| material.name.as_deref() == Some(name))
            .unwrap()
    };

    let gloss = material("Gloss");
    let legacy = gloss.legacy.unwrap();
    assert_eq!(gloss.shading_model, ShadingModel::LegacyPhong);
    assert_eq!(gloss.alpha_mode, AlphaMode::Blend(BlendMode::Alpha));
    assert_eq!(gloss.emissive, [0.25, 0.5, 1.0]);
    assert_eq!(legacy.ambient, [0.125, 0.25, 0.5]);
    assert_eq!(legacy.diffuse, [0.5, 0.75, 1.0]);
    assert_eq!(legacy.specular, [1.0, 0.5, 0.25]);
    assert_eq!(legacy.shininess, 32.0);
    assert_eq!(legacy.optical_density, Some(1.25));
    close(legacy.opacity, 0.4);

    let blinn = material("Blinn");
    assert_eq!(blinn.shading_model, ShadingModel::LegacyPhong);
    assert_eq!(blinn.legacy.unwrap().shininess, 12.0);
    let matte = material("Matte");
    assert_eq!(matte.legacy.unwrap().specular, [0.0; 3]);
    close(matte.legacy.unwrap().opacity, 1.0 - 0.5 * 0.212_671);
    assert_eq!(matte.alpha_mode, AlphaMode::Blend(BlendMode::Alpha));

    let flat = material("Flat");
    assert_eq!(flat.shading_model, ShadingModel::Unlit);
    assert_eq!(
        flat.pbr_metallic_roughness.unwrap().base_color,
        [0.125, 0.25, 0.5, 1.0]
    );
}

const TRIANGLE: &str = r##"
  <library_geometries><geometry id="triangle"><mesh>
    <source id="position"><float_array id="posArray" count="9">0 0 0  1 0 0  0 1 0</float_array>
      <technique_common><accessor source="#posArray" count="3" stride="3">
        <param name="X" type="float"/><param name="Y" type="float"/><param name="Z" type="float"/>
      </accessor></technique_common>
    </source>
    <source id="uv"><float_array id="uvArray" count="6">0 0  1 0  0 1</float_array>
      <technique_common><accessor source="#uvArray" count="3" stride="2">
        <param name="S" type="float"/><param name="T" type="float"/>
      </accessor></technique_common>
    </source>
    <vertices id="verts"><input semantic="POSITION" source="#position"/></vertices>
    <triangles material="surface" count="1">
      <input semantic="VERTEX" source="#verts" offset="0"/>
      <input semantic="TEXCOORD" source="#uv" set="0" offset="0"/>
      <input semantic="TEXCOORD" source="#uv" set="3" offset="0"/>
      <p>0 1 2</p>
    </triangles>
  </mesh></geometry></library_geometries>"##;

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

#[test]
fn material_uv_variants_retain_and_charge_authored_extras() {
    let nodes = format!(
        "{}{}{}",
        textured_node(0, &uv_bind(0)),
        textured_node(1, &uv_bind(3)),
        textured_node(2, &uv_bind(3))
    );
    let (mut io, model, _) = textured_asset(TRIANGLE, &nodes);
    let source = std::str::from_utf8(io.get(&model).unwrap()).unwrap().replace(
        "</material>",
        r#"<extra><technique profile="DCC"><finish>gloss</finish></technique></extra></material>"#,
    );
    io.insert(model.clone(), source.into_bytes());
    let importer = importer(ImportMode::Strict);
    let options = ImportOptions::new()
        .with_mode(ImportMode::Strict)
        .with_option(CustomPropertiesOptions::CaptureAll);
    let scene = importer
        .read_asset_with(
            &io,
            &model,
            &options.clone().with_limits(ImportLimits {
                max_custom_properties: 2,
                ..ImportLimits::default()
            }),
        )
        .unwrap()
        .scene;
    assert_eq!(scene.materials.len(), 2);
    for material in &scene.materials {
        let Some(MetadataValue::Map(profiles)) = material.metadata.get("collada.extra") else {
            panic!("missing extras: {:?}", material.metadata);
        };
        let MetadataValue::Map(paths) = &profiles["DCC"] else {
            panic!("missing DCC paths")
        };
        assert_eq!(
            paths["finish"],
            MetadataValue::Array(vec![MetadataValue::String("gloss".into())])
        );
    }
    let error = importer
        .read_asset_with(
            &io,
            &model,
            &options.with_limits(ImportLimits {
                max_custom_properties: 1,
                ..ImportLimits::default()
            }),
        )
        .unwrap_err();
    assert!(
        matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "custom properties",
                maximum: 1,
                actual: 2,
            }
        ),
        "{error}"
    );
}

#[test]
fn surface_sampler_and_instance_uv_bindings_keep_shared_images() {
    let nodes: String = [0, 3, 3]
        .into_iter()
        .enumerate()
        .map(|(index, set)| textured_node(index, &uv_bind(set)))
        .collect();
    let (io, model, image_path) = textured_asset(TRIANGLE, &nodes);
    let report = importer(ImportMode::Strict)
        .with_limits(ImportLimits {
            max_image_bytes: PNG_SIGNATURE.len() as u64,
            ..ImportLimits::default()
        })
        .read_asset(&io, &model)
        .unwrap();
    assert!(report.loaded_assets().eq([&model, &image_path]));
    let scene = report.scene;
    scene.validate().unwrap();
    assert_eq!(scene.images.len(), 1);
    assert_eq!(scene.textures.len(), 1);
    assert_eq!(scene.materials.len(), 2);
    let sampler = &scene[scene.textures[0].sampler.unwrap()];
    assert_eq!(sampler.address_u, TextureAddressMode::MirroredRepeat);
    let ids: Vec<_> = scene
        .mesh_instances
        .iter()
        .map(|instance| scene[instance.mesh].primitives[0].material.unwrap())
        .collect();
    assert_ne!(ids[0], ids[1]);
    assert_eq!(ids[1], ids[2]);
    let binding = |material: &Material| *material.binding(TextureRole::Diffuse).unwrap();
    assert_eq!(binding(&scene[ids[0]]).uv_set, 0);
    assert_eq!(binding(&scene[ids[1]]).uv_set, 1);
    assert_eq!(
        binding(&scene[ids[0]]).texture,
        binding(&scene[ids[1]]).texture
    );
    let primitive = &scene[scene.mesh_instances[1].mesh].primitives[0];
    assert_eq!(
        primitive.texcoord(1).unwrap().name.as_deref(),
        Some("TEXCOORD_3")
    );
}

#[test]
fn padded_instance_material_symbols_share_the_same_primitive_binding() {
    let geometry = TRIANGLE.replace(r#"material="surface""#, r#"material=" surface ""#);
    let clean = textured_node(0, &uv_bind(3));
    let padded =
        textured_node(1, &uv_bind(3)).replace(r#"symbol="surface""#, r#"symbol=" surface ""#);
    let (io, model, _) = textured_asset(&geometry, &format!("{clean}{padded}"));
    let report = importer(ImportMode::Strict)
        .read_asset(&io, &model)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let scene = report.scene;
    scene.validate().unwrap();
    let first = scene.mesh_instances[0].mesh;
    let second = scene.mesh_instances[1].mesh;
    let material = scene[second].primitives[0]
        .material
        .expect("padded symbol must bind the material");
    assert_eq!(first, second);
    assert_eq!(
        scene[material]
            .binding(TextureRole::Diffuse)
            .unwrap()
            .uv_set,
        1
    );
}

#[test]
fn single_authored_uv_set_one_binds_to_first_primitive_channel() {
    let geometry = TRIANGLE
        .lines()
        .filter(|line| !line.contains(r#" set="0""#))
        .collect::<Vec<_>>()
        .join("\n")
        .replace(r#" set="3""#, r#" set="1""#);
    let nodes = textured_node(0, &uv_bind(1));
    let (io, model, _) = textured_asset(&geometry, &nodes);
    let report = importer(ImportMode::Strict)
        .read_asset(&io, &model)
        .unwrap();
    assert!(report.diagnostics.is_empty());
    let scene = report.scene;
    let primitive = &scene[scene.mesh_instances[0].mesh].primitives[0];
    let binding = scene[primitive.material.unwrap()]
        .binding(TextureRole::Diffuse)
        .unwrap();
    assert_eq!(primitive.texcoords.len(), 1);
    assert_eq!(binding.uv_set, 0);
    assert_eq!(
        primitive.texcoord(binding.uv_set).unwrap().name.as_deref(),
        Some("TEXCOORD_1")
    );
}

fn textured_node(index: usize, binds: &str) -> String {
    format!(
        r##"<node id="root{index}"><instance_geometry url="#triangle"><bind_material><technique_common>
          <instance_material symbol="surface" target="#mat">{binds}</instance_material>
        </technique_common></bind_material></instance_geometry></node>"##
    )
}

fn uv_bind(set: u32) -> String {
    format!(
        r#"<bind_vertex_input semantic="customUV" input_semantic="TEXCOORD" input_set="{set}"/>"#
    )
}

fn textured_document(geometry: &str, nodes: &str, image_source: &str) -> String {
    let libraries = format!(
        r##"
          <library_images><image id="paper" name="Paper"><init_from>{image_source}</init_from></image></library_images>
          <library_effects><effect id="fx"><profile_COMMON>
            <newparam sid="surfaceParam"><surface type="2D"><init_from>paper</init_from></surface></newparam>
            <newparam sid="sampler"><sampler2D><source>surfaceParam</source><wrap_s>MIRROR</wrap_s></sampler2D></newparam>
            <technique sid="common"><lambert><diffuse><texture texture="sampler" texcoord="customUV"/></diffuse></lambert></technique>
          </profile_COMMON></effect></library_effects>
          <library_materials><material id="mat"><instance_effect url="#fx"/></material></library_materials>
          {geometry}"##
    );
    document("1.4.1", &libraries, nodes)
}

fn textured_asset(geometry: &str, nodes: &str) -> (MemoryAssetIo, AssetPath, AssetPath) {
    let model = AssetPath::new("models/appearance.dae").unwrap();
    let image = AssetPath::new("models/textures/a.png").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(
        model.clone(),
        textured_document(geometry, nodes, "./textures/a.png").into_bytes(),
    );
    io.insert(image.clone(), PNG_SIGNATURE);
    (io, model, image)
}

#[test]
fn ambiguous_or_missing_texture_coordinates_follow_import_mode() {
    let without_uv = TRIANGLE
        .lines()
        .filter(|line| !line.contains("TEXCOORD"))
        .collect::<Vec<_>>()
        .join("\n");
    for (geometry, binds, message, expected) in [
        (
            TRIANGLE,
            format!("{}{}", uv_bind(3), uv_bind(0)),
            "multiple bind_vertex_input",
            Some(1),
        ),
        (TRIANGLE, uv_bind(2), "absent TEXCOORD set 2", Some(0)),
        (
            TRIANGLE,
            String::new(),
            "requires bind_vertex_input",
            Some(0),
        ),
        (
            without_uv.as_str(),
            uv_bind(0),
            "absent TEXCOORD set 0",
            None,
        ),
    ] {
        let (io, model, _) = textured_asset(geometry, &textured_node(0, &binds));
        let error = importer(ImportMode::Strict)
            .read_asset(&io, &model)
            .unwrap_err();
        assert!(error.to_string().contains(message), "{error}");
        let report = importer(ImportMode::Lenient)
            .read_asset(&io, &model)
            .unwrap();
        assert!(
            report
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == "collada.texture_coordinates")
        );
        let scene = report.scene;
        scene.validate().unwrap();
        let primitive = &scene[scene.mesh_instances[0].mesh].primitives[0];
        let binding = scene[primitive.material.unwrap()].binding(TextureRole::Diffuse);
        assert_eq!(binding.map(|binding| binding.uv_set), expected);
    }
}

fn image_asset(image_source: &str) -> (MemoryAssetIo, AssetPath) {
    let model = AssetPath::new("appearance.dae").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(
        model.clone(),
        textured_document(TRIANGLE, &textured_node(0, &uv_bind(0)), image_source).into_bytes(),
    );
    (io, model)
}

struct ImageSandboxIo {
    assets: MemoryAssetIo,
    deny_references: bool,
}

impl AssetIo for ImageSandboxIo {
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
        self.assets
            .open(path)
            .map_err(|_| Error::from(ErrorKind::PermissionDenied).into())
    }

    fn resolve(&self, origin: &AssetPath, reference: &str) -> Result<AssetPath, IoError> {
        if self.deny_references {
            return Err(IoError::ExternalDenied);
        }
        self.assets
            .resolve(origin, reference)
            .map_err(|error| match error {
                IoError::Path(PathError::Escape) => IoError::OutsideRoot,
                error => error,
            })
    }
}

#[test]
fn image_sidecar_denied_by_policy_is_fatal_in_both_modes() {
    assert_image_reference_error("textures/denied.png", true);
}

#[test]
fn image_sidecar_outside_the_root_is_fatal_in_both_modes() {
    assert_image_reference_error("../secret.png", false);
}

fn assert_image_reference_error(reference: &str, deny_references: bool) {
    let (assets, model) = image_asset(reference);
    let io = ImageSandboxIo {
        assets,
        deny_references,
    };
    for mode in [ImportMode::Lenient, ImportMode::Strict] {
        let Err(error) = importer(mode).read_asset(&io, &model) else {
            panic!("{mode:?} accepted the rejected image reference {reference:?}");
        };
        let ImportErrorKind::Reference {
            origin,
            reference: rejected,
            source,
        } = error.kind()
        else {
            panic!("{mode:?} lost the structured image reference error: {error}");
        };
        assert_eq!(origin, &model);
        assert_eq!(rejected, reference);
        assert!(matches!(
            (deny_references, source),
            (true, IoError::ExternalDenied) | (false, IoError::OutsideRoot)
        ));
    }
}

#[test]
fn image_sidecar_open_preserves_unexpected_io_errors_in_both_modes() {
    let (assets, model) = image_asset("textures/unreadable.png");
    let io = ImageSandboxIo {
        assets,
        deny_references: false,
    };
    for mode in [ImportMode::Lenient, ImportMode::Strict] {
        let Err(error) = importer(mode).read_asset(&io, &model) else {
            panic!("{mode:?} accepted the unreadable image sidecar");
        };
        assert!(
            matches!(error.kind(), ImportErrorKind::Asset { path, source: IoError::Io(source) }
                if path.as_str() == "textures/unreadable.png" && source.kind() == ErrorKind::PermissionDenied),
            "{mode:?}: {error:?}"
        );
    }
}

fn assert_image_omitted(report: &ImportReport) {
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "collada.image");
    let scene = &report.scene;
    assert!(scene.images.is_empty());
    assert!(scene.textures.is_empty());
    let primitive = &scene[scene.mesh_instances[0].mesh].primitives[0];
    let material = &scene[primitive.material.unwrap()];
    assert!(material.binding(TextureRole::Diffuse).is_none());
}

#[test]
fn missing_image_sidecar_is_recoverable_only_in_lenient_mode() {
    let (io, model) = image_asset("textures/missing.png");
    let report = importer(ImportMode::Lenient)
        .read_asset(&io, &model)
        .unwrap();
    assert_image_omitted(&report);

    let error = importer(ImportMode::Strict)
        .read_asset(&io, &model)
        .unwrap_err();
    assert!(error.is_not_found(), "{error:?}");
    assert!(matches!(error.kind(), ImportErrorKind::Asset { path, .. }
        if path.as_str() == "textures/missing.png"));
}

#[test]
fn image_sidecar_without_backend_is_recoverable_only_in_lenient_mode() {
    let (io, model) = image_asset("textures/a.png");
    let bytes = io.get(&model).unwrap();
    let report = importer(ImportMode::Lenient)
        .read_bytes(model.as_str(), bytes)
        .unwrap();
    assert_image_omitted(&report);

    let error = importer(ImportMode::Strict)
        .read_bytes(model.as_str(), bytes)
        .unwrap_err();
    assert!(
        matches!(error.kind(), ImportErrorKind::Reference { origin, reference, source: IoError::NoBackend }
            if origin == &model && reference == "textures/a.png"),
        "{error:?}"
    );
}

#[test]
fn empty_image_sidecar_is_recoverable_only_in_lenient_mode() {
    let (mut io, model) = image_asset("textures/empty.png");
    io.insert(AssetPath::new("textures/empty.png").unwrap(), &[][..]);
    let report = importer(ImportMode::Lenient)
        .read_asset(&io, &model)
        .unwrap();
    assert_image_omitted(&report);

    let error = importer(ImportMode::Strict)
        .read_asset(&io, &model)
        .unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
}

#[test]
fn dependencies_include_images_at_each_common_effect_scope() {
    let source = document(
        "1.4.1",
        r##"
          <library_images><image id="library"><init_from>textures/shared.png</init_from></image></library_images>
          <library_effects><effect id="fx">
            <image id="effect-image"><init_from>textures/effect%20image.png</init_from></image>
            <profile_COMMON>
              <image id="profile-image"><init_from>textures/profile.png</init_from></image>
              <image id="shared-image"><init_from>textures/shared.png</init_from></image>
              <technique sid="common">
                <image id="technique-image"><init_from>textures/technique.png</init_from></image>
                <image id="embedded"><data>89504e470d0a1a0a</data></image>
                <phong>
                  <emission><texture texture="effect-image" texcoord="UV0"/></emission>
                  <ambient><texture texture="profile-image" texcoord="UV0"/></ambient>
                  <diffuse><texture texture="technique-image" texcoord="UV0"/></diffuse>
                  <specular><texture texture="shared-image" texcoord="UV0"/></specular>
                  <transparent><texture texture="embedded" texcoord="UV0"/></transparent>
                </phong>
              </technique>
            </profile_COMMON>
            <profile_GLSL><image id="ignored"><init_from>textures/ignored.png</init_from></image></profile_GLSL>
          </effect></library_effects>
          <library_materials><material id="mat"><instance_effect url="#fx"/></material></library_materials>"##,
        r#"<node id="root"/>"#,
    );
    let model = AssetPath::new("models/appearance.dae").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(model.clone(), source.into_bytes());
    let importer = importer(ImportMode::Strict);
    let deps = importer.list_dependencies_asset(&io, &model).unwrap();
    let expected = [
        (
            "textures/effect%20image.png",
            "models/textures/effect image.png",
            TextureRole::Emissive,
        ),
        (
            "textures/profile.png",
            "models/textures/profile.png",
            TextureRole::Ambient,
        ),
        (
            "textures/shared.png",
            "models/textures/shared.png",
            TextureRole::Specular,
        ),
        (
            "textures/technique.png",
            "models/textures/technique.png",
            TextureRole::Diffuse,
        ),
    ];
    assert_eq!(deps.len(), expected.len());
    for (dependency, (reference, path, _)) in deps.iter().zip(expected) {
        let path = AssetPath::new(path).unwrap();
        assert_eq!(dependency.reference, reference);
        assert_eq!(dependency.resolved.as_ref(), Some(&path));
        assert_eq!(dependency.kind, DependencyKind::Image);
        assert!(!dependency.required);
        io.insert(path, PNG_SIGNATURE);
    }

    let report = importer.read_asset(&io, &model).unwrap();
    assert!(report.diagnostics.is_empty());
    let scene = report.scene;
    scene.validate().unwrap();
    let material = &scene.materials[0];
    for (reference, _, role) in expected {
        let texture = &scene[material.binding(role).unwrap().texture];
        let ImageData::Encoded { uri, .. } = &scene[texture.image].data else {
            panic!("expected encoded image for {role:?}");
        };
        assert_eq!(uri.as_deref(), Some(reference));
    }
    let texture = &scene[material.binding(TextureRole::Opacity).unwrap().texture];
    let ImageData::Encoded { bytes, uri, .. } = &scene[texture.image].data else {
        panic!("expected embedded opacity image");
    };
    assert!(uri.is_none());
    assert_eq!(bytes.as_ref(), PNG_SIGNATURE);
}

#[test]
fn collada_15_discovers_ref_and_counts_embedded_hex_in_image_quota() {
    let source = document(
        "1.5.0",
        r##"
          <library_images>
            <image id="external"><init_from><ref>textures/a%20color.png</ref></init_from></image>
            <image id="embedded"><init_from><hex format="PNG">89504e47 0d0a1a0a</hex></init_from></image>
          </library_images>
          <library_effects><effect id="fx"><profile_COMMON>
            <newparam sid="paint"><sampler2D><instance_image url="#external"/></sampler2D></newparam>
            <newparam sid="mask"><sampler2D><instance_image url="#embedded"/></sampler2D></newparam>
            <technique sid="common"><lambert>
              <diffuse><texture texture="paint" texcoord="UV0"/></diffuse>
              <transparent opaque="A_ONE"><texture texture="mask" texcoord="UV0"/></transparent>
              <transparency><float>0.5</float></transparency>
            </lambert></technique>
          </profile_COMMON></effect></library_effects>
          <library_materials><material id="mat"><instance_effect url="#fx"/></material></library_materials>"##,
        r#"<node id="root"/>"#,
    );
    let model = AssetPath::new("models/appearance.dae").unwrap();
    let image_path = AssetPath::new("models/textures/a color.png").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(model.clone(), source.into_bytes());
    io.insert(image_path.clone(), PNG_SIGNATURE);
    let deps = importer(ImportMode::Strict)
        .list_dependencies_asset(&io, &model)
        .unwrap();
    assert_eq!(deps.len(), 1);
    assert_eq!(deps[0].kind, DependencyKind::Image);
    assert_eq!(deps[0].reference, "textures/a%20color.png");
    assert_eq!(deps[0].resolved, Some(image_path.clone()));

    let report = importer(ImportMode::Strict)
        .read_asset(&io, &model)
        .unwrap();
    assert!(report.loaded_assets().eq([&model, &image_path]));
    let scene = report.scene;
    scene.validate().unwrap();
    assert_eq!(scene.images.len(), 2);
    for image in &scene.images {
        let ImageData::Encoded {
            bytes, media_type, ..
        } = &image.data
        else {
            panic!("expected encoded image");
        };
        assert_eq!(bytes.as_ref(), PNG_SIGNATURE);
        assert_eq!(media_type.as_deref(), Some("image/png"));
    }
    let material = &scene.materials[0];
    assert_eq!(material.alpha_mode, AlphaMode::Blend(BlendMode::Alpha));
    let opacity = material.binding(TextureRole::Opacity).unwrap();
    assert_eq!(opacity.swizzle, TextureChannelSwizzle::ALPHA);
    close(opacity.strength, 0.5);

    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let error = importer(mode)
            .with_limits(ImportLimits {
                max_image_bytes: 15,
                ..ImportLimits::default()
            })
            .read_asset(&io, &model)
            .unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "image bytes",
                maximum: 15,
                actual: 16,
            }
        ));
    }
}

#[test]
fn common_camera_and_light_definitions_keep_source_units_and_local_axes() {
    let source = document(
        "1.4.1",
        r##"
          <library_cameras>
            <camera id="persp" name="Perspective"><optics><technique_common><perspective>
              <xfov>90</xfov><aspect_ratio>2</aspect_ratio><znear>0.25</znear><zfar>120</zfar>
            </perspective></technique_common></optics></camera>
            <camera id="ortho" name="Orthographic"><optics><technique_common><orthographic>
              <xmag>3</xmag><aspect_ratio>2</aspect_ratio><znear>0</znear><zfar>120</zfar>
            </orthographic></technique_common></optics></camera>
          </library_cameras>
          <library_lights>
            <light id="ambient"><technique_common><ambient><color>0.5 0.75 1</color></ambient></technique_common></light>
            <light id="sun"><technique_common><directional><color>1 1 1</color></directional></technique_common></light>
            <light id="point"><technique_common><point><color>1 0 0</color>
              <linear_attenuation>0.25</linear_attenuation>
            </point></technique_common></light>
            <light id="spot" name="Spot"><technique_common><spot><color>1 0.5 0.25</color>
              <constant_attenuation>0</constant_attenuation><quadratic_attenuation>0.125</quadratic_attenuation>
              <falloff_angle>60</falloff_angle><falloff_exponent>2</falloff_exponent>
            </spot></technique_common></light>
          </library_lights>"##,
        r##"<node id="root">
              <instance_camera url="#persp"/><instance_camera url="#ortho"/>
              <instance_light url="#ambient"/><instance_light url="#sun"/>
              <instance_light url="#point"/><instance_light url="#spot"/>
            </node>"##,
    );
    let scene = importer(ImportMode::Strict)
        .read_bytes("visuals.dae", source.as_bytes())
        .unwrap()
        .scene;
    scene.validate().unwrap();
    let node = &scene[scene.roots[0]];
    let [perspective, orthographic] = node.cameras.as_slice() else {
        panic!("expected two camera attachments");
    };
    let perspective = &scene[*perspective];
    assert_eq!(perspective.name.as_deref(), Some("Perspective"));
    assert_eq!(perspective.local_axes.forward, Axis::NegZ);
    let CameraProjection::Perspective {
        yfov,
        aspect_ratio,
        znear,
        zfar,
    } = perspective.projection
    else {
        panic!("expected perspective camera");
    };
    close(yfov, 2.0 * 0.5_f32.atan());
    assert_eq!((aspect_ratio, znear, zfar), (Some(2.0), 0.25, Some(120.0)));
    assert_eq!(
        scene[*orthographic].projection,
        CameraProjection::Orthographic {
            xmag: 3.0,
            ymag: 1.5,
            znear: 0.0,
            zfar: 120.0
        }
    );

    let [ambient, directional, point, spot] = node.lights.as_slice() else {
        panic!("expected four light attachments");
    };
    assert_eq!(scene[*ambient].kind, LightKind::Ambient);
    assert_eq!(scene[*ambient].color, [0.5, 0.75, 1.0]);
    assert_eq!(scene[*directional].kind, LightKind::Directional);
    assert_eq!(scene[*point].kind, LightKind::Point { range: None });
    assert_eq!(scene[*point].attenuation.unwrap().linear, 0.25);
    let spot = &scene[*spot];
    assert_eq!(spot.name.as_deref(), Some("Spot"));
    assert_eq!(spot.local_axes.forward, Axis::NegZ);
    assert_eq!(spot.intensity, 1.0);
    assert_eq!(
        spot.attenuation,
        Some(LegacyAttenuation {
            constant: 0.0,
            linear: 0.0,
            quadratic: 0.125
        })
    );
    let LightKind::Spot {
        outer_cone_angle, ..
    } = spot.kind
    else {
        panic!("expected spotlight");
    };
    close(outer_cone_angle, 30_f32.to_radians());
}
