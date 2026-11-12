use baozi_import::{
    ImportOperationControl, ImportRequest, MetadataOwnerRef, MetadataValueRef, OptionCompileLimits,
    RegistryBuildLimits, RegistryBuilder, SceneSnapshotLimits, SourceObjectKind,
    SourceObjectLocatorRef,
};
use baozi_io::AssetPath;

const DOCUMENT_EXTRAS: &str = r#"{ "标签" : [-0, 184467440737095516160, "\u0061"] }"#;
const SCENE_ROW: &str = r#"{"nodes":[0],"extras":[]}"#;
const NODE_ROW: &str = r#"{"name":"节点","camera":0,"extr\u0061s":false}"#;
const CAMERA_ROW: &str = r#"{"type":"perspective","extras":true,"perspective":{"yfov":1,"znear":0.1,"extras":{"nested":-0.00}}}"#;
const PROFILE_JSON: &str = r#"{"asset":{"version":"2.0","extras":null},"extras":{ "标签" : [-0, 184467440737095516160, "\u0061"] },"scene":0,"scenes":[{"nodes":[0],"extras":[]}],"nodes":[{"name":"节点","camera":0,"extr\u0061s":false},{"extras":"unselected"}],"cameras":[{"type":"perspective","extras":true,"perspective":{"yfov":1,"znear":0.1,"extras":{"nested":-0.00}}}]}"#;

const EXPECTED_EXTRAS: [(usize, &str, &str); 6] = [
    (0, "org.baozi.gltf:asset-extras", "null"),
    (0, "org.baozi.gltf:extras", DOCUMENT_EXTRAS),
    (1, "org.baozi.gltf:extras", "[]"),
    (2, "org.baozi.gltf:extras", "false"),
    (3, "org.baozi.gltf:extras", "true"),
    (
        3,
        "org.baozi.gltf:perspective-extras",
        r#"{"nested":-0.00}"#,
    ),
];

fn glb(json: &[u8]) -> Vec<u8> {
    let mut padded = json.to_vec();
    while !padded.len().is_multiple_of(4) {
        padded.push(b' ');
    }
    let mut output = Vec::new();
    output.extend_from_slice(b"glTF");
    output.extend_from_slice(&2_u32.to_le_bytes());
    output.extend_from_slice(&(20_u32 + padded.len() as u32).to_le_bytes());
    output.extend_from_slice(&(padded.len() as u32).to_le_bytes());
    output.extend_from_slice(b"JSON");
    output.extend_from_slice(&padded);
    output
}

fn json_base(bytes: &[u8]) -> usize {
    if bytes.starts_with(b"glTF") { 20 } else { 0 }
}

#[test]
fn public_import_preserves_literal_profiles_and_extras_after_report_drop_for_json_and_glb() {
    let mut registry = RegistryBuilder::new();
    registry.register(crate::GltfImporter).unwrap();
    let plan = registry
        .freeze(RegistryBuildLimits::default())
        .unwrap()
        .plan(&ImportRequest::new(), OptionCompileLimits::default())
        .unwrap();
    for primary in [
        PROFILE_JSON.as_bytes().to_vec(),
        glb(PROFILE_JSON.as_bytes()),
    ] {
        let base = json_base(&primary);
        let report = plan
            .read_bytes(
                AssetPath::new("literal-profile.gltf").unwrap(),
                &primary,
                ImportOperationControl::default(),
            )
            .unwrap();
        assert!(report.evidence().matches_scene(report.scene()));
        assert!(report.loss_evidence().is_empty());
        let scene = report.scene();
        let snapshot = scene
            .capture_snapshot(SceneSnapshotLimits::try_new(32 * 1024, 128, 1_000_000).unwrap())
            .unwrap();
        assert_eq!(snapshot.profile_resource_count(), 1);
        assert_eq!(snapshot.profile_source_count(), 4);
        assert_eq!(snapshot.profile_metadata_entry_count(), 6);
        let sources = scene.source_identities().collect::<Vec<_>>();
        for (source, (kind, raw)) in sources.iter().zip([
            (SourceObjectKind::Document, PROFILE_JSON),
            (SourceObjectKind::Scene, SCENE_ROW),
            (SourceObjectKind::Node, NODE_ROW),
            (SourceObjectKind::Camera, CAMERA_ROW),
        ]) {
            let SourceObjectLocatorRef::Structural(locator) = source.locator() else {
                panic!("selected glTF declaration must have a structural locator");
            };
            let offset = base + PROFILE_JSON.find(raw).unwrap();
            assert_eq!(locator.kind(), kind);
            assert_eq!(locator.parent_index(), None);
            assert_eq!(locator.index(), 0);
            assert_eq!(
                locator.byte_range(),
                offset as u64..(offset + raw.len()) as u64
            );
        }
        let mut detached = scene
            .metadata_entries()
            .map(|entry| {
                let MetadataOwnerRef::SourceObject(source) = entry.owner() else {
                    panic!("source extras have source-object owners");
                };
                let MetadataValueRef::Bytes {
                    media_type,
                    payload,
                } = entry.value()
                else {
                    panic!("source extras retain raw JSON bytes");
                };
                assert_eq!(media_type, "application/json");
                (source.index(), entry.key().to_owned(), payload.to_vec())
            })
            .collect::<Vec<_>>();
        detached.sort_unstable_by(|left, right| (left.0, &left.1).cmp(&(right.0, &right.1)));
        drop(sources);
        drop(report);
        assert_eq!(detached.len(), EXPECTED_EXTRAS.len());
        for ((owner, key, bytes), (expected_owner, expected_key, raw)) in
            detached.iter().zip(EXPECTED_EXTRAS)
        {
            assert_eq!(*owner, expected_owner);
            assert_eq!(key, expected_key);
            assert_eq!(bytes, raw.as_bytes());
        }
    }
}
