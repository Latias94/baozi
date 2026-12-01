//! Borrowing USDA 1.0 reader for the internal layer model.

mod lexer;
mod paths;
#[cfg(test)]
mod tests;
mod value;
mod variants;

use std::borrow::Cow;

use baozi_import::{DecodeBudget, ImportContext, ImportError, ImportLimits};

use crate::layer::{Field, Layer, ListOp, Name, Prim, Property, Specifier, Value, push};

use self::lexer::{Kind, Lexer, Token};
use self::value::ValueShape;
use self::variants::Selection;

const MAX_PRIM_DEPTH: usize = 256;
const MAX_NESTING: usize = 64;
const MAX_IDENTIFIER_BYTES: usize = 4096;

pub(crate) fn read<'a>(
    bytes: &'a [u8],
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<Layer<'a>, ImportError> {
    ctx.check_cancelled()?;
    ImportLimits::check_bytes(
        "USDA layer bytes",
        bytes.len() as u64,
        ctx.limits().max_file_bytes,
    )?;
    let mut lex = Lexer::new(bytes, budget, ctx)?;
    let token = lex.next()?;
    let mut parser = Parser {
        lex,
        token,
        budget,
        ctx,
    };
    let layer = parser.layer()?;
    ctx.check_cancelled()?;
    Ok(layer)
}

struct Parser<'a, 'b, 'ctx> {
    lex: Lexer<'a, 'b, 'ctx>,
    token: Token,
    budget: &'b DecodeBudget,
    ctx: &'b ImportContext<'ctx>,
}

impl<'a> Parser<'a, '_, '_> {
    fn layer(&mut self) -> Result<Layer<'a>, ImportError> {
        let mut layer = Layer {
            fields: self.metadata()?,
            prims: Vec::new(),
        };
        while self.token.kind != Kind::End {
            if self.is_word(b"reorder") {
                self.advance()?;
                let name = self.word()?;
                if self.lex.raw(name) != b"rootPrims" {
                    return Err(name.invalid("expected USDA rootPrims after reorder"));
                }
                let field = self.order(name)?;
                push(&mut layer.fields, field, self.budget)?;
                self.statement_end(None)?;
            } else {
                self.prim(&mut layer, None, 1)?;
            }
        }
        Ok(layer)
    }

    fn prim(
        &mut self,
        layer: &mut Layer<'a>,
        parent: Option<usize>,
        depth: usize,
    ) -> Result<(), ImportError> {
        let limits = self.ctx.limits();
        ImportLimits::check_count(
            "USDA prim depth",
            depth,
            limits.max_depth.min(MAX_PRIM_DEPTH),
        )?;
        ImportLimits::check_count(
            "USDA prims",
            layer.prims.len().saturating_add(1),
            limits.max_nodes,
        )?;
        let keyword = self.word()?;
        let specifier = match self.lex.raw(keyword) {
            b"def" => Specifier::Def,
            b"over" => Specifier::Over,
            b"class" => Specifier::Class,
            _ => return Err(keyword.invalid("expected a USDA def, over, or class prim")),
        };
        let type_name = if self.token.kind == Kind::Word {
            self.prim_type()?
        } else {
            Cow::Borrowed("")
        };
        let name_token = self.token;
        let name = self.string()?;
        ImportLimits::check_count("USDA prim name bytes", name.len(), MAX_IDENTIFIER_BYTES)?;
        if !valid_prim_name(&name, self.ctx)? {
            return Err(name_token.invalid("invalid USDA prim name"));
        }
        let fields = self.metadata()?;
        let selection = Selection::find(&fields, self.ctx)?;
        self.expect(b'{')?;

        let index = layer.prims.len();
        push(
            &mut layer.prims,
            Prim {
                parent,
                specifier,
                name,
                type_name,
                fields,
                properties: Vec::new(),
            },
            self.budget,
        )?;
        self.prim_body(layer, index, depth, selection)
    }

    fn prim_body(
        &mut self,
        layer: &mut Layer<'a>,
        index: usize,
        depth: usize,
        mut selection: Option<Selection>,
    ) -> Result<(), ImportError> {
        let first_property = layer.prims[index].properties.len();
        let mut variant_count = 0;
        let mut body = None;
        while !self.eat(b'}')? {
            if self.is_specifier() {
                self.prim(layer, Some(index), depth + 1)?;
                continue;
            }
            if self.is_word(b"variantSet") {
                self.advance()?;
                let fields = &mut layer.prims[index].fields;
                let choice = selection.and_then(|selection| selection.choice(fields));
                let (field, chosen) = self.variant_set(choice)?;
                if let Some(range) = chosen {
                    body = Some((fields.len(), range));
                }
                variant_count += 1;
                push(fields, field, self.budget)?;
                continue;
            }
            let first = self.word()?;
            if self.lex.raw(first) == b"reorder" && self.is_order_name() {
                // An explicit order needs composition across both sets of opinions.
                selection = None;
                let name = self.word()?;
                let field = self.order(name)?;
                push(&mut layer.prims[index].fields, field, self.budget)?;
            } else {
                let property = self.property(first)?;
                push(&mut layer.prims[index].properties, property, self.budget)?;
            }
            self.statement_end(Some(b'}'))?;
        }
        paths::merge_properties(
            &mut layer.prims,
            index,
            first_property,
            self.budget,
            self.ctx,
        )?;
        if variant_count == 1
            && let (Some(selection), Some((marker, body))) = (selection, body)
        {
            self.apply_variant(layer, index, depth, selection, marker, body)?;
        }
        Ok(())
    }

    fn prim_type(&mut self) -> Result<Name<'a>, ImportError> {
        let first = self.word()?;
        let mut last = first;
        let mut length = first.len();
        while self.eat(b'.')? {
            last = self.word()?;
            length += 1 + last.len();
        }
        self.lex.joined(first, last, length)
    }

    fn type_name(&mut self, base: Token) -> Result<Name<'a>, ImportError> {
        if self.eat(b'[')? {
            let end = self.expect(b']')?;
            self.lex.joined(base, end, base.len() + 2)
        } else {
            self.lex.text(base)
        }
    }

    fn property(&mut self, mut first: Token) -> Result<Property<'a>, ImportError> {
        let operation = self.list_operation(first);
        if operation.is_some() {
            first = self.word()?;
        }
        let is_custom = self.lex.raw(first) == b"custom";
        if is_custom {
            first = self.word()?;
        }
        if matches!(self.lex.raw(first), b"uniform" | b"varying" | b"config") {
            first = self.word()?;
        }
        let type_name = self.type_name(first)?;
        let relationship = type_name == "rel";
        let base = self.word()?;
        let (name, suffix) = if self.eat(b'.')? {
            let suffix = self.word()?;
            let name = self
                .lex
                .joined(base, suffix, base.len() + 1 + suffix.len())?;
            (name, Some(suffix))
        } else {
            (self.lex.text(base)?, None)
        };
        let suffix_name = suffix.map(|suffix| self.lex.raw(suffix));
        let shape = ValueShape::for_type(&type_name);
        if operation.is_some()
            && !(relationship && suffix.is_none() || suffix_name == Some(b"connect"))
        {
            return Err(
                first.invalid("USDA property list operation requires a relationship or connection")
            );
        }
        let value = if suffix.is_some() || self.token.kind == Kind::Punct(b'=') {
            self.expect(b'=')?;
            Some(match suffix_name {
                Some(b"timeSamples") if !relationship => self.samples(shape)?,
                Some(b"connect") if !relationship => self.paths()?,
                Some(b"default") if relationship => self.path_value()?,
                Some(b"spline") if !relationship => {
                    return Err(self.token.invalid("USDA spline values are unsupported"));
                }
                Some(_) => {
                    return Err(suffix
                        .expect("suffix token")
                        .invalid("unsupported USDA property suffix"));
                }
                None if relationship => self.paths()?,
                None => self.value(shape, 0)?,
            })
        } else if relationship && self.token.kind == Kind::Punct(b'[') {
            return Err(self
                .token
                .invalid("USDA relationship target specifications are unsupported"));
        } else {
            None
        };
        let mut fields = self.metadata()?;
        if let Some(operation) = operation {
            // The authored target stays in `value`. The marker carries only its list operation.
            let field = if relationship {
                "targetPaths"
            } else {
                "connectionPaths"
            };
            push(
                &mut fields,
                Field {
                    name: Cow::Borrowed(field),
                    value: Value::None,
                    operation: Some(operation),
                },
                self.budget,
            )?;
        }
        Ok(Property {
            name,
            type_name,
            is_custom,
            value,
            fields,
        })
    }

    fn metadata(&mut self) -> Result<Vec<Field<'a>>, ImportError> {
        let mut fields = Vec::new();
        if self.eat(b'(')? {
            while !self.eat(b')')? {
                let field = self.field()?;
                push(&mut fields, field, self.budget)?;
                self.statement_end(Some(b')'))?;
            }
        }
        Ok(fields)
    }

    fn field(&mut self) -> Result<Field<'a>, ImportError> {
        if matches!(self.token.kind, Kind::String(_)) {
            return Ok(Field {
                name: Cow::Borrowed("comment"),
                value: Value::Text(self.string()?),
                operation: None,
            });
        }
        let mut key = self.word()?;
        let operation = if self.token.kind == Kind::Word {
            self.list_operation(key)
        } else {
            None
        };
        if operation.is_some() {
            key = self.word()?;
        }
        self.expect(b'=')?;
        let value = match self.lex.raw(key) {
            b"references" | b"payload" => self.arcs(false)?,
            b"subLayers" => self.arcs(true)?,
            b"inherits" | b"specializes" => self.paths()?,
            b"variantSets" => self.names()?,
            b"relocates" => self.mapping(|parser| parser.path_value())?,
            b"prefixSubstitutions" | b"suffixSubstitutions" => {
                self.mapping(|parser| parser.string().map(Value::Text))?
            }
            b"active" | b"hidden" | b"instanceable" => self.value(ValueShape::BOOLEAN, 0)?,
            _ => self.value(ValueShape::GENERIC, 0)?,
        };
        Ok(Field {
            name: self.lex.text(key)?,
            value,
            operation,
        })
    }

    fn order(&mut self, key: Token) -> Result<Field<'a>, ImportError> {
        self.expect(b'=')?;
        Ok(Field {
            name: self.lex.text(key)?,
            value: self.names()?,
            operation: Some(ListOp::Reorder),
        })
    }

    fn names(&mut self) -> Result<Value<'a>, ImportError> {
        if self.eat(b'[')? {
            self.list(b']', |parser| parser.string().map(Value::Text))
                .map(Value::Array)
        } else {
            self.string().map(Value::Text)
        }
    }

    fn list<T>(
        &mut self,
        end: u8,
        mut item: impl FnMut(&mut Self) -> Result<T, ImportError>,
    ) -> Result<Vec<T>, ImportError> {
        let mut items = Vec::new();
        while !self.eat(end)? {
            let value = item(self)?;
            push(&mut items, value, self.budget)?;
            if self.eat(end)? {
                break;
            }
            self.expect(b',')?;
        }
        Ok(items)
    }

    fn statement_end(&mut self, closer: Option<u8>) -> Result<(), ImportError> {
        if self.eat(b';')?
            || self.token.line_break
            || self.token.kind == Kind::End
            || closer.is_some_and(|end| self.token.kind == Kind::Punct(end))
        {
            Ok(())
        } else {
            Err(self
                .token
                .invalid("expected a USDA line break or semicolon"))
        }
    }

    fn is_specifier(&self) -> bool {
        self.token.kind == Kind::Word
            && matches!(self.lex.raw(self.token), b"def" | b"over" | b"class")
    }

    fn is_order_name(&self) -> bool {
        self.token.kind == Kind::Word
            && matches!(self.lex.raw(self.token), b"nameChildren" | b"properties")
    }

    fn list_operation(&self, token: Token) -> Option<ListOp> {
        Some(match self.lex.raw(token) {
            b"add" => ListOp::Add,
            b"append" => ListOp::Append,
            b"delete" => ListOp::Delete,
            b"prepend" => ListOp::Prepend,
            b"reorder" => ListOp::Reorder,
            _ => return None,
        })
    }

    fn is_word(&self, word: &[u8]) -> bool {
        self.token.kind == Kind::Word && self.lex.raw(self.token) == word
    }

    fn word(&mut self) -> Result<Token, ImportError> {
        if self.token.kind != Kind::Word {
            return Err(self.token.invalid("expected a USDA identifier"));
        }
        self.advance()
    }

    fn expect_string(&mut self) -> Result<Token, ImportError> {
        if !matches!(self.token.kind, Kind::String(_)) {
            return Err(self.token.invalid("expected a USDA quoted string"));
        }
        self.advance()
    }

    fn string(&mut self) -> Result<Name<'a>, ImportError> {
        let token = self.expect_string()?;
        self.lex.text(token)
    }

    fn eat(&mut self, byte: u8) -> Result<bool, ImportError> {
        if self.token.kind == Kind::Punct(byte) {
            self.advance()?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn expect(&mut self, byte: u8) -> Result<Token, ImportError> {
        if self.token.kind != Kind::Punct(byte) {
            return Err(self.token.invalid(match byte {
                b'=' => "expected '=' in USDA layer",
                b',' => "expected ',' in USDA layer",
                b':' => "expected ':' in USDA layer",
                b'{' => "expected '{' in USDA layer",
                b'}' => "expected '}' in USDA layer",
                b']' => "expected ']' in USDA layer",
                _ => "expected USDA delimiter",
            }));
        }
        self.advance()
    }

    fn advance(&mut self) -> Result<Token, ImportError> {
        let token = self.token;
        self.token = self.lex.next()?;
        Ok(token)
    }
}

fn valid_prim_name(name: &str, ctx: &ImportContext<'_>) -> Result<bool, ImportError> {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return Ok(false);
    };
    if !(first == '_' || first.is_alphabetic()) {
        return Ok(false);
    }
    for (index, ch) in chars.enumerate() {
        if index.is_multiple_of(1024) {
            ctx.check_cancelled()?;
        }
        if ch.is_ascii() && !(ch == '_' || ch.is_ascii_alphanumeric())
            || ch.is_whitespace()
            || ch.is_control()
        {
            return Ok(false);
        }
    }
    Ok(true)
}
