use baozi::{AssetPath, Exporter, Importer, MemoryAssetIo};

const GLTF: &[u8] = br#"{
  "asset":{"version":"2.0"}, "scene":0,
  "scenes":[{"nodes":[0]}], "nodes":[{"mesh":0}],
  "meshes":[{"primitives":[{"attributes":{"POSITION":0},"mode":0}]}],
  "accessors":[{"bufferView":0,"componentType":5126,"type":"VEC3","count":1,
                "min":[0,0,0],"max":[0,0,0]}],
  "bufferViews":[{"buffer":0,"byteLength":12}],
  "buffers":[{"uri":"point.bin","byteLength":12}]
}"#;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let importer = Importer::default();
    let primary = AssetPath::new("https://example.org/models/point.gltf")?;
    let mut io = MemoryAssetIo::new();
    io.insert(primary.clone(), GLTF);

    for dependency in importer.list_dependencies_asset(&io, &primary)? {
        if let Some(path) = dependency.resolved {
            // A browser host would fetch these bytes before calling read_asset.
            assert_eq!(path.as_str(), "https://example.org/models/point.bin");
            io.insert(path, vec![0; 12]);
        }
    }
    let scene = importer.read_asset(&io, &primary)?.scene;
    let (assets, report) = Exporter::default().export_to_memory("point.gltf", &scene)?;
    assert!(assets.primary.starts_with(b"{"));
    println!(
        "Exported {} sidecars as {}",
        assets.sidecars.len(),
        report.format.name
    );
    Ok(())
}
