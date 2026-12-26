//! Bound Python input before copying it, without trusting iterable length hints.

use baozi::model::{ModelError, ModelErrorKind};
use pyo3::exceptions::{PyMemoryError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PySlice, PyString};

use crate::error;

pub(crate) const CHUNK_CODE_POINTS: usize = 16_384;

pub(crate) fn checkpoint(py: Python<'_>, index: usize) -> PyResult<()> {
    if index.is_multiple_of(1024) {
        py.check_signals()?;
    }
    Ok(())
}

pub(crate) fn model_limit(py: Python<'_>, resource: &'static str) -> PyErr {
    error::model(
        py,
        ModelError::new(ModelErrorKind::BudgetExceeded, resource),
    )
}

pub(crate) fn sequence<T>(
    input: &Bound<'_, PyAny>,
    max_items: usize,
    remaining: &mut usize,
    exceeded: impl Fn() -> PyErr,
    mut convert: impl FnMut(&Bound<'_, PyAny>, &mut usize) -> PyResult<T>,
) -> PyResult<Vec<T>> {
    let mut output = Vec::new();
    for (index, item) in input.try_iter()?.enumerate() {
        let item = item?;
        checkpoint(input.py(), index)?;
        if index >= max_items {
            return Err(exceeded());
        }
        *remaining = remaining
            .checked_sub(size_of::<T>())
            .ok_or_else(&exceeded)?;
        let value = convert(&item, remaining)?;
        output
            .try_reserve(1)
            .map_err(|_| PyMemoryError::new_err("could not allocate input sequence"))?;
        output.push(value);
    }
    Ok(output)
}

// Mapping keys are always strings. Values are either text or fixed-size scalars
// and handles. Bill every yielded pair, even if a key is repeated.
pub(crate) fn mapping<'py>(
    input: &Bound<'py, PyAny>,
    max_items: usize,
    mut remaining: usize,
    exceeded: impl Fn() -> PyErr,
) -> PyResult<impl Iterator<Item = PyResult<(String, Bound<'py, PyAny>)>>> {
    let py = input.py();
    let items = input.call_method0("items")?.try_iter()?;
    Ok(items.enumerate().map(move |(index, pair)| {
        let pair = pair?;
        checkpoint(py, index)?;
        if index >= max_items {
            return Err(exceeded());
        }
        let (key, value): (Bound<'_, PyString>, Bound<'_, PyAny>) = pair.extract()?;
        let key = text(&key, &mut remaining, &exceeded)?;
        let bytes = if let Ok(string) = value.cast::<PyString>() {
            bounded_utf8_size(string, string.code_point_len()?, remaining)?
                .map_err(|_| exceeded())?
        } else {
            size_of::<f64>()
        };
        remaining = remaining.checked_sub(bytes).ok_or_else(&exceeded)?;
        Ok((key, value))
    }))
}

pub(crate) fn options<'py>(
    input: &Bound<'py, PyAny>,
) -> PyResult<impl Iterator<Item = PyResult<(String, Bound<'py, PyAny>)>>> {
    // Option dictionaries have a small fixed vocabulary, independent of asset size.
    mapping(input, 1024, 64 * 1024, || {
        PyValueError::new_err("option mapping exceeds its input budget")
    })
}

pub(crate) fn text(
    source: &Bound<'_, PyString>,
    remaining: &mut usize,
    exceeded: impl Fn() -> PyErr,
) -> PyResult<String> {
    let points = source.code_point_len()?;
    let direct = direct_utf8(source, points, *remaining)?;
    let size = match &direct {
        Some(bytes) => bytes.as_bytes().len(),
        None => bounded_utf8_size(source, points, *remaining)?.map_err(|_| exceeded())?,
    };
    *remaining -= size;
    let mut owned = String::new();
    owned
        .try_reserve_exact(size)
        .map_err(|_| PyMemoryError::new_err("could not allocate input string"))?;
    let mut append = |bytes: &Bound<'_, PyBytes>| {
        owned.push_str(std::str::from_utf8(bytes.as_bytes()).expect("Python encoded UTF-8"));
    };
    if let Some(bytes) = direct {
        append(&bytes);
    } else {
        for chunk in utf8_chunks(source, points, utf8_chunk_size(size))? {
            append(&chunk?.0);
        }
    }
    Ok(owned)
}

// Four bytes per code point is an upper bound even for mixed-width strings.
// Keep larger encodings interruptible regardless of the caller's budget.
pub(crate) fn direct_utf8<'py>(
    source: &Bound<'py, PyString>,
    points: usize,
    limit: usize,
) -> PyResult<Option<Bound<'py, PyBytes>>> {
    (points <= (limit / 4).min(CHUNK_CODE_POINTS))
        .then(|| source.encode_utf8())
        .transpose()
}

pub(crate) fn bounded_utf8_bytes<'py>(
    source: &Bound<'py, PyString>,
    limit: usize,
    memory_limit: usize,
) -> PyResult<Result<Bound<'py, PyBytes>, usize>> {
    let code_points = source.code_point_len()?;
    // The core parser bills the encoded input buffer. Borrow immutable Python
    // bytes directly to avoid the extra Rust copy made by abi3-py39 to_cow().
    if let Some(bytes) = direct_utf8(source, code_points, limit)? {
        return Ok(Ok(bytes));
    }
    let size = match bounded_utf8_size(source, code_points, limit)? {
        Ok(size) => size,
        Err(bytes) => return Ok(Err(bytes)),
    };

    // CPython can reserve four bytes per code point when encoding a mixed-width
    // string. Fill the exact-sized buffer by slices after the length check.
    let chunk_size = utf8_chunk_size(limit.min(memory_limit - size));
    PyBytes::new_with(source.py(), size, |mut output| {
        for chunk in utf8_chunks(source, code_points, chunk_size)? {
            let (encoded, _) = chunk?;
            let bytes = encoded.as_bytes();
            let (head, tail) = output.split_at_mut(bytes.len());
            head.copy_from_slice(bytes);
            output = tail;
        }
        Ok(())
    })
    .map(Ok)
}

fn bounded_utf8_size(
    source: &Bound<'_, PyString>,
    code_points: usize,
    limit: usize,
) -> PyResult<Result<usize, usize>> {
    // Each unscanned code point contributes at least one UTF-8 byte.
    let mut size = code_points;
    if size > limit {
        return Ok(Err(size));
    }
    for chunk in utf8_chunks(source, code_points, utf8_chunk_size(limit))? {
        let (encoded, points) = chunk?;
        size = size.saturating_add(encoded.as_bytes().len() - points);
        if size > limit {
            return Ok(Err(size));
        }
    }
    Ok(Ok(size))
}

fn utf8_chunk_size(bytes: usize) -> usize {
    // A slice and its UTF-8 encoding can each use four bytes per code point.
    (bytes / 8).clamp(1, CHUNK_CODE_POINTS)
}

pub(crate) fn utf8_chunks<'a, 'py>(
    source: &'a Bound<'py, PyString>,
    code_points: usize,
    chunk_size: usize,
) -> PyResult<impl Iterator<Item = PyResult<(Bound<'py, PyBytes>, usize)>> + 'a> {
    let py = source.py();
    let get_slice = py.get_type::<PyString>().getattr("__getitem__")?;
    let slice_type = py.get_type::<PySlice>();
    Ok((0..code_points).step_by(chunk_size).map(move |start| {
        py.check_signals()?;
        let end = start.saturating_add(chunk_size).min(code_points);
        let slice = slice_type.call1((start, end, 1))?;
        let chunk = get_slice.call1((source, slice))?.cast_into::<PyString>()?;
        Ok((chunk.encode_utf8()?, end - start))
    }))
}
