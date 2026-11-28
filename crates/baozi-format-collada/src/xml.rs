use std::borrow::Cow;
use std::ops::Range;

use baozi_import::{ImportContext, ImportError, ImportLimits, SourceLocation};
use quick_xml::{
    NsReader, XmlVersion,
    escape::resolve_xml_entity,
    events::{BytesStart, Event, attributes::Attributes},
    name::ResolveResult,
};

use crate::{invalid, push};

const NAMESPACE_14: &str = "http://www.collada.org/2005/11/COLLADASchema";
const NAMESPACE_15: &str = "http://www.collada.org/2008/03/COLLADASchema";
const MAX_ATTRIBUTE_BYTES: usize = 64 * 1024;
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

struct Attribute<'a> {
    key: &'a str,
    value: Cow<'a, str>,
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
            .find(|attribute| attribute.key == key)
            .map(|attribute| attribute.value.as_ref())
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
            Ok(Event::Start(tag) | Event::Empty(tag)) => {
                return tag.local_name().into_inner() == "COLLADA";
            }
            Ok(Event::Decl(_) | Event::Comment(_) | Event::PI(_)) => {}
            Ok(Event::Text(text)) if text.trim().is_empty() => {}
            _ => return false,
        }
    }
}

impl<'a> Document<'a> {
    pub(crate) fn read(
        bytes: &'a [u8],
        context: &mut ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let input = std::str::from_utf8(bytes).map_err(|_| invalid("XML input must be UTF-8"))?;
        let input = input.strip_prefix('\u{feff}').unwrap_or(input);
        let mut reader = NsReader::from_str(input);
        reader.config_mut().check_comments = true;
        let mut parser = Parser {
            input,
            reader,
            stack: Vec::new(),
            document: Self {
                rows: Vec::new(),
                attributes: Vec::new(),
                ids: Vec::new(),
            },
            namespace: None,
        };
        parser.read(context).map_err(|error| {
            if matches!(
                error.kind(),
                baozi_import::ImportErrorKind::InvalidData { .. }
            ) {
                let pos = parser.reader.buffer_position() as usize;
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
            .binary_search_by(|&(value, _)| self.attributes[value].value.as_ref().cmp(id))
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
    input: &'a str,
    reader: NsReader<&'a [u8]>,
    stack: Vec<Frame>,
    document: Document<'a>,
    namespace: Option<&'static str>,
}

impl<'a> Parser<'a> {
    fn read(&mut self, context: &mut ImportContext<'_>) -> Result<(), ImportError> {
        let mut at_start = true;
        loop {
            context.check_cancelled()?;
            match self.reader.read_event().map_err(xml_error)? {
                Event::Start(start) => self.start(start, false, context)?,
                Event::Empty(start) => self.start(start, true, context)?,
                Event::End(_) => {
                    self.stack
                        .pop()
                        .ok_or_else(|| invalid("unexpected XML end tag"))?;
                }
                Event::Text(text) => {
                    let text = text.into_inner();
                    if !self.stack.is_empty() || !text.trim().is_empty() {
                        self.text(text, context)?;
                    }
                }
                Event::CData(text) => self.text(text.into_inner(), context)?,
                Event::GeneralRef(entity) => {
                    let mut buffer = [0; 4];
                    let text = match entity.resolve_char_ref().map_err(xml_error)? {
                        Some(character) => &*character.encode_utf8(&mut buffer),
                        None => resolve_xml_entity(&entity)
                            .ok_or_else(|| invalid("unknown XML entity reference"))?,
                    };
                    self.append_entity(text, context)?;
                }
                Event::Decl(declaration) if at_start => {
                    let encoding = declaration.encoding().transpose().map_err(xml_error)?;
                    if declaration.version().map_err(xml_error)? != "1.0"
                        || encoding.is_some_and(|name| !name.eq_ignore_ascii_case("UTF-8"))
                    {
                        return Err(invalid("expected a UTF-8 XML 1.0 declaration"));
                    }
                }
                Event::Decl(_) => return Err(invalid("unexpected XML declaration")),
                Event::DocType(_) => return Err(invalid("XML document types are not supported")),
                Event::Eof => break,
                Event::Comment(_) | Event::PI(_) => {}
            }
            at_start = false;
        }
        if !self.stack.is_empty() || self.document.rows.is_empty() {
            return Err(invalid("expected one complete COLLADA root element"));
        }
        let attributes = &self.document.attributes;
        self.document
            .ids
            .sort_unstable_by(|a, b| attributes[a.0].value.cmp(&attributes[b.0].value));
        if self
            .document
            .ids
            .windows(2)
            .any(|pair| attributes[pair[0].0].value == attributes[pair[1].0].value)
        {
            return Err(invalid("duplicate XML ID"));
        }
        context.check_cancelled()
    }

    fn start(
        &mut self,
        start: BytesStart<'a>,
        empty: bool,
        context: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let depth = self.stack.len() + 1;
        ImportLimits::check_count(
            "COLLADA XML depth",
            depth,
            context.limits().max_depth.clamp(8, 256),
        )?;
        if self.stack.is_empty() && !self.document.rows.is_empty() {
            return Err(invalid("more than one XML root"));
        }

        // A slice reader reports offsets in the admitted input, so tag names and ordinary
        // attribute values can borrow the source without keeping quick-xml event objects.
        let end = (self.reader.buffer_position() as usize)
            .checked_sub(1 + usize::from(empty))
            .ok_or_else(|| invalid("invalid XML tag offset"))?;
        let raw_offset = end
            .checked_sub(start.len())
            .ok_or_else(|| invalid("invalid XML tag length"))?;
        let raw = self
            .input
            .get(raw_offset..end)
            .filter(|raw| *raw == &*start)
            .ok_or_else(|| invalid("invalid XML tag span"))?;
        let name_end = start.name().into_inner().len();
        let raw_name = &raw[..name_end];
        let local = raw_name.rsplit_once(':').map_or(raw_name, |(_, name)| name);
        let namespace = self.reader.resolver().resolve_element(start.name()).0;
        let namespace = match namespace {
            ResolveResult::Bound(uri) => uri.into_inner(),
            ResolveResult::Unbound => "",
            ResolveResult::Unknown(_) => return Err(invalid("undeclared XML namespace prefix")),
        };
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
        let accepted = self.namespace == Some(namespace)
            && self.stack.last().is_none_or(|frame| frame.id != NO_ELEMENT);
        let offset = self.document.attributes.len();
        for (index, attribute) in Attributes::new(raw, name_end).enumerate() {
            ImportLimits::check_count("COLLADA XML attributes", index + 1, MAX_ATTRIBUTES)?;
            let attribute = attribute.map_err(xml_error)?;
            ImportLimits::check_count(
                "COLLADA XML attribute bytes",
                attribute.value.len(),
                MAX_ATTRIBUTE_BYTES,
            )?;
            if attribute.value.contains('<') {
                return Err(invalid("unescaped '<' in XML attribute"));
            }
            let value = attribute
                .normalized_value(XmlVersion::Implicit1_0)
                .map_err(xml_error)?;
            if accepted
                && !attribute.key.into_inner().contains(':')
                && attribute.key.into_inner() != "xmlns"
            {
                if matches!(&value, Cow::Owned(_)) {
                    context
                        .reserve_bytes("COLLADA normalized XML attributes", value.len() as u64)?
                        .commit();
                }
                push(
                    &mut self.document.attributes,
                    Attribute {
                        key: attribute.key.into_inner(),
                        value,
                    },
                    context,
                )?;
            }
        }
        let mut id = NO_ELEMENT;
        if accepted {
            id = u32::try_from(self.document.rows.len())
                .ok()
                .filter(|&id| id != NO_ELEMENT)
                .ok_or_else(|| invalid("XML element count exceeds the supported range"))?;
            let attributes = offset..self.document.attributes.len();
            if let Some(index) = attributes
                .clone()
                .find(|&index| self.document.attributes[index].key == "id")
            {
                let value = &self.document.attributes[index].value;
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
                    name: local,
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

    fn text(
        &mut self,
        value: Cow<'a, str>,
        context: &ImportContext<'_>,
    ) -> Result<(), ImportError> {
        let frame = self
            .stack
            .last()
            .ok_or_else(|| invalid("XML text outside the root element"))?;
        if frame.id == NO_ELEMENT {
            return Ok(());
        }
        let text = &mut self.document.rows[frame.id as usize].text;
        if text.is_empty() && matches!(&value, Cow::Borrowed(_)) {
            *text = value;
            return Ok(());
        }
        append(text, &value, context)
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
        if frame.id == NO_ELEMENT {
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

fn xml_error(error: impl std::fmt::Display) -> ImportError {
    invalid(format_args!("invalid XML: {error}"))
}
