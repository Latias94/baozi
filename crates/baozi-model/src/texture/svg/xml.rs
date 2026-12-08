use crate::budget::product;
use crate::error::ModelError;

use super::syntax::space;
use super::{Resources, invalid, limit, sort_factor};

const MAX_DEPTH: usize = 64;
const MAX_ATTRIBUTES: usize = 32;
const MAX_NAME_BYTES: usize = 128;
const MAX_ATTRIBUTE_BYTES: usize = 8192;

type Attribute<'text> = (&'text str, &'text str);

pub(super) struct Element<'text> {
    pub(super) name: &'text str,
    pub(super) attributes: Vec<Attribute<'text>>,
    end: usize,
}

impl<'text> Element<'text> {
    pub(super) fn get(&self, name: &str) -> Option<&'text str> {
        self.attributes
            .iter()
            .find_map(|&(key, value)| (key == name).then_some(value))
    }

    pub(super) fn validate(&self, permitted: impl Fn(&str) -> bool) -> Result<(), ModelError> {
        for &(name, _) in &self.attributes {
            if name != "id" && !permitted(name) {
                return Err(invalid(format_args!(
                    "unsupported attribute {name} on <{}>",
                    self.name
                )));
            }
        }
        Ok(())
    }
}

/// A preorder document with borrowed names and values and exclusive subtree ends.
pub(super) struct Document<'text> {
    pub(super) elements: Vec<Element<'text>>,
}

impl<'text> Document<'text> {
    pub(super) fn parse(
        text: &'text str,
        resources: &mut Resources<'_, '_>,
    ) -> Result<Self, ModelError> {
        let max_bytes = resources.ledger.budget().max_recipe_bytes;
        if text.len() > max_bytes {
            return Err(limit(format_args!(
                "document bytes exceed limit {max_bytes}"
            )));
        }
        resources.ledger.charge_work(text.len())?;
        let mut lexer = Lexer {
            text,
            pos: 0,
            control: resources.control,
        };
        let mut elements = Vec::new();
        lexer.consume("\u{feff}");
        if lexer.consume("<?xml") {
            if lexer.peek().is_some_and(space) {
                lexer.declaration(resources)?;
            } else {
                return Err(invalid("processing instruction is unsupported"));
            }
        }
        lexer.misc()?;
        lexer.element(1, &mut elements, resources)?;
        lexer.misc()?;
        if lexer.peek().is_some() {
            lexer.reject_special()?;
            return Err(invalid("unexpected content after the root element"));
        }
        if elements[0].name != "svg" {
            return Err(invalid("root element must be <svg>"));
        }
        let mut ids = Vec::new();
        for element in &elements {
            resources.control.check()?;
            if let Some(id) = element.get("id") {
                resources.push(&mut ids, id)?;
            }
        }
        resources
            .ledger
            .charge_work(product(ids.len(), sort_factor(ids.len()))?)?;
        ids.sort_unstable();
        resources.control.check()?;
        if ids.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(invalid("duplicate id"));
        }
        Ok(Self { elements })
    }

    pub(super) fn children(&self, index: usize) -> impl Iterator<Item = usize> + '_ {
        let start = index + 1;
        let end = self.elements[index].end;
        std::iter::successors((start < end).then_some(start), move |&child| {
            let next = self.elements[child].end;
            (next < end).then_some(next)
        })
    }
}

pub(super) fn identifier(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_NAME_BYTES && text.bytes().all(name_byte)
}

fn name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b':' | b'.' | b'-')
}

struct Lexer<'text, 'control> {
    text: &'text str,
    pos: usize,
    control: crate::csg::CsgControl<'control>,
}

impl<'text> Lexer<'text, '_> {
    fn peek(&self) -> Option<u8> {
        self.text.as_bytes().get(self.pos).copied()
    }

    fn starts_with(&self, prefix: &str) -> bool {
        self.text.as_bytes()[self.pos..].starts_with(prefix.as_bytes())
    }

    fn consume(&mut self, prefix: &str) -> bool {
        if self.starts_with(prefix) {
            self.pos += prefix.len();
            true
        } else {
            false
        }
    }

    fn step(&mut self) -> Result<(), ModelError> {
        if self.peek().is_some_and(|byte| byte < b' ' && !space(byte))
            || (self.peek() == Some(0xef)
                && (self.starts_with("\u{fffe}") || self.starts_with("\u{ffff}")))
        {
            return Err(invalid("invalid XML character"));
        }
        self.pos += 1;
        if self.pos.is_multiple_of(4096) {
            self.control.check()?;
        }
        Ok(())
    }

    fn whitespace(&mut self) -> Result<bool, ModelError> {
        let start = self.pos;
        while self.peek().is_some_and(space) {
            self.step()?;
        }
        Ok(self.pos != start)
    }

    fn misc(&mut self) -> Result<(), ModelError> {
        loop {
            self.whitespace()?;
            if !self.consume("<!--") {
                return Ok(());
            }
            self.control.check()?;
            while !self.consume("-->") {
                if self.starts_with("--") {
                    return Err(invalid("invalid double hyphen in comment"));
                }
                if self.peek().is_none() {
                    return Err(invalid("truncated comment"));
                }
                self.step()?;
            }
        }
    }

    fn name(&mut self) -> Result<&'text str, ModelError> {
        let start = self.pos;
        if !self
            .peek()
            .is_some_and(|byte| byte.is_ascii_alphabetic() || matches!(byte, b'_' | b':'))
        {
            return Err(invalid("expected an XML name"));
        }
        while self.peek().is_some_and(name_byte) {
            self.step()?;
            if self.pos - start > MAX_NAME_BYTES {
                return Err(limit("XML name is too long"));
            }
        }
        Ok(&self.text[start..self.pos])
    }

    fn quoted(&mut self) -> Result<&'text str, ModelError> {
        let quote = self
            .peek()
            .filter(|&byte| matches!(byte, b'\'' | b'"'))
            .ok_or_else(|| invalid("expected a quoted XML attribute value"))?;
        self.step()?;
        let start = self.pos;
        loop {
            match self.peek() {
                Some(byte) if byte == quote => {
                    let end = self.pos;
                    self.step()?;
                    return Ok(&self.text[start..end]);
                }
                Some(b'&') => return Err(invalid("entity references are unsupported")),
                Some(b'<') => return Err(invalid("unexpected '<' in attribute value")),
                Some(_) => self.step()?,
                None => return Err(invalid("truncated attribute value")),
            }
        }
    }

    fn attributes(
        &mut self,
        declaration: bool,
        resources: &mut Resources<'_, '_>,
    ) -> Result<(Vec<Attribute<'text>>, bool), ModelError> {
        let mut attributes = Vec::new();
        loop {
            let spaced = self.whitespace()?;
            if declaration {
                if self.consume("?>") {
                    return Ok((attributes, true));
                }
            } else if self.consume("/>") {
                return Ok((attributes, true));
            } else if self.consume(">") {
                return Ok((attributes, false));
            }
            if self.peek().is_none() {
                return Err(invalid("truncated opening tag"));
            }
            if !spaced {
                return Err(invalid("expected whitespace between XML attributes"));
            }
            if attributes.len() == MAX_ATTRIBUTES {
                return Err(limit("too many attributes on one element"));
            }
            let name = self.name()?;
            if matches!(name.rsplit(':').next(), Some("href" | "src")) || name == "xml:base" {
                return Err(invalid(
                    "href, src and external resource attributes are unsupported",
                ));
            }
            if attributes.iter().any(|&(key, _)| key == name) {
                return Err(invalid(format_args!("duplicate attribute {name}")));
            }
            self.whitespace()?;
            if !self.consume("=") {
                return Err(invalid(format_args!("expected '=' after attribute {name}")));
            }
            self.whitespace()?;
            let value = self.quoted()?;
            if !matches!(name, "d" | "points") && value.len() > MAX_ATTRIBUTE_BYTES {
                return Err(limit("attribute value is too long"));
            }
            if name == "id" && !identifier(value) {
                return Err(invalid("id must be a bounded local identifier"));
            }
            resources.push(&mut attributes, (name, value))?;
        }
    }

    fn declaration(&mut self, resources: &mut Resources<'_, '_>) -> Result<(), ModelError> {
        let (attributes, _) = self.attributes(true, resources)?;
        let [("version", "1.0"), optional @ ..] = attributes.as_slice() else {
            return Err(invalid("XML declaration must start with version 1.0"));
        };
        let optional = match optional {
            [("encoding", encoding), rest @ ..] if encoding.eq_ignore_ascii_case("utf-8") => rest,
            other => other,
        };
        if !matches!(optional, [] | [("standalone", "yes" | "no")]) {
            return Err(invalid(
                "unsupported XML declaration; the input must be UTF-8",
            ));
        }
        Ok(())
    }

    fn reject_special(&self) -> Result<(), ModelError> {
        if self.starts_with("<!") {
            return Err(invalid(
                "DOCTYPE, entity declarations and other markup declarations are unsupported",
            ));
        }
        if self.starts_with("<?") {
            return Err(invalid("processing instruction is unsupported"));
        }
        if self.peek() == Some(b'&') {
            return Err(invalid("entity references are unsupported"));
        }
        Ok(())
    }

    fn element(
        &mut self,
        depth: usize,
        elements: &mut Vec<Element<'text>>,
        resources: &mut Resources<'_, '_>,
    ) -> Result<(), ModelError> {
        self.reject_special()?;
        if !self.consume("<") {
            return Err(invalid("expected an opening tag"));
        }
        self.control.check()?;
        resources.ledger.check_depth(depth)?;
        if depth > MAX_DEPTH {
            return Err(limit("document nesting is too deep"));
        }
        resources.ledger.charge_nodes(1)?;
        let name = self.name()?;
        if name.rsplit(':').next() == Some("image") {
            return Err(invalid("image and image href resources are unsupported"));
        }
        let (attributes, empty) = self.attributes(false, resources)?;
        let index = elements.len();
        resources.push(
            elements,
            Element {
                name,
                attributes,
                end: index + 1,
            },
        )?;

        if !empty {
            loop {
                self.misc()?;
                if self.consume("</") {
                    let close = self.name()?;
                    self.whitespace()?;
                    if close != name || !self.consume(">") {
                        return Err(invalid(format_args!("expected closing tag </{name}>")));
                    }
                    break;
                }
                self.reject_special()?;
                match self.peek() {
                    Some(b'<') => self.element(depth + 1, elements, resources)?,
                    Some(_) => return Err(invalid("text content is unsupported")),
                    None => return Err(invalid(format_args!("missing closing tag </{name}>"))),
                }
            }
        }
        elements[index].end = elements.len();
        Ok(())
    }
}
