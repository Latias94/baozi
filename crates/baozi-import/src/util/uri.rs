use std::borrow::Cow;

use memchr::memchr;

use crate::{ImportError, ImportErrorKind};

/// Decodes `%HH` escapes once, leaving literal `+` bytes intact.
pub fn percent_decode(input: &str) -> Result<Cow<'_, [u8]>, ImportError> {
    let bytes = input.as_bytes();
    let Some(first_escape) = memchr(b'%', bytes) else {
        return Ok(Cow::Borrowed(bytes));
    };

    let mut decoded = Vec::new();
    decoded
        .try_reserve_exact(bytes.len())
        .map_err(|_| ImportErrorKind::Allocation {
            resource: "percent-decoded URI bytes",
            additional: bytes.len(),
        })?;
    decoded.extend_from_slice(&bytes[..first_escape]);
    let mut remaining = bytes[first_escape..].iter().copied();
    while let Some(byte) = remaining.next() {
        let byte = if byte == b'%' {
            let high = remaining.next().and_then(hex_digit);
            let low = remaining.next().and_then(hex_digit);
            let (high, low) = high
                .zip(low)
                .ok_or_else(|| ImportError::invalid_data("invalid percent escape in URI"))?;
            (high << 4) | low
        } else {
            byte
        };
        decoded.push(byte);
    }
    Ok(Cow::Owned(decoded))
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
            .map_err(|_| ImportErrorKind::Allocation {
                resource: "relative asset URI bytes",
                additional: uri.len(),
            })?;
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
