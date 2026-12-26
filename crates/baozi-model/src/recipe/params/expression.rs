use std::collections::BTreeMap;

use super::{ParamValue, TemplateBudget, charge, invalid};
use crate::error::ModelError;

#[derive(Clone, Copy, Debug)]
pub(super) enum Numeric {
    Int(i64),
    Uint(u64),
    Float(f64),
}

pub(super) fn exact_float(n: i64) -> Result<f64, ModelError> {
    let promoted = n as f64;
    if promoted.is_finite() && (promoted as i128) == i128::from(n) {
        Ok(promoted)
    } else {
        Err(invalid(
            "integer cannot be promoted to float without precision loss",
        ))
    }
}

impl Numeric {
    pub(super) fn float(self) -> Result<f64, ModelError> {
        match self {
            Self::Int(n) => exact_float(n),
            Self::Uint(n) => {
                let promoted = n as f64;
                if promoted as u128 == u128::from(n) {
                    Ok(promoted)
                } else {
                    Err(invalid(
                        "integer cannot be promoted to float without precision loss",
                    ))
                }
            }
            Self::Float(n) => Ok(n),
        }
    }

    fn finite(n: f64) -> Result<Self, ModelError> {
        if n.is_finite() {
            Ok(Self::Float(if n == 0.0 { 0.0 } else { n }))
        } else {
            Err(invalid("expression result must be finite"))
        }
    }

    fn checked(n: Option<i64>) -> Result<Self, ModelError> {
        n.map(Self::Int)
            .ok_or_else(|| invalid("integer arithmetic overflow"))
    }

    fn negate(self) -> Result<Self, ModelError> {
        match self {
            Self::Int(n) => Self::checked(n.checked_neg()),
            Self::Uint(n) => Self::checked(i64::try_from(-i128::from(n)).ok()),
            Self::Float(n) => Self::finite(-n),
        }
    }

    fn integer(self) -> Option<i128> {
        match self {
            Self::Int(n) => Some(i128::from(n)),
            Self::Uint(n) => Some(i128::from(n)),
            Self::Float(_) => None,
        }
    }

    fn from_wide(n: Option<i128>) -> Result<Self, ModelError> {
        n.and_then(|n| {
            u64::try_from(n)
                .map(Self::Uint)
                .or_else(|_| i64::try_from(n).map(Self::Int))
                .ok()
        })
        .ok_or_else(|| invalid("integer arithmetic overflow"))
    }

    fn binary(self, op: &str, rhs: Self) -> Result<Self, ModelError> {
        if let (Self::Int(a), Self::Int(b)) = (self, rhs) {
            match op {
                "+" => return Self::checked(a.checked_add(b)),
                "-" => return Self::checked(a.checked_sub(b)),
                "*" => return Self::checked(a.checked_mul(b)),
                "min" => return Ok(Self::Int(a.min(b))),
                "max" => return Ok(Self::Int(a.max(b))),
                _ => {}
            }
        }
        if let (Some(a), Some(b)) = (self.integer(), rhs.integer()) {
            match op {
                "+" => return Self::from_wide(a.checked_add(b)),
                "-" => return Self::from_wide(a.checked_sub(b)),
                "*" => return Self::from_wide(a.checked_mul(b)),
                "min" => return Self::from_wide(Some(a.min(b))),
                "max" => return Self::from_wide(Some(a.max(b))),
                _ => {}
            }
        }
        let (a, b) = (self.float()?, rhs.float()?);
        Self::finite(match op {
            "+" => a + b,
            "-" => a - b,
            "*" => a * b,
            "min" => a.min(b),
            "max" => a.max(b),
            _ => unreachable!(),
        })
    }

    fn unary_function(self, name: &str) -> Result<Self, ModelError> {
        match self {
            Self::Int(n) if name == "abs" => Self::checked(n.checked_abs()),
            Self::Int(_) | Self::Uint(_) => Ok(self),
            Self::Float(n) if name == "abs" => Self::finite(n.abs()),
            Self::Float(n) => {
                let rounded = match name {
                    "floor" => n.floor(),
                    "ceil" => n.ceil(),
                    "round" => n.round(),
                    _ => unreachable!(),
                };
                if (i64::MIN as f64..-(i64::MIN as f64)).contains(&rounded) {
                    Ok(Self::Int(rounded as i64))
                } else {
                    Err(invalid("rounded result is outside the i64 range"))
                }
            }
        }
    }

    fn clamp(self, lo: Self, hi: Self) -> Result<Self, ModelError> {
        if let (Self::Int(x), Self::Int(lo), Self::Int(hi)) = (self, lo, hi) {
            if lo > hi {
                return Err(invalid("clamp minimum exceeds maximum"));
            }
            return Ok(Self::Int(x.clamp(lo, hi)));
        }
        if let (Some(x), Some(lo), Some(hi)) = (self.integer(), lo.integer(), hi.integer()) {
            if lo > hi {
                return Err(invalid("clamp minimum exceeds maximum"));
            }
            return Self::from_wide(Some(x.clamp(lo, hi)));
        }
        let (x, lo, hi) = (self.float()?, lo.float()?, hi.float()?);
        if lo > hi {
            return Err(invalid("clamp minimum exceeds maximum"));
        }
        Self::finite(x.clamp(lo, hi))
    }

    pub(super) fn from_param(value: &ParamValue) -> Result<Self, ModelError> {
        match value {
            ParamValue::Int(n) => Ok(Self::Int(*n)),
            ParamValue::Uint(n) => Ok(Self::Uint(*n)),
            ParamValue::Float(n) => Self::finite(*n),
            _ => Err(invalid("expression requires a numeric parameter")),
        }
    }
}

pub(super) fn evaluate_located(
    text: &str,
    params: &BTreeMap<String, ParamValue>,
    budget: &TemplateBudget,
    steps: &mut usize,
    unsigned_literals: bool,
) -> Result<Numeric, (ModelError, usize, Option<&'static str>)> {
    charge(
        &mut 0,
        text.len(),
        budget.max_expr_bytes,
        "expression bytes",
    )
    .map_err(|error| (error, 0, None))?;
    let mut parser = Parser {
        remaining: text,
        token: "",
        tokens: 0,
        params,
        budget,
        steps,
        unsigned_literals,
        input_len: text.len(),
        token_offset: 0,
        error_offset: None,
        error_code: None,
    };
    parser
        .advance()
        .and_then(|()| {
            let result = parser.sum(1)?;
            if !parser.token.is_empty() {
                return Err(invalid("unexpected trailing expression token"));
            }
            Ok(result.value)
        })
        .map_err(|error| {
            (
                error,
                parser.error_offset.unwrap_or(parser.token_offset),
                parser.error_code,
            )
        })
}

struct Term {
    value: Numeric,
    height: usize,
}

impl Term {
    fn leaf(value: Numeric) -> Self {
        Self { value, height: 1 }
    }
}

struct Parser<'a, 'b> {
    remaining: &'a str,
    token: &'a str,
    tokens: usize,
    params: &'b BTreeMap<String, ParamValue>,
    budget: &'b TemplateBudget,
    steps: &'b mut usize,
    unsigned_literals: bool,
    input_len: usize,
    token_offset: usize,
    error_offset: Option<usize>,
    error_code: Option<&'static str>,
}

impl Parser<'_, '_> {
    fn advance(&mut self) -> Result<(), ModelError> {
        self.remaining = self.remaining.trim_start();
        self.token_offset = self.input_len - self.remaining.len();
        let bytes = self.remaining.as_bytes();
        let Some(&first) = bytes.first() else {
            self.token = "";
            return Ok(());
        };
        let mut len = 1;
        match first {
            b'0'..=b'9' | b'.' => {
                while let Some(&next) = bytes.get(len) {
                    if next.is_ascii_digit()
                        || matches!(next, b'.' | b'e' | b'E')
                        || (matches!(next, b'+' | b'-') && matches!(bytes[len - 1], b'e' | b'E'))
                    {
                        len += 1;
                    } else {
                        break;
                    }
                }
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                while bytes
                    .get(len)
                    .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
                {
                    len += 1;
                }
            }
            b'+' | b'-' | b'*' | b'/' | b'(' | b')' | b',' => {}
            _ => return Err(invalid("invalid expression token")),
        }
        charge(
            &mut self.tokens,
            1,
            self.budget.max_expr_tokens,
            "expression tokens",
        )?;
        (self.token, self.remaining) = self.remaining.split_at(len);
        Ok(())
    }

    fn step(&mut self) -> Result<(), ModelError> {
        charge(
            self.steps,
            1,
            self.budget.max_eval_steps,
            "expression evaluation steps",
        )
    }

    fn depth(&self, depth: usize) -> Result<(), ModelError> {
        charge(
            &mut 0,
            depth,
            self.budget.max_expr_depth.min(128),
            "expression depth",
        )
    }

    fn expect(&mut self, token: &str) -> Result<(), ModelError> {
        if self.token != token {
            self.error_offset = Some(self.token_offset);
            return Err(invalid(format!("expected expression token {token:?}")));
        }
        self.advance()
    }

    fn sum(&mut self, depth: usize) -> Result<Term, ModelError> {
        let mut lhs = self.product(depth)?;
        while matches!(self.token, "+" | "-") {
            let op = self.token;
            let offset = self.token_offset;
            self.advance()?;
            let rhs = self.product(depth)?;
            lhs = self
                .binary(lhs, op, rhs, depth)
                .inspect_err(|_| self.error_offset = Some(offset))?;
        }
        Ok(lhs)
    }

    fn product(&mut self, depth: usize) -> Result<Term, ModelError> {
        let mut lhs = self.atom(depth)?;
        while matches!(self.token, "*" | "/") {
            let op = self.token;
            let offset = self.token_offset;
            self.advance()?;
            let rhs = self.atom(depth)?;
            lhs = self
                .binary(lhs, op, rhs, depth)
                .inspect_err(|_| self.error_offset = Some(offset))?;
        }
        Ok(lhs)
    }

    fn binary(&mut self, lhs: Term, op: &str, rhs: Term, depth: usize) -> Result<Term, ModelError> {
        let height = lhs.height.max(rhs.height) + 1;
        self.depth(depth - 1 + height)?;
        self.step()?;
        let value = if op == "/" {
            let (a, b) = (lhs.value.float()?, rhs.value.float()?);
            if b == 0.0 {
                self.error_code = Some("bzi.math_domain_error");
                return Err(invalid("division by zero"));
            }
            Numeric::finite(a / b)?
        } else {
            lhs.value.binary(op, rhs.value)?
        };
        Ok(Term { value, height })
    }

    fn atom(&mut self, depth: usize) -> Result<Term, ModelError> {
        self.depth(depth)?;
        self.step()?;
        let token = self.token;
        let offset = self.token_offset;
        self.advance()?;
        self.operand(token, depth).inspect_err(|_| {
            self.error_offset.get_or_insert(offset);
        })
    }

    fn operand(&mut self, token: &str, depth: usize) -> Result<Term, ModelError> {
        match token {
            "-" => {
                // The magnitude of the smallest signed integer is one past i64::MAX.
                if self.token == "9223372036854775808" {
                    self.advance()?;
                    return Ok(Term::leaf(Numeric::Int(i64::MIN)));
                }
                let term = self.atom(depth + 1)?;
                Ok(Term {
                    value: term.value.negate()?,
                    height: term.height + 1,
                })
            }
            "(" => {
                let term = self.sum(depth + 1)?;
                self.expect(")")?;
                Ok(term)
            }
            _ if token.starts_with(|c: char| c.is_ascii_digit() || c == '.') => {
                let value = if token.contains(['.', 'e', 'E']) {
                    Numeric::finite(
                        token
                            .parse()
                            .map_err(|_| invalid("invalid float literal"))?,
                    )?
                } else if self.unsigned_literals {
                    Numeric::Uint(
                        token
                            .parse()
                            .map_err(|_| invalid("integer literal is outside the u64 range"))?,
                    )
                } else {
                    Numeric::Int(
                        token
                            .parse()
                            .map_err(|_| invalid("integer literal is outside the i64 range"))?,
                    )
                };
                Ok(Term::leaf(value))
            }
            _ if token.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                && self.token == "(" =>
            {
                self.function(token, depth + 1)
            }
            _ if token.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') => {
                let value = self
                    .params
                    .get(token)
                    .ok_or_else(|| invalid(format!("unknown numeric parameter {token:?}")))?;
                Ok(Term::leaf(Numeric::from_param(value)?))
            }
            _ => Err(invalid("expected numeric expression operand")),
        }
    }

    fn function(&mut self, name: &str, depth: usize) -> Result<Term, ModelError> {
        self.expect("(")?;
        let first = self.sum(depth)?;
        let term = match name {
            "abs" | "floor" | "ceil" | "round" => Term {
                value: first.value.unary_function(name)?,
                height: first.height + 1,
            },
            "min" | "max" | "clamp" => {
                self.expect(",")?;
                let second = self.sum(depth)?;
                let height = first.height.max(second.height);
                if name == "clamp" {
                    self.expect(",")?;
                    let third = self.sum(depth)?;
                    Term {
                        value: first.value.clamp(second.value, third.value)?,
                        height: height.max(third.height) + 1,
                    }
                } else {
                    Term {
                        value: first.value.binary(name, second.value)?,
                        height: height + 1,
                    }
                }
            }
            _ => return Err(invalid(format!("unknown expression function {name:?}"))),
        };
        self.expect(")")?;
        Ok(term)
    }
}
