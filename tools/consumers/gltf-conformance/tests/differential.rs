#![forbid(unsafe_code)]

use baozi_import::{AssetPath, ImportReport, Importer, MemoryAssetIo};

#[path = "differential/khronos.rs"]
mod khronos;
#[path = "differential/normalization.rs"]
mod normalization;
#[path = "differential/selection.rs"]
mod selection;

fn read_files(importer: &Importer, source: &str, files: &[(&str, &[u8])]) -> ImportReport {
    let mut io = MemoryAssetIo::new();
    for &(path, bytes) in files {
        io.insert(AssetPath::new(path).unwrap(), bytes.into());
    }
    importer
        .read_asset(&io, &AssetPath::new(source).unwrap())
        .unwrap()
}

fn glb(json: &str, binary: &[u8]) -> Vec<u8> {
    let json_len = json.len().next_multiple_of(4);
    let bin_len = binary.len().next_multiple_of(4);
    let len = 28 + json_len + bin_len;
    let mut bytes = Vec::with_capacity(len);
    bytes.extend_from_slice(b"glTF");
    bytes.extend_from_slice(&2_u32.to_le_bytes());
    bytes.extend_from_slice(&u32::try_from(len).unwrap().to_le_bytes());
    bytes.extend_from_slice(&u32::try_from(json_len).unwrap().to_le_bytes());
    bytes.extend_from_slice(b"JSON");
    bytes.extend_from_slice(json.as_bytes());
    bytes.resize(20 + json_len, b' ');
    bytes.extend_from_slice(&u32::try_from(bin_len).unwrap().to_le_bytes());
    bytes.extend_from_slice(b"BIN\0");
    bytes.extend_from_slice(binary);
    bytes.resize(len, 0);
    bytes
}

fn assert_float_rows<const N: usize>(
    actual: &[[f32; N]],
    expected: impl IntoIterator<Item = [f32; N]>,
) {
    let actual: Vec<_> = actual.iter().map(|row| row.map(f32::to_bits)).collect();
    let expected: Vec<_> = expected
        .into_iter()
        .map(|row| row.map(f32::to_bits))
        .collect();
    assert_eq!(actual, expected);
}

fn assert_normalized<const N: usize>(actual: &[[f32; N]], numerators: &[[u16; N]], maximum: u16) {
    assert_eq!(actual.len(), numerators.len());
    for (vertex, (values, raw)) in actual.iter().zip(numerators).enumerate() {
        for (lane, (&value, &numerator)) in values.iter().zip(raw).enumerate() {
            // Both operands are exact in f32. Division rounds the exact ratio once.
            let expected = f32::from(numerator) / f32::from(maximum);
            assert_eq!(
                value.to_bits(),
                expected.to_bits(),
                "{numerator}/{maximum} at vertex {vertex}, lane {lane}"
            );
        }
    }
}
