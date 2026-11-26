use std::collections::TryReserveError;

const HEADER: &[u8] = b"o baozi_scale\nv 0 0 0\nv 1 0 0\nv 0 1 0\n";
const FACE: &[u8] = b"f 1 2 3\n";

pub const SCALES: [usize; 4] = [1, 10, 100, 1000];
pub const BASE_FACES: usize = 256;

pub fn repeated_triangles(faces: usize) -> Result<Vec<u8>, TryReserveError> {
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(
        HEADER
            .len()
            .saturating_add(FACE.len().saturating_mul(faces)),
    )?;
    bytes.extend_from_slice(HEADER);
    for _ in 0..faces {
        bytes.extend_from_slice(FACE);
    }
    Ok(bytes)
}
