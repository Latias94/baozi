use baozi_import::ImportError;

use crate::invalid;

pub(crate) fn floats<const N: usize>(text: &str) -> Result<[f32; N], ImportError> {
    vector(text, scalar)
}

pub(crate) fn floats64<const N: usize>(text: &str) -> Result<[f64; N], ImportError> {
    vector(text, scalar64)
}

fn vector<T: Copy + Default, const N: usize>(
    text: &str,
    scalar: impl Fn(&str) -> Result<T, ImportError>,
) -> Result<[T; N], ImportError> {
    let mut components = text.split_ascii_whitespace();
    let mut result = [T::default(); N];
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

pub(crate) fn scalar64(text: &str) -> Result<f64, ImportError> {
    text.trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
        .ok_or_else(|| invalid("expected a finite number"))
}

pub(crate) fn nonnegative(text: &str) -> Option<f64> {
    scalar64(text).ok().filter(|&value| value >= 0.0)
}
