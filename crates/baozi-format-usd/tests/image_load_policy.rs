use std::sync::Mutex;

use baozi_core::{ImageData, TextureAddressMode, TextureRole};
use baozi_format_usd::UsdImporter;
use baozi_import::{
    AssetHandle, AssetIo, AssetPath, ImageLoadPolicy, ImportErrorKind, ImportLimits, ImportMode,
    ImportReport, Importer, IoError, MemoryAssetIo,
};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\x0dIDAT\x78\x9c\x63\x50\x75\x68\x38\0\0\x03\x19\x01\xa6\xbe\xad\x8e\xd3\0\0\0\0IEND\xae\x42\x60\x82";
const INLINE: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGNQdWg4AAADGQGmvq2O0wAAAABJRU5ErkJggg==";
const PACKAGE: &str = "models/chair.usdz";
const PACKAGE_ROOT: &str = "layers/chair.usda";
const PACKAGE_IMAGE: &str = "textures/Paint.PNG";

#[derive(Default)]
struct CountingIo {
    assets: MemoryAssetIo,
    opens: Mutex<Vec<AssetPath>>,
}

impl CountingIo {
    fn with(mut self, path: &str, bytes: &[u8]) -> Self {
        self.assets.insert(AssetPath::new(path).unwrap(), bytes);
        self
    }

    fn assert_only_primary(&self, source: &AssetPath, report: &ImportReport) {
        assert_eq!(
            self.opens.lock().unwrap().as_slice(),
            std::slice::from_ref(source)
        );
        assert_eq!(report.observed_assets.len(), 1);
        assert_eq!(report.loaded_assets().next(), Some(source));
        assert!(report.missing_assets().next().is_none());
        assert!(report.failed_assets().next().is_none());
    }
}

impl AssetIo for CountingIo {
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
        self.opens.lock().unwrap().push(path.clone());
        self.assets.open(path)
    }

    fn resolve(&self, origin: &AssetPath, reference: &str) -> Result<AssetPath, IoError> {
        self.assets.resolve(origin, reference)
    }
}

fn importer(mode: ImportMode) -> Importer {
    Importer::default().with_format(UsdImporter).with_mode(mode)
}

fn no_image_bytes() -> ImportLimits {
    ImportLimits {
        max_image_bytes: 0,
        ..ImportLimits::default()
    }
}

fn layer(reference: &str, uv: bool) -> String {
    let uv = if uv {
        r#"texCoord2f[] primvars:st = [(0, 0), (1, 0), (0, 1)] (interpolation = "vertex")"#
    } else {
        ""
    };
    format!(
        r#"#usda 1.0
def Material "Paint" {{
    token outputs:surface.connect = </Paint/PBR.outputs:surface>
    def Shader "PBR" {{
        uniform token info:id = "UsdPreviewSurface"
        float inputs:roughness = 0.375
        color3f inputs:emissiveColor = (0, 0.25, 0)
        color3f inputs:diffuseColor.connect = </Paint/Texture.outputs:rgb>
        token outputs:surface
    }}
    def Shader "Texture" {{
        uniform token info:id = "UsdUVTexture"
        asset inputs:file = @{reference}@
        float4 inputs:fallback = (0.5, 0.5, 0.75, 1)
        float4 inputs:scale = (0.5, 1, 1, 1)
        float2 inputs:st.connect = </Paint/Reader.outputs:result>
        float3 outputs:rgb
    }}
    def Shader "Reader" {{
        uniform token info:id = "UsdPrimvarReader_float2"
        string inputs:varname = "st"
        float2 outputs:result
    }}
}}
def Mesh "Panel" {{
    uniform token subdivisionScheme = "none"
    point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
    {uv}
    rel material:binding = </Paint>
}}
"#
    )
}

fn assert_bound_texture(report: &ImportReport) -> &ImageData {
    let scene = &report.scene;
    scene.validate().unwrap();
    let primitive = &scene.meshes[0].primitives[0];
    let material = &scene[primitive.material.unwrap()];
    let binding = material.binding(TextureRole::BaseColor).unwrap();
    let texture = &scene[binding.texture];
    assert_eq!(
        scene[texture.sampler.unwrap()].address_u,
        TextureAddressMode::ClampToBorder
    );
    assert_eq!(scene.images.len(), 1);
    &scene[texture.image].data
}

fn assert_external(report: &ImportReport, expected: &str, mime: Option<&str>) {
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    let ImageData::External { uri, media_type } = assert_bound_texture(report) else {
        panic!("expected an external image");
    };
    assert_eq!(uri, expected);
    assert_eq!(media_type.as_deref(), mime);
}

fn assert_skipped(report: &ImportReport) {
    assert!(report.diagnostics.is_empty(), "{:?}", report.diagnostics);
    let scene = &report.scene;
    scene.validate().unwrap();
    assert!(scene.images.is_empty());
    assert!(scene.textures.is_empty());
    assert!(scene.samplers.is_empty());
    let primitive = &scene.meshes[0].primitives[0];
    assert_eq!(primitive.positions.len(), 3);
    assert_eq!(primitive.indices.as_deref(), Some(&[0, 1, 2][..]));
    let material = &scene[primitive.material.unwrap()];
    assert!(material.bindings.is_empty());
    assert_eq!(material.name.as_deref(), Some("Paint"));
    assert_eq!(material.emissive, [0.0, 0.25, 0.0]);
    let factors = material.pbr_metallic_roughness.unwrap();
    assert_eq!(factors.roughness, 0.375);
    assert_eq!(factors.base_color, [0.25, 0.5, 0.75, 1.0]);
}

#[test]
fn default_load_still_opens_relative_sidecars() {
    let path = AssetPath::new("models/chair.usda").unwrap();
    let io = CountingIo::default()
        .with(path.as_str(), layer("./Paint.PNG", true).as_bytes())
        .with("models/Paint.PNG", PNG);
    let report = importer(ImportMode::Strict).read_asset(&io, &path).unwrap();
    let ImageData::Encoded {
        bytes,
        media_type,
        uri,
    } = assert_bound_texture(&report)
    else {
        panic!("expected an encoded image");
    };
    assert_eq!(bytes.as_ref(), PNG);
    assert_eq!(media_type.as_deref(), Some("image/png"));
    assert_eq!(uri.as_deref(), Some("./Paint.PNG"));
    let image_path = AssetPath::new("models/Paint.PNG").unwrap();
    assert_eq!(
        *io.opens.lock().unwrap(),
        [path.clone(), image_path.clone()]
    );
    assert!(report.loaded_assets().eq([&path, &image_path]));
}

#[test]
fn reference_only_keeps_standalone_uris_without_opening_them() {
    for (origin, reference, uri, mime) in [
        (
            "https://assets.example.test/kit/models/chair.usda?rev=1",
            "../textures/Paint%20One.PNG?rev=2#view",
            "https://assets.example.test/kit/textures/Paint%20One.PNG?rev=2#view",
            Some("image/png"),
        ),
        (
            "models/chair.usda",
            "https://cdn.example.test/Paint%2BOne.JPEG?version=2#frame",
            "https://cdn.example.test/Paint%2BOne.JPEG?version=2#frame",
            Some("image/jpeg"),
        ),
        (
            "models/chair.usda",
            "/library/Paint.opaque",
            "/library/Paint.opaque",
            None,
        ),
        (
            "models/chair.usda",
            "./Paint.PNG",
            "models/Paint.PNG",
            Some("image/png"),
        ),
    ] {
        let path = AssetPath::new(origin).unwrap();
        let io = CountingIo::default().with(origin, layer(reference, true).as_bytes());
        let report = importer(ImportMode::Strict)
            .with_image_load_policy(ImageLoadPolicy::ExternalRefOnly)
            .with_limits(no_image_bytes())
            .read_asset(&io, &path)
            .unwrap();
        io.assert_only_primary(&path, &report);
        assert_external(&report, uri, mime);
    }
}

#[test]
fn nonloading_policies_still_import_referenced_material_layers() {
    let source = AssetPath::new("models/chair.usda").unwrap();
    let part = AssetPath::new("models/layers/panel.usda").unwrap();
    let root = br#"#usda 1.0
def Xform "Assembly" (prepend references = @layers/panel.usda@</Part>) {}
"#;
    let child = layer("./Paint.PNG", true);
    let child = format!(
        "#usda 1.0\ndef Xform \"Part\" {{ {} }}",
        child
            .strip_prefix("#usda 1.0\n")
            .unwrap()
            .replace("</Paint", "</Part/Paint")
    );
    for policy in [ImageLoadPolicy::ExternalRefOnly, ImageLoadPolicy::Skip] {
        let io = CountingIo::default()
            .with(source.as_str(), root)
            .with(part.as_str(), child.as_bytes());
        let report = importer(ImportMode::Strict)
            .with_image_load_policy(policy)
            .read_asset(&io, &source)
            .unwrap();
        assert_eq!(*io.opens.lock().unwrap(), [source.clone(), part.clone()]);
        assert_eq!(report.observed_assets.len(), 2);
        assert!(report.loaded_assets().eq([&source, &part]));
        if policy == ImageLoadPolicy::ExternalRefOnly {
            assert_external(&report, "models/layers/Paint.PNG", Some("image/png"));
        } else {
            assert_skipped(&report);
        }
    }
}

#[test]
fn skip_keeps_the_material_graph_fallback_without_requiring_texture_coordinates() {
    let source = layer("./missing.png", false);
    let path = AssetPath::new("models/chair.usda").unwrap();
    let io = CountingIo::default().with(path.as_str(), source.as_bytes());
    let importer = importer(ImportMode::Strict)
        .with_image_load_policy(ImageLoadPolicy::Skip)
        .with_limits(no_image_bytes());
    let report = importer.read_asset(&io, &path).unwrap();
    io.assert_only_primary(&path, &report);
    assert_skipped(&report);
    assert!(report.scene.meshes[0].primitives[0].texcoords.is_empty());

    let broken = source.replace(
        "/Paint/PBR.outputs:surface",
        "/Paint/Absent.outputs:surface",
    );
    let error = importer
        .read_bytes(path.as_str(), broken.as_bytes())
        .unwrap_err();
    assert!(error.to_string().contains("cannot resolve /Paint/Absent"));
}

#[test]
fn skip_omits_connected_normal_and_occlusion_without_treating_them_as_constants() {
    let source = layer("./color.png", true)
        .replace(
            "float inputs:roughness = 0.375",
            "float inputs:roughness = 0.375\n\
             normal3f inputs:normal.connect = </Paint/Maps.outputs:rgb>\n\
             float inputs:occlusion.connect = </Paint/Maps.outputs:a>",
        )
        .replace(
            r#"def Shader "Reader""#,
            r#"def Shader "Maps" {
        uniform token info:id = "UsdUVTexture"
        asset inputs:file = @./maps.png@
        float4 inputs:scale = (2, 2, 2, 1)
        float4 inputs:bias = (-1, -1, -1, 0)
        float4 inputs:fallback = (0.5, 0.5, 0.5, 0.25)
        token inputs:sourceColorSpace = "raw"
        float2 inputs:st.connect = </Paint/Reader.outputs:result>
        float3 outputs:rgb
        float outputs:a
    }
    def Shader "Reader""#,
        );
    let path = AssetPath::new("models/chair.usda").unwrap();
    let io = CountingIo::default().with(path.as_str(), source.as_bytes());
    let report = importer(ImportMode::Strict)
        .with_image_load_policy(ImageLoadPolicy::Skip)
        .read_asset(&io, &path)
        .unwrap();
    io.assert_only_primary(&path, &report);
    assert_skipped(&report);
}

#[test]
fn reference_only_loads_inline_data_but_skip_does_not_decode_it() {
    let source = layer(INLINE, true);
    let path = AssetPath::new("chair.usda").unwrap();
    let io = CountingIo::default().with(path.as_str(), source.as_bytes());
    let report = importer(ImportMode::Strict)
        .with_image_load_policy(ImageLoadPolicy::ExternalRefOnly)
        .read_asset(&io, &path)
        .unwrap();
    io.assert_only_primary(&path, &report);
    let ImageData::Encoded {
        bytes,
        media_type,
        uri,
    } = assert_bound_texture(&report)
    else {
        panic!("expected inline encoded image bytes");
    };
    assert_eq!(bytes.as_ref(), PNG);
    assert_eq!(media_type.as_deref(), Some("image/png"));
    assert!(uri.is_none());

    let invalid = layer("data:image/png;base64,!!!!", true);
    let report = importer(ImportMode::Strict)
        .with_image_load_policy(ImageLoadPolicy::Skip)
        .with_limits(no_image_bytes())
        .read_bytes(path.as_str(), invalid.as_bytes())
        .unwrap();
    assert_skipped(&report);
}

#[test]
fn nonloading_usdz_policies_do_not_read_or_leave_the_package() {
    let layer = layer("../textures/Paint.PNG", true);
    let path = AssetPath::new(PACKAGE).unwrap();
    let mut members = vec![(PACKAGE_ROOT, layer.as_bytes(), crc32(layer.as_bytes()))];
    for texture_member in [Some((PACKAGE_IMAGE, PNG, crc32(PNG) ^ 1)), None] {
        members.extend(texture_member);
        let package = stored_zip(&members);
        let io = || {
            CountingIo::default()
                .with(PACKAGE, &package)
                .with(PACKAGE_IMAGE, PNG)
        };
        if texture_member.is_some() {
            let error = importer(ImportMode::Strict)
                .read_asset(&io(), &path)
                .unwrap_err();
            assert!(
                matches!(error.kind(), ImportErrorKind::Asset { path, .. } if path.as_str() == PACKAGE_IMAGE),
                "{error}"
            );
            assert!(!error.is_not_found());
        }
        for policy in [ImageLoadPolicy::ExternalRefOnly, ImageLoadPolicy::Skip] {
            let io = io();
            let report = importer(ImportMode::Strict)
                .with_image_load_policy(policy)
                .with_limits(no_image_bytes())
                .read_asset(&io, &path)
                .unwrap();
            io.assert_only_primary(&path, &report);
            match policy {
                ImageLoadPolicy::ExternalRefOnly => assert_external(
                    &report,
                    "models/chair.usdz[textures/Paint.PNG]",
                    Some("image/png"),
                ),
                ImageLoadPolicy::Skip => assert_skipped(&report),
                _ => unreachable!(),
            }
        }
        members.truncate(1);
    }
}

#[test]
fn a_usdz_texture_cannot_redirect_reference_only_into_the_host_namespace() {
    let url = "https://cdn.example.test/Paint.PNG";
    let source = layer(url, true);
    let package = stored_zip(&[(PACKAGE_ROOT, source.as_bytes(), crc32(source.as_bytes()))]);
    let path = AssetPath::new(PACKAGE).unwrap();
    let backend = || CountingIo::default().with(PACKAGE, &package).with(url, PNG);
    let io = backend();
    let error = importer(ImportMode::Strict)
        .with_image_load_policy(ImageLoadPolicy::ExternalRefOnly)
        .read_asset(&io, &path)
        .unwrap_err();
    assert!(!error.is_not_found());
    assert_eq!(
        io.opens.lock().unwrap().as_slice(),
        std::slice::from_ref(&path)
    );

    let io = backend();
    let report = importer(ImportMode::Lenient)
        .with_image_load_policy(ImageLoadPolicy::ExternalRefOnly)
        .read_asset(&io, &path)
        .unwrap();
    io.assert_only_primary(&path, &report);
    assert!(report.scene.images.is_empty());
    assert_eq!(report.diagnostics[0].code, "usd.texture_asset");
}

fn stored_zip(members: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let mut zip = Vec::new();
    let mut directory = Vec::new();
    for &(name, bytes, crc) in members {
        let offset = u32::try_from(zip.len()).unwrap();
        let data_offset = zip.len() + 30 + name.len();
        let extra = (data_offset + 4).next_multiple_of(64) - data_offset;
        let size = u32::try_from(bytes.len()).unwrap().to_le_bytes();
        let name_len = u16::try_from(name.len()).unwrap().to_le_bytes();
        let mut entry = Vec::from(b"\x14\x00\x00\x00\x00\x00\x00\x00\x21\x00");
        entry.extend(crc.to_le_bytes());
        entry.extend(size);
        entry.extend(size);
        entry.extend(name_len);
        zip.extend(b"PK\x03\x04");
        zip.extend_from_slice(&entry);
        zip.extend(u16::try_from(extra).unwrap().to_le_bytes());
        zip.extend(name.as_bytes());
        zip.extend(b"\x86\x19");
        zip.extend(u16::try_from(extra - 4).unwrap().to_le_bytes());
        zip.resize(zip.len() + extra - 4, 0);
        zip.extend(bytes);

        directory.extend(b"PK\x01\x02\x14\x00");
        directory.extend(entry);
        directory.extend([0; 12]);
        directory.extend(offset.to_le_bytes());
        directory.extend(name.as_bytes());
    }
    let offset = u32::try_from(zip.len()).unwrap();
    let length = u32::try_from(directory.len()).unwrap();
    let count = u16::try_from(members.len()).unwrap().to_le_bytes();
    zip.extend(directory);
    zip.extend(b"PK\x05\x06\x00\x00\x00\x00");
    zip.extend(count);
    zip.extend(count);
    zip.extend(length.to_le_bytes());
    zip.extend(offset.to_le_bytes());
    zip.extend([0, 0]);
    zip
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = 0u32.wrapping_sub(crc & 1);
            crc = (crc >> 1) ^ (0xedb8_8320 & mask);
        }
    }
    !crc
}
