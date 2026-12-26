use std::io::Cursor;

use baozi_format_usd::UsdImporter;
use baozi_import::{
    AssetDependency, AssetHandle, AssetIo, AssetPath, DependencyKind, FormatImporter,
    ImportErrorKind, ImportLimits, ImportMode, Importer, IoError, MatchConfidence, MemoryAssetIo,
    ProbeInput, SceneSummary, ZipAssetIo,
};

const PACKAGE: &[u8] = include_bytes!("../fixtures/moving_mesh.usdz");
const ROOT: Member<'_> = Member::stored("root.usda", b"#usda 1.0\ndef Xform \"World\" {}\n");
const DISCOVERY_LAYER: &[u8] = br#"#usda 1.0
(defaultPrim = "World")
def Xform "World" (prepend references = @parts/panel.usda@) {
    custom asset paint = @textures/paint.png@
    custom asset mask = @textures/paint.png@
}
"#;

fn importer(mode: ImportMode) -> Importer {
    Importer::default().with_format(UsdImporter).with_mode(mode)
}

#[test]
fn probe_accepts_mixed_case_usd_extensions_without_a_signature() {
    for extension in ["USD", "UsDa", "USDC", "UsDz"] {
        let probe = ProbeInput::new(b"", Some(extension), None);
        assert_eq!(
            UsdImporter.can_read(&probe),
            MatchConfidence::ExtensionOnly,
            "{extension}"
        );
    }
}

#[test]
fn probe_recognizes_zip_signature_with_an_uppercase_usdz_extension() {
    let probe = ProbeInput::new(&PACKAGE[..4], Some("USDZ"), Some(PACKAGE.len() as u64));
    assert_eq!(UsdImporter.can_read(&probe), MatchConfidence::High);
}

#[test]
fn explicit_format_detects_usdz_without_the_package_suffix() {
    let importer = importer(ImportMode::Strict);
    let named = importer.read_bytes("model.usdz", PACKAGE).unwrap();
    let options = importer.options().clone().with_format_id("usd");
    let forced = importer
        .read_bytes_with("blob.bin", PACKAGE, &options)
        .unwrap();

    assert_eq!(forced.scene, named.scene);
    assert_eq!(forced.diagnostics, named.diagnostics);
}

#[test]
fn usd_package_preserves_transform_and_skeletal_clip_names() {
    let importer = importer(ImportMode::Strict);
    for (layer, clip_name, rate) in [
        (
            include_str!("../fixtures/moving_mesh.usda"),
            "moving_panel",
            24,
        ),
        (
            include_str!("../fixtures/animated_skin.usda"),
            "katana_stance",
            20,
        ),
    ] {
        for (documentation, expected) in [(clip_name, Some(clip_name)), ("", None)] {
            let root = layer.replacen(
                "(\n    defaultPrim",
                &format!("(\n    documentation = \"  {documentation}  \"\n    defaultPrim"),
                1,
            );
            let package = zip(&[Member::stored(ROOT.name, root.as_bytes())]);
            let report = importer.read_bytes("animation.usdz", &package).unwrap();
            let [clip] = report.scene.animations.as_slice() else {
                panic!("expected one clip for {clip_name}");
            };
            assert!(!clip.channels.is_empty());
            assert_eq!(clip.name.as_deref(), expected, "{clip_name}");
        }
        let root = format!(
            "#usda 1.0\n(\n    subLayers = [@animation.usda@]\n    timeCodesPerSecond = {rate}\n)\n"
        );
        let sublayer = layer.replacen(
            "(\n    defaultPrim",
            "(\n    documentation = \"Sublayer documentation\"\n    defaultPrim",
            1,
        );
        let package = zip(&[
            Member::stored(ROOT.name, root.as_bytes()),
            Member::stored("animation.usda", sublayer.as_bytes()),
        ]);
        let report = importer.read_bytes("animation.usdz", &package).unwrap();
        assert_eq!(report.scene.animations.len(), 1);
        assert_eq!(report.scene.animations[0].name, None);
    }
}

#[test]
fn explicit_format_detects_a_seekable_usdz_stream() {
    struct StreamedPackage;

    impl AssetIo for StreamedPackage {
        fn open(&self, _: &AssetPath) -> Result<AssetHandle, IoError> {
            Ok(AssetHandle::Stream(Box::new(Cursor::new(PACKAGE))))
        }
    }

    let importer = importer(ImportMode::Strict);
    let options = importer.options().clone().with_format_id("usd");
    let path = AssetPath::new("blob.bin").unwrap();
    let report = importer
        .read_asset_with(&StreamedPackage, &path, &options)
        .unwrap();
    assert_eq!(report.scene.name.as_deref(), Some("World"));
    assert!(report.loaded_assets().eq([&path]));
    assert!(report.diagnostics.is_empty());
}

#[test]
fn concrete_layer_suffixes_still_require_their_layer_encoding() {
    let importer = importer(ImportMode::Strict);
    let options = importer.options().clone().with_format_id("usd");

    for name in ["model.usda", "model.USDC"] {
        let error = importer
            .read_bytes_with(name, PACKAGE, &options)
            .unwrap_err();
        assert!(
            error.to_string().contains("encoding does not match"),
            "{error}"
        );
    }
}

#[test]
fn generic_zip_magic_does_not_select_usd() {
    let bytes = zip(&[Member::stored("data.txt", b"ordinary ZIP member")]);
    let importer = importer(ImportMode::Strict);
    for name in ["archive.zip", "archive"] {
        let error = importer.read_bytes(name, &bytes).unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::UnknownFormat(_)));
    }
}

#[test]
fn compressed_and_misaligned_files_are_rejected_even_when_unused() {
    let image = Member::stored("preview.png", b"unused image payload");
    let compressed = zip(&[
        ROOT,
        Member {
            deflate: true,
            ..image
        },
    ]);
    let ordinary_zip =
        ZipAssetIo::from_bytes(compressed.as_slice().into(), &ImportLimits::default()).unwrap();
    let AssetHandle::Bytes(payload) = ordinary_zip
        .open(&AssetPath::new(image.name).unwrap())
        .unwrap()
    else {
        panic!("expected buffered ZIP member");
    };
    assert_eq!(payload.as_ref(), image.bytes);
    assert_rejected(&compressed, "must use Stored compression");

    let misaligned = zip(&[
        ROOT,
        Member {
            align: false,
            ..image
        },
    ]);
    assert_rejected(&misaligned, "is not aligned");
}

#[test]
fn the_first_file_must_be_a_layer_with_matching_encoding() {
    let wrong_first = zip(&[Member::stored("preview.png", b"image bytes"), ROOT]);
    assert_rejected(&wrong_first, "first USDZ member must be a USD layer");

    let wrong_encoding = zip(&[Member::stored("root.usdc", ROOT.bytes)]);
    assert_rejected(&wrong_encoding, "encoding does not match");
}

#[test]
fn unsupported_member_types_and_nested_packages_are_rejected() {
    for member in [
        Member::stored("notes.txt", b"notes"),
        Member::stored("parts/nested.usdz", PACKAGE),
    ] {
        assert_rejected(&zip(&[ROOT, member]), "unsupported USDZ member type");
    }
}

#[test]
fn an_archive_member_cannot_escape_the_package_root() {
    let bytes = zip(&[ROOT, Member::stored("../outside.usda", ROOT.bytes)]);
    assert_rejected(&bytes, "outside the filesystem root");
}

#[test]
fn a_package_reference_cannot_escape_to_the_host_backend() {
    let layer = br#"#usda 1.0
def Xform "World" (prepend references = @../outside.usda@) {}
"#;
    let path = AssetPath::new("models/model.usdz").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(path.clone(), zip(&[Member::stored(ROOT.name, layer)]));
    io.insert(AssetPath::new("outside.usda").unwrap(), ROOT.bytes);

    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let error = importer(mode).read_asset(&io, &path).unwrap_err();
        assert!(
            matches!(error.io_error(), Some(IoError::OutsideRoot)),
            "{error}"
        );
    }
}

fn textured_layer(reference: &str) -> String {
    format!(
        r#"#usda 1.0
def Material "Paint" {{
    token outputs:surface.connect = </Paint/Surface.outputs:surface>
    def Shader "Surface" {{
        uniform token info:id = "UsdPreviewSurface"
        color3f inputs:diffuseColor.connect = </Paint/Image.outputs:rgb>
        token outputs:surface
    }}
    def Shader "Image" {{
        uniform token info:id = "UsdUVTexture"
        asset inputs:file = @{reference}@
        float3 outputs:rgb
    }}
}}
def Mesh "Triangle" {{
    uniform token subdivisionScheme = "none"
    point3f[] points = [(0, 0, 0), (1, 0, 0), (0, 1, 0)]
    int[] faceVertexCounts = [3]
    int[] faceVertexIndices = [0, 1, 2]
    texCoord2f[] primvars:st = [(0, 0), (1, 0), (0, 1)] (interpolation = "vertex")
    rel material:binding = </Paint>
}}
"#
    )
}

#[test]
fn a_package_texture_cannot_escape_to_the_host_backend() {
    let layer = textured_layer("../secret.png");
    let path = AssetPath::new("models/model.usdz").unwrap();
    let mut io = MemoryAssetIo::new();
    io.insert(
        path.clone(),
        zip(&[Member::stored(ROOT.name, layer.as_bytes())]),
    );

    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let error = importer(mode).read_asset(&io, &path).unwrap_err();
        assert!(
            matches!(error.kind(), ImportErrorKind::Asset { path, .. } if path.as_str() == ROOT.name),
            "{mode:?}: {error}"
        );
        assert!(
            matches!(error.io_error(), Some(IoError::OutsideRoot)),
            "{mode:?}: {error}"
        );
    }
}

#[test]
fn missing_package_texture_is_recoverable_only_in_lenient_mode() {
    let layer = textured_layer("missing.png");
    let bytes = zip(&[Member::stored(ROOT.name, layer.as_bytes())]);
    let error = importer(ImportMode::Strict)
        .read_bytes("model.usdz", &bytes)
        .unwrap_err();
    assert!(error.is_not_found(), "{error}");
    assert!(
        matches!(error.kind(), ImportErrorKind::Asset { path, .. } if path.as_str() == "missing.png"),
        "{error}"
    );

    let report = importer(ImportMode::Lenient)
        .read_bytes("model.usdz", &bytes)
        .unwrap();
    assert_eq!(report.diagnostics.len(), 1);
    assert_eq!(report.diagnostics[0].code, "usd.texture_asset");
    assert!(report.scene.materials[0].bindings.is_empty());
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn filesystem_texture_io_denials_are_fatal_in_both_modes() {
    use std::{fs, mem::discriminant, path::PathBuf, time::SystemTime};

    use baozi_import::{ExternalRefPolicy, FsAssetIo};

    struct Cleanup(PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    let tick = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let directory = std::env::temp_dir().join(format!("baozi-usd-{}-{tick}", std::process::id()));
    fs::create_dir(&directory).unwrap();
    let root = Cleanup(directory);
    fs::create_dir(root.0.join("directory.png")).unwrap();
    let path = AssetPath::new(ROOT.name).unwrap();

    for (reference, policy, source) in [
        (
            "paint.png",
            ExternalRefPolicy::Deny,
            IoError::ExternalDenied,
        ),
        (
            "../secret.png",
            ExternalRefPolicy::SameRoot,
            IoError::OutsideRoot,
        ),
        (
            "directory.png",
            ExternalRefPolicy::SameRoot,
            IoError::UnsupportedPath,
        ),
    ] {
        fs::write(root.0.join(ROOT.name), textured_layer(reference)).unwrap();
        let io = FsAssetIo::new(&root.0).with_policy(policy);
        for mode in [ImportMode::Strict, ImportMode::Lenient] {
            let error = importer(mode).read_asset(&io, &path).unwrap_err();
            assert_eq!(
                error.io_error().map(discriminant),
                Some(discriminant(&source)),
                "{mode:?}: {error}"
            );
            match source {
                IoError::UnsupportedPath => assert!(
                    matches!(error.kind(), ImportErrorKind::Asset { path, .. } if path.as_str() == reference),
                    "{mode:?}: {error}"
                ),
                _ => assert!(
                    matches!(error.kind(), ImportErrorKind::Reference { origin, reference: name, .. }
                        if origin == &path && name == reference),
                    "{mode:?}: {error}"
                ),
            }
        }
    }
}

#[test]
fn package_discovery_lists_the_root_scene_and_keeps_dependencies_internal() {
    let panel = br#"#usda 1.0
(defaultPrim = "Panel")
def Xform "Panel" { def Xform "Attached" {} }
"#;
    let bytes = zip(&[
        Member::stored("layers/root.usd", DISCOVERY_LAYER),
        Member::stored("layers/parts/panel.usda", panel),
        Member::stored("layers/textures/paint.png", b"unused image bytes"),
    ]);
    let importer = importer(ImportMode::Strict);
    for name in ["model.usdz", "model.usd"] {
        assert_eq!(
            importer.list_scenes_bytes(name, &bytes).unwrap(),
            [SceneSummary::new(0, Some("World".into()), true)]
        );
        assert!(
            importer
                .list_dependencies_bytes(name, &bytes)
                .unwrap()
                .is_empty()
        );
        let report = importer.read_bytes(name, &bytes).unwrap();
        assert!(
            report
                .scene
                .nodes
                .iter()
                .any(|node| node.name.as_deref() == Some("Attached"))
        );
        assert!(report.loaded_assets().eq([&AssetPath::new(name).unwrap()]));
    }
}

#[test]
fn standalone_discovery_reports_resolved_and_deduplicated_dependencies() {
    let dependencies = importer(ImportMode::Strict)
        .list_dependencies_bytes("models/root.usda", DISCOVERY_LAYER)
        .unwrap();
    assert_eq!(
        dependencies,
        [
            AssetDependency::new(
                "parts/panel.usda",
                Some(AssetPath::new("models/parts/panel.usda").unwrap()),
                DependencyKind::ModelPart,
                true,
            ),
            AssetDependency::new(
                "textures/paint.png",
                Some(AssetPath::new("models/textures/paint.png").unwrap()),
                DependencyKind::Image,
                false,
            ),
        ]
    );
}

#[test]
fn forced_package_import_shares_archive_file_and_byte_limits() {
    let bytes = zip(&[ROOT, Member::stored("preview.png", b"image bytes")]);
    for limits in [
        ImportLimits::default().with_max_files(1),
        ImportLimits::default().with_max_total_bytes(bytes.len() as u64),
    ] {
        let importer = importer(ImportMode::Strict).with_limits(limits);
        let options = importer.options().clone().with_format_id("usd");
        for error in [
            importer.read_bytes("model.usdz", &bytes).unwrap_err(),
            importer
                .read_bytes_with("blob.bin", &bytes, &options)
                .unwrap_err(),
        ] {
            assert!(
                matches!(error.kind(), ImportErrorKind::LimitExceeded { .. }),
                "{error}"
            );
        }
    }
}

fn assert_rejected(bytes: &[u8], message: &str) {
    for mode in [ImportMode::Strict, ImportMode::Lenient] {
        let importer = importer(mode);
        let options = importer.options().clone().with_format_id("usd");
        for error in [
            importer.read_bytes("model.usdz", bytes).unwrap_err(),
            importer
                .read_bytes_with("blob.bin", bytes, &options)
                .unwrap_err(),
            importer.list_scenes_bytes("model.usdz", bytes).unwrap_err(),
            importer
                .list_dependencies_bytes("model.usdz", bytes)
                .unwrap_err(),
        ] {
            assert!(
                matches!(error.kind(), ImportErrorKind::InvalidData { .. }),
                "{error}"
            );
            assert!(error.to_string().contains(message), "{error}");
        }
    }
}

struct Member<'a> {
    name: &'a str,
    bytes: &'a [u8],
    align: bool,
    deflate: bool,
}

impl<'a> Member<'a> {
    const fn stored(name: &'a str, bytes: &'a [u8]) -> Self {
        Self {
            name,
            bytes,
            align: true,
            deflate: false,
        }
    }
}

// Builds small, single-disk ZIPs with no data descriptors. The local extra field supplies padding.
fn zip(members: &[Member<'_>]) -> Vec<u8> {
    let mut archive = Vec::new();
    let mut directory = Vec::new();
    for member in members {
        let name = member.name.as_bytes();
        let offset = u32::try_from(archive.len()).unwrap();
        let data_offset = archive.len() + 30 + name.len();
        let extra_len = if member.align && !data_offset.is_multiple_of(64) {
            (data_offset + 4).next_multiple_of(64) - data_offset
        } else {
            0
        };

        let mut deflated = Vec::new();
        let (method, payload) = if member.deflate {
            // BFINAL=1 and BTYPE=00 encode one final uncompressed DEFLATE block.
            let len = u16::try_from(member.bytes.len()).unwrap();
            deflated.push(1);
            deflated.extend(len.to_le_bytes());
            deflated.extend((!len).to_le_bytes());
            deflated.extend_from_slice(member.bytes);
            (8u16, deflated.as_slice())
        } else {
            (0u16, member.bytes)
        };

        let mut fields = [0; 24];
        fields[0..2].copy_from_slice(&20u16.to_le_bytes()); // Version needed.
        fields[4..6].copy_from_slice(&method.to_le_bytes());
        fields[8..10].copy_from_slice(&0x21u16.to_le_bytes()); // Jan 1, 1980.
        fields[10..14].copy_from_slice(&crc32(member.bytes).to_le_bytes());
        fields[14..18].copy_from_slice(&u32::try_from(payload.len()).unwrap().to_le_bytes());
        fields[18..22].copy_from_slice(&u32::try_from(member.bytes.len()).unwrap().to_le_bytes());
        fields[22..24].copy_from_slice(&u16::try_from(name.len()).unwrap().to_le_bytes());

        archive.extend_from_slice(b"PK\x03\x04");
        archive.extend(fields);
        archive.extend(u16::try_from(extra_len).unwrap().to_le_bytes());
        archive.extend_from_slice(name);
        if extra_len != 0 {
            archive.extend(0x1986u16.to_le_bytes());
            archive.extend(u16::try_from(extra_len - 4).unwrap().to_le_bytes());
            archive.resize(archive.len() + extra_len - 4, 0);
        }
        archive.extend_from_slice(payload);

        directory.extend_from_slice(b"PK\x01\x02\x14\x00");
        directory.extend(fields);
        directory.extend([0; 12]);
        directory.extend(offset.to_le_bytes());
        directory.extend_from_slice(name);
    }
    let offset = u32::try_from(archive.len()).unwrap();
    let directory_len = u32::try_from(directory.len()).unwrap();
    let count = u16::try_from(members.len()).unwrap();
    archive.extend(directory);
    archive.extend_from_slice(b"PK\x05\x06\x00\x00\x00\x00");
    archive.extend(count.to_le_bytes());
    archive.extend(count.to_le_bytes());
    archive.extend(directory_len.to_le_bytes());
    archive.extend(offset.to_le_bytes());
    archive.extend([0; 2]);
    archive
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ if crc & 1 == 0 { 0 } else { 0xedb8_8320 };
        }
    }
    !crc
}
