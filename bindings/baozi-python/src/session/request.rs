use std::io::{self, Write};

use baozi::session::{SessionError, SessionErrorKind};
use pyo3::exceptions::{
    PyKeyboardInterrupt, PyMemoryError, PyOverflowError, PyRecursionError, PyTypeError,
    PyValueError,
};
use pyo3::prelude::*;
use pyo3::types::{
    PyBool, PyByteArray, PyBytes, PyDict, PyFloat, PyInt, PyList, PySlice, PyString, PyTuple,
};
use serde_json::ser::{CharEscape, CompactFormatter, Formatter};

use crate::error;

const CHUNK_CODE_POINTS: usize = 16_384;
const MAX_CONTAINER_DEPTH: usize = 256;

pub(super) fn encode_text(text: &Bound<'_, PyString>, limit: usize) -> PyResult<Vec<u8>> {
    let mut output = RequestBuffer::new(limit);
    // At most four UTF-8 bytes per code point. Only encode the whole request
    // when this upper bound fits the budget.
    visit_utf8(text, limit, limit / 4, |bytes| {
        output
            .write_all(bytes)
            .map_err(|err| write_error(text.py(), err))
    })?;
    Ok(output.bytes)
}

pub(super) fn encode_mapping(request: &Bound<'_, PyAny>, limit: usize) -> PyResult<Vec<u8>> {
    let py = request.py();
    let mut encoder = JsonEncoder {
        py,
        mapping_type: py.import("collections.abc")?.getattr("Mapping")?,
        output: RequestBuffer::new(limit),
        active: Vec::new(),
    };
    if !encoder.is_mapping(request)? {
        return Err(invalid_request(py, "expected a JSON string or mapping"));
    }
    encoder
        .container(request, |encoder| encoder.mapping(request))
        .map_err(|err| conversion_error(py, err))?;
    Ok(encoder.output.bytes)
}

/// Visits strictly encoded UTF-8 without building an unbounded Python bytes object.
fn visit_utf8(
    text: &Bound<'_, PyString>,
    limit: usize,
    direct_code_points: usize,
    mut visit: impl FnMut(&[u8]) -> PyResult<()>,
) -> PyResult<()> {
    let py = text.py();
    let length = text.code_point_len()?;
    if length > limit {
        return Err(request_limit(py));
    }
    if length <= direct_code_points {
        let bytes = text
            .encode_utf8()
            .map_err(|err| conversion_error(py, err))?;
        return visit(bytes.as_bytes());
    }

    // Use the built-in str slicing implementation, including for subclasses.
    // Both slicing and encode_utf8 are available with abi3-py39.
    let get_slice = py.get_type::<PyString>().getattr("__getitem__")?;
    let slice_type = py.get_type::<PySlice>();
    for start in (0..length).step_by(CHUNK_CODE_POINTS) {
        let end = start.saturating_add(CHUNK_CODE_POINTS).min(length);
        let slice = slice_type.call1((start, end, 1))?;
        let chunk = get_slice.call1((text, slice))?.cast_into::<PyString>()?;
        let bytes = chunk
            .encode_utf8()
            .map_err(|err| conversion_error(py, err))?;
        visit(bytes.as_bytes())?;
    }
    Ok(())
}

struct RequestBuffer {
    bytes: Vec<u8>,
    limit: usize,
}

impl RequestBuffer {
    fn new(limit: usize) -> Self {
        Self {
            bytes: Vec::new(),
            limit,
        }
    }

    fn remaining(&self) -> usize {
        self.limit - self.bytes.len()
    }

    fn write_escaped(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut start = 0;
        for (index, &byte) in bytes.iter().enumerate() {
            let escape = match byte {
                b'"' => CharEscape::Quote,
                b'\\' => CharEscape::ReverseSolidus,
                b'\x08' => CharEscape::Backspace,
                b'\x0c' => CharEscape::FormFeed,
                b'\n' => CharEscape::LineFeed,
                b'\r' => CharEscape::CarriageReturn,
                b'\t' => CharEscape::Tab,
                0..=0x1f => CharEscape::AsciiControl(byte),
                _ => continue,
            };
            self.write_all(&bytes[start..index])?;
            CompactFormatter.write_char_escape(self, escape)?;
            start = index + 1;
        }
        self.write_all(&bytes[start..])
    }
}

impl Write for RequestBuffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.remaining() {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        let required = self.bytes.len() + bytes.len();
        if required > self.bytes.capacity() {
            // Grow geometrically without letting Vec's capacity overshoot the budget.
            let capacity = required
                .max(self.bytes.capacity().saturating_mul(2))
                .min(self.limit);
            self.bytes
                .try_reserve_exact(capacity - self.bytes.len())
                .map_err(|_| io::ErrorKind::OutOfMemory)?;
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

struct JsonEncoder<'py> {
    py: Python<'py>,
    mapping_type: Bound<'py, PyAny>,
    output: RequestBuffer,
    active: Vec<usize>,
}

impl<'py> JsonEncoder<'py> {
    fn append(&mut self, bytes: &[u8]) -> PyResult<()> {
        self.output
            .write_all(bytes)
            .map_err(|err| write_error(self.py, err))
    }

    fn is_mapping(&self, value: &Bound<'py, PyAny>) -> PyResult<bool> {
        Ok(value.is_instance_of::<PyDict>() || value.is_instance(&self.mapping_type)?)
    }

    fn container(
        &mut self,
        value: &Bound<'py, PyAny>,
        encode: impl FnOnce(&mut Self) -> PyResult<()>,
    ) -> PyResult<()> {
        let identity = value.as_ptr() as usize;
        if self.active.contains(&identity) {
            return Err(invalid_request(self.py, "circular reference in request"));
        }
        if self.active.len() >= MAX_CONTAINER_DEPTH {
            return Err(invalid_request(self.py, "request container depth exceeded"));
        }
        self.active.push(identity);
        let result = encode(self);
        self.active.pop();
        result
    }

    fn mapping(&mut self, value: &Bound<'py, PyAny>) -> PyResult<()> {
        self.append(b"{")?;
        // Python's items() is a lazy view for dict and the Mapping ABC. The
        // PyO3 mapping.items() helper would materialize a list of every pair.
        for (index, item) in value.call_method0("items")?.try_iter()?.enumerate() {
            let mut pair = item?.try_iter()?;
            let (Some(key), Some(value), None) = (
                pair.next().transpose()?,
                pair.next().transpose()?,
                pair.next().transpose()?,
            ) else {
                return Err(invalid_request(
                    self.py,
                    "mapping items must be key/value pairs",
                ));
            };
            let key = key
                .cast::<PyString>()
                .map_err(|_| invalid_request(self.py, "JSON object keys must be strings"))?;
            if index != 0 {
                self.append(b",")?;
            }
            self.string(key)?;
            self.append(b":")?;
            self.value(&value)?;
        }
        self.append(b"}")
    }

    fn array(&mut self, value: &Bound<'py, PyAny>) -> PyResult<()> {
        self.append(b"[")?;
        for (index, item) in value.try_iter()?.enumerate() {
            if index != 0 {
                self.append(b",")?;
            }
            self.value(&item?)?;
        }
        self.append(b"]")
    }

    fn string(&mut self, value: &Bound<'py, PyString>) -> PyResult<()> {
        self.append(b"\"")?;
        let limit = self.output.remaining().saturating_sub(1);
        let direct = (limit / 4).min(CHUNK_CODE_POINTS);
        visit_utf8(value, limit, direct, |bytes| {
            self.output
                .write_escaped(bytes)
                .map_err(|err| write_error(self.py, err))
        })?;
        self.append(b"\"")
    }

    fn integer(&mut self, value: &Bound<'py, PyInt>) -> PyResult<()> {
        match value.extract::<i64>() {
            Ok(number) => {
                return CompactFormatter
                    .write_i64(&mut self.output, number)
                    .map_err(|err| write_error(self.py, err));
            }
            Err(err) if err.is_instance_of::<PyOverflowError>(self.py) => {}
            Err(err) => return Err(err),
        }
        match value.extract::<u64>() {
            Ok(number) => {
                return CompactFormatter
                    .write_u64(&mut self.output, number)
                    .map_err(|err| write_error(self.py, err));
            }
            Err(err) if err.is_instance_of::<PyOverflowError>(self.py) => {}
            Err(err) => return Err(err),
        }

        let int_type = self.py.get_type::<PyInt>();
        let bits = int_type
            .call_method1("bit_length", (value,))?
            .extract::<usize>()?;
        // Use a lower bound on log10(2) to reject oversized decimal integers
        // before creating their string representation. Values that might fit
        // are still checked against the actual byte budget below.
        let min_digits = (bits.saturating_sub(1) as u128 * 301_029_995) / 1_000_000_000 + 1;
        let limit = self.output.remaining();
        if min_digits > limit as u128 {
            return Err(request_limit(self.py));
        }
        let decimal = int_type
            .call_method1("__repr__", (value,))?
            .cast_into::<PyString>()?;
        visit_utf8(
            &decimal,
            limit,
            (limit / 4).min(CHUNK_CODE_POINTS),
            |bytes| self.append(bytes),
        )
    }

    fn float(&mut self, value: &Bound<'py, PyFloat>) -> PyResult<()> {
        if !value.value().is_finite() {
            return Err(invalid_request(self.py, "JSON numbers must be finite"));
        }
        // Keep Python's numeric spelling so previously serialized raw recipes
        // and the same mapping still identify the same idempotent intent.
        let decimal = self
            .py
            .get_type::<PyFloat>()
            .call_method1("__repr__", (value,))?
            .cast_into::<PyString>()?;
        self.append(decimal.encode_utf8()?.as_bytes())
    }

    fn value(&mut self, value: &Bound<'py, PyAny>) -> PyResult<()> {
        if value.is_none() {
            self.append(b"null")
        } else if let Ok(boolean) = value.cast::<PyBool>() {
            self.append(if boolean.is_true() { b"true" } else { b"false" })
        } else if let Ok(integer) = value.cast::<PyInt>() {
            self.integer(integer)
        } else if let Ok(float) = value.cast::<PyFloat>() {
            self.float(float)
        } else if let Ok(string) = value.cast::<PyString>() {
            self.string(string)
        } else if value.is_instance_of::<PyList>() || value.is_instance_of::<PyTuple>() {
            self.container(value, |encoder| encoder.array(value))
        } else if value.is_instance_of::<PyBytes>() || value.is_instance_of::<PyByteArray>() {
            Err(invalid_request(self.py, "bytes are not JSON values"))
        } else if self.is_mapping(value)? {
            self.container(value, |encoder| encoder.mapping(value))
        } else {
            Err(invalid_request(self.py, "unsupported JSON value type"))
        }
    }
}

fn request_limit(py: Python<'_>) -> PyErr {
    error::session(
        py,
        SessionError::new(
            SessionErrorKind::BudgetExceeded,
            "request byte budget exceeded",
        ),
    )
}

fn invalid_request(py: Python<'_>, message: &str) -> PyErr {
    error::session(
        py,
        SessionError::new(SessionErrorKind::InvalidRequest, message),
    )
}

fn conversion_error(py: Python<'_>, original: PyErr) -> PyErr {
    if original.is_instance_of::<PyMemoryError>(py)
        || original.is_instance_of::<PyKeyboardInterrupt>(py)
    {
        return original;
    }
    if original.is_instance_of::<PyValueError>(py)
        || original.is_instance_of::<PyTypeError>(py)
        || original.is_instance_of::<PyRecursionError>(py)
    {
        let err = invalid_request(py, "request contains invalid JSON content");
        err.set_cause(py, Some(original));
        err
    } else {
        original
    }
}

fn write_error(py: Python<'_>, err: io::Error) -> PyErr {
    match err.kind() {
        io::ErrorKind::FileTooLarge => request_limit(py),
        io::ErrorKind::OutOfMemory => {
            PyMemoryError::new_err("could not allocate the request buffer")
        }
        _ => error::session(py, SessionError::new(SessionErrorKind::Io, err)),
    }
}

#[cfg(test)]
mod tests;
