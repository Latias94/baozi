//! URI decoding helpers for format plugins.

use std::borrow::Cow;
use std::io::{self, Read};

use base64::{Engine, engine::general_purpose, read::DecoderReader};
use memchr::memchr;

use crate::util::alloc::try_reserve_exact;
use crate::{ImportError, ImportLimits, ImportMode};

/// Decodes `%HH` escapes once, leaving literal `+` bytes intact.
pub fn percent_decode(input: &str) -> Result<Cow<'_, [u8]>, ImportError> {
    percent_decode_with_capacity(input, input.len())
}

fn percent_decode_with_capacity(
    input: &str,
    capacity: usize,
) -> Result<Cow<'_, [u8]>, ImportError> {
    let bytes = input.as_bytes();
    let Some(first_escape) = memchr(b'%', bytes) else {
        return Ok(Cow::Borrowed(bytes));
    };

    let mut decoded = Vec::new();
    try_reserve_exact(&mut decoded, capacity, "percent-decoded URI bytes")?;
    decoded.extend_from_slice(&bytes[..first_escape]);
    let mut remaining = &bytes[first_escape..];
    while let Some(byte) = next_percent_byte(&mut remaining)
        .map_err(|error| ImportError::invalid_data(error.to_string()))?
    {
        decoded.push(byte);
    }
    Ok(Cow::Owned(decoded))
}

fn next_percent_byte(bytes: &mut &[u8]) -> io::Result<Option<u8>> {
    let Some((&first, rest)) = bytes.split_first() else {
        return Ok(None);
    };
    if first != b'%' {
        *bytes = rest;
        return Ok(Some(first));
    }
    if let [high, low, rest @ ..] = rest
        && let Some((high, low)) = hex_digit(*high).zip(hex_digit(*low))
    {
        *bytes = rest;
        return Ok(Some((high << 4) | low));
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid percent escape in URI",
    ))
}

struct PercentReader<'a>(&'a [u8]);

impl Read for PercentReader<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        for (index, slot) in buffer.iter_mut().enumerate() {
            let Some(byte) = next_percent_byte(&mut self.0)? else {
                return Ok(index);
            };
            *slot = byte;
        }
        Ok(buffer.len())
    }
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Converts a relative URI to a UTF-8 path with forward slashes.
/// Percent escapes cannot introduce separators, colons, or control characters.
/// Resolving dot segments against the origin and enforcing root containment
/// are the responsibility of the asset resolver.
pub fn normalize_relative_uri(uri: &str) -> Result<Cow<'_, str>, ImportError> {
    if uri.contains(['?', '#']) {
        return Err(ImportError::invalid_data(
            "relative asset URI contains a query or fragment",
        ));
    }

    if uri.is_empty() || uri.starts_with(['/', '\\']) {
        return Err(ImportError::invalid_data("expected a relative asset URI"));
    }

    let mut path = uri.contains(['%', '\\']).then(String::new);
    if let Some(path) = &mut path {
        path.try_reserve_exact(uri.len())
            .map_err(|_| ImportError::allocation("relative asset URI bytes", uri.len()))?;
    }

    for (index, raw_segment) in uri.split(['/', '\\']).enumerate() {
        let decoded = percent_decode(raw_segment)?;
        let segment = match &decoded {
            Cow::Borrowed(_) => raw_segment,
            Cow::Owned(bytes) => std::str::from_utf8(bytes)
                .map_err(|_| ImportError::invalid_data("relative asset URI is not UTF-8"))?,
        };
        if segment
            .chars()
            .any(|value| value.is_control() || matches!(value, '/' | '\\' | ':'))
        {
            return Err(ImportError::invalid_data(
                "relative asset URI contains an invalid path character",
            ));
        }
        if let Some(path) = &mut path {
            if index != 0 {
                path.push('/');
            }
            path.push_str(segment);
        }
    }
    Ok(path.map_or(Cow::Borrowed(uri), Cow::Owned))
}

/// The borrowed header and payload of a `data:` URI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataUri<'a> {
    /// Media type and parameters, empty when omitted.
    pub metadata: &'a str,
    /// Whether the header ends in a `;base64` marker.
    pub is_base64: bool,
    /// The payload after the first comma, excluding any fragment.
    pub payload: &'a str,
}

/// Splits a `data:` URI for the caller to decode according to its content.
pub fn split_data_uri(uri: &str) -> Result<DataUri<'_>, ImportError> {
    let uri = uri.split_once('#').map_or(uri, |(body, _)| body);
    let (_, body) = uri
        .split_once(':')
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("data"))
        .ok_or_else(|| ImportError::invalid_data("expected a data URI"))?;
    let (metadata, payload) = body
        .split_once(',')
        .ok_or_else(|| ImportError::invalid_data("data URI is missing its comma separator"))?;
    let base64_metadata = metadata
        .rsplit_once(';')
        .filter(|(_, marker)| marker.trim_ascii().eq_ignore_ascii_case("base64"))
        .map(|(metadata, _)| metadata);

    Ok(DataUri {
        metadata: base64_metadata.unwrap_or(metadata),
        is_base64: base64_metadata.is_some(),
        payload,
    })
}

/// Computes the decoded data URI length without allocating.
/// This validates percent escapes. The base64 alphabet and padding are checked at decode time.
pub fn data_uri_byte_len(data: &DataUri<'_>) -> Result<u64, ImportError> {
    data_uri_lengths(data).map(|(_, decoded)| decoded as u64)
}

/// Decodes a parsed data URI with a maximum decoded length in bytes.
/// The encoded and decoded lengths are checked before allocating. Strict mode requires
/// canonical standard base64 padding. Lenient mode also accepts unpadded base64.
/// Escaped base64 is decoded in bounded chunks without buffering its unescaped text.
pub fn decode_data_uri(
    data: &DataUri<'_>,
    maximum: u64,
    mode: ImportMode,
) -> Result<Vec<u8>, ImportError> {
    let unescaped_maximum = if data.is_base64 {
        maximum.div_ceil(3).saturating_mul(4)
    } else {
        maximum
    };
    ImportLimits::check_bytes(
        "encoded data URI bytes",
        data.payload.len() as u64,
        unescaped_maximum.saturating_mul(3),
    )?;
    let (unescaped, decoded) = data_uri_lengths(data)?;
    ImportLimits::check_bytes("data URI bytes", decoded as u64, maximum)?;

    if !data.is_base64 {
        return match percent_decode_with_capacity(data.payload, unescaped)? {
            Cow::Owned(bytes) => Ok(bytes),
            Cow::Borrowed(bytes) => {
                let mut owned = Vec::new();
                try_reserve_exact(&mut owned, decoded, "data URI bytes")?;
                owned.extend_from_slice(bytes);
                Ok(owned)
            }
        };
    }

    let engine = if mode == ImportMode::Lenient && strip_base64_padding(data.payload).is_none() {
        &general_purpose::STANDARD_NO_PAD
    } else {
        &general_purpose::STANDARD
    };
    let mut bytes = Vec::new();
    try_reserve_exact(&mut bytes, decoded, "data URI bytes")?;
    bytes.resize(decoded, 0);
    if data.payload.contains('%') {
        let mut reader = DecoderReader::new(PercentReader(data.payload.as_bytes()), engine);
        let extra = reader
            .read_exact(&mut bytes)
            .and_then(|()| reader.read(&mut [0]))
            .map_err(|error| {
                ImportError::invalid_data(format!("invalid base64 data URI: {error}"))
            })?;
        if extra != 0 {
            return Err(ImportError::invalid_data("invalid base64 data URI length"));
        }
    } else {
        let written = engine
            .decode_slice(data.payload.as_bytes(), &mut bytes)
            .map_err(|error| {
                ImportError::invalid_data(format!("invalid base64 data URI: {error}"))
            })?;
        bytes.truncate(written);
    }
    Ok(bytes)
}

fn strip_base64_padding(payload: &str) -> Option<&str> {
    payload
        .strip_suffix('=')
        .or_else(|| payload.strip_suffix("%3D"))
        .or_else(|| payload.strip_suffix("%3d"))
}

fn data_uri_lengths(data: &DataUri<'_>) -> Result<(usize, usize), ImportError> {
    let mut unpadded = data.payload;
    let mut padding = 0;
    if data.is_base64 {
        for _ in 0..2 {
            let Some(stripped) = strip_base64_padding(unpadded) else {
                break;
            };
            unpadded = stripped;
            padding += 1;
        }
    }
    let mut escapes = 0;
    for tail in unpadded.split('%').skip(1) {
        if !tail
            .as_bytes()
            .get(..2)
            .is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit))
        {
            return Err(ImportError::invalid_data("invalid percent escape in URI"));
        }
        escapes += 1;
    }
    let unescaped = unpadded.len() - 2 * escapes;
    let decoded = if data.is_base64 {
        unescaped - unescaped.div_ceil(4)
    } else {
        unescaped
    };
    Ok((unescaped + padding, decoded))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ImportErrorKind;

    #[test]
    fn percent_decoding_borrows_plain_bytes_and_decodes_once() {
        assert!(matches!(
            percent_decode("fixture+name").unwrap(),
            Cow::Borrowed(b"fixture+name")
        ));
        assert_eq!(
            percent_decode("fixture+%aF%252F").unwrap().as_ref(),
            b"fixture+\xAF%2F"
        );
        for malformed in ["fixture%", "fixture%A", "fixture%0G"] {
            let error = percent_decode(malformed).expect_err(malformed);
            assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
        }
    }

    #[test]
    fn relative_uris_decode_segments_without_collapsing_dot_segments() {
        assert!(matches!(
            normalize_relative_uri("models/mesh.gltf").unwrap(),
            Cow::Borrowed("models/mesh.gltf")
        ));
        assert_eq!(
            normalize_relative_uri(r"models\%2E%2e/caf%C3%A9%20map%23%252F.bin").unwrap(),
            "models/../caf\u{e9} map#%2F.bin"
        );
    }

    #[test]
    fn relative_uris_reject_escaped_separators_and_hidden_prefixes() {
        for uri in [
            "folder%2Fmesh.bin",
            "folder%5cmesh.bin",
            "folder/../C:/fixture.bin",
            "folder/../asset://fixture.test/mesh.bin",
            "folder/mesh%3Ameta.bin",
            "folder/mesh%00.bin",
            "folder/mesh%C2%85.bin",
            "folder/\tmesh.bin",
            "folder/mesh%ff.bin",
            "folder/mesh.bin?variant=fixture",
            "folder/mesh.bin#preview",
            "/folder/mesh.bin",
            r"\folder\mesh.bin",
            "",
        ] {
            let error = normalize_relative_uri(uri).expect_err(uri);
            assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
        }
    }

    #[test]
    fn data_uri_markers_and_fragments_do_not_change_payload_bytes() {
        assert_eq!(
            split_data_uri("DATA:text/plain;charset=UTF-8; \tBaSe64 \r\n,Zml4dHVyZQ==#preview")
                .unwrap(),
            DataUri {
                metadata: "text/plain;charset=UTF-8",
                is_base64: true,
                payload: "Zml4dHVyZQ==",
            }
        );
        assert_eq!(
            split_data_uri("data:,fixture%23,mesh#preview").unwrap(),
            DataUri {
                metadata: "",
                is_base64: false,
                payload: "fixture%23,mesh",
            }
        );
        assert!(split_data_uri("data:text/plain#preview,fixture").is_err());
        assert!(split_data_uri("asset:,fixture").is_err());
    }

    #[test]
    fn escaped_base64_preserves_padding_rules_across_chunks() {
        let payload = format!("{}%5A%67%3d%3D", "%5A%6D%39%76".repeat(4096));
        let data = DataUri {
            metadata: "",
            is_base64: true,
            payload: &payload,
        };
        let expected = "foo".repeat(4096) + "f";
        let length = expected.len() as u64;
        assert_eq!(data_uri_byte_len(&data).unwrap(), length);
        assert_eq!(
            decode_data_uri(&data, length, ImportMode::Strict).unwrap(),
            expected.as_bytes()
        );
        assert!(matches!(
            decode_data_uri(&data, length - 1, ImportMode::Strict)
                .unwrap_err()
                .kind(),
            ImportErrorKind::LimitExceeded { .. }
        ));
        let unpadded = DataUri {
            payload: "%5a%67",
            ..data
        };
        assert!(decode_data_uri(&unpadded, 1, ImportMode::Strict).is_err());
        assert_eq!(
            decode_data_uri(&unpadded, 1, ImportMode::Lenient).unwrap(),
            b"f"
        );
        for payload in ["%5A%67%3D%3DZg==", "%5A%68%3D%3D", "%5A%21%3D%3D", "%5A"] {
            assert!(decode_data_uri(&DataUri { payload, ..data }, 8, ImportMode::Strict).is_err());
        }
    }
}
