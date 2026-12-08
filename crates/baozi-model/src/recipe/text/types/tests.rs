use super::{
    Dim, Ty, Typed, Val, eval_binary, eval_builtin, eval_unary, type_binary, type_builtin,
};

const FLOAT: Ty = Ty::Number(Dim::FLOAT);
const LENGTH: Ty = Ty::Number(Dim::LENGTH);
const ANGLE: Ty = Ty::Number(Dim::ANGLE);

fn array(element: Ty, len: Option<usize>) -> Ty {
    Ty::Array(Box::new(element), len)
}

fn signed(ty: Ty, value: i64) -> Typed {
    Typed {
        ty,
        value: Val::Int(value),
    }
}

fn unsigned(value: u64) -> Typed {
    Typed {
        ty: Ty::Uint,
        value: Val::Uint(value),
    }
}

fn number(ty: Ty, value: f64) -> Typed {
    Typed {
        ty,
        value: Val::Number(value),
    }
}

#[test]
fn literal_unification_is_symmetric_and_does_not_escape_let() {
    for expected in [Ty::Int, Ty::Uint, FLOAT, LENGTH, ANGLE] {
        assert_eq!(Ty::ZeroLiteral.unify(&expected).unwrap(), expected);
        assert_eq!(expected.unify(&Ty::ZeroLiteral).unwrap(), expected);
    }
    for expected in [Ty::Int, Ty::Uint, FLOAT] {
        assert_eq!(Ty::PosIntLiteral.unify(&expected).unwrap(), expected);
        assert_eq!(expected.unify(&Ty::PosIntLiteral).unwrap(), expected);
    }
    assert!(LENGTH.unify(&Ty::PosIntLiteral).is_err());
    assert!(ANGLE.unify(&FLOAT).is_err());
    assert!(Ty::Int.unify(&Ty::Uint).is_err());

    let origin_type = array(Ty::ZeroLiteral, Some(3));
    let typed_origin = array(LENGTH, Some(3));
    assert!(typed_origin.accepts(&origin_type));
    assert!(!typed_origin.accepts(&origin_type.collapse()));
    let origin = Typed {
        ty: origin_type,
        value: Val::Array(vec![Val::Int(0); 3]),
    };
    assert_eq!(
        origin.coerce(&typed_origin).unwrap().value,
        Val::Array(vec![Val::Number(0.0); 3])
    );

    let mixed_literals = Ty::ZeroLiteral.unify(&Ty::PosIntLiteral).unwrap();
    assert!(Ty::Uint.accepts(&mixed_literals));
    assert!(!LENGTH.accepts(&mixed_literals));
    assert!(array(array(Ty::Shape, Some(1)), None).contains_shape());
}

#[test]
fn slice_widening_and_exact_vector_promotion_are_recursive() {
    let row = array(Ty::Int, Some(2));
    let typed_row = array(FLOAT, Some(2));
    let slice = array(typed_row.clone(), None);
    let fixed = array(row, Some(1));
    assert!(slice.accepts(&fixed));
    assert!(!array(typed_row.clone(), Some(1)).accepts(&slice));
    assert!(fixed.unify(&Ty::EmptyArray).is_err());
    for empty in [array(typed_row, Some(0)), slice.clone()] {
        assert_eq!(empty.unify(&Ty::EmptyArray).unwrap(), empty);
        assert_eq!(Ty::EmptyArray.unify(&empty).unwrap(), empty);
    }

    let input = |value| Typed {
        ty: fixed.clone(),
        value: Val::Array(vec![Val::Array(vec![Val::Int(1), Val::Int(value)])]),
    };
    assert_eq!(
        input(9_007_199_254_740_994).coerce(&slice).unwrap().value,
        Val::Array(vec![Val::Array(vec![
            Val::Number(1.0),
            Val::Number(9_007_199_254_740_994.0),
        ])])
    );
    assert_eq!(
        input(9_007_199_254_740_993)
            .coerce(&slice)
            .unwrap_err()
            .code,
        "bzi.inexact_int_to_float"
    );
}

#[test]
fn arithmetic_keeps_integer_signedness_and_compares_without_promotion() {
    let one = || signed(Ty::PosIntLiteral, 1);
    assert_eq!(eval_binary("-", unsigned(6), one()).unwrap(), unsigned(5));
    assert_eq!(
        eval_binary("<", signed(Ty::Int, i64::MAX), unsigned(u64::MAX))
            .unwrap()
            .value,
        Val::Bool(true)
    );
    assert_eq!(
        eval_binary("==", signed(Ty::Int, -1), unsigned(u64::MAX))
            .unwrap()
            .value,
        Val::Bool(false)
    );
    assert!(type_binary("+", &Ty::Int, &Ty::Uint).is_err());
    for failure in [
        eval_binary("+", signed(Ty::Int, i64::MAX), one()),
        eval_binary("-", unsigned(0), one()),
        eval_binary("*", unsigned(u64::MAX), unsigned(2)),
        eval_unary("-", signed(Ty::Int, i64::MIN)),
        eval_builtin("abs", vec![signed(Ty::Int, i64::MIN)]),
    ] {
        assert_eq!(failure.unwrap_err().code, "bzi.integer_overflow");
    }
    assert_eq!(
        eval_binary("/", one(), signed(Ty::PosIntLiteral, 2)).unwrap(),
        number(FLOAT, 0.5)
    );
}

#[test]
fn dimensional_arithmetic_checks_exponents_and_zero_context() {
    let area = Ty::Number(Dim {
        len: 2,
        ..Dim::FLOAT
    });
    let zero = || signed(Ty::ZeroLiteral, 0);
    assert_eq!(type_binary("*", &LENGTH, &LENGTH).unwrap(), area);
    assert_eq!(type_builtin("sqrt", &[area]).unwrap(), LENGTH);
    assert!(type_builtin("sqrt", &[LENGTH]).is_err());
    assert!(type_builtin("hypot", &[ANGLE, ANGLE]).is_err());
    let max_length = Ty::Number(Dim {
        len: i8::MAX,
        ..Dim::FLOAT
    });
    let min_angle = Ty::Number(Dim {
        ang: i8::MIN,
        ..Dim::FLOAT
    });
    for failure in [
        type_binary("*", &max_length, &LENGTH),
        type_binary("/", &min_angle, &ANGLE),
    ] {
        assert_eq!(failure.unwrap_err().code, "bzi.dimension_overflow");
    }
    assert_eq!(
        eval_binary("+", number(LENGTH, 0.01), zero()).unwrap(),
        number(LENGTH, 0.01)
    );
    assert_eq!(
        eval_binary("*", zero(), number(LENGTH, 0.01)).unwrap(),
        number(LENGTH, 0.0)
    );
    assert_eq!(eval_binary("+", zero(), zero()).unwrap().ty, Ty::Int);
    assert_eq!(
        eval_builtin("hypot", vec![zero(), zero()]).unwrap(),
        number(FLOAT, 0.0)
    );
    assert_eq!(
        eval_builtin("atan2", vec![zero(), zero()]).unwrap(),
        number(ANGLE, 0.0)
    );
    assert_eq!(
        eval_builtin("clamp", vec![zero(), zero(), number(LENGTH, 2.0)]).unwrap(),
        number(LENGTH, 0.0)
    );
}

#[test]
fn builtins_use_kernel_bits_and_report_domain_failures() {
    let sin = eval_builtin("sin", vec![number(ANGLE, 30.0)]).unwrap();
    let Val::Number(sin) = sin.value else {
        panic!("expected a float");
    };
    assert_eq!(sin.to_bits(), 0x3fe0_0000_0000_0000);
    for name in ["min", "max"] {
        let result = eval_builtin(name, vec![number(FLOAT, -0.0), number(FLOAT, 0.0)]).unwrap();
        let Val::Number(result) = result.value else {
            panic!("expected a float");
        };
        assert_eq!(result.to_bits(), 0);
    }
    assert_eq!(
        eval_builtin("round", vec![number(FLOAT, -2.5)]).unwrap(),
        signed(Ty::Int, -3)
    );
    assert_eq!(
        eval_builtin("ceil", vec![number(LENGTH, 0.015)]).unwrap(),
        number(LENGTH, 1.0)
    );
    let ends = vec![
        number(LENGTH, 2.0),
        number(LENGTH, 4.0),
        number(FLOAT, 0.25),
    ];
    assert_eq!(eval_builtin("lerp", ends).unwrap(), number(LENGTH, 2.5));
    for failure in [
        eval_binary("/", number(LENGTH, 1.0), number(FLOAT, 0.0)),
        eval_builtin("tan", vec![number(ANGLE, 90.0)]),
        eval_builtin("sqrt", vec![number(FLOAT, -1.0)]),
        eval_builtin(
            "approx_eq",
            vec![number(FLOAT, 1.0), number(FLOAT, 1.0), number(FLOAT, -0.25)],
        ),
    ] {
        assert_eq!(failure.unwrap_err().code, "bzi.math_domain_error");
    }
    assert_eq!(
        eval_builtin("clamp", vec![unsigned(0), unsigned(2), unsigned(1)])
            .unwrap_err()
            .code,
        "bzi.invalid_clamp_bounds"
    );
}
