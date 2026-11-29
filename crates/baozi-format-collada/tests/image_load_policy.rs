use std::{
    io::{Error, ErrorKind},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use baozi_core::{ImageData, Material, Primitive, Scene, TextureRole};
use baozi_format_collada::ColladaImporter;
use baozi_import::{
    AssetHandle, AssetIo, AssetObservation, AssetPath, ImageLoadPolicy, ImportLimits, ImportMode,
    ImportOptions, Importer, IoError, ObservedAsset,
};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const HEX_PNG: &str = r#"<init_from><hex format="PNG">89504e47 0d0a1a0a</hex></init_from>"#;
const LEGACY_PNG: &str = r#"<data format="PNG">89504e47 0d0a1a0a</data>"#;
const PRIMARY: &str = "assets/models/scene.dae";
const SIDECAR: &str = "assets/textures/a paint.PNG";

#[test]
fn reference_only_preserves_resolved_paths_and_embedded_hex_or_data_without_opening_sidecars() {
    for (primary, uri, inline) in [
        (PRIMARY, SIDECAR, HEX_PNG),
        (
            "https://example.test/assets/models/scene.dae?v=1",
            "https://example.test/assets/textures/a%20paint.PNG",
            LEGACY_PNG,
        ),
    ] {
        let io = SidecarIo::new(primary, document(inline));
        let report = importer()
            .read_asset_with(
                &io,
                &io.primary,
                &options(ImageLoadPolicy::ExternalRefOnly, PNG.len() as u64),
            )
            .unwrap();
        assert_eq!(io.image_opens.load(Ordering::Relaxed), 0);
        assert_eq!(io.resolutions.load(Ordering::Relaxed), 1);
        assert_eq!(report.observed_assets, [io.primary_observation()]);
        assert!(report.diagnostics.is_empty());

        let scene = &report.scene;
        let (primitive, material) = surface(scene);
        let diffuse = material.binding(TextureRole::Diffuse).unwrap();
        assert_eq!(diffuse.uv_set, 1);
        assert_eq!(primitive.texcoords[1].name.as_deref(), Some("TEXCOORD_3"));
        assert_eq!(
            scene[scene[diffuse.texture].image].data,
            ImageData::External {
                uri: uri.into(),
                media_type: Some("image/png".into()),
            }
        );
        let specular = material.binding(TextureRole::Specular).unwrap();
        assert_eq!(
            scene[scene[specular.texture].image].data,
            ImageData::Encoded {
                bytes: PNG.into(),
                uri: None,
                media_type: Some("image/png".into()),
            }
        );
        assert_eq!(scene.images.len(), 2);
        assert_eq!(scene.textures.len(), 2);
        assert_eq!(scene.samplers.len(), 1);
    }
}

#[test]
fn skip_neither_resolves_sidecars_nor_decodes_inline_content() {
    let mut io = SidecarIo::new(
        PRIMARY,
        document("<init_from><hex>not hex</hex></init_from>"),
    );
    io.deny_resolution = true;
    let report = importer()
        .read_asset_with(&io, &io.primary, &options(ImageLoadPolicy::Skip, 0))
        .unwrap();
    assert_eq!(io.image_opens.load(Ordering::Relaxed), 0);
    assert_eq!(io.resolutions.load(Ordering::Relaxed), 0);
    assert_eq!(report.observed_assets, [io.primary_observation()]);
    assert!(report.diagnostics.is_empty());

    let scene = &report.scene;
    let (primitive, material) = surface(scene);
    assert_eq!(primitive.texcoords.len(), 2);
    assert_eq!(primitive.texcoords[1].name.as_deref(), Some("TEXCOORD_3"));
    assert!(material.bindings.is_empty());
    assert!(scene.images.is_empty());
    assert!(scene.textures.is_empty());
    assert!(scene.samplers.is_empty());

    let error = importer()
        .read_bytes_with(
            PRIMARY,
            &io.source,
            &options(ImageLoadPolicy::ExternalRefOnly, PNG.len() as u64),
        )
        .unwrap_err();
    assert!(error.to_string().contains("non-hexadecimal"), "{error}");
}

#[test]
fn skip_does_not_copy_fragmented_inline_text_into_the_xml_tree() {
    let hex = "AB".repeat(32 * 1024);
    for (start, end) in [
        ("<init_from><hex>", "</hex></init_from>"),
        ("<data>", "</data>"),
    ] {
        let source = document(&format!("{start}&#x38;0<![CDATA[{hex}]]>{end}"));
        let options = options(ImageLoadPolicy::Skip, 0).with_limits(ImportLimits {
            max_image_bytes: 0,
            max_total_bytes: source.len() as u64 + 32 * 1024,
            ..ImportLimits::default()
        });
        let report = importer()
            .read_bytes_with(PRIMARY, source.as_bytes(), &options)
            .unwrap();
        assert!(report.diagnostics.is_empty());
        assert!(report.scene.images.is_empty());
        surface(&report.scene);
    }
}

#[test]
fn reference_only_can_resolve_without_a_backend_but_load_preserves_no_backend() {
    let source = document(HEX_PNG);
    let report = importer()
        .read_bytes_with(
            PRIMARY,
            source.as_bytes(),
            &options(ImageLoadPolicy::ExternalRefOnly, PNG.len() as u64),
        )
        .unwrap();
    assert_eq!(report.observed_assets.len(), 1);
    assert!(matches!(
        &report.scene.images[0].data,
        ImageData::External { uri, .. } if uri == SIDECAR
    ));

    let error = importer()
        .read_bytes(PRIMARY, source.as_bytes())
        .unwrap_err();
    assert!(matches!(error.io_error(), Some(IoError::NoBackend)));
    assert!(!error.is_not_found());
}

#[test]
fn resolver_denials_and_load_permission_errors_are_not_recovered() {
    let mut denied = SidecarIo::new(PRIMARY, document(HEX_PNG));
    denied.deny_resolution = true;
    let unreadable = SidecarIo::new(PRIMARY, document(HEX_PNG));
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let reference_only = options(ImageLoadPolicy::ExternalRefOnly, 0).with_mode(mode);
        let error = importer()
            .read_asset_with(&denied, &denied.primary, &reference_only)
            .unwrap_err();
        assert!(matches!(error.io_error(), Some(IoError::ExternalDenied)));
        let error = importer()
            .with_mode(mode)
            .read_asset(&unreadable, &unreadable.primary)
            .unwrap_err();
        assert!(matches!(
            error.io_error(),
            Some(IoError::Io(source)) if source.kind() == ErrorKind::PermissionDenied
        ));
    }
    assert_eq!(denied.image_opens.load(Ordering::Relaxed), 0);
    assert_eq!(unreadable.image_opens.load(Ordering::Relaxed), 2);
}

#[test]
fn default_load_reads_sidecars_and_preserves_the_authored_uri() {
    let mut io = SidecarIo::new(PRIMARY, document(HEX_PNG));
    let sidecar = AssetPath::new(SIDECAR).unwrap();
    io.readable_sidecar = Some(sidecar.clone());
    let report = importer().read_asset(&io, &io.primary).unwrap();
    assert_eq!(io.image_opens.load(Ordering::Relaxed), 1);
    assert_eq!(
        report.loaded_assets().collect::<Vec<_>>(),
        [&io.primary, &sidecar]
    );
    let (_, material) = surface(&report.scene);
    let binding = material.binding(TextureRole::Diffuse).unwrap();
    let image = &report.scene[report.scene[binding.texture].image];
    assert_eq!(
        image.data,
        ImageData::Encoded {
            bytes: PNG.into(),
            uri: Some("../textures/a%20paint.PNG".into()),
            media_type: Some("image/png".into()),
        }
    );
}

fn importer() -> Importer {
    Importer::default()
        .with_format(ColladaImporter)
        .with_mode(ImportMode::Strict)
}

fn options(policy: ImageLoadPolicy, max_image_bytes: u64) -> ImportOptions {
    ImportOptions::new()
        .with_mode(ImportMode::Strict)
        .with_image_load_policy(policy)
        .with_limits(ImportLimits {
            max_image_bytes,
            ..ImportLimits::default()
        })
}

fn surface(scene: &Scene) -> (&Primitive, &Material) {
    scene.validate().unwrap();
    let primitive = &scene[scene.mesh_instances[0].mesh].primitives[0];
    let material = &scene[primitive.material.unwrap()];
    assert_eq!(material.name.as_deref(), Some("Surface"));
    assert_eq!(material.legacy.as_ref().unwrap().emissive, [0.25, 0.5, 1.0]);
    (primitive, material)
}

struct SidecarIo {
    primary: AssetPath,
    source: Arc<[u8]>,
    readable_sidecar: Option<AssetPath>,
    deny_resolution: bool,
    image_opens: AtomicUsize,
    resolutions: AtomicUsize,
}

impl SidecarIo {
    fn new(primary: &str, source: String) -> Self {
        Self {
            primary: AssetPath::new(primary).unwrap(),
            source: source.into_bytes().into(),
            readable_sidecar: None,
            deny_resolution: false,
            image_opens: AtomicUsize::new(0),
            resolutions: AtomicUsize::new(0),
        }
    }

    fn primary_observation(&self) -> ObservedAsset {
        ObservedAsset::new(
            self.primary.clone(),
            AssetObservation::Loaded {
                byte_len: self.source.len() as u64,
            },
        )
    }
}

impl AssetIo for SidecarIo {
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
        if path == &self.primary {
            return Ok(AssetHandle::Bytes(self.source.clone()));
        }
        self.image_opens.fetch_add(1, Ordering::Relaxed);
        if self.readable_sidecar.as_ref() == Some(path) {
            return Ok(AssetHandle::Bytes(PNG.into()));
        }
        Err(Error::from(ErrorKind::PermissionDenied).into())
    }

    fn resolve(&self, origin: &AssetPath, reference: &str) -> Result<AssetPath, IoError> {
        self.resolutions.fetch_add(1, Ordering::Relaxed);
        if self.deny_resolution {
            return Err(IoError::ExternalDenied);
        }
        if origin.is_uri() {
            return Ok(origin.resolve_uri_same_origin(reference)?);
        }
        Ok(origin.resolve_from_file(reference)?)
    }
}

fn document(inline: &str) -> String {
    format!(
        r##"<COLLADA xmlns="http://www.collada.org/2008/03/COLLADASchema" version="1.5.0">
  <library_images>
    <image id="external"><init_from><ref>../textures/a%20paint.PNG</ref></init_from></image>
    <image id="embedded">{inline}</image>
  </library_images>
  <library_effects><effect id="fx"><profile_COMMON>
    <newparam sid="paint"><sampler2D><instance_image url="#external"/><wrap_s>MIRROR</wrap_s></sampler2D></newparam>
    <technique sid="common"><phong>
      <emission><color>0.25 0.5 1 1</color></emission>
      <diffuse><texture texture="paint" texcoord="detail"/></diffuse>
      <specular><texture texture="embedded" texcoord="UV0"/></specular>
      <shininess><float>24</float></shininess>
    </phong></technique>
  </profile_COMMON></effect></library_effects>
  <library_materials><material id="mat" name="Surface"><instance_effect url="#fx"/></material></library_materials>
  <library_geometries><geometry id="triangle"><mesh>
    <source id="positions"><float_array id="p" count="9">0 0 0  1 0 0  0 1 0</float_array>
      <technique_common><accessor source="#p" count="3" stride="3">
        <param name="X" type="float"/><param name="Y" type="float"/><param name="Z" type="float"/>
      </accessor></technique_common>
    </source>
    <source id="uv"><float_array id="u" count="6">0 0  1 0  0 1</float_array>
      <technique_common><accessor source="#u" count="3" stride="2">
        <param name="S" type="float"/><param name="T" type="float"/>
      </accessor></technique_common>
    </source>
    <vertices id="verts"><input semantic="POSITION" source="#positions"/></vertices>
    <triangles material="paintSlot" count="1">
      <input semantic="VERTEX" source="#verts" offset="0"/>
      <input semantic="TEXCOORD" source="#uv" set="0" offset="0"/>
      <input semantic="TEXCOORD" source="#uv" set="3" offset="0"/>
      <p>0 1 2</p>
    </triangles>
  </mesh></geometry></library_geometries>
  <library_visual_scenes><visual_scene id="scene"><node id="root">
    <instance_geometry url="#triangle"><bind_material><technique_common>
      <instance_material symbol="paintSlot" target="#mat">
        <bind_vertex_input semantic="detail" input_semantic="TEXCOORD" input_set="3"/>
      </instance_material>
    </technique_common></bind_material></instance_geometry>
  </node></visual_scene></library_visual_scenes>
  <scene><instance_visual_scene url="#scene"/></scene>
</COLLADA>"##
    )
}
