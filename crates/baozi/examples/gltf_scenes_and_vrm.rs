use baozi::formats::gltf::{GltfOptions, GltfSceneSelection, VrmMetadata};
use baozi::{ImportOptions, Importer};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let document = br#"{
      "asset":{"version":"2.0"}, "scene":0,
      "scenes":[{"name":"Preview"},{"name":"Avatar","nodes":[0]}],
      "nodes":[{"name":"Hip joint"}],
      "extensionsUsed":["VRMC_vrm"],
      "extensions":{"VRMC_vrm":{
        "specVersion":"1.0", "humanoid":{"humanBones":{"hips":{"node":0}}}
      }}
    }"#;
    let importer = Importer::default();
    let options = ImportOptions::new().with_format_id("gltf");
    let scenes = importer.list_scenes_bytes_with("avatar.asset", document, &options)?;
    let options = options.with_option(GltfOptions {
        scene_selection: GltfSceneSelection::Index(scenes[1].index),
        ..Default::default()
    });
    let report = importer.read_bytes_with("avatar.asset", document, &options)?;
    if let Some(vrm) = VrmMetadata::from_scene(&report.scene)
        && let Some(hips) = vrm.human_bone("hips")
    {
        println!("Avatar hips reference node {hips}");
    }
    Ok(())
}
