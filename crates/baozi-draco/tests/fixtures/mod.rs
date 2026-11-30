use base64::{Engine, engine::general_purpose::STANDARD};

// Generated with Google Draco 1.5.7 (8786740086a9) ExpertEncoder from a
// nine-point grid and five triangles. Sequential and Edgebreaker preserve
// different point and face orders. The reference decoder supplied the orders
// below, and MeshStripifier supplied the strip indices.
pub(super) const POSITIONS: [[f32; 3]; 9] = [
    [0., 0., 0.],
    [0., 1., 0.],
    [1., 0., 0.],
    [1., 1., 0.],
    [2., 0., 0.],
    [2., 1., 0.],
    [3., 0., 0.],
    [3., 1., 0.],
    [4., 0., 0.],
];
pub(super) const SEQUENTIAL_POINTS: [usize; 9] = [0, 1, 2, 3, 4, 5, 6, 7, 8];
pub(super) const EDGE_POINTS: [usize; 9] = [6, 8, 7, 5, 3, 4, 2, 1, 0];
pub(super) const SEQUENTIAL_FACES: [u8; 15] = [0, 2, 1, 1, 2, 3, 2, 4, 3, 3, 4, 5, 6, 8, 7];
pub(super) const EDGE_FACES: [u8; 15] = [0, 1, 2, 3, 4, 5, 5, 4, 6, 4, 7, 6, 7, 8, 6];
pub(super) const SEQUENTIAL_STRIP: [u8; 17] = [4, 3, 2, 1, 0, 0, 3, 3, 3, 4, 5, 5, 6, 6, 6, 8, 7];
pub(super) const EDGE_STRIP: [u8; 17] = [0, 1, 2, 2, 7, 7, 7, 6, 4, 5, 3, 3, 7, 7, 7, 8, 6];

// Raw connectivity and float attributes, direct integer corrections and
// nested Draco metadata. IDs 17/33/42/66/77 are position/normal/UV/color/matrix.
const RAW: &str = "RFJBQ08CAgEAAIAAAQZzb3VyY2UTZ2VuZXJhdGVkIHRlc3QgbWVzaAEHZGV0YWlscwEIcmV2aXNpb24EAQAAAAAFCQEAAgEBAgMCBAMDBAUGCAcBBQAJAwARAQkDACEDCQIAKgIEBAFCBAEJAU0AAAABAQAAAAAAAAAAAAAAAAAAAAAAAIA/AAAAAAAAgD8AAAAAAAAAAAAAgD8AAIA/AAAAAAAAAEAAAAAAAAAAAAAAAEAAAIA/AAAAAAAAQEAAAAAAAAAAAAAAQEAAAIA/AAAAAAAAgEAAAAAAAAAAAAAAAAAAAAAAAACAPwAAAAAAAAAAAACAPwAAAAAAAAAAAACAPwAAAAAAAAAAAACAPwAAAAAAAAAAAACAPwAAAAAAAAAAAACAPwAAAAAAAAAAAACAPwAAAAAAAAAAAACAPwAAAAAAAAAAAACAPwAAAAAAAAAAAAAAAAAAgD8AAIA+AAAAAAAAgD4AAIA/AAAAPwAAAAAAAAA/AACAPwAAQD8AAAAAAABAPwAAgD8AAIA/AAAAAAABAAEA/wEAAgAAAAIAAAACAAAAAgAAAAIAAAACAAAAAgAAAAIAAAAAAAAA/wAAAAABAAESAQQGCAoMDhAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAACA////CAAAAA==";

// Entropy-coded index differences, quantized floats, octahedral normals,
// entropy-coded integer corrections and difference prediction.
const SEQUENTIAL: &str = "RFJBQ08CAgEAAAAFCQABAwXNDANZFRERzQwGUbKAhOGLAQUACQMAEQEJAwAhAwkCACoCBAQBQgQBCQFNAgMCAQEAAQEBAoEBjSP/82ECfQmZEAj7QoNQIX7ngAAAAAD/AAAAAAMBAQGAAXE8//eRAwOgzIr/AAAAfwAAAAABAQECgQFVFTkOOQ7/65EDA60KB2r4WP+l85cAAAAA/wAAAAABAQECgAI5LskBOQ7////vyQEHbGH5pe/0tgAAAAD/AAAAAAEBAAYD5TgLHQcDPR6FMhCDFHMQAAAAAAAAAAAAgP///wgAAAAAAAAAAAAAAAAAAAAAAIBACAgAAAAAAAAAAAAAgD8I";

// Standard traversal with parallelogram positions and unpredicted colors.
const STANDARD_EDGE: &str = "RFJBQ08CAgEBAAAACQUDBQAAAn83/wEi/wEz/wEz/wEzBP8AAAAAAAEAAAIAAAEACQMAEQIBAQkDACEDAQMJAgAqAgECBAQBQgEBAQEBAv4BqSphAv/zHQd9Cf/vYQIHvuqkUl65WgAAAAD/AAAAAAAAAAAAAAAAAAAAAACAQAgAAwEBAYABcTz/95EDA6DMiv8AAAB/AAAACAEBAQAJA5EjHQcPHQc5DgTw9rac/QPYHwAoIAAAAAAA/wAAAAAAAAAAAAAAAACAPwj+AQED/wPFEQPJAQPJAQPJAQPJAQPJAQPJAQPJAQPJAf///7sBEP////P9Dw4Yk8svz73NaycSeeXXtA==";

// Valence traversal with constrained multi-parallelogram positions,
// portable texture coordinates and geometric normals.
const VALENCE: &str = "RFJBQ08CAgEBAAACCQUDBQAA/wEi/wEz/wEz/wEzAwAEB60qVRUDoHqBTgEBAQMHAUABAAAAAAAE/wABAAAAAQAAAgAAAQAJAwARAgEBCQMAIQMBAwkCACoCAQIEBAFCAQQBAQEF/gGpKmEC//MdB30J/+9hAge+6qRSXrlaA/8BMwAAAAAAAAD/AAAAAAAAAAAAAAAAAAAAAACAQAgGAwEBAwEBQAEA/wAAAH8AAAD/AplACAUBAQAJAzkOEx0HrSoE+0bCgf0DwL39AYACvcCAvQD0AgUAAAAzA92vgAAAAAD/AAAAAAAAAAAAAAAAAIA/CAEBAQAJA5EjOQ4dBw8dBwQU6y+cEP8BABEFICAAAAAAAAD/AAAA";

// ExpertEncoder with split_mesh_on_seams=true. The single connectivity
// group contains POSITION and either or both of its prediction consumers.
const SINGLE_CONNECTIVITY: [&str; 3] = [
    "RFJBQ08CAgEBAAAACQUABQAAAn83/wEiAf8AAAQACQMAEQEJAwAhAwkCACoCBAQBQgIDAgEEAQEBBf4BqSphAv/zHQd9Cf/vYQIHvuqkUl65WgP/ATMAAAAAAAAA/wAAAAYDAQEDAQFAAQD/AAAAfwAAAP8CmUAFAQEACQM5DhMdB60qBPtGwoH9A8C9/QGAAr3AgL0A9AIFAAAAMwPdr4AAAAAA/wAAAAEBAQAJA5EjOQ4dBw8dBwQU6y+cEP8BABEFICAAAAAAAAD/AAAAAAAAAAAAAAAAAAAAAACAQAgIAAAAAAAAAAAAAIA/CA==",
    "RFJBQ08CAgEBAAAACQUABQAAAn83/wEiAf8AAAQACQMAEQEJAwAhAwkCACoCBAQBQgIDAgEEAQEBBf4BqSphAv/zHQd9Cf/vYQIHvuqkUl65WgP/ATMAAAAAAAAA/wAAAAYDAQEDAQFAAQD/AAAAfwAAAP8CmUAAAQEBBf4BOQ7FETkO/++tCpED/++RAwiMYWSb7EzHgQAAAAD/AAAAAQEBAAkDkSM5Dh0HDx0HBBTrL5wQ/wEAEQUgIAAAAAAAAP8AAAAAAAAAAAAAAAAAAAAAAIBACAgAAAAAAAAAAAAAgD8I",
    "RFJBQ08CAgEBAAAACQUABQAAAn83/wEiAf8AAAQACQMAEQEJAwAhAwkCACoCBAQBQgIDAgEEAQEBBf4BqSphAv/zHQd9Cf/vYQIHvuqkUl65WgP/ATMAAAAAAAAA/wAAAAADAQEEgAFxPP/3kQMDoMyK/wAAAH8AAAAFAQEACQM5DhMdB60qBPtGwoH9A8C9/QGAAr3AgL0A9AIFAAAAMwPdr4AAAAAA/wAAAAEBAQAJA5EjOQ4dBw8dBwQU6y+cEP8BABEFICAAAAAAAAD/AAAAAAAAAAAAAAAAAAAAAACAQAgIAAAAAAAAAAAAAIA/CA==",
];

// Encoder 1.5.7 with SequentialNormalAttributeEncoder selecting its
// non-canonicalized octahedral transform (ID 2). Normals alternate +Z/-Z.
// The unmodified 1.5.7 decoder reads this 2.2 stream without a center field.
const OCTAHEDRAL_2: &str = "RFJBQ08CAgEAAAAFCQEAAgEBAgMCBAMDBAUGCAcBBAAJAwARAQkDACEDCQIAKgIEBAFCAgMCAQABAQECgQGNI//zYQJ9CZkQCPtCg1AhfueAAAAAAP8AAAAAAgEBAv8BASA5Dv/zkQP/9zkOBtRmjweUmP8AAAAAAQEBAoEBVRU5DjkO/+uRAwOtCgdq+Fj/pfOXAAAAAP8AAAAAAQEBAoACOS7JATkO////78kBB2xh+aXv9LYAAAAA/wAAAAAAAAAAAAAAAAAAAAAAgEAICAAAAAAAAAAAAACAPwg=";

// The current Google encoder does not emit the original multi-parallelogram
// predictor. This 2.2 stream was made with draco-core 2.5.1's legacy predictor
// and its ordered position bytes were checked with the Google 1.5.7 decoder.
const MULTI: &str = "RFJBQ08CAgEBAAAACQUABQAAAn83/wEiAf8AAAEACQMAEQICAQEBAv4BqSphAv/zHQd9Cf/vYQIHvuqkUl65WgAAAAD/AAAAAAAAAAAAAAAAAAAAAACAQAg=";

pub(super) fn raw() -> Vec<u8> {
    STANDARD.decode(RAW).unwrap()
}
pub(super) fn sequential() -> Vec<u8> {
    STANDARD.decode(SEQUENTIAL).unwrap()
}
pub(super) fn standard() -> Vec<u8> {
    STANDARD.decode(STANDARD_EDGE).unwrap()
}
pub(super) fn valence() -> Vec<u8> {
    STANDARD.decode(VALENCE).unwrap()
}
pub(super) fn single_connectivity() -> [Vec<u8>; 3] {
    SINGLE_CONNECTIVITY.map(|stream| STANDARD.decode(stream).unwrap())
}

pub(super) fn integer_position_shared_group(raw: bool) -> Vec<u8> {
    let mut stream = STANDARD.decode(SINGLE_CONNECTIVITY[0]).unwrap();
    stream[30] = 3;
    stream[49] = u8::from(!raw);
    stream.drain(207..224);
    if raw {
        let traversal: [[i16; 3]; 9] = [
            [255, 0, 0],
            [191, 64, 0],
            [191, 0, 0],
            [64, 64, 0],
            [128, 0, 0],
            [128, 64, 0],
            [64, 0, 0],
            [0, 64, 0],
            [0, 0, 0],
        ];
        stream.splice(
            53..97,
            traversal.into_iter().flatten().flat_map(i16::to_le_bytes),
        );
    }
    stream
}

pub(super) fn boolean_triangle(integer: bool) -> Vec<u8> {
    let mut stream = b"DRACO\x02\x02\x01\x00\x00\x00".to_vec();
    stream.extend([
        1,
        3,
        1,
        0,
        1,
        2,
        1,
        2,
        0,
        9,
        3,
        0,
        17,
        4,
        11,
        1,
        0,
        66,
        0,
        u8::from(integer),
    ]);
    stream.extend(
        [[0.0_f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
            .into_iter()
            .flatten()
            .flat_map(f32::to_le_bytes),
    );
    if integer {
        stream.extend([0xff, 0, 1, 2, 0, 2]);
    } else {
        stream.extend([1, 0, 1]);
    }
    stream
}

pub(super) fn octahedral_2() -> Vec<u8> {
    STANDARD.decode(OCTAHEDRAL_2).unwrap()
}
pub(super) fn multi() -> Vec<u8> {
    STANDARD.decode(MULTI).unwrap()
}
