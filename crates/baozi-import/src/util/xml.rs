//! Bounded XML 1.0 events for importers reading UTF-8 assets.
//!
//! Read from a slice admitted through [`ImportContext`]. The reader enforces XML event
//! safeguards and accounts for normalized attribute values. The caller defines the document
//! shape and source locations.

use std::borrow::Cow;

use quick_xml::{
    Reader, XmlVersion,
    escape::resolve_xml_entity,
    events::{BytesRef, BytesStart, Event as RawEvent, attributes::Attributes},
    name::{Namespace, NamespaceResolver, PrefixDeclaration, QName, ResolveResult},
};

use crate::util::alloc::{try_reserve, try_reserve_exact};
use crate::{ByteReservation, ImportContext, ImportError, ImportLimits};

/// Maximum encoded bytes in an attribute value, including namespace declarations.
pub const MAX_ATTRIBUTE_BYTES: usize = 64 * 1024;

/// The first element of a UTF-8 XML header, without reading the document body.
#[derive(Debug, PartialEq, Eq)]
pub struct RootProbe {
    /// Element name without the prefix.
    pub local_name: String,
    /// Bound namespace URI, if any.
    pub namespace: Option<String>,
    /// Whether the name has an explicit prefix.
    pub prefixed: bool,
}

/// Reads a complete root start tag after XML trivia. Rejects DTDs and unbound prefixes.
pub fn probe_root_element(header: &[u8]) -> Option<RootProbe> {
    let mut reader = quick_xml::NsReader::from_reader(header);
    reader.config_mut().check_comments = true;
    loop {
        let (namespace, event) = reader.read_resolved_event().ok()?;
        match event {
            RawEvent::Start(tag) | RawEvent::Empty(tag) => {
                check_qualified_name(tag.name()).ok()?;
                let namespace = match namespace {
                    ResolveResult::Bound(uri) => Some(uri.into_inner().to_owned()),
                    ResolveResult::Unbound => None,
                    ResolveResult::Unknown(_) => return None,
                };
                return Some(RootProbe {
                    local_name: tag.local_name().into_inner().to_owned(),
                    namespace,
                    prefixed: tag.name().prefix().is_some(),
                });
            }
            RawEvent::Decl(_) | RawEvent::Comment(_) | RawEvent::PI(_) => {}
            RawEvent::Text(text) if text.trim().is_empty() => {}
            _ => return None,
        }
    }
}

/// Reads an unprefixed root element name from a UTF-8 XML header, allowing the root
/// start tag's attributes to extend past the probe buffer once the name and a legal
/// delimiter have been seen. Rejects DTDs, prefixes, and UTF-16 BOMs.
pub fn probe_unprefixed_root_name(header: &[u8]) -> Option<String> {
    if header.starts_with(&[0xFE, 0xFF]) || header.starts_with(&[0xFF, 0xFE]) {
        return None;
    }
    let mut reader = quick_xml::NsReader::from_reader(header);
    reader.config_mut().check_comments = true;
    loop {
        let before = usize::try_from(reader.buffer_position()).ok()?;
        match reader.read_resolved_event() {
            Ok((namespace, RawEvent::Start(tag) | RawEvent::Empty(tag))) => {
                check_qualified_name(tag.name()).ok()?;
                if matches!(namespace, ResolveResult::Unknown(_)) || tag.name().prefix().is_some() {
                    return None;
                }
                return Some(tag.local_name().into_inner().to_owned());
            }
            Ok((_, RawEvent::Decl(_) | RawEvent::Comment(_) | RawEvent::PI(_))) => {}
            Ok((_, RawEvent::Text(text))) if text.trim().is_empty() => {}
            Err(quick_xml::Error::Syntax(quick_xml::errors::SyntaxError::UnclosedTag)) => {
                return truncated_unprefixed_root_name(header.get(before..)?);
            }
            _ => return None,
        }
    }
}

fn truncated_unprefixed_root_name(tail: &[u8]) -> Option<String> {
    let tail = tail.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(tail);
    let trimmed = tail
        .iter()
        .position(|&b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
        .map(|i| &tail[i..])?;
    if !trimmed.starts_with(b"<")
        || trimmed.starts_with(b"<!")
        || trimmed.starts_with(b"<?")
        || trimmed.starts_with(b"</")
    {
        return None;
    }
    let rest = &trimmed[1..];
    let end = rest
        .iter()
        .position(|&b| matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>'))?;
    let name = std::str::from_utf8(&rest[..end]).ok()?;
    let mut chars = name.chars();
    let first = chars.next()?;
    if !(first.is_ascii_alphabetic() || first == '_' || !first.is_ascii()) {
        return None;
    }
    if name.contains(':')
        || !chars
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') || !c.is_ascii())
    {
        return None;
    }
    Some(name.to_owned())
}

/// Limits and event settings for an XML reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct XmlOptions {
    /// Maximum element depth, with the root at depth one. Namespace scope depth also has a
    /// representation limit of 65,535 levels.
    pub max_depth: usize,
    /// Maximum attributes per element, including declarations.
    /// With `None`, scratch vector growth is charged against the import's byte limit.
    pub max_attributes: Option<usize>,
    /// Expose empty elements as consecutive start and end events.
    pub expand_empty_elements: bool,
    /// Require prefixes on attributes to be declared. Formats that discard qualified
    /// attributes may allow an undeclared prefix without exposing it as a plain attribute.
    pub require_attribute_namespace: bool,
}

impl XmlOptions {
    /// Sets the maximum open-element depth.
    pub fn with_max_depth(mut self, value: usize) -> Self {
        self.max_depth = value;
        self
    }
    /// Sets the optional maximum attribute count per element.
    pub fn with_max_attributes(mut self, value: Option<usize>) -> Self {
        self.max_attributes = value;
        self
    }
    /// Selects whether empty tags emit a start event followed by an end event.
    pub fn with_expand_empty_elements(mut self, value: bool) -> Self {
        self.expand_empty_elements = value;
        self
    }
    /// Selects whether qualified attributes require a declared prefix.
    pub fn with_require_attribute_namespace(mut self, value: bool) -> Self {
        self.require_attribute_namespace = value;
        self
    }
}

impl Default for XmlOptions {
    fn default() -> Self {
        Self {
            max_depth: ImportLimits::default().max_depth,
            max_attributes: Some(256),
            expand_empty_elements: false,
            require_attribute_namespace: true,
        }
    }
}

/// A checked XML attribute in source order.
#[derive(Debug)]
pub struct Attribute<'input> {
    /// Qualified name, including its prefix when present.
    pub name: &'input str,
    value: Cow<'input, str>,
    _normalized_bytes: Option<ByteReservation>,
}

impl Attribute<'_> {
    /// Returns the XML 1.0 normalized value. Plain values borrow the input.
    pub fn value(&self) -> &str {
        &self.value
    }
}

/// A start tag with checked, normalized attributes in caller-owned scratch space.
#[derive(Debug)]
pub struct StartTag<'input, 'scratch> {
    name: QName<'input>,
    attributes: &'scratch mut Vec<Attribute<'input>>,
}

impl<'input> StartTag<'input, '_> {
    /// Returns the qualified element name.
    pub fn name(&self) -> &'input str {
        self.name.into_inner()
    }

    /// Returns the element name without the namespace prefix.
    pub fn local_name(&self) -> &'input str {
        self.name.local_name().into_inner()
    }

    /// Borrows the normalized attributes, including namespace declarations.
    pub fn attributes(&self) -> &[Attribute<'input>] {
        self.attributes
    }

    /// Moves normalized attributes and their byte reservations out of the tag.
    pub fn drain_attributes(&mut self) -> impl Iterator<Item = Attribute<'input>> + '_ {
        self.attributes.drain(..)
    }
}

impl Drop for StartTag<'_, '_> {
    fn drop(&mut self) {
        self.attributes.clear();
    }
}

/// An XML event from a checked reader.
#[derive(Debug)]
#[non_exhaustive]
pub enum Event<'input, 'scratch> {
    /// An opening element tag.
    Start(StartTag<'input, 'scratch>),
    /// A self-closing element tag.
    Empty(StartTag<'input, 'scratch>),
    /// A closing tag whose name matches the open element.
    End(&'input str),
    /// Character data between markup and references.
    Text(&'input str),
    /// Character data from a CDATA section.
    CData(&'input str),
    /// A character resolved from a numeric reference or one of the five built-in XML entities.
    Reference(char),
    /// An XML 1.0 declaration, with UTF-8 encoding if explicitly declared.
    Declaration,
    /// An XML comment.
    Comment(&'input str),
    /// An XML processing instruction.
    ProcessingInstruction(&'input str),
    /// The end of the input.
    Eof,
}

/// Streams guarded events from an admitted UTF-8 slice.
#[derive(Debug)]
pub struct XmlReader<'input> {
    input: &'input str,
    reader: Reader<&'input [u8]>,
    namespaces: NamespaceResolver,
    namespace_bytes: Vec<(u16, ByteReservation)>,
    options: XmlOptions,
    pending_scope_pop: bool,
    pending_empty_end: Option<&'input str>,
    at_start: bool,
    failed: bool,
}

impl<'input> XmlReader<'input> {
    /// Starts reading at the beginning of the slice.
    pub fn new(input: &'input str, options: XmlOptions) -> Self {
        let mut reader = Reader::from_str(input);
        reader.config_mut().check_comments = true;
        Self {
            input,
            reader,
            namespaces: NamespaceResolver::default(),
            namespace_bytes: Vec::new(),
            options,
            pending_scope_pop: false,
            pending_empty_end: None,
            at_start: true,
            failed: false,
        }
    }

    /// Returns the current byte offset in the supplied slice.
    pub fn position(&self) -> usize {
        // The slice reader consumes a UTF-8 BOM without advancing its buffer position.
        self.input.len() - self.reader.get_ref().len()
    }

    /// Returns the number of elements still open after the most recent event.
    pub fn depth(&self) -> usize {
        usize::from(self.namespaces.level()) - usize::from(self.pending_scope_pop)
    }

    /// Resolves an element name in the current event's scope, including the default namespace.
    pub fn element_namespace(&self, name: &str) -> Option<&str> {
        bound_namespace(self.namespaces.resolve_element(QName(name)).0)
    }

    /// Resolves an attribute name in the current event's scope. Plain attributes have no namespace.
    pub fn attribute_namespace(&self, name: &str) -> Option<&str> {
        bound_namespace(self.namespaces.resolve_attribute(QName(name)).0)
    }

    /// Looks up a named namespace prefix in the current event's scope, including `xml`.
    pub fn prefix_namespace(&self, prefix: &str) -> Option<&str> {
        if prefix.is_empty() || prefix == "xmlns" || prefix.contains(':') {
            return None;
        }
        let name = format!("{prefix}:");
        bound_namespace(self.namespaces.resolve_prefix(QName(&name).prefix(), false))
    }

    /// Reads one event, polling cancellation and reusing `attributes` for start tags.
    ///
    /// A start tag borrows this scratch vector independently of the reader. This permits nested
    /// reads with another scratch vector. Dropping the tag clears its scratch values while
    /// retaining the capacity. Namespace lookups reflect the current event's scope.
    /// A read error terminates the stream.
    pub fn read_event<'scratch>(
        &mut self,
        attributes: &'scratch mut Vec<Attribute<'input>>,
        context: &ImportContext<'_>,
    ) -> Result<Event<'input, 'scratch>, ImportError> {
        if self.failed {
            return Err(ImportError::invalid_data(
                "XML reader has stopped after an error",
            ));
        }
        let result = self.read_next(attributes, context);
        self.failed = result.is_err();
        result
    }

    fn read_next<'scratch>(
        &mut self,
        attributes: &'scratch mut Vec<Attribute<'input>>,
        context: &ImportContext<'_>,
    ) -> Result<Event<'input, 'scratch>, ImportError> {
        attributes.clear();
        context.check_cancelled()?;
        if std::mem::take(&mut self.pending_scope_pop) {
            if self
                .namespace_bytes
                .last()
                .is_some_and(|(level, _)| *level == self.namespaces.level())
            {
                self.namespace_bytes.pop();
            }
            self.namespaces.pop();
        }
        if let Some(name) = self.pending_empty_end.take() {
            self.pending_scope_pop = true;
            return Ok(Event::End(name));
        }
        let at_start = std::mem::replace(&mut self.at_start, false);
        match self.reader.read_event().map_err(xml_error)? {
            RawEvent::Start(raw) => Ok(Event::Start(self.start(&raw, false, attributes, context)?)),
            RawEvent::Empty(raw) => {
                let start = self.start(&raw, true, attributes, context)?;
                if self.options.expand_empty_elements {
                    self.pending_empty_end = Some(start.name());
                    Ok(Event::Start(start))
                } else {
                    self.pending_scope_pop = true;
                    Ok(Event::Empty(start))
                }
            }
            RawEvent::End(end) => {
                self.pending_scope_pop = true;
                self.source_text(&end).map(Event::End)
            }
            RawEvent::Text(text) => self.source_text(&text).map(Event::Text),
            RawEvent::CData(text) => self.source_text(&text).map(Event::CData),
            RawEvent::GeneralRef(reference) => resolve_reference(&reference).map(Event::Reference),
            RawEvent::Decl(decl) if at_start => {
                let encoding = decl.encoding().transpose().map_err(xml_error)?;
                if decl.version().map_err(xml_error)? != "1.0"
                    || encoding.is_some_and(|name| !name.eq_ignore_ascii_case("UTF-8"))
                {
                    return Err(ImportError::invalid_data("expected UTF-8 XML 1.0"));
                }
                Ok(Event::Declaration)
            }
            RawEvent::Decl(_) => Err(ImportError::invalid_data("unexpected XML declaration")),
            RawEvent::DocType(_) => Err(ImportError::invalid_data(
                "XML document types are not supported",
            )),
            RawEvent::Comment(text) => self.source_text(&text).map(Event::Comment),
            RawEvent::PI(instruction) => self
                .source_text(&instruction)
                .map(Event::ProcessingInstruction),
            RawEvent::Eof if self.depth() != 0 => {
                Err(ImportError::invalid_data("unclosed XML element"))
            }
            RawEvent::Eof => Ok(Event::Eof),
        }
    }

    fn source_text(&self, value: &str) -> Result<&'input str, ImportError> {
        if value.is_empty() {
            return Ok("");
        }
        value
            .as_ptr()
            .addr()
            .checked_sub(self.input.as_ptr().addr())
            .and_then(|start| self.input.get(start..)?.get(..value.len()))
            .ok_or_else(|| ImportError::invalid_data("XML event does not borrow the source"))
    }

    fn start<'scratch>(
        &mut self,
        start: &BytesStart<'input>,
        empty: bool,
        attributes: &'scratch mut Vec<Attribute<'input>>,
        context: &ImportContext<'_>,
    ) -> Result<StartTag<'input, 'scratch>, ImportError> {
        let depth = self.depth() + 1;
        ImportLimits::check_count("XML depth", depth, self.options.max_depth)?;
        ImportLimits::check_count("XML namespace depth", depth, usize::from(u16::MAX))?;

        // Recover the slice reader's source lifetime for both the tag and its attributes.
        let raw = self
            .position()
            .checked_sub(1 + usize::from(empty))
            .and_then(|end| {
                let first = end.checked_sub(start.len())?;
                self.input.get(first..end)
            })
            .ok_or_else(|| ImportError::invalid_data("invalid XML tag span"))?;
        let name_len = start.name().into_inner().len();
        let name = QName(
            raw.get(..name_len)
                .ok_or_else(|| ImportError::invalid_data("invalid XML element name span"))?,
        );
        check_qualified_name(name)?;
        if name.prefix().is_some_and(|prefix| prefix.is_xmlns()) {
            return Err(ImportError::invalid_data(
                "reserved xmlns prefix on XML element",
            ));
        }
        let tag = StartTag { name, attributes };
        let attributes = &mut *tag.attributes;
        let max_attributes = self.options.max_attributes.unwrap_or(usize::MAX);
        for (index, attribute) in Attributes::new(raw, name_len).enumerate() {
            if index != 0 && index.is_multiple_of(256) {
                context.check_cancelled()?;
            }
            ImportLimits::check_count("XML attributes", index + 1, max_attributes)?;
            let attribute = attribute.map_err(xml_error)?;
            check_qualified_name(attribute.key)?;
            ImportLimits::check_count(
                "XML attribute bytes",
                attribute.value.len(),
                MAX_ATTRIBUTE_BYTES,
            )?;
            if attribute.value.contains('<') {
                return Err(ImportError::invalid_data("unescaped '<' in XML attribute"));
            }
            let (value, normalized_bytes) = if attribute.value.contains(['\t', '\r', '\n', '&']) {
                // quick-xml allocates at the encoded length. XML 1.0 whitespace and
                // built-in or numeric references cannot expand beyond that length.
                let bytes = context.reserve_bytes(
                    "XML normalized attribute bytes",
                    attribute.value.len() as u64,
                )?;
                let value = attribute
                    .normalized_value_with(XmlVersion::Implicit1_0, 1, resolve_xml_entity)
                    .map_err(xml_error)?;
                (value, Some(bytes))
            } else {
                (attribute.value, None)
            };
            if attributes.len() == attributes.capacity() {
                if self.options.max_attributes.is_none() {
                    const RESOURCE: &str = "XML attribute slots";
                    let additional = attributes.capacity().max(1);
                    let bytes = (additional as u64)
                        .checked_mul(size_of::<Attribute<'_>>() as u64)
                        .ok_or_else(|| {
                            ImportError::invalid_data("XML attribute storage overflow")
                        })?;
                    let charge = context.reserve_bytes(RESOURCE, bytes)?;
                    try_reserve_exact(attributes, additional, RESOURCE)?;
                    charge.commit();
                } else {
                    try_reserve(attributes, 1, "XML attributes")?;
                }
            }
            attributes.push(Attribute {
                name: attribute.key.into_inner(),
                value,
                _normalized_bytes: normalized_bytes,
            });
        }

        self.namespaces.set_level(depth as u16);
        let mut bindings: Option<ByteReservation> = None;
        for attribute in attributes.iter() {
            if let Some(prefix) = QName(attribute.name).as_namespace_binding() {
                let value = attribute.value();
                if matches!(prefix, PrefixDeclaration::Named(_)) && value.is_empty() {
                    return Err(ImportError::invalid_data(
                        "XML 1.0 requires a nonempty namespace URI for a named prefix",
                    ));
                }
                // NamespaceResolver copies both strings until the scope is popped.
                let prefix_len = match prefix {
                    PrefixDeclaration::Default => 0,
                    PrefixDeclaration::Named(name) => name.len(),
                };
                let length = (prefix_len + value.len()) as u64;
                const RESOURCE: &str = "XML namespace bytes";
                if let Some(charge) = &mut bindings {
                    charge.reserve_more(RESOURCE, length)?;
                } else {
                    bindings = Some(context.reserve_bytes(RESOURCE, length)?);
                }
                self.namespaces
                    .add(prefix, Namespace(value))
                    .map_err(xml_error)?;
            }
        }
        if matches!(
            self.namespaces.resolve_element(name).0,
            ResolveResult::Unknown(_)
        ) {
            return Err(ImportError::invalid_data("undeclared XML namespace prefix"));
        }
        if self.options.require_attribute_namespace {
            for attribute in attributes.iter() {
                if let Some(prefix) = QName(attribute.name).prefix()
                    && matches!(
                        self.namespaces.resolve_prefix(Some(prefix), false),
                        ResolveResult::Unknown(_)
                    )
                {
                    return Err(ImportError::invalid_data(
                        "undeclared XML attribute namespace prefix",
                    ));
                }
            }
        }
        if let Some(charge) = bindings {
            try_reserve(&mut self.namespace_bytes, 1, "XML namespace scopes")?;
            self.namespace_bytes.push((depth as u16, charge));
        }
        Ok(tag)
    }
}

/// Normalizes CRLF and bare CR to LF, as required for literal XML 1.0 text.
/// Text without CR borrows its original storage.
pub fn normalize_xml10_line_endings(text: &str) -> Cow<'_, str> {
    try_normalize_xml10_line_endings(text).expect("XML line ending allocation failed")
}

/// Normalizes XML 1.0 literal line endings with fallible allocation.
/// Text without CR borrows the input. The output requires at most `text.len()` bytes.
pub fn try_normalize_xml10_line_endings(text: &str) -> Result<Cow<'_, str>, ImportError> {
    if !text.as_bytes().contains(&b'\r') {
        return Ok(Cow::Borrowed(text));
    }
    let mut output = String::new();
    output
        .try_reserve_exact(text.len())
        .map_err(|_| ImportError::allocation("XML line endings", text.len()))?;
    let mut chunks = text.split('\r');
    output.push_str(chunks.next().unwrap_or_default());
    for chunk in chunks {
        output.push('\n');
        output.push_str(chunk.strip_prefix('\n').unwrap_or(chunk));
    }
    Ok(Cow::Owned(output))
}

fn check_qualified_name(name: QName<'_>) -> Result<(), ImportError> {
    let (local, prefix) = name.decompose();
    let local = local.into_inner();
    if local.is_empty()
        || local.contains(':')
        || prefix.is_some_and(|prefix| prefix.into_inner().is_empty())
    {
        return Err(ImportError::invalid_data("invalid qualified XML name"));
    }
    Ok(())
}

fn bound_namespace(result: ResolveResult<'_>) -> Option<&str> {
    match result {
        ResolveResult::Bound(uri) => Some(uri.into_inner()),
        ResolveResult::Unbound | ResolveResult::Unknown(_) => None,
    }
}

fn resolve_reference(reference: &BytesRef<'_>) -> Result<char, ImportError> {
    reference
        .resolve_char_ref()
        .map_err(xml_error)?
        .or_else(|| resolve_xml_entity(reference).and_then(|text| text.chars().next()))
        .ok_or_else(|| ImportError::invalid_data("unknown XML entity reference"))
}

fn xml_error(error: impl std::fmt::Display) -> ImportError {
    ImportError::invalid_data(format!("invalid XML: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AssetHandle, AssetPath, ImportErrorKind, ImportOptions};

    fn context<'a>(source: &str, options: &'a ImportOptions) -> ImportContext<'a> {
        ImportContext::new(
            options,
            None,
            &AssetPath::new("fixture.xml").unwrap(),
            AssetHandle::Bytes(source.as_bytes().into()),
        )
        .unwrap()
    }

    #[test]
    fn root_probe_resolves_namespaces_and_refuses_document_types() {
        let root =
            probe_root_element(b"<?xml version='1.0'?><!--x--><c:COLLADA xmlns:c='urn:test'>")
                .unwrap();
        assert_eq!(root.local_name, "COLLADA");
        assert!(root.prefixed);
        assert_eq!(root.namespace.as_deref(), Some("urn:test"));
        assert_eq!(
            probe_root_element(b"<model xmlns='urn:default'/>")
                .unwrap()
                .namespace
                .as_deref(),
            Some("urn:default")
        );
        for header in [
            b"<!DOCTYPE robot><robot/>".as_slice(),
            b"<!DOCTYPE COLLADA [<!ENTITY x 'x'>]><COLLADA/>",
            b"<p:robot/>",
            b"<robot",
        ] {
            assert_eq!(probe_root_element(header), None);
        }
    }

    #[test]
    fn namespace_charges_follow_scope_even_after_attributes_drop() {
        let source = "<r xmlns='abc'><x xmlns:y='xyz'/><z/></r>";
        let options = ImportOptions::default();
        let context = context(source, &options);
        let mut xml = XmlReader::new(source, XmlOptions::default());
        let mut scratch = Vec::new();
        for extra in [3, 7, 3, 3, 0] {
            xml.read_event(&mut scratch, &context).unwrap();
            assert_eq!(context.budget().used(), source.len() as u64 + extra);
        }
        assert!(matches!(
            try_normalize_xml10_line_endings("abc").unwrap(),
            Cow::Borrowed("abc")
        ));
        assert_eq!(
            try_normalize_xml10_line_endings("a\r\nb\rc").unwrap(),
            "a\nb\nc"
        );
    }

    #[test]
    fn bom_events_keep_offsets_in_the_original_utf8_source() {
        let source = "\u{feff}<?xml version='1.0'?><élément id='é'><empty/></élément>";
        let options = ImportOptions::default();
        let context = context(source, &options);
        let mut scratch = Vec::new();
        let mut xml = XmlReader::new(source, XmlOptions::default());
        assert_eq!(xml.position(), 0);
        assert!(matches!(
            xml.read_event(&mut scratch, &context).unwrap(),
            Event::Declaration
        ));
        assert_eq!(xml.position(), source.find("<élément").unwrap());
        {
            let Event::Start(start) = xml.read_event(&mut scratch, &context).unwrap() else {
                panic!("expected a start tag");
            };
            assert_eq!(start.name(), "élément");
            assert_eq!(start.attributes()[0].name, "id");
            assert_eq!(start.attributes()[0].value(), "é");
            assert_eq!(xml.position(), source.find("<empty").unwrap());
        }
        assert!(matches!(
            xml.read_event(&mut scratch, &context).unwrap(),
            Event::Empty(tag) if tag.name() == "empty"
        ));
        assert_eq!(xml.position(), source.find("</élément>").unwrap());
        assert!(matches!(
            xml.read_event(&mut scratch, &context).unwrap(),
            Event::End(_)
        ));
        assert_eq!(xml.position(), source.len());
    }

    #[test]
    fn normalized_attributes_share_the_budget_until_they_are_dropped() {
        let source = "<root escaped='&amp;' scalar='7'><child escaped='&#49;'/></root>";
        let input_bytes = source.len() as u64;
        let options = ImportOptions::default();
        let context = context(source, &options);
        let budget = context.budget();
        let mut outer = Vec::new();
        let mut inner = Vec::new();
        let mut xml = XmlReader::new(source, XmlOptions::default());

        let Event::Start(mut root) = xml.read_event(&mut outer, &context).unwrap() else {
            panic!("expected the root tag");
        };
        assert_eq!(budget.used(), input_bytes + 5);
        {
            let Event::Empty(child) = xml.read_event(&mut inner, &context).unwrap() else {
                panic!("expected the empty child tag");
            };
            assert_eq!(child.attributes()[0].value(), "1");
            assert_eq!(budget.used(), input_bytes + 10);
        }
        assert_eq!(budget.used(), input_bytes + 5);

        let retained = root.drain_attributes().next().unwrap();
        drop(root);
        assert_eq!(retained.value(), "&");
        assert_eq!(budget.used(), input_bytes + 5);
        drop(retained);
        assert_eq!(budget.used(), input_bytes);
    }

    #[test]
    fn attribute_budget_is_checked_before_normalization_and_rolled_back_on_error() {
        let source = "<root first='&amp;' second='&unknown;'/>";
        let input_bytes = source.len() as u64;
        let options = ImportOptions::default()
            .with_limits(ImportLimits::default().with_max_total_bytes(input_bytes + 13));
        let context = context(source, &options);
        let budget = context.budget();
        let mut scratch = Vec::new();
        let mut xml = XmlReader::new(source, XmlOptions::default());

        let error = xml.read_event(&mut scratch, &context).unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "XML normalized attribute bytes",
                maximum,
                actual,
            } if *maximum == input_bytes + 13 && *actual == input_bytes + 14
        ));
        assert_eq!(budget.used(), input_bytes);
    }

    #[test]
    fn empty_elements_count_towards_depth_in_both_event_modes() {
        let source = "<root><empty/></root>";
        let options = ImportOptions::default();
        let context = context(source, &options);
        let mut scratch = Vec::new();
        for expand_empty_elements in [false, true] {
            let mut xml = XmlReader::new(
                source,
                XmlOptions {
                    max_depth: 1,
                    expand_empty_elements,
                    ..XmlOptions::default()
                },
            );
            assert!(matches!(
                xml.read_event(&mut scratch, &context).unwrap(),
                Event::Start(_)
            ));
            let error = xml.read_event(&mut scratch, &context).unwrap_err();
            assert!(matches!(
                error.kind(),
                ImportErrorKind::LimitExceeded {
                    resource: "XML depth",
                    maximum: 1,
                    actual: 2,
                }
            ));
        }
    }

    #[test]
    fn namespace_declarations_count_towards_the_tag_attribute_limit() {
        let source = "<root xmlns:x='urn:example' a='1' b='2'/>";
        let options = ImportOptions::default();
        let context = context(source, &options);
        let mut scratch = Vec::new();
        let mut xml = XmlReader::new(
            source,
            XmlOptions {
                max_attributes: Some(2),
                ..XmlOptions::default()
            },
        );
        let error = xml.read_event(&mut scratch, &context).unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "XML attributes",
                maximum: 2,
                actual: 3,
            }
        ));
    }

    #[test]
    fn xml_1_0_rejects_empty_prefixed_namespace_declarations() {
        let source = "<root xmlns:p='urn:outer'><child xmlns:p=''/></root>";
        let options = ImportOptions::default();
        let context = context(source, &options);
        let mut scratch = Vec::new();
        let mut xml = XmlReader::new(source, XmlOptions::default());

        xml.read_event(&mut scratch, &context).unwrap();
        let error = xml.read_event(&mut scratch, &context).unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::InvalidData { .. }));
    }

    #[test]
    fn namespace_lookup_uses_builtin_and_scoped_prefixes() {
        let source = "<root xmlns='urn:default' xmlns:p='urn:outer'>\
            <p:child xmlns='' xmlns:p='urn:inner' xml:lang='en'/><p:sibling/></root>";
        let options = ImportOptions::default();
        let context = context(source, &options);
        let mut scratch = Vec::new();
        let mut xml = XmlReader::new(source, XmlOptions::default());

        assert_eq!(
            xml.prefix_namespace("xml"),
            Some("http://www.w3.org/XML/1998/namespace")
        );
        assert_eq!(xml.prefix_namespace("p"), None);
        xml.read_event(&mut scratch, &context).unwrap();
        assert_eq!(xml.prefix_namespace("p"), Some("urn:outer"));
        assert_eq!(xml.prefix_namespace(""), None);
        assert_eq!(xml.prefix_namespace("p:other"), None);
        xml.read_event(&mut scratch, &context).unwrap();
        assert_eq!(xml.prefix_namespace("p"), Some("urn:inner"));
        assert_eq!(xml.element_namespace("unprefixed"), None);
        xml.read_event(&mut scratch, &context).unwrap();
        assert_eq!(xml.prefix_namespace("p"), Some("urn:outer"));
        assert_eq!(xml.element_namespace("unprefixed"), Some("urn:default"));
    }

    #[test]
    fn attribute_scratch_growth_uses_the_byte_budget_without_a_count_limit() {
        let source = "<root a='1'><reuse a='2'/><grow a='3' b='4'/></root>";
        let slot_bytes = size_of::<Attribute<'_>>() as u64;
        let limit = source.len() as u64 + slot_bytes;
        let options = ImportOptions::default()
            .with_limits(ImportLimits::default().with_max_total_bytes(limit));
        let context = context(source, &options);
        let mut scratch = Vec::new();
        let mut xml = XmlReader::new(
            source,
            XmlOptions {
                max_attributes: None,
                ..XmlOptions::default()
            },
        );

        xml.read_event(&mut scratch, &context).unwrap();
        xml.read_event(&mut scratch, &context).unwrap();
        let error = xml.read_event(&mut scratch, &context).unwrap_err();
        assert!(matches!(
            error.kind(),
            ImportErrorKind::LimitExceeded {
                resource: "XML attribute slots",
                maximum,
                actual,
            } if *maximum == limit && *actual == limit + slot_bytes
        ));
        assert_eq!(context.budget().used(), limit);
        assert!(scratch.is_empty());
    }

    #[test]
    fn observes_cancellation_after_the_stream_has_started() {
        let source = "<root><empty/></root>";
        let options = ImportOptions::default();
        let context = context(source, &options);
        let mut scratch = Vec::new();
        let mut xml = XmlReader::new(source, XmlOptions::default());
        xml.read_event(&mut scratch, &context).unwrap();
        options.cancellation().cancel();
        let error = xml.read_event(&mut scratch, &context).unwrap_err();
        assert!(matches!(error.kind(), ImportErrorKind::Cancelled));
        assert_eq!(xml.position(), "<root>".len());
    }
}
