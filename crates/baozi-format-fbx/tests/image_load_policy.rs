use std::{
    io::{Error, ErrorKind},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use baozi_core::{ImageData, Material, Primitive, Scene, TextureRole};
use baozi_format_fbx::FbxImporter;
use baozi_import::{
    AssetHandle, AssetIo, AssetObservation, AssetPath, ImageLoadPolicy, ImportLimits, ImportMode,
    ImportOptions, Importer, IoError, ObservedAsset,
};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const BASE64_PNG: &str = "iVBORw0KGgo=";
const PRIMARY: &str = "assets/models/scene.fbx";
const SIDECAR: &str = "assets/textures/paint.PNG";

#[test]
fn reference_only_keeps_resolved_images_and_embedded_bytes_without_opening_sidecars() {
    for (primary, uri) in [
        (PRIMARY, SIDECAR),
        (
            "https://example.test/assets/models/scene.fbx?v=1",
            "https://example.test/assets/textures/paint.PNG",
        ),
    ] {
        let io = SidecarIo::new(primary, document(BASE64_PNG));
        let report = importer()
            .read_asset_with(
                &io,
                &io.primary,
                &options(ImageLoadPolicy::ExternalRefOnly, PNG.len() as u64),
            )
            .unwrap();
        assert_eq!(io.image_opens.load(Ordering::Relaxed), 0);
        assert_eq!(io.resolutions.load(Ordering::Relaxed), 2);
        assert_eq!(report.observed_assets, [io.primary_observation()]);
        assert!(report.diagnostics.is_empty());

        let scene = &report.scene;
        let (primitive, material) = surface(scene);
        let diffuse = material.binding(TextureRole::Diffuse).unwrap();
        assert_eq!(diffuse.uv_set, 1);
        assert_eq!(primitive.texcoords[1].name.as_deref(), Some("Detail"));
        let external = scene[diffuse.texture].image;
        let ambient = material.binding(TextureRole::Ambient).unwrap();
        assert_eq!(scene[ambient.texture].image, external);
        assert_eq!(
            scene[external].data,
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
        assert_eq!(scene.textures.len(), 3);
        assert_eq!(scene.samplers.len(), 1);
    }
}

#[test]
fn skip_neither_resolves_sidecars_nor_decodes_inline_content() {
    let mut io = SidecarIo::new(PRIMARY, document("!!!!"));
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
    assert_eq!(primitive.texcoords[1].name.as_deref(), Some("Detail"));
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
    assert!(error.to_string().contains("invalid Base64"), "{error}");
}

#[test]
fn skip_does_not_copy_escaped_ascii_image_strings() {
    let source = document(&format!("&quot;{}", "AAAA".repeat(16 * 1024)));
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

#[test]
fn reference_only_can_resolve_without_a_backend_but_load_preserves_no_backend() {
    let source = document(BASE64_PNG);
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
    let mut denied = SidecarIo::new(PRIMARY, document(BASE64_PNG));
    denied.deny_resolution = true;
    let unreadable = SidecarIo::new(PRIMARY, document(BASE64_PNG));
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
fn default_load_reads_and_shares_the_sidecar_across_path_aliases() {
    let mut io = SidecarIo::new(PRIMARY, document(BASE64_PNG));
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
            uri: Some("../textures/paint.PNG".into()),
            media_type: Some("image/png".into()),
        }
    );
    assert_eq!(report.scene.images.len(), 2);
}

fn importer() -> Importer {
    Importer::default()
        .with_format(FbxImporter)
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
    assert_eq!(material.legacy.as_ref().unwrap().diffuse, [0.5, 0.25, 1.0]);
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
        r#"; FBX 7.4.0 project file
FBXHeaderExtension: {{ FBXVersion: 7400 }}
Objects: {{
    Model: 1, "Model::Mesh", "Mesh" {{}}
    Geometry: 2, "Geometry::Mesh", "Mesh" {{
        Vertices: *9 {{ a: 0,0,0,1,0,0,0,1,0 }}
        PolygonVertexIndex: *3 {{ a: 0,1,-3 }}
        LayerElementUV: 0 {{
            Name: "Primary"
            MappingInformationType: "ByPolygonVertex"
            ReferenceInformationType: "Direct"
            UV: *6 {{ a: 0,0,1,0,0,1 }}
        }}
        LayerElementUV: 7 {{
            Name: "Detail"
            MappingInformationType: "ByPolygonVertex"
            ReferenceInformationType: "Direct"
            UV: *6 {{ a: 1,1,0,1,1,0 }}
        }}
    }}
    Material: 3, "Material::Surface", "" {{
        ShadingModel: "phong"
        Properties70: {{ P: "DiffuseColor", "Color", "", "A", 0.5,0.25,1 }}
    }}
    Texture: 4, "Texture::Paint", "" {{
        RelativeFilename: "../textures/paint.PNG"
        Properties70: {{
            P: "UVSet", "KString", "", "", "Detail"
            P: "WrapModeU", "enum", "", "", 1
        }}
    }}
    Texture: 5, "Texture::Alias", "" {{ FileName: "../textures/./paint.PNG" }}
    Texture: 6, "Texture::Embedded", "" {{}}
    Video: 7, "Video::Embedded", "Clip" {{
        Filename: "C:\Author\original.png"
        Content: , "{inline}"
    }}
}}
Connections: {{
    C: "OO",1,0
    C: "OO",2,1
    C: "OO",3,1
    C: "OP",4,3,"DiffuseColor"
    C: "OP",5,3,"AmbientColor"
    C: "OP",6,3,"SpecularColor"
    C: "OO",7,6
}}
"#
    )
}
