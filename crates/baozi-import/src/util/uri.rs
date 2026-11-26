use std::borrow::Cow;

use memchr::memchr;

use crate::ImportError;

/// Decodes `%HH` escapes once, leaving literal `+` bytes intact.
pub fn percent_decode(input: &str) -> Result<Cow<'_, [u8]>, ImportError> {
    let bytes = input.as_bytes();
    let Some(first_escape) = memchr(b'%', bytes) else {
        return Ok(Cow::Borrowed(bytes));
    };

    let mut decoded = Vec::new();
    decoded
        .try_reserve_exact(bytes.len())
        .map_err(|_| ImportError::invalid_data("URI is too large to percent-decode"))?;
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
/// Resolving dot segments against the origin and enforcing root containment
/// are the responsibility of the asset resolver.
pub fn normalize_relative_uri(uri: &str) -> Result<Cow<'_, str>, ImportError> {
    if uri.contains(['?', '#']) {
        return Err(ImportError::invalid_data(
            "relative asset URI contains a query or fragment",
        ));
    }

    let path = match percent_decode(uri)? {
        Cow::Borrowed(_) => Cow::Borrowed(uri),
        Cow::Owned(bytes) => Cow::Owned(
            String::from_utf8(bytes)
                .map_err(|_| ImportError::invalid_data("relative asset URI is not UTF-8"))?,
        ),
    };

    if path.is_empty() || path.chars().any(char::is_control) {
        return Err(ImportError::invalid_data(
            "relative asset URI is empty or contains a control character",
        ));
    }
    if path.starts_with(['/', '\\'])
        || path
            .split(['/', '\\'])
            .find(|segment| !matches!(*segment, "" | "."))
            .is_some_and(|segment| segment.contains(':'))
    {
        return Err(ImportError::invalid_data("expected a relative asset URI"));
    }

    if path.contains('\\') {
        return Ok(Cow::Owned(path.replace('\\', "/")));
    }
    Ok(path)
}

/// The borrowed header and payload of a `data:` URI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataUri<'a> {
    /// Media type and parameters, empty when omitted.
    pub metadata: &'a str,
    /// Whether the header ends in a `;base64` marker.
    pub is_base64: bool,
    /// The original payload after the first comma.
    pub payload: &'a str,
}

/// Splits a `data:` URI for the caller to decode according to its content.
pub fn split_data_uri(uri: &str) -> Result<DataUri<'_>, ImportError> {
    let (_, body) = uri
        .split_once(':')
        .filter(|(scheme, _)| scheme.eq_ignore_ascii_case("data"))
        .ok_or_else(|| ImportError::invalid_data("expected a data URI"))?;
    let (metadata, payload) = body
        .split_once(',')
        .ok_or_else(|| ImportError::invalid_data("data URI is missing its comma separator"))?;
    let base64_metadata = metadata
        .rsplit_once(';')
        .filter(|(_, marker)| marker.eq_ignore_ascii_case("base64"))
        .map(|(metadata, _)| metadata);

    Ok(DataUri {
        metadata: base64_metadata.unwrap_or(metadata),
        is_base64: base64_metadata.is_some(),
        payload,
    })
}
