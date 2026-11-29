//! The streams were exported by Google Draco 1.5.7 (8786740086a9) with
//! sequential encoding and speed options (10, 10). Expected indices come from
//! `MeshStripifier::GenerateTriangleStripsWithDegenerateTriangles` after decoding
//! each stream with the same release.

use baozi_core::TopologyKind;
use baozi_draco::DracoMeshDecoder;
use baozi_format_gltf::{
    DracoAccessorFormat, DracoAccessorRequest, DracoAccessorShape, DracoAttributeRequest,
    DracoComponentType, DracoDecodeRequest, DracoDecoder,
};
use baozi_import::{ImportError, ImportErrorKind};
use base64::{Engine, engine::general_purpose::STANDARD};

const SEPARATE_FANS: &str = "RFJBQ08CAgEAAAADBQEAAQIAAQMBAAQBAQAJAwARAAAAAAAAAAAAAAAAAAAAgD8AAAAAAAAAAAAAAAAAAIA/AAAAAAAAAAAAAAAAAACAPwAAAAAAAIC/AAAAAA==";
const MIRRORED_FACE: &str = "RFJBQ08CAgEAAAADBAEAAQIAAQMBAAIBAQAJAwARAAAAAAAAAAAAAAAAAAAAgD8AAAAAAAAAAAAAAAAAAIA/AAAAAAAAAAAAAAAAAACAPw==";
const FOLDED_FAN: &str = "RFJBQ08CAgEAAAAEBQEABAEAAgEAAwIAAQMBAQAJAwARAAAAAAAAAAAAAAAAAAAAgD8AAAAAAAAAAAAAAAAAAIA/AAAAAAAAAAAAAAAAAACAPwAAAAAAAIC/AAAAAA==";
const INDEPENDENT_FOLDS: &str = "RFJBQ08CAgEAAAAICwEABAEGCgcAAgEGCAcAAwIGCQgAAQMGBwkBAQAJAwARAAAAAAAAAAAAAAAAAAAAgD8AAAAAAAAAAAAAAAAAAIA/AAAAAAAAAAAAAAAAAACAPwAAAAAAAIC/AAAAAAAAAAAAAAAAAACAvwAAAEAAAAAAAAAAAAAAQEAAAAAAAAAAAAAAAEAAAIA/AAAAAAAAAEAAAAAAAACAPwAAAEAAAIC/AAAAAA==";
const INTERACTING_FOLDS: &str = "RFJBQ08CAgEAAAAGBgEABQEAAwEAAgMABAIAAQQAAgUBAQAJAwARAAAAAAAAAAAAAAAAAAAAgD8AAAAAAAAAAAAAAAAAAIA/AAAAAAAAAAAAAAAAAACAPwAAAAAAAIC/AAAAAAAAAAAAAAAAAACAvw==";
const FOUR_FACES: &str = "RFJBQ08CAgEAAAAEBgEAAQIAAQMBAAQBAAUBAQAJAwARAAAAAAAAAAAAAAAAAAAAgD8AAAAAAAAAAAAAAAAAAIA/AAAAAAAAAAAAAAAAAACAPwAAAAAAAIC/AAAAAAAAAAAAAAAAAACAvw==";

fn decode_strip(source: &str, points: usize, draw_count: usize) -> Result<Vec<u8>, ImportError> {
    let compressed = STANDARD.decode(source).unwrap();
    let attributes = [DracoAttributeRequest {
        semantic: "POSITION",
        id: 17,
        accessor: DracoAccessorRequest {
            format: DracoAccessorFormat {
                shape: DracoAccessorShape::Vec3,
                component_type: DracoComponentType::F32,
                normalized: false,
            },
            count: points,
            byte_len: points * 12,
        },
    }];
    let indices = DracoAccessorRequest {
        format: DracoAccessorFormat {
            shape: DracoAccessorShape::Scalar,
            component_type: DracoComponentType::U8,
            normalized: false,
        },
        count: draw_count,
        byte_len: draw_count,
    };
    DracoMeshDecoder::default()
        .decode(DracoDecodeRequest {
            compressed: &compressed,
            attributes: &attributes,
            topology: TopologyKind::TriangleStrip,
            vertex_count: points,
            indices: Some(indices),
            max_output_bytes: points * 12 + draw_count,
        })
        .map(|result| result.indices.unwrap().bytes)
}

#[test]
fn three_faces_pair_with_the_first_eligible_corner() {
    let expected = [2, 0, 1, 4, 4, 0, 0, 1, 3];
    assert_eq!(
        decode_strip(SEPARATE_FANS, 5, expected.len()).unwrap(),
        expected
    );
}

#[test]
fn three_faces_skip_the_mirrored_candidate() {
    let expected = [0, 1, 2, 2, 3, 3, 3, 0, 1, 2];
    assert_eq!(
        decode_strip(MIRRORED_FACE, 4, expected.len()).unwrap(),
        expected
    );
}

#[test]
fn three_faces_in_one_vertex_fan_cut_the_fold() {
    let expected = [0, 4, 1, 1, 1, 1, 1, 3, 0, 2, 1];
    assert_eq!(
        decode_strip(FOLDED_FAN, 5, expected.len()).unwrap(),
        expected
    );
}

#[test]
fn folds_in_disconnected_fans_are_cut_independently() {
    let expected = [
        0, 4, 1, 1, 6, 6, 6, 10, 7, 7, 1, 1, 1, 3, 0, 2, 1, 1, 7, 7, 7, 9, 6, 8, 7,
    ];
    assert_eq!(
        decode_strip(INDEPENDENT_FOLDS, 11, expected.len()).unwrap(),
        expected
    );
}

#[test]
fn interacting_folds_remain_outside_the_strip_profile() {
    let error = decode_strip(INTERACTING_FOLDS, 6, 17).unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
    assert!(error.to_string().contains("share a vertex fan"), "{error}");
}

#[test]
fn four_faces_remain_outside_the_strip_profile() {
    let error = decode_strip(FOUR_FACES, 6, 9).unwrap_err();
    assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
    assert!(
        error.to_string().contains("more than three faces"),
        "{error}"
    );
}
