use baozi::io::AssetHandle;
use baozi::{
    AssetIo, AssetPath, ExportMode, Exporter, ImportMode, Importer, IoError, MemoryAssetIo,
};

const GLTF: &[u8] = br#"{
  "asset":{"version":"2.0"}, "scene":0,
  "scenes":[{"nodes":[0]}], "nodes":[{"mesh":0}],
  "meshes":[{"primitives":[{"attributes":{"POSITION":0},"mode":0}]}],
  "accessors":[{"bufferView":0,"componentType":5126,"type":"VEC3","count":1,
                "min":[0,0,0],"max":[0,0,0]}],
  "bufferViews":[{"buffer":0,"byteLength":12}],
  "buffers":[{"uri":"point.bin","byteLength":12}]
}"#;

#[derive(Default)]
struct BrowserAssets(MemoryAssetIo);

impl AssetIo for BrowserAssets {
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
        self.0.open(path)
    }

    fn resolve(&self, origin: &AssetPath, reference: &str) -> Result<AssetPath, IoError> {
        Ok(origin.resolve_uri_same_origin(reference)?)
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let importer = Importer::default().with_mode(ImportMode::Strict);
    let primary = AssetPath::new("https://example.org/models/point.gltf")?;
    let mut io = BrowserAssets::default();
    io.0.insert(primary.clone(), GLTF);

    for dependency in importer.list_dependencies_asset(&io, &primary)? {
        let path = dependency.resolved.ok_or(IoError::ExternalDenied)?;
        assert_eq!(path.as_str(), "https://example.org/models/point.bin");
        // A browser supplies these bytes via fetch before the synchronous import.
        io.0.insert(path, vec![0; 12]);
    }
    let scene = importer.read_asset(&io, &primary)?.scene;
    let (assets, report) = Exporter::default()
        .with_mode(ExportMode::Strict)
        .export_to_memory("point.glb", &scene)?;
    assert!(assets.primary.starts_with(b"glTF"));
    assert!(assets.sidecars.is_empty());
    println!(
        "Exported {} bytes as {}",
        assets.primary.len(),
        report.format.name
    );
    Ok(())
}
