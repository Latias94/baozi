use crate::recipe::text::parser::{Field, Form, Value};
use crate::recipe::text::{TextError, TextSpan};

use super::arithmetic::{common_number, require};
use super::{Dim, Ty, TypeError, Typed, Val, math};

const FLOAT: Ty = Ty::Number(Dim::FLOAT);
const ANGLE: Ty = Ty::Number(Dim::ANGLE);
const LENGTH: Ty = Ty::Number(Dim::LENGTH);

#[derive(Clone, Copy)]
enum SketchSignature {
    Fixed(usize, &'static [SketchArg]),
    Transform(usize, &'static [(&'static str, SketchArg)]),
    Translate,
    Boolean(&'static [&'static str]),
}

enum SketchArg {
    Length,
    Angle,
    Float,
    Count,
    String,
    Profile,
    Vector,
    Radii,
    Points,
}

impl SketchSignature {
    fn named(name: &str) -> Option<Self> {
        use SketchArg::*;

        Some(match name {
            "rect" => Self::Fixed(2, &[Length, Length]),
            "rounded_rect" => Self::Fixed(3, &[Length, Length, Radii, Count]),
            "circle" => Self::Fixed(1, &[Length, Count]),
            "slot" | "annulus" => Self::Fixed(2, &[Length, Length, Count]),
            "regular_polygon" => Self::Fixed(2, &[Count, Length]),
            "trapezoid" => Self::Fixed(3, &[Length, Length, Length]),
            "polygon_rounded" => Self::Fixed(1, &[Points, Count]),
            "translate_2d" => Self::Translate,
            "rotate_2d" => Self::Transform(1, &[("angle", Angle)]),
            "scale_2d" => Self::Transform(1, &[("sx", Float), ("sy", Float)]),
            "pattern_linear_2d" => Self::Transform(2, &[("count", Count), ("step", Vector)]),
            "pattern_polar_2d" => Self::Transform(1, &[("count", Count), ("angle_span", Angle)]),
            "union_2d" | "intersect_2d" => Self::Boolean(&["other", "others", "profiles"]),
            "difference_2d" => Self::Boolean(&["cut", "cutters", "profiles"]),
            "offset_2d" => Self::Transform(1, &[("delta", Length), ("join", String)]),
            "fillet_corners_2d" => Self::Transform(1, &[("radius", Length), ("segments", Count)]),
            _ => return None,
        })
    }

    fn signature(self, name: &str, args: &[Ty]) -> Result<Ty, TypeError> {
        use SketchArg::*;

        let expected = match self {
            Self::Fixed(min, expected) if (min..=expected.len()).contains(&args.len()) => expected,
            Self::Translate if args.len() == 2 => &[Profile, Vector],
            Self::Translate if args.len() == 3 => &[Profile, Length, Length],
            Self::Transform(min, parameters) => {
                if let [profile, rest @ ..] = args
                    && (min..=parameters.len()).contains(&rest.len())
                {
                    require(&Ty::Profile, profile)?;
                    for (argument, (_, expected)) in rest.iter().zip(parameters) {
                        expected.require(argument)?;
                    }
                    return Ok(Ty::Profile);
                }
                return Err(sketch_arity(
                    name,
                    &argument_count(min + 1, parameters.len() + 1),
                ));
            }
            Self::Boolean(_) => {
                match args {
                    [Ty::Array(element, count)] if count.is_none_or(|n| n >= 2) => {
                        require(&Ty::Profile, element)?;
                    }
                    [Ty::Profile, Ty::Array(element, count)] if count.is_none_or(|n| n >= 1) => {
                        require(&Ty::Profile, element)?;
                    }
                    [_, _, ..] => {
                        for ty in args {
                            require(&Ty::Profile, ty)?;
                        }
                    }
                    _ => {
                        return Err(sketch_arity(
                            name,
                            "at least two profiles or a list of profiles",
                        ));
                    }
                }
                return Ok(Ty::Profile);
            }
            Self::Fixed(min, expected) => {
                return Err(sketch_arity(name, &argument_count(min, expected.len())));
            }
            Self::Translate => {
                return Err(sketch_arity(
                    name,
                    "a profile and an XY vector or two lengths",
                ));
            }
        };
        for (argument, expected) in args.iter().zip(expected) {
            expected.require(argument)?;
        }
        Ok(Ty::Profile)
    }

    fn arguments(&self) -> String {
        let arguments = match self {
            Self::Translate => return "profile, [length; 2] or profile, length, length".into(),
            Self::Boolean(_) => return "profile, profile, ... or [profile]".into(),
            Self::Fixed(min, args) => args
                .iter()
                .enumerate()
                .map(|(i, arg)| arg.label(i >= *min))
                .collect::<Vec<_>>(),
            Self::Transform(min, args) => {
                let mut parameters = vec!["profile".to_owned()];
                parameters.extend(args.iter().enumerate().map(|(i, (name, arg))| {
                    let parameter = format!("{name}: {}", arg.label(false));
                    if i >= *min {
                        format!("[{parameter}]")
                    } else {
                        parameter
                    }
                }));
                parameters
            }
        };
        arguments.join(", ")
    }
}

fn argument_count(min: usize, max: usize) -> String {
    if min == max {
        format!("{min} arguments")
    } else {
        format!("{min} to {max} arguments")
    }
}

pub(in crate::recipe::text) fn is_profile_operation(name: &str) -> bool {
    matches!(
        SketchSignature::named(name),
        Some(
            SketchSignature::Transform(..)
                | SketchSignature::Translate
                | SketchSignature::Boolean(_)
        )
    )
}

pub(in crate::recipe::text) fn builtin_arguments<'a>(
    name: &str,
    args: &'a [Value],
    piped: bool,
    source: &str,
    span: TextSpan,
) -> Result<impl Iterator<Item = &'a Value> + use<'a>, TextError> {
    let arity = args
        .iter()
        .take_while(|arg| !matches!(arg.kind, Form::NamedArg(..)))
        .count();
    let (positional, named) = args.split_at(arity);
    let slots = if let Some(first) = named.first() {
        let supplied = arity + usize::from(piped);
        let named = named.iter().map(|arg| keyword_argument(arg, source));
        bind_named(name, named, supplied, piped, span, first.span)?
    } else {
        [None; 3]
    };
    Ok(positional.iter().chain(slots.into_iter().flatten()))
}

pub(in crate::recipe::text) fn profile_record_arguments<'a>(
    name: &str,
    fields: &'a [Field],
    source: &str,
    span: TextSpan,
) -> Result<impl Iterator<Item = &'a Value> + use<'a>, TextError> {
    let fields = fields.iter().map(|field| {
        let key = super::record_key(field.key, source, field.value.span)?;
        Ok((key, &field.value, field.value.span))
    });
    Ok(bind_named(name, fields, 1, true, span, span)?
        .into_iter()
        .flatten())
}

fn bind_named<'a, 's>(
    name: &str,
    mut named: impl ExactSizeIterator<Item = Result<(&'s str, &'a Value, TextSpan), TextError>>,
    supplied: usize,
    piped: bool,
    span: TextSpan,
    first_span: TextSpan,
) -> Result<[Option<&'a Value>; 3], TextError> {
    match SketchSignature::named(name) {
        Some(SketchSignature::Transform(min, parameters)) => {
            let mut names = ["profile"; 3];
            for (slot, (parameter, _)) in names[1..].iter_mut().zip(parameters) {
                *slot = parameter;
            }
            bind_sketch_keywords(
                name,
                named,
                supplied,
                piped,
                &names[..1 + parameters.len()],
                min + 1,
                span,
            )
        }
        Some(SketchSignature::Translate) => bind_sketch_keywords(
            name,
            named,
            supplied,
            piped,
            &["profile", "dx", "dy"],
            3,
            span,
        ),
        Some(SketchSignature::Boolean(keywords)) if piped => {
            let count = named.len();
            if let Some(argument) = named.next() {
                let (key, value, span) = argument?;
                if key == "profile" {
                    return Err(duplicate_profile(span));
                }
                if keywords.contains(&key) && count == 1 {
                    return Ok([Some(value), None, None]);
                }
            }
            Err(TextError::coded(
                "bzi.named_argument",
                first_span,
                format!(
                    "`{name}` accepts one keyword operand (`{}`) or a `profiles` list",
                    keywords[0]
                ),
            ))
        }
        _ => Err(TextError::coded(
            "bzi.named_argument",
            first_span,
            "built-ins use positional arguments",
        )),
    }
}

fn keyword_argument<'a, 's>(
    arg: &'a Value,
    source: &'s str,
) -> Result<(&'s str, &'a Value, TextSpan), TextError> {
    let Form::NamedArg(key, value) = &arg.kind else {
        return Err(TextError::coded(
            "bzi.named_argument",
            arg.span,
            "positional arguments must precede keyword arguments",
        ));
    };
    Ok((key.text(source), value, key.span))
}

fn bind_sketch_keywords<'a, 's>(
    operation: &str,
    arguments: impl Iterator<Item = Result<(&'s str, &'a Value, TextSpan), TextError>>,
    supplied: usize,
    piped: bool,
    names: &[&str],
    required: usize,
    span: TextSpan,
) -> Result<[Option<&'a Value>; 3], TextError> {
    let mut slots = [None; 3];
    let mut end = required;
    for argument in arguments {
        let (key, value, span) = argument?;
        let key = match (key, names.last()) {
            ("angle" | "angle_deg", Some(&"angle_span")) => "angle_span",
            _ => key,
        };
        let index = names.iter().position(|&name| name == key).ok_or_else(|| {
            TextError::coded(
                "bzi.unknown_field",
                span,
                format!("unknown keyword argument `{key}` in `{operation}`"),
            )
        })?;
        if index == 0 && piped {
            return Err(duplicate_profile(span));
        }
        if index < supplied || slots[index].replace(value).is_some() {
            return Err(TextError::coded(
                "bzi.duplicate_field",
                span,
                format!("duplicate argument `{key}`"),
            ));
        }
        end = end.max(index + 1);
    }
    for index in supplied..end {
        if slots[index].is_none() {
            return Err(TextError::coded(
                "bzi.missing_field",
                span,
                format!("missing required argument `{}`", names[index]),
            ));
        }
    }
    Ok(slots)
}

fn duplicate_profile(span: TextSpan) -> TextError {
    TextError::coded(
        "bzi.pipe_source",
        span,
        "piped stage already receives its profile",
    )
}

impl SketchArg {
    fn label(&self, optional: bool) -> String {
        let label = match self {
            Self::Length => "length",
            Self::Angle => "angle",
            Self::Float => "float",
            Self::Count => "int or uint",
            Self::String => "string",
            Self::Profile => "profile",
            Self::Vector => "[length; 2]",
            Self::Radii => "length or [length; 4]",
            Self::Points => "point array",
        };
        if optional {
            format!("[{label}]")
        } else {
            label.into()
        }
    }

    fn require(&self, actual: &Ty) -> Result<(), TypeError> {
        match self {
            Self::Length => require(&LENGTH, actual),
            Self::Angle => require(&ANGLE, actual),
            Self::Float => require(&FLOAT, actual),
            Self::Count if actual.is_integer() => Ok(()),
            Self::Count => Err(TypeError::mismatch(&Ty::Int, actual)),
            Self::String => require(&Ty::String, actual),
            Self::Profile => require(&Ty::Profile, actual),
            Self::Vector => lengths(actual, &[2], "a two-element length array"),
            Self::Radii if matches!(actual, Ty::Array(..)) => {
                lengths(actual, &[4], "four corner radii")
            }
            Self::Radii => require(&LENGTH, actual),
            Self::Points => match actual {
                Ty::Array(point, count) if count.is_none_or(|n| n >= 3) => lengths(
                    point,
                    &[2, 3],
                    "a point with two coordinates and an optional radius",
                ),
                _ => Err(TypeError::new(
                    "bzi.type_mismatch",
                    "expected a list of at least three points",
                )),
            },
        }
    }
}

fn lengths(actual: &Ty, sizes: &[usize], description: &str) -> Result<(), TypeError> {
    if let Ty::Array(element, len) = actual
        && len.is_none_or(|len| sizes.contains(&len))
    {
        require(&LENGTH, element)
    } else {
        Err(TypeError::new(
            "bzi.type_mismatch",
            format!("expected {description}, found {actual}"),
        ))
    }
}

fn sketch_arity(name: &str, expected: &str) -> TypeError {
    TypeError::new("bzi.invalid_arity", format!("`{name}` expects {expected}"))
}

#[derive(Clone, Copy)]
enum Builtin {
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan2,
    Hypot,
    Sqrt,
    ArcLength,
    Lerp,
    ApproxEq,
    Abs,
    Floor,
    Ceil,
    Round,
    Min,
    Max,
    Clamp,
    Uint,
    Float,
}

impl Builtin {
    fn named(name: &str) -> Option<Self> {
        Some(match name {
            "sin" => Self::Sin,
            "cos" => Self::Cos,
            "tan" => Self::Tan,
            "asin" => Self::Asin,
            "acos" => Self::Acos,
            "atan2" => Self::Atan2,
            "hypot" => Self::Hypot,
            "sqrt" => Self::Sqrt,
            "arc_length" => Self::ArcLength,
            "lerp" => Self::Lerp,
            "approx_eq" => Self::ApproxEq,
            "abs" => Self::Abs,
            "floor" => Self::Floor,
            "ceil" => Self::Ceil,
            "round" => Self::Round,
            "min" => Self::Min,
            "max" => Self::Max,
            "clamp" => Self::Clamp,
            "uint" => Self::Uint,
            "float" => Self::Float,
            _ => return None,
        })
    }

    fn arity(self) -> usize {
        match self {
            Self::Atan2 | Self::Hypot | Self::ArcLength | Self::Min | Self::Max => 2,
            Self::Lerp | Self::ApproxEq | Self::Clamp => 3,
            _ => 1,
        }
    }

    fn signature_description(self) -> (&'static str, &'static str) {
        match self {
            Self::Sin | Self::Cos | Self::Tan => ("angle", "float"),
            Self::Asin | Self::Acos => ("float", "angle"),
            Self::Atan2 => ("y: T, x: T", "angle"),
            Self::Hypot | Self::Min | Self::Max => ("T, T", "T"),
            Self::Sqrt => (
                "number with even exponents and no angle",
                "square root dimension",
            ),
            Self::ArcLength => ("length, angle", "length"),
            Self::Lerp => ("T, T, float", "T"),
            Self::ApproxEq => ("T, T, T", "bool"),
            Self::Abs => ("number", "same dimension"),
            Self::Floor | Self::Ceil | Self::Round => (
                "int, uint, float, length or angle",
                "int, uint, length or angle",
            ),
            Self::Clamp => ("value: T, min: T, max: T", "T"),
            Self::Uint => ("float", "uint"),
            Self::Float => ("float", "float"),
        }
    }

    fn signature<'a>(
        self,
        name: &str,
        args: impl ExactSizeIterator<Item = &'a Ty>,
    ) -> Result<Ty, TypeError> {
        self.check_signature(name, args).map_err(|error| {
            let (arguments, result) = self.signature_description();
            error.with_signature(format_args!("{name}({arguments}) -> {result}"))
        })
    }

    fn check_signature<'a>(
        self,
        name: &str,
        mut args: impl ExactSizeIterator<Item = &'a Ty>,
    ) -> Result<Ty, TypeError> {
        if args.len() != self.arity() {
            return Err(TypeError::new(
                "bzi.invalid_arity",
                format!(
                    "`{name}` expects {} arguments, found {}",
                    self.arity(),
                    args.len()
                ),
            ));
        }
        match (self, args.next(), args.next(), args.next()) {
            (Self::Sin | Self::Cos | Self::Tan, Some(a), None, None) => {
                require(&ANGLE, a)?;
                Ok(FLOAT)
            }
            (Self::Asin | Self::Acos, Some(a), None, None) => {
                require(&FLOAT, a)?;
                Ok(ANGLE)
            }
            (Self::Sqrt, Some(a), None, None) => Ok(Ty::Number(a.numeric_dim()?.sqrt()?)),
            (Self::ArcLength, Some(radius), Some(angle), None) => {
                require(&LENGTH, radius)?;
                require(&ANGLE, angle)?;
                Ok(LENGTH)
            }
            (Self::Hypot | Self::Atan2, Some(a), Some(b), None) => {
                let dim = common_number(a, b)?.numeric_dim()?;
                if dim.ang != 0 {
                    return Err(TypeError::new(
                        "bzi.dimension_mismatch",
                        format!("`{name}` requires equal dimensions with no angle exponent"),
                    ));
                }
                Ok(if matches!(self, Self::Atan2) {
                    ANGLE
                } else {
                    Ty::Number(dim)
                })
            }
            (Self::Lerp, Some(a), Some(b), Some(t)) => {
                require(&FLOAT, t)?;
                Ok(Ty::Number(common_number(a, b)?.numeric_dim()?))
            }
            (Self::ApproxEq, Some(a), Some(b), Some(tol)) => {
                common_three(a, b, tol)?;
                Ok(Ty::Bool)
            }
            (Self::Abs, Some(a), None, None) => {
                a.numeric_dim()?;
                Ok(a.collapse())
            }
            (Self::Floor | Self::Ceil | Self::Round, Some(a), None, None) => match a {
                Ty::Number(Dim::FLOAT) | Ty::ZeroFloatLiteral => Ok(Ty::Int),
                Ty::Number(Dim::LENGTH | Dim::ANGLE) => Ok(a.clone()),
                _ if a.is_integer() => Ok(a.collapse()),
                _ => Err(TypeError::new(
                    "bzi.type_mismatch",
                    format!("`{name}` requires an integer, float, length, or angle, found {a}"),
                )),
            },
            (Self::Min | Self::Max, Some(a), Some(b), None) => Ok(common_number(a, b)?.collapse()),
            (Self::Clamp, Some(a), Some(lo), Some(hi)) => Ok(common_three(a, lo, hi)?.collapse()),
            (Self::Uint | Self::Float, Some(a), None, None) => {
                require(&FLOAT, a)?;
                Ok(if matches!(self, Self::Uint) {
                    Ty::Uint
                } else {
                    FLOAT
                })
            }
            _ => Err(TypeError::invalid_value()),
        }
    }

    fn rounding(self, value: Typed) -> Result<Val, TypeError> {
        let Val::Number(number) = value.value else {
            return Ok(value.value);
        };
        if FLOAT.accepts(&value.ty) {
            Ok(Val::Int(match self {
                Self::Floor => math::floor_i64(number)?,
                Self::Ceil => math::ceil_i64(number)?,
                Self::Round => math::round_i64(number)?,
                _ => return Err(TypeError::invalid_value()),
            }))
        } else {
            Ok(Val::Number(match self {
                Self::Floor => math::floor_f64(number)?,
                Self::Ceil => math::ceil_f64(number)?,
                Self::Round => math::round_f64(number)?,
                _ => return Err(TypeError::invalid_value()),
            }))
        }
    }
}

pub(in crate::recipe::text) fn is_builtin(name: &str) -> bool {
    Builtin::named(name).is_some()
        || SketchSignature::named(name).is_some()
        || super::rotations::Rotation::named(name).is_some()
}

pub(in crate::recipe::text) fn type_builtin(name: &str, args: &[Ty]) -> Result<Ty, TypeError> {
    if let Some(sketch) = SketchSignature::named(name) {
        sketch.signature(name, args).map_err(|error| {
            let arguments = sketch.arguments();
            error.with_signature(format_args!("{name}({arguments}) -> profile"))
        })
    } else if let Some(rotation) = super::rotations::Rotation::named(name) {
        rotation.signature(name, args.iter())
    } else {
        builtin(name)?.signature(name, args.iter())
    }
}

pub(in crate::recipe::text) fn eval_builtin(
    name: &str,
    args: Vec<Typed>,
) -> Result<Typed, TypeError> {
    use Builtin as B;

    if let Some(rotation) = super::rotations::Rotation::named(name) {
        return rotation.eval(name, args);
    }
    let builtin = builtin(name)?;
    let ty = builtin.signature(name, args.iter().map(|arg| &arg.ty))?;
    let mut args = args.into_iter();
    let value = match (builtin, args.next(), args.next(), args.next()) {
        (B::Sin, Some(a), None, None) => Val::Number(math::sin_deg(a.value.number()?)?),
        (B::Cos, Some(a), None, None) => Val::Number(math::cos_deg(a.value.number()?)?),
        (B::Tan, Some(a), None, None) => Val::Number(math::tan_deg(a.value.number()?)?),
        (B::Asin, Some(a), None, None) => Val::Number(math::asin_deg(a.value.number()?)?),
        (B::Acos, Some(a), None, None) => Val::Number(math::acos_deg(a.value.number()?)?),
        (B::Sqrt, Some(a), None, None) => Val::Number(math::sqrt(a.value.number()?)?),
        (B::ArcLength, Some(radius), Some(angle), None) => Val::Number(math::finite(
            radius.value.number()? * angle.value.number()?.to_radians(),
        )?),
        (B::Hypot, Some(a), Some(b), None) => {
            Val::Number(math::hypot(a.value.number()?, b.value.number()?)?)
        }
        (B::Atan2, Some(a), Some(b), None) => {
            Val::Number(math::atan2_deg(a.value.number()?, b.value.number()?)?)
        }
        (B::Lerp, Some(a), Some(b), Some(t)) => Val::Number(math::lerp(
            a.value.number()?,
            b.value.number()?,
            t.value.number()?,
        )?),
        (B::ApproxEq, Some(a), Some(b), Some(tol)) => Val::Bool(math::approx_eq(
            a.value.number()?,
            b.value.number()?,
            tol.value.number()?,
        )?),
        (B::Abs, Some(a), None, None) => match a.value {
            Val::Int(value) => Val::Int(math::checked_abs_i64(value)?),
            Val::Uint(value) => Val::Uint(value),
            Val::Number(value) => Val::Number(math::finite(value.abs())?),
            _ => return Err(TypeError::invalid_value()),
        },
        (B::Floor | B::Ceil | B::Round, Some(a), None, None) => builtin.rounding(a)?,
        (B::Min | B::Max, Some(a), Some(b), None) => extremum(
            a.coerce(&ty)?.value,
            b.coerce(&ty)?.value,
            matches!(builtin, B::Min),
        )?,
        (B::Clamp, Some(a), Some(lo), Some(hi)) => clamp(
            a.coerce(&ty)?.value,
            lo.coerce(&ty)?.value,
            hi.coerce(&ty)?.value,
        )?,
        (B::Uint, Some(a), None, None) => Val::Uint(to_uint(a.value)?),
        (B::Float, Some(a), None, None) => Val::Number(a.value.number()?),
        _ => return Err(TypeError::invalid_value()),
    };
    Ok(Typed { ty, value })
}

fn to_uint(value: Val) -> Result<u64, TypeError> {
    let converted = match value {
        Val::Uint(value) => Some(value),
        Val::Int(value) => u64::try_from(value).ok(),
        // u64::MAX rounds up to 2^64 in f64, which is the exclusive upper bound.
        Val::Number(value) if (0.0..u64::MAX as f64).contains(&value) && value.fract() == 0.0 => {
            Some(value as u64)
        }
        _ => None,
    };
    converted.ok_or_else(|| {
        TypeError::new(
            "bzi.invalid_cast",
            "`uint` requires an exact nonnegative integer in the uint range",
        )
    })
}

fn builtin(name: &str) -> Result<Builtin, TypeError> {
    Builtin::named(name)
        .ok_or_else(|| TypeError::new("bzi.unknown_builtin", format!("unknown builtin `{name}`")))
}

fn common_three(a: &Ty, b: &Ty, c: &Ty) -> Result<Ty, TypeError> {
    if [a, b, c].contains(&&FLOAT) {
        for arg in [a, b, c] {
            require(&FLOAT, arg)?;
        }
        Ok(FLOAT)
    } else {
        common_number(&common_number(a, b)?, c)
    }
}

fn extremum(a: Val, b: Val, min: bool) -> Result<Val, TypeError> {
    Ok(match (a, b) {
        (Val::Int(a), Val::Int(b)) => Val::Int(if min { a.min(b) } else { a.max(b) }),
        (Val::Uint(a), Val::Uint(b)) => Val::Uint(if min { a.min(b) } else { a.max(b) }),
        (Val::Number(a), Val::Number(b)) => Val::Number(if min {
            math::min_f64(a, b)?
        } else {
            math::max_f64(a, b)?
        }),
        _ => return Err(TypeError::invalid_value()),
    })
}

fn clamp(value: Val, lo: Val, hi: Val) -> Result<Val, TypeError> {
    Ok(match (value, lo, hi) {
        (Val::Int(value), Val::Int(lo), Val::Int(hi)) => Val::Int(math::clamp_i64(value, lo, hi)?),
        (Val::Uint(value), Val::Uint(lo), Val::Uint(hi)) => {
            Val::Uint(math::clamp_u64(value, lo, hi)?)
        }
        (Val::Number(value), Val::Number(lo), Val::Number(hi)) => {
            Val::Number(math::clamp_f64(value, lo, hi)?)
        }
        _ => return Err(TypeError::invalid_value()),
    })
}
