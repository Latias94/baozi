use std::borrow::Cow;
use std::ops::Range;

use baozi_import::{
    ImageLoadPolicy, ImportContext, ImportError, ImportErrorKind, SourceLocation,
    util::xml::{Attribute, Event, StartTag, XmlOptions, XmlReader},
};
use quick_xml::{NsReader, events::Event as ProbeEvent};

use crate::{invalid, push};

const NAMESPACE_14: &str = "http://www.collada.org/2005/11/COLLADASchema";
const NAMESPACE_15: &str = "http://www.collada.org/2008/03/COLLADASchema";
const MAX_ATTRIBUTES: usize = 256;
const NO_ELEMENT: u32 = u32::MAX;

pub(crate) struct Document<'a> {
    rows: Vec<Row<'a>>,
    attributes: Vec<Attribute<'a>>,
    ids: Vec<(usize, u32)>,
}

struct Row<'a> {
    name: &'a str,
    text: Cow<'a, str>,
    attributes: Range<usize>,
    first_child: u32,
    next_sibling: u32,
}

#[derive(Clone, Copy)]
pub(crate) struct Element<'a> {
    document: &'a Document<'a>,
    id: u32,
}

impl<'a> Element<'a> {
    pub(crate) fn index(self) -> usize {
        self.id as usize
    }

    fn row(self) -> &'a Row<'a> {
        &self.document.rows[self.index()]
    }

    pub(crate) fn name(self) -> &'a str {
        self.row().name
    }

    pub(crate) fn text(self) -> &'a str {
        &self.row().text
    }

    pub(crate) fn attr(self, key: &str) -> Option<&'a str> {
        self.document.attributes[self.row().attributes.clone()]
            .iter()
            .find(|attribute| attribute.name == key)
            .map(Attribute::value)
    }

    pub(crate) fn child(self, name: &str) -> Option<Self> {
        self.children().find(|child| child.name() == name)
    }

    pub(crate) fn first_child(self) -> Option<Self> {
        let id = self.row().first_child;
        (id != NO_ELEMENT).then_some(Self {
            document: self.document,
            id,
        })
    }

    pub(crate) fn next_sibling(self) -> Option<Self> {
        let id = self.row().next_sibling;
        (id != NO_ELEMENT).then_some(Self {
            document: self.document,
            id,
        })
    }

    pub(crate) fn children(self) -> impl Iterator<Item = Self> + 'a {
        let document = self.document;
        let mut next = self.row().first_child;
        std::iter::from_fn(move || {
            let row = document.rows.get(next as usize)?;
            let element = Self { document, id: next };
            next = row.next_sibling;
            Some(element)
        })
    }

    pub(crate) fn children_named(self, name: &'static str) -> impl Iterator<Item = Self> + 'a {
        self.children().filter(move |child| child.name() == name)
    }
}

pub(crate) fn matches_header(header: &[u8]) -> bool {
    let mut reader = NsReader::from_reader(header);
    loop {
        match reader.read_event() {
            Ok(ProbeEvent::Start(tag) | ProbeEvent::Empty(tag)) => {
                return tag.local_name().into_inner() == "COLLADA";
            }
            Ok(ProbeEvent::Decl(_) | ProbeEvent::Comment(_) | ProbeEvent::PI(_)) => {}
            Ok(ProbeEvent::Text(text)) if text.trim().is_empty() => {}
            _ => return false,
        }
    }
}

impl<'a> Document<'a> {
    pub(crate) fn read(
        bytes: &'a [u8],
        capture_extra: bool,
        context: &mut ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let input = std::str::from_utf8(bytes).map_err(|_| invalid("XML input must be UTF-8"))?;
        let reader = XmlReader::new(
            input,
            XmlOptions::default()
                .with_max_depth(context.limits().max_depth)
                .with_max_attributes(Some(MAX_ATTRIBUTES))
                .with_require_attribute_namespace(false),
        );
        let mut parser = Parser {
            reader,
            stack: Vec::new(),
            document: Self {
                rows: Vec::new(),
                attributes: Vec::new(),
                ids: Vec::new(),
            },
            namespace: None,
            skip_image_payloads: context.image_load_policy() == ImageLoadPolicy::Skip,
            capture_extra,
            extra_depth: None,
        };
        parser.read(context).map_err(|error| {
            if matches!(error.kind(), ImportErrorKind::InvalidData { .. }) {
                let pos = parser.reader.position();
                error.with_location(
                    SourceLocation::new(context.source_path().clone()).with_byte_span(pos..pos),
                )
            } else {
                error
            }
        })?;
        Ok(parser.document)
    }

    pub(crate) fn root(&self) -> Element<'_> {
        Element {
            document: self,
            id: 0,
        }
    }

    pub(crate) fn get(&self, id: &str) -> Option<Element<'_>> {
        let row = self
            .ids
            .binary_search_by(|&(value, _)| self.attributes[value].value().cmp(id))
            .ok()?;
        Some(Element {
            document: self,
            id: self.ids[row].1,
        })
    }
}

struct Frame {
    id: u32,
    last_child: u32,
}

struct Parser<'a> {
    reader: XmlReader<'a>,
    stack: Vec<Frame>,
    document: Document<'a>,
    namespace: Option<&'static str>,
    skip_image_payloads: bool,
    capture_extra: bool,
    extra_depth: Option<usize>,
}

impl<'a> Parser<'a> {
    fn read(&mut self, context: &mut ImportContext<'_>) -> Result<(), ImportError> {
        let mut attributes = Vec::new();
        loop {
            match self
                .reader
                .read_event(&mut attributes, context)
                .map_err(xml_error)?
            {
                Event::Start(start) => self.start(start, false, context)?,
                Event::Empty(start) => self.start(start, true, context)?,
                Event::End(_) => {
                    if self.extra_depth == Some(self.stack.len()) {
                        self.extra_depth = None;
                    }
                    self.stack
                        .pop()
                        .ok_or_else(|| invalid("unexpected XML end tag"))?;
                }
                Event::Text(text) => {
                    if !self.stack.is_empty() || !text.trim().is_empty() {
                        self.text(text, context)?;
                    }
                }
                Event::CData(text) => self.text(text, context)?,
                Event::Reference(character) => {
                    self.append_entity(character.encode_utf8(&mut [0; 4]), context)?;
                }
                Event::Eof => break,
                Event::Declaration | Event::Comment(_) | Event::ProcessingInstruction(_) => {}
                _ => return Err(invalid("unsupported XML event")),
            }
        }
        if !self.stack.is_empty() || self.document.rows.is_empty() {
            return Err(invalid("expected one complete COLLADA root element"));
        }
        let attributes = &self.document.attributes;
        self.document
            .ids
            .sort_unstable_by(|a, b| attributes[a.0].value().cmp(attributes[b.0].value()));
        if self
            .document
            .ids
            .windows(2)
            .any(|pair| attributes[pair[0].0].value() == attributes[pair[1].0].value())
        {
            return Err(invalid("duplicate XML ID"));
        }
        context.check_cancelled()
    }

    fn start(
        &mut self,
        mut start: StartTag<'a, '_>,
        empty: bool,
        context: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        if self.stack.is_empty() && !self.document.rows.is_empty() {
            return Err(invalid("more than one XML root"));
        }

        let local = start.local_name();
        let namespace = self
            .reader
            .element_namespace(start.name())
            .unwrap_or_default();
        if self.document.rows.is_empty() {
            if local != "COLLADA" {
                return Err(invalid("expected COLLADA root element"));
            }
            self.namespace = Some(match namespace {
                NAMESPACE_14 => NAMESPACE_14,
                NAMESPACE_15 => NAMESPACE_15,
                "" => "",
                _ => return Err(invalid("unknown COLLADA root namespace")),
            });
        }
        let in_extra = self.extra_depth.is_some();
        let accepted = in_extra
            || (self.namespace == Some(namespace)
                && self.stack.last().is_none_or(|frame| frame.id != NO_ELEMENT));
        let mut id = NO_ELEMENT;
        if accepted {
            if !in_extra && !empty && self.starts_extra_technique(&start) {
                self.extra_depth = Some(self.stack.len() + 1);
            }
            let name = if in_extra { start.name() } else { local };
            let offset = self.document.attributes.len();
            // Technique payloads can use vendor namespaces and have their own ID semantics.
            if !in_extra {
                for attribute in start.drain_attributes() {
                    if attribute.name.contains(':') || attribute.name == "xmlns" {
                        continue;
                    }
                    push(&mut self.document.attributes, attribute, context)?;
                }
            }
            id = u32::try_from(self.document.rows.len())
                .ok()
                .filter(|&id| id != NO_ELEMENT)
                .ok_or_else(|| invalid("XML element count exceeds the supported range"))?;
            let attributes = offset..self.document.attributes.len();
            if let Some(index) = attributes
                .clone()
                .find(|&index| self.document.attributes[index].name == "id")
            {
                let value = self.document.attributes[index].value();
                if value.trim().is_empty() || value.contains(['#', ':', '/']) {
                    return Err(invalid("invalid XML ID"));
                }
                if value.contains(char::is_whitespace) {
                    context.recover(
                        "collada.xml_id",
                        "COLLADA XML ID contains whitespace",
                        None,
                    )?;
                }
                push(&mut self.document.ids, (index, id), context)?;
            }
            if let Some(parent) = self.stack.last_mut() {
                if parent.last_child == NO_ELEMENT {
                    self.document.rows[parent.id as usize].first_child = id;
                } else {
                    self.document.rows[parent.last_child as usize].next_sibling = id;
                }
                parent.last_child = id;
            }
            push(
                &mut self.document.rows,
                Row {
                    name,
                    text: Cow::Borrowed(""),
                    attributes,
                    first_child: NO_ELEMENT,
                    next_sibling: NO_ELEMENT,
                },
                context,
            )?;
        }
        if !empty {
            push(
                &mut self.stack,
                Frame {
                    id,
                    last_child: NO_ELEMENT,
                },
                context,
            )?;
        }
        Ok(())
    }

    fn starts_extra_technique(&self, start: &StartTag<'_, '_>) -> bool {
        if !self.capture_extra || start.local_name() != "technique" {
            return false;
        }
        let mut ancestors = self
            .stack
            .iter()
            .rev()
            .map(|frame| self.document.rows[frame.id as usize].name);
        ancestors.next() == Some("extra")
            && match ancestors.next() {
                Some("COLLADA" | "node" | "geometry" | "material") => true,
                Some("mesh") => ancestors.next() == Some("geometry"),
                _ => false,
            }
            && start.attributes().iter().any(|attribute| {
                attribute.name == "profile" && !attribute.value().trim().is_empty()
            })
    }

    fn skips_text(&self, id: u32) -> bool {
        if id == NO_ELEMENT {
            return true;
        }
        if !self.skip_image_payloads || self.extra_depth.is_some() {
            return false;
        }
        let ancestor = |depth| {
            self.stack
                .iter()
                .rev()
                .nth(depth)
                .and_then(|frame| self.document.rows.get(frame.id as usize))
                .map(|row| row.name)
        };
        match self.document.rows[id as usize].name {
            "data" => ancestor(1) == Some("image"),
            "hex" => ancestor(1) == Some("init_from") && ancestor(2) == Some("image"),
            _ => false,
        }
    }

    fn text(&mut self, value: &'a str, context: &ImportContext<'_>) -> Result<(), ImportError> {
        let frame = self
            .stack
            .last()
            .ok_or_else(|| invalid("XML text outside the root element"))?;
        if self.skips_text(frame.id) {
            return Ok(());
        }
        let text = &mut self.document.rows[frame.id as usize].text;
        let Some((first, remainder)) = value.split_once('\r') else {
            if text.is_empty() && matches!(text, Cow::Borrowed(_)) {
                *text = Cow::Borrowed(value);
                return Ok(());
            }
            return append(text, value, context);
        };
        if text.is_empty() && matches!(text, Cow::Borrowed(_)) {
            *text = Cow::Borrowed(first);
        } else {
            append(text, first, context)?;
        }
        // Normalize CRLF and CR directly into the budgeted document buffer.
        for (index, chunk) in remainder.split('\r').enumerate() {
            if index % 4096 == 0 {
                context.check_cancelled()?;
            }
            append(text, "\n", context)?;
            append(text, chunk.strip_prefix('\n').unwrap_or(chunk), context)?;
        }
        Ok(())
    }

    fn append_entity(
        &mut self,
        value: &str,
        context: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let frame = self
            .stack
            .last()
            .ok_or_else(|| invalid("XML entity outside the root element"))?;
        if self.skips_text(frame.id) {
            return Ok(());
        }
        append(
            &mut self.document.rows[frame.id as usize].text,
            value,
            context,
        )
    }
}

fn append(
    text: &mut Cow<'_, str>,
    suffix: &str,
    context: &ImportContext<'_>,
) -> Result<(), ImportError> {
    let length = text
        .len()
        .checked_add(suffix.len())
        .ok_or_else(|| invalid("XML text length overflow"))?;
    let capacity = match text {
        Cow::Owned(s) => s.capacity(),
        Cow::Borrowed(_) => 0,
    };
    if length > capacity {
        let capacity_next = length
            .checked_next_power_of_two()
            .ok_or_else(|| invalid("XML text capacity overflow"))?;
        let charge = context.reserve_bytes(
            "COLLADA decoded XML text",
            (capacity_next - capacity) as u64,
        )?;
        match text {
            Cow::Owned(existing) => existing.try_reserve_exact(capacity_next - existing.len()),
            Cow::Borrowed(copied) => {
                let mut owned = String::new();
                owned.try_reserve_exact(capacity_next).map(|()| {
                    owned.push_str(copied);
                    *text = Cow::Owned(owned);
                })
            }
        }
        .map_err(|_| ImportError::allocation("COLLADA XML text", capacity_next))?;
        charge.commit();
    }
    if let Cow::Owned(text) = text {
        text.push_str(suffix);
    }
    Ok(())
}

fn xml_error(error: ImportError) -> ImportError {
    match error.kind() {
        ImportErrorKind::InvalidData { message, .. } => invalid(message),
        ImportErrorKind::LimitExceeded {
            resource,
            maximum,
            actual,
        } => {
            let resource = match *resource {
                "XML depth" => "COLLADA XML depth",
                "XML attributes" => "COLLADA XML attributes",
                "XML attribute bytes" => "COLLADA XML attribute bytes",
                _ => return error,
            };
            ImportError::limit_exceeded(resource, *actual, *maximum)
        }
        _ => error,
    }
}
