use baozi_import::ImportError;

use crate::invalid;

pub(crate) fn floats<const N: usize>(text: &str) -> Result<[f32; N], ImportError> {
    let mut components = text.split_ascii_whitespace();
    let mut result = [0.0; N];
    for lane in &mut result {
        *lane = scalar(
            components
                .next()
                .ok_or_else(|| invalid("too few vector components"))?,
        )?;
    }
    if components.next().is_some() {
        return Err(invalid("too many vector components"));
    }
    Ok(result)
}

pub(crate) fn scalar(text: &str) -> Result<f32, ImportError> {
    text.trim()
        .parse::<f32>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(|| invalid("expected a finite number"))
}
