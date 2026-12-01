use std::io::Write;

use flate2::{Compression, Crc, write::DeflateEncoder};

/// Packs named files into an uncompressed Stored ZIP archive using safe Rust.
pub fn write_stored_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    write_zip_inner(entries, false)
}

/// Packs named files into a ZIP archive, applying DEFLATE to entries that shrink.
pub fn write_deflated_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    write_zip_inner(entries, true)
}

fn write_zip_inner(entries: &[(&str, &[u8])], try_deflate: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();

    for &(name, data) in entries {
        let name_bytes = name.as_bytes();
        let offset = out.len() as u32;
        let uncompressed_len = data.len() as u32;
        let mut crc = Crc::new();
        crc.update(data);
        let checksum = crc.sum();

        let (method, compressed_buf): (u16, Option<Vec<u8>>) = if try_deflate && data.len() >= 128 {
            let mut enc = DeflateEncoder::new(Vec::new(), Compression::best());
            if enc.write_all(data).is_ok()
                && let Ok(compressed) = enc.finish()
                && compressed.len() + 16 < data.len()
            {
                (8u16, Some(compressed))
            } else {
                (0u16, None)
            }
        } else {
            (0u16, None)
        };
        let payload: &[u8] = compressed_buf.as_deref().unwrap_or(data);
        let compressed_len = payload.len() as u32;

        // Local file header
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0x0800u16.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&checksum.to_le_bytes());
        out.extend_from_slice(&compressed_len.to_le_bytes());
        out.extend_from_slice(&uncompressed_len.to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(payload);

        // Central directory header
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0x0800u16.to_le_bytes());
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&checksum.to_le_bytes());
        central.extend_from_slice(&compressed_len.to_le_bytes());
        central.extend_from_slice(&uncompressed_len.to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }

    let central_offset = out.len() as u32;
    let central_size = central.len() as u32;
    let count = entries.len() as u16;
    out.extend_from_slice(&central);

    // End of central directory
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&central_size.to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    out
}
