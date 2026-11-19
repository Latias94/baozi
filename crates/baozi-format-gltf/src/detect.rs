use baozi_import::{
    DetectionInconclusive, DetectionOutcome, DetectionResult, DetectionScope, Probe,
    ReadConfidence, ReadHint,
};

pub(crate) fn can_read(
    probe: &Probe<'_>,
    hint: &ReadHint,
    scope: &mut DetectionScope<'_, '_>,
) -> DetectionResult<DetectionOutcome> {
    if starts_with_accounted(scope, probe.bytes(), b"glTF")? {
        return Ok(DetectionOutcome::Match(ReadConfidence::Certain));
    }

    let json_object = json_object_prefix(probe, scope)?;
    let extension_match = hint.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("gltf") || extension.eq_ignore_ascii_case("glb")
    });
    if let Some(text) = json_object
        && has_gltf_json_signature(text, scope)?
    {
        Ok(DetectionOutcome::Match(ReadConfidence::Likely))
    } else if extension_match {
        Ok(DetectionOutcome::Match(ReadConfidence::Maybe))
    } else if !probe.is_complete() {
        Ok(DetectionOutcome::Inconclusive(
            DetectionInconclusive::ProbeExhausted,
        ))
    } else if json_object.is_some() {
        Ok(DetectionOutcome::Inconclusive(
            DetectionInconclusive::InsufficientContentEvidence,
        ))
    } else {
        Ok(DetectionOutcome::NoMatch)
    }
}

fn json_object_prefix<'bytes>(
    probe: &Probe<'bytes>,
    scope: &mut DetectionScope<'_, '_>,
) -> DetectionResult<Option<&'bytes str>> {
    let Some(text) = valid_utf8_prefix(probe, scope)? else {
        return Ok(None);
    };
    let text = strip_bom_accounted(text, scope)?;
    let text = account_detection_work(scope, text.len(), || text.trim_start())?;
    Ok(starts_with_accounted(scope, text.as_bytes(), b"{")?.then_some(text))
}

fn has_gltf_json_signature(
    text: &str,
    scope: &mut DetectionScope<'_, '_>,
) -> DetectionResult<bool> {
    for needle in ["\"asset\"", "\"version\"", "\"2.0\""] {
        let contains = account_detection_work(scope, text.len(), || text.contains(needle))?;
        if !contains {
            return Ok(false);
        }
    }
    Ok(true)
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

fn strip_bom_accounted<'text>(
    text: &'text str,
    scope: &mut DetectionScope<'_, '_>,
) -> DetectionResult<&'text str> {
    const UTF8_BOM: &str = "\u{feff}";
    let inspected = if text.len() >= UTF8_BOM.len() {
        UTF8_BOM.len()
    } else {
        0
    };
    account_detection_work(scope, inspected, || {
        text.strip_prefix(UTF8_BOM).unwrap_or(text)
    })
}

fn starts_with_accounted(
    scope: &mut DetectionScope<'_, '_>,
    bytes: &[u8],
    prefix: &[u8],
) -> DetectionResult<bool> {
    let inspected = if bytes.len() >= prefix.len() {
        prefix.len()
    } else {
        0
    };
    account_detection_work(scope, inspected, || bytes.starts_with(prefix))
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
