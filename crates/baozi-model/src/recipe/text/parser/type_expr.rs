use crate::recipe::text::{types::Dim, units};

use super::*;

impl Parser<'_, '_, '_> {
    pub(super) fn type_expr(&mut self, depth: usize) -> Result<TypeExpr, TextError> {
        self.lines();
        self.depth(depth)?;
        self.step()?;
        let start = self.peek();
        let kind = if self.take(Kind::OpenBracket) {
            let element = self.type_expr(depth + 1)?;
            let length = if self.take_lines(Kind::Semicolon) {
                let token = self.expect_lines(Kind::Number, "expected a fixed-array length")?;
                Some(token.text(self.source).parse::<usize>().map_err(|_| {
                    self.invalid(token.span, "expected a nonnegative integer array length")
                })?)
            } else {
                None
            };
            self.expect_lines(Kind::CloseBracket, "expected `]` after array type")?;
            TypeForm::Array(self.boxed(element)?, length)
        } else if self.take(Kind::OpenBrace) {
            let mut fields = Vec::new();
            while !self.take_lines(Kind::CloseBrace) {
                self.lines();
                let field = self.plain_name("expected a record field name")?;
                self.expect_lines(Kind::Colon, "expected `:` after record field name")?;
                let ty = self.type_expr(depth + 1)?;
                push(&mut fields, (field, ty), self.ledger)?;
                if self.take_lines(Kind::CloseBrace) {
                    break;
                }
                self.expect_lines(Kind::Comma, "expected `,` between record fields")?;
            }
            TypeForm::Record(fields)
        } else if start.kind == Kind::OpenParen
            || self.quantity_type()
            || Dim::named(start.text(self.source)).is_some()
        {
            let dim = self.dimension_product(depth, false)?;
            if self.last_end() == start.span.end {
                TypeForm::Named(start)
            } else {
                TypeForm::Dimension(dim)
            }
        } else {
            TypeForm::Named(self.plain_name("expected a type name")?)
        };
        Ok(TypeExpr {
            kind,
            span: TextSpan::new(start.span.start, self.last_end()),
        })
    }

    fn dimension_product(&mut self, depth: usize, unit: bool) -> Result<Dim, TextError> {
        self.depth(depth)?;
        let mut dim = self.dimension_factor(depth, unit)?;
        let mut divided = false;
        loop {
            let index = self.significant(self.cursor);
            let token = self.at(index);
            let multiply = match token.kind {
                Kind::Star => true,
                Kind::Slash => false,
                _ => return Ok(dim),
            };
            if divided {
                return Err(TextError::coded(
                    "bzi.ambiguous_dimension_type",
                    token.span,
                    "use parentheses after a dimension division (e.g. `kg / (m * m2)` or `(force / length) / time`), or use negative exponents (e.g. `kg * m^-1 * s^-1`)",
                ));
            }
            divided = !multiply;
            self.step()?;
            self.cursor = index + 1;
            let right = self.dimension_factor(depth, unit)?;
            dim = dim
                .combine(right, multiply)
                .map_err(|error| TextError::coded(error.code, token.span, error.message))?;
        }
    }

    fn dimension_factor(&mut self, depth: usize, unit: bool) -> Result<Dim, TextError> {
        self.lines();
        let start = self.peek();
        let dim = if self.take(Kind::OpenParen) {
            let dim = self.dimension_product(depth + 1, unit)?;
            self.expect_lines(Kind::CloseParen, "expected `)` after dimensions")?;
            dim
        } else if !unit && self.quantity_type() {
            self.next();
            self.expect_lines(Kind::Less, "expected `<` after `qty`")?;
            let dim = self.dimension_product(depth + 1, true)?;
            self.expect_lines(Kind::Greater, "expected `>` after quantity units")?;
            dim
        } else if unit && start.kind == Kind::Number && start.text(self.source) == "1" {
            self.next();
            Dim::FLOAT
        } else {
            let name = self.plain_name("expected a physical dimension or unit")?;
            let name = name.text(self.source);
            if unit {
                units::named(name).map(units::Unit::dim)
            } else {
                Dim::named(name)
            }
            .ok_or_else(|| self.invalid(start.span, "unknown physical dimension or unit"))?
        };
        if !self.take_lines(Kind::Caret) {
            return Ok(dim);
        }
        let negative = self.take_lines(Kind::Minus);
        let power = self.expect_lines(Kind::Number, "expected an integer dimension exponent")?;
        let exponent = power
            .text(self.source)
            .parse::<i64>()
            .map_err(|_| self.invalid(power.span, "expected an integer dimension exponent"))?;
        dim.pow(if negative { -exponent } else { exponent })
            .map_err(|error| TextError::coded(error.code, power.span, error.message))
    }

    fn quantity_type(&self) -> bool {
        self.keyword("qty") && self.at(self.significant(self.cursor + 1)).kind == Kind::Less
    }
}
