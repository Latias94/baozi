use crate::{document::decode::parse_version, json_syntax::DecodedScalars};
use baozi_import::{
    DetectionInconclusive, DetectionOutcome, DetectionResult, DetectionScope, Probe,
    ReadConfidence, ReadHint,
};

pub(crate) fn can_read(
    probe: &Probe<'_>,
    hint: &ReadHint,
    scope: &mut DetectionScope<'_, '_>,
) -> DetectionResult<DetectionOutcome> {
    let bytes = probe.bytes();
    if bytes.len() >= 4 && scope.with_work(4, || Ok(bytes.starts_with(b"glTF")))? {
        return Ok(DetectionOutcome::Match(ReadConfidence::Certain));
    }

    let signature = json_signature(probe, scope)?;
    let extension_match = hint.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("gltf") || extension.eq_ignore_ascii_case("glb")
    });
    if signature == Some(true) {
        Ok(DetectionOutcome::Match(ReadConfidence::Likely))
    } else if extension_match {
        Ok(DetectionOutcome::Match(ReadConfidence::Maybe))
    } else if !probe.is_complete() {
        Ok(DetectionOutcome::Inconclusive(
            DetectionInconclusive::ProbeExhausted,
        ))
    } else if signature.is_some() {
        Ok(DetectionOutcome::Inconclusive(
            DetectionInconclusive::InsufficientContentEvidence,
        ))
    } else {
        Ok(DetectionOutcome::NoMatch)
    }
}

fn json_signature(
    probe: &Probe<'_>,
    scope: &mut DetectionScope<'_, '_>,
) -> DetectionResult<Option<bool>> {
    let Some(text) = valid_utf8_prefix(probe, scope)?.filter(|text| !text.is_empty()) else {
        return Ok(None);
    };
    scope.with_work(text.len() as u64, || {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let bytes = text.trim_start().as_bytes();
        Ok(bytes.starts_with(b"{").then(|| {
            object_member(bytes, b"asset")
                .and_then(|asset| object_member(asset, b"version"))
                .and_then(string_token)
                .is_some_and(|(version, _)| is_gltf_version(version))
        }))
    })
}

// Read a direct member from a bounded prefix. The document parser checks full JSON syntax.
fn object_member<'bytes>(mut bytes: &'bytes [u8], expected: &[u8]) -> Option<&'bytes [u8]> {
    bytes = bytes.strip_prefix(b"{")?;
    loop {
        let (key, suffix) = string_token(bytes.trim_ascii_start())?;
        let value = suffix
            .trim_ascii_start()
            .strip_prefix(b":")?
            .trim_ascii_start();
        if string_matches(key, expected) {
            return Some(value);
        }
        bytes = after_value_comma(value)?;
    }
}

fn after_value_comma(mut bytes: &[u8]) -> Option<&[u8]> {
    let mut depth = 0;
    loop {
        let (&byte, rest) = bytes.split_first()?;
        match byte {
            b'"' => {
                bytes = string_token(bytes)?.1;
                continue;
            }
            b'{' | b'[' => depth += 1,
            b',' if depth == 0 => return Some(rest),
            b'}' | b']' if depth == 0 => return None,
            b'}' | b']' => depth -= 1,
            _ => {}
        }
        bytes = rest;
    }
}

fn string_token(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let bytes = bytes.strip_prefix(b"\"")?;
    let mut offset = 0;
    while let Some(&byte) = bytes.get(offset) {
        match byte {
            b'"' => return Some((&bytes[..offset], &bytes[offset + 1..])),
            b'\\' => offset += 2,
            _ => offset += 1,
        }
    }
    None
}

fn string_matches(token: &[u8], expected: &[u8]) -> bool {
    if token == expected {
        return true;
    }
    let mut scalars = DecodedScalars::new(token, 0, token.len());
    expected
        .iter()
        .all(|&byte| scalars.next_scalar() == Ok(Some(u32::from(byte))))
        && scalars.next_scalar() == Ok(None)
}

fn is_gltf_version(token: &[u8]) -> bool {
    // A decoded version has two components of at most nine decimal digits each.
    let mut version = [0; 19];
    let mut scalars = DecodedScalars::new(token, 0, token.len());
    let mut length = 0;
    loop {
        match scalars.next_scalar() {
            Ok(None) => break,
            Ok(Some(scalar)) if scalar <= 0x7f && length < version.len() => {
                version[length] = scalar as u8;
                length += 1;
            }
            _ => return false,
        }
    }
    str::from_utf8(&version[..length])
        .ok()
        .and_then(parse_version)
        .is_some_and(|(major, _)| major == 2)
}

fn valid_utf8_prefix<'bytes>(
    probe: &Probe<'bytes>,
    scope: &mut DetectionScope<'_, '_>,
) -> DetectionResult<Option<&'bytes str>> {
    let bytes = probe.bytes();
    let decoded = account_detection_work(scope, bytes.len(), || std::str::from_utf8(bytes))?;
    Ok(match decoded {
        Ok(text) => Some(text),
        Err(error) if !probe.is_complete() && error.error_len().is_none() => {
            let prefix = &bytes[..error.valid_up_to()];
            account_detection_work(scope, prefix.len(), || std::str::from_utf8(prefix))?.ok()
        }
        Err(_) => None,
    })
}

fn account_detection_work<T>(
    scope: &mut DetectionScope<'_, '_>,
    byte_count: usize,
    work: impl FnOnce() -> T,
) -> DetectionResult<T> {
    if byte_count == 0 {
        return Ok(work());
    }
    scope.with_work(byte_count as u64, || Ok(work()))
}
