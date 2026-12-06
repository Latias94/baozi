use super::*;
use crate::error::{BaoziInvalidInputError, BaoziLimitExceededError};
use pyo3::exceptions::PyUnicodeEncodeError;

fn with_python(test: impl FnOnce(Python<'_>)) {
    Python::initialize();
    Python::attach(|py| {
        let module = PyModule::new(py, "request_tests").unwrap();
        error::register(&module).unwrap();
        test(py);
    });
}

fn assert_limit(py: Python<'_>, err: PyErr) {
    assert!(err.is_instance_of::<BaoziLimitExceededError>(py));
    assert_eq!(
        err.value(py)
            .getattr("code")
            .unwrap()
            .extract::<String>()
            .unwrap(),
        "session.budget_exceeded"
    );
}

#[test]
fn buffer_growth_respects_the_exact_capacity_limit() {
    let mut buffer = RequestBuffer::new(37);
    for _ in 0..37 {
        buffer.write_all(b"x").unwrap();
        assert!(buffer.bytes.capacity() <= 37);
    }
    assert_eq!(
        buffer.write_all(b"y").unwrap_err().kind(),
        io::ErrorKind::FileTooLarge
    );
    assert_eq!(buffer.bytes, b"x".repeat(37));
    let mut empty = RequestBuffer::new(0);
    empty.write_all(b"").unwrap();
    assert_eq!(
        empty.write_all(b"x").unwrap_err().kind(),
        io::ErrorKind::FileTooLarge
    );
    assert_eq!(empty.bytes.capacity(), 0);
}

#[test]
fn raw_text_preserves_utf8_at_exact_budget_boundaries() {
    with_python(|py| {
        for character in ["a", "é", "雪", "😀"] {
            let source = character.repeat(CHUNK_CODE_POINTS + 1);
            let text = PyString::new(py, &source);
            let exact = source.len();
            assert_eq!(encode_text(&text, exact).unwrap(), source.as_bytes());
            assert_eq!(
                encode_text(&text, 4 * (CHUNK_CODE_POINTS + 1)).unwrap(),
                source.as_bytes()
            );
            assert_limit(py, encode_text(&text, exact - 1).unwrap_err());
        }
        let text = py.eval(cr"'\ud800'", None, None).unwrap();
        let err = encode_text(text.cast::<PyString>().unwrap(), 4).unwrap_err();
        assert!(err.is_instance_of::<BaoziInvalidInputError>(py));
        assert!(
            err.cause(py)
                .unwrap()
                .is_instance_of::<PyUnicodeEncodeError>(py)
        );
    });
}

#[test]
fn mapping_encoder_matches_python_number_and_string_semantics() {
    with_python(|py| {
        let scope = PyDict::new(py);
        let result = py.run(
            cr#"class Number(int):
    def __repr__(self):
        return 'wrong'
class Real(float):
    def __repr__(self):
        return 'wrong'
class Text(str):
    def __getitem__(self, key):
        raise AssertionError('use the built-in str slicing implementation')
shared = [None, True, False, -2**63, 2**63, 2**64 - 1, 2**64, -2**128, Number(2**100)]
request = {
    'scalars': shared,
    'reused': shared,
    'floats': (1.0, -0.0, 1e-7, 1e20, 5e-324, Real(1.25)),
    'strings': ('\"\\' + ''.join(map(chr, range(32))), Text('é雪😀\n' * 16385)),
    '雪😀': {'empty': [], 'object': {}}
}
"#,
            Some(&scope),
            None,
        );
        if let Err(err) = result {
            err.print(py);
            panic!("could not construct the encoder test values");
        }
        let request = scope.get_item("request").unwrap().unwrap();
        let options = PyDict::new(py);
        options.set_item("ensure_ascii", false).unwrap();
        options.set_item("separators", (",", ":")).unwrap();
        let expected = py
            .import("json")
            .unwrap()
            .call_method("dumps", (&request,), Some(&options))
            .unwrap()
            .cast_into::<PyString>()
            .unwrap()
            .encode_utf8()
            .unwrap();
        let exact = expected.as_bytes().len();
        assert_eq!(
            encode_mapping(&request, exact).unwrap(),
            expected.as_bytes()
        );
        assert_limit(py, encode_mapping(&request, exact - 1).unwrap_err());

        let text = py
            .eval(c"Text('😀' * 17000)", Some(&scope), None)
            .unwrap()
            .cast_into::<PyString>()
            .unwrap();
        assert_eq!(
            encode_text(&text, 68000).unwrap(),
            "😀".repeat(17000).as_bytes()
        );
    });
}

#[test]
fn oversized_integers_are_rejected_before_decimal_conversion() {
    with_python(|py| {
        let request = py.eval(c"{'number': 1 << 100000}", None, None).unwrap();
        assert_limit(py, encode_mapping(&request, 100).unwrap_err());
    });
}

#[test]
fn mapping_container_depth_boundary_is_explicit() {
    with_python(|py| {
        let request = PyDict::new(py);
        let mut value = py.None().into_bound(py);
        for _ in 1..MAX_CONTAINER_DEPTH {
            value = PyList::new(py, [value]).unwrap().into_any();
        }
        request.set_item("value", &value).unwrap();
        assert!(encode_mapping(request.as_any(), 4096).is_ok());
        request
            .set_item("value", PyList::new(py, [value]).unwrap())
            .unwrap();
        let err = encode_mapping(request.as_any(), 4096).unwrap_err();
        assert!(err.is_instance_of::<BaoziInvalidInputError>(py));
        assert!(err.to_string().contains("depth"));
    });
}
