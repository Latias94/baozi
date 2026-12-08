use std::cell::Cell;

use super::*;

const DYNAMIC_8X8: &[u8] = b"\x78\x9c\x75\xc5\xc9\x01\xc0\x20\x0c\x03\x30\x43\xee\x04\xca\xfe\xdb\x76\x02\xeb\x23\x60\x69\xa1\x74\xf1\xb7\xf5\x6a\xdb\x6c\x6c\xf1\xd9\xe3\xc2\x86\x68\x1c\x39\xa1\x6c\xa8\xe5\xd5\x9b\xc6\x86\x79\x7d\xf6\x95\xb3\xe1\xd1\xcf\x5f\x07\x1b\x91\x83\xc0\x24\xfb\x07\xe6\x26\x06\x81";
const ADAM7_2X2: &[u8] = b"\x78\x01\x01\x06\x00\xf9\xff\x00\x00\x00\x80\x00\x80\x02\x06\x01\x01";

fn push_chunk(png: &mut Vec<u8>, name: &[u8; 4], bytes: &[u8]) {
    png.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    let start = png.len();
    png.extend_from_slice(name);
    png.extend_from_slice(bytes);
    let state = png[start..].iter().fold(u32::MAX, |state, &byte| {
        (state >> 8) ^ CRC_TABLE[((state as u8) ^ byte) as usize]
    });
    png.extend_from_slice(&(!state).to_be_bytes());
}

fn header(size: [u32; 2], depth: u8, color: u8, interlaced: bool) -> Vec<u8> {
    let mut png = SIGNATURE.to_vec();
    let mut bytes = Vec::from(size.map(u32::to_be_bytes).as_flattened());
    bytes.extend_from_slice(&[depth, color, 0, 0, u8::from(interlaced)]);
    push_chunk(&mut png, b"IHDR", &bytes);
    png
}

fn dynamic_png() -> Vec<u8> {
    let mut png = header([8, 8], 8, 6, false);
    for data in DYNAMIC_8X8.chunks(13) {
        push_chunk(&mut png, b"IDAT", data);
    }
    push_chunk(&mut png, b"IEND", &[]);
    png
}

#[test]
fn decodes_dynamic_huffman_across_multiple_idat_chunks() {
    let png = dynamic_png();
    let expected: Vec<_> = (0..8)
        .flat_map(|y| (0..32).map(move |i| ((i * i + y) % 16) as u8))
        .collect();
    assert_eq!(dimensions(&png), Some([8, 8]));
    assert_eq!(decode_rgba8(&png, 1024, || Ok(())).unwrap(), expected);
}

#[test]
fn decodes_interlaced_indexed_transparency() {
    let mut png = header([2, 2], 1, 3, true);
    push_chunk(&mut png, b"PLTE", &[255, 0, 0, 0, 255, 0]);
    push_chunk(&mut png, b"tRNS", &[128]);
    push_chunk(&mut png, b"IDAT", ADAM7_2X2);
    push_chunk(&mut png, b"IEND", &[]);
    let red = [255, 0, 0, 128];
    let green = [0, 255, 0, 255];
    assert_eq!(
        decode_rgba8(&png, 22, || Ok(())).unwrap(),
        [red, green, green, red].as_flattened()
    );
}

#[test]
fn rejects_truncated_images_and_enforces_working_memory_and_cancellation() {
    let png = dynamic_png();
    for end in 0..png.len() {
        assert!(decode_rgba8(&png[..end], 1024, || Ok(())).is_err());
    }
    let error = decode_rgba8(&png, 8 * 8 * 4, || Ok(())).unwrap_err();
    assert!(matches!(
        error.kind(),
        PostProcessErrorKind::LimitExceeded(_)
    ));
    let checks = Cell::new(0);
    let error = decode_rgba8(&png, 1024, || {
        checks.set(checks.get() + 1);
        if checks.get() == 10 {
            Err(PostProcessErrorKind::Cancelled.into())
        } else {
            Ok(())
        }
    })
    .unwrap_err();
    assert!(matches!(error.kind(), PostProcessErrorKind::Cancelled));
}
