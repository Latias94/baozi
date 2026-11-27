use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::sync::Arc;

use baozi_import::{
    AssetHandle, AssetIo, AssetPath, AssetStream, ImportErrorKind, ImportLimits, ImportMode,
    IoError, SceneSummary,
};
use serde_json::json;

use super::{glb, importer, point_document};
use baozi_format_gltf::{GltfOptions, GltfSceneSelection};

#[test]
fn discovery_reports_authored_scenes_in_declaration_order_without_dependencies() {
    let mut doc = point_document();
    doc["scene"] = json!(2.0);
    doc["scenes"] = json!([
        {"name":"repeated","nodes":[0]}, {"nodes":[0]}, {"name":"repeated","nodes":[0]}
    ]);
    doc["extras"] = json!("x".repeat(128 * 1024));
    doc["buffers"] = json!([{"byteLength":12,"uri":"missing.bin"}]);
    doc["bufferViews"] = json!([{"buffer":0,"byteLength":12}]);
    doc["accessors"][0]["bufferView"] = json!(0);

    let json = serde_json::to_vec(&doc).unwrap();
    let glb = glb(&doc, &[]);
    let expected = [
        SceneSummary {
            index: 0,
            name: Some("repeated".into()),
            is_default: false,
        },
        SceneSummary {
            index: 1,
            name: None,
            is_default: false,
        },
        SceneSummary {
            index: 2,
            name: Some("repeated".into()),
            is_default: true,
        },
    ];
    let path = AssetPath::new("model.data").unwrap();
    for mode in [ImportMode::Lenient, ImportMode::Strict] {
        let importer = importer().with_mode(mode).with_option(GltfOptions {
            scene_selection: GltfSceneSelection::Index(0),
            ..Default::default()
        });
        for bytes in [json.as_slice(), glb.as_slice()] {
            let io = PrimaryOnlyIo {
                bytes: Arc::from(bytes),
                unreadable: 0..0,
                reported_len: None,
            };
            assert_eq!(importer.list_scenes_asset(&io, &path).unwrap(), expected);
            assert!(
                importer
                    .read_bytes(path.as_str(), bytes)
                    .unwrap_err()
                    .io_error()
                    .is_some()
            );
        }
    }
}

#[test]
fn discovery_does_not_promote_an_implicit_selection_to_default() {
    for names in [Vec::new(), vec!["sole"], vec!["first", "second"]] {
        let doc = json!({
            "asset": {"version":"2.0"},
            "scenes": names.iter().map(|name| json!({"name":name})).collect::<Vec<_>>(),
        });
        let expected: Vec<_> = names
            .into_iter()
            .enumerate()
            .map(|(index, name)| SceneSummary {
                index,
                name: Some(name.into()),
                is_default: false,
            })
            .collect();
        let json = serde_json::to_vec(&doc).unwrap();
        let glb = glb(&doc, &[]);
        for mode in [ImportMode::Lenient, ImportMode::Strict] {
            let importer = importer().with_mode(mode);
            assert_eq!(
                importer.list_scenes_bytes("model.gltf", &json).unwrap(),
                expected
            );
            assert_eq!(
                importer.list_scenes_bytes("model.glb", &glb).unwrap(),
                expected
            );
        }
    }
}

#[test]
fn discovery_rejects_an_out_of_range_default() {
    let doc = json!({"asset":{"version":"2.0"}, "scenes":[{}], "scene":1});
    let json = serde_json::to_vec(&doc).unwrap();
    for mode in [ImportMode::Lenient, ImportMode::Strict] {
        let error = importer()
            .with_mode(mode)
            .list_scenes_bytes("model.gltf", &json)
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("default scene index 1 is out of range"),
            "{error}"
        );
    }
}

struct RestrictedStream {
    cursor: Cursor<Arc<[u8]>>,
    unreadable: std::ops::Range<u64>,
    reported_len: Option<u64>,
}

impl Read for RestrictedStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let start = self.cursor.position();
        let end = start + buffer.len() as u64;
        if start < self.unreadable.end && end > self.unreadable.start {
            return Err(io::Error::other(
                "read into GLB BIN beyond the format probe",
            ));
        }
        self.cursor.read(buffer)
    }
}

impl Seek for RestrictedStream {
    fn seek(&mut self, seek: SeekFrom) -> io::Result<u64> {
        if let (SeekFrom::End(0), Some(length)) = (seek, self.reported_len) {
            self.cursor.set_position(length);
            return Ok(length);
        }
        self.cursor.seek(seek)
    }
}

impl AssetStream for RestrictedStream {}

struct PrimaryOnlyIo {
    bytes: Arc<[u8]>,
    unreadable: std::ops::Range<u64>,
    reported_len: Option<u64>,
}

impl AssetIo for PrimaryOnlyIo {
    fn open(&self, path: &AssetPath) -> Result<AssetHandle, IoError> {
        assert_eq!(path.as_str(), "model.data");
        Ok(AssetHandle::Stream(Box::new(RestrictedStream {
            cursor: Cursor::new(self.bytes.clone()),
            unreadable: self.unreadable.clone(),
            reported_len: self.reported_len,
        })))
    }

    fn resolve(&self, _: &AssetPath, _: &str) -> Result<AssetPath, IoError> {
        panic!("discovery must not resolve a scene dependency")
    }
}

#[test]
fn discovery_reports_early_eof_for_false_stream_lengths() {
    let doc = json!({"asset":{"version":"2.0"}, "scenes":[{"name":"preview"}]});
    let mut text = serde_json::to_vec(&doc).unwrap();
    let mut binary = glb(&doc, &[]);
    // Keep enough real data for the format probe and truncate the JSON payload itself.
    text.resize(8192, b' ');
    binary.resize(8192, b' ');
    let binary_len = 256 * 1024u32;
    binary[8..12].copy_from_slice(&binary_len.to_le_bytes());
    binary[12..16].copy_from_slice(&(binary_len - 20).to_le_bytes());

    let importer = importer().with_limits(ImportLimits {
        max_file_bytes: u64::MAX,
        max_total_bytes: u64::MAX,
        ..Default::default()
    });
    let path = AssetPath::new("model.data").unwrap();
    // The text length is larger than a Vec can reserve in one operation.
    for (bytes, length) in [(text, usize::MAX as u64), (binary, u64::from(binary_len))] {
        let io = PrimaryOnlyIo {
            bytes: bytes.into(),
            unreadable: 0..0,
            reported_len: Some(length),
        };
        let error = importer.list_scenes_asset(&io, &path).unwrap_err();
        assert!(
            matches!(error.io_error(), Some(IoError::Io(error)) if error.kind() == io::ErrorKind::UnexpectedEof),
            "{length}: {error}"
        );
    }
}

#[test]
fn glb_discovery_seeks_past_bin_but_still_validates_framing_and_input_budget() {
    let doc = json!({"asset":{"version":"2.0"}, "scenes":[{"name":"preview"}], "scene":0});
    let bin = vec![0; 128 * 1024];
    let mut bytes = glb(&doc, &[(b"BIN\0", &bin), (b"VNDR", b"meta")]);
    let json_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as u64;
    let bin_start = 20 + json_len + 8;
    let bin_end = bin_start + bin.len() as u64;
    let unreadable = bin_start.max(4096)..bin_end;
    let path = AssetPath::new("model.data").unwrap();
    let io = PrimaryOnlyIo {
        bytes: Arc::from(bytes.as_slice()),
        unreadable: unreadable.clone(),
        reported_len: None,
    };
    let expected = [SceneSummary {
        index: 0,
        name: Some("preview".into()),
        is_default: true,
    }];
    let strict = importer().with_mode(ImportMode::Strict);
    assert_eq!(strict.list_scenes_asset(&io, &path).unwrap(), expected);
    let error = strict
        .with_limits(ImportLimits {
            max_file_bytes: bytes.len() as u64 - 1,
            ..ImportLimits::default()
        })
        .list_scenes_asset(&io, &path)
        .unwrap_err();
    assert!(matches!(
        error.kind(),
        ImportErrorKind::LimitExceeded {
            resource: "file bytes",
            ..
        }
    ));

    let trailing_header = bin_end as usize;
    bytes[trailing_header..trailing_header + 4].copy_from_slice(&8u32.to_le_bytes());
    let malformed = PrimaryOnlyIo {
        bytes: bytes.into(),
        unreadable,
        reported_len: None,
    };
    let error = importer().list_scenes_asset(&malformed, &path).unwrap_err();
    assert!(
        matches!(error.kind(), ImportErrorKind::InvalidData { .. }),
        "{error}"
    );
}
