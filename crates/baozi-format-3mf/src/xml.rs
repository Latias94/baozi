use std::borrow::Cow;

use baozi_import::{
    AssetPath, ImportContext, ImportError, ImportErrorKind, ImportLimits, SourceLocation,
};
use quick_xml::{
    NsReader, XmlVersion,
    escape::resolve_xml_entity,
    events::{BytesRef, BytesStart, Event},
    name::{PrefixDeclaration, ResolveResult},
};

use crate::{invalid, reserve};

pub(crate) const CORE: &str = "http://schemas.microsoft.com/3dmanufacturing/core/2015/02";
pub(crate) const MATERIAL: &str = "http://schemas.microsoft.com/3dmanufacturing/material/2015/02";
pub(crate) const PRODUCTION: &str =
    "http://schemas.microsoft.com/3dmanufacturing/production/2015/06";

pub(crate) struct Xml<'data, 'import> {
    reader: NsReader<&'data [u8]>,
    context: &'data ImportContext<'import>,
    depth: usize,
    events: usize,
}

impl<'data, 'import> Xml<'data, 'import> {
    pub(crate) fn parse<T>(
        bytes: &'data [u8],
        path: &AssetPath,
        context: &'data ImportContext<'import>,
        root: (&str, &str),
        parse_root: impl FnOnce(&mut Self, BytesStart<'data>) -> Result<T, ImportError>,
    ) -> Result<T, ImportError> {
        let source = std::str::from_utf8(bytes)
            .map_err(|_| ImportError::invalid_at("3MF XML must be UTF-8", location(path, 0)))?;
        let mut reader = NsReader::from_str(source);
        reader.config_mut().expand_empty_elements = true;
        reader.config_mut().check_comments = true;
        let mut xml = Self {
            reader,
            context,
            depth: 0,
            events: 0,
        };
        xml.document(root, parse_root).map_err(|error| {
            if let ImportErrorKind::InvalidData {
                message,
                location: None,
            } = error.kind()
            {
                ImportError::invalid_at(
                    message,
                    location(path, xml.reader.buffer_position() as usize),
                )
            } else {
                error
            }
        })
    }

    fn document<T>(
        &mut self,
        (namespace, name): (&str, &str),
        parse_root: impl FnOnce(&mut Self, BytesStart<'data>) -> Result<T, ImportError>,
    ) -> Result<T, ImportError> {
        let start = loop {
            match self.read()? {
                Event::Decl(decl) if self.events == 1 => {
                    let encoding = decl.encoding().transpose().map_err(xml_error)?;
                    if decl.version().map_err(xml_error)? != "1.0"
                        || encoding.is_some_and(|name| !name.eq_ignore_ascii_case("UTF-8"))
                    {
                        return Err(invalid("expected UTF-8 XML 1.0"));
                    }
                }
                Event::Text(text) if text.trim().is_empty() => {}
                Event::Comment(_) | Event::PI(_) => {}
                Event::Start(start) if self.is(&start, namespace, name) => break start,
                _ => return Err(invalid(format!("expected a {name} root element"))),
            }
        };
        let result = parse_root(self, start)?;
        loop {
            match self.read()? {
                Event::Eof => return Ok(result),
                Event::Text(text) if text.trim().is_empty() => {}
                Event::Comment(_) | Event::PI(_) => {}
                _ => return Err(invalid("unexpected content after the XML root element")),
            }
        }
    }

    fn read(&mut self) -> Result<Event<'data>, ImportError> {
        if self.events.is_multiple_of(1024) {
            self.context.check_cancelled()?;
        }
        self.events += 1;
        let event = self.reader.read_event().map_err(xml_error)?;
        match &event {
            Event::Start(start) => {
                self.depth += 1;
                ImportLimits::check_count(
                    "XML depth",
                    self.depth,
                    self.context.limits().max_depth.max(8),
                )?;
                if matches!(
                    self.reader.resolver().resolve_element(start.name()).0,
                    ResolveResult::Unknown(_)
                ) {
                    return Err(invalid("undeclared XML namespace prefix"));
                }
                for attr in start.attributes() {
                    let attr = attr.map_err(xml_error)?;
                    if attr.key.into_inner().contains(':')
                        && matches!(
                            self.reader.resolver().resolve_attribute(attr.key).0,
                            ResolveResult::Unknown(_)
                        )
                    {
                        return Err(invalid("undeclared XML attribute namespace prefix"));
                    }
                    if attr.value.contains('<') {
                        return Err(invalid("unescaped '<' in XML attribute"));
                    }
                    if attr.value.contains('&') {
                        attr.normalized_value(XmlVersion::Implicit1_0)
                            .map_err(xml_error)?;
                    }
                }
            }
            Event::End(_) => {
                self.depth = self
                    .depth
                    .checked_sub(1)
                    .ok_or_else(|| invalid("unexpected XML closing element"))?
            }
            Event::DocType(_) => return Err(invalid("XML document types are not supported")),
            Event::Eof if self.depth != 0 => return Err(invalid("unclosed XML element")),
            _ => {}
        }
        Ok(event)
    }

    pub(crate) fn is(&self, start: &BytesStart<'_>, namespace: &str, name: &str) -> bool {
        start.local_name().into_inner() == name && self.in_namespace(start, namespace)
    }

    pub(crate) fn in_namespace(&self, start: &BytesStart<'_>, namespace: &str) -> bool {
        matches!(
            self.reader.resolver().resolve_element(start.name()).0,
            ResolveResult::Bound(uri) if uri.into_inner() == namespace
        )
    }

    pub(crate) fn extension(&self, prefix: &str) -> Option<&str> {
        self.reader.resolver().bindings().find_map(|(name, uri)| {
            (name == PrefixDeclaration::Named(prefix)).then(|| uri.into_inner())
        })
    }

    pub(crate) fn children(
        &mut self,
        mut visit: impl FnMut(&mut Self, BytesStart<'data>) -> Result<(), ImportError>,
    ) -> Result<(), ImportError> {
        loop {
            match self.read()? {
                Event::Start(start) => visit(self, start)?,
                Event::End(_) => return Ok(()),
                Event::Text(text) if text.trim().is_empty() => {}
                Event::Comment(_) | Event::PI(_) => {}
                _ => return Err(invalid("unexpected XML content inside an element")),
            }
        }
    }

    pub(crate) fn skip(&mut self) -> Result<(), ImportError> {
        let outer = self.depth;
        loop {
            match self.read()? {
                Event::End(_) if self.depth < outer => return Ok(()),
                Event::GeneralRef(reference) => {
                    reference_text(&reference, &mut [0; 4])?;
                }
                Event::Decl(_) | Event::Eof => {
                    return Err(invalid("unexpected end of XML element"));
                }
                _ => {}
            }
        }
    }

    pub(crate) fn text(&mut self) -> Result<String, ImportError> {
        let mut result = String::new();
        loop {
            match self.read()? {
                Event::End(_) => return Ok(result),
                Event::Text(text) => {
                    append(&mut result, &text.xml_content(XmlVersion::Implicit1_0))?
                }
                Event::CData(text) => {
                    append(&mut result, &text.xml_content(XmlVersion::Implicit1_0))?
                }
                Event::GeneralRef(reference) => {
                    append(&mut result, reference_text(&reference, &mut [0; 4])?)?;
                }
                Event::Comment(_) | Event::PI(_) => {}
                _ => return Err(invalid("expected XML text content")),
            }
        }
    }

    pub(crate) fn production_path<'element>(
        &self,
        start: &'element BytesStart<'_>,
    ) -> Result<Option<Cow<'element, str>>, ImportError> {
        let mut path = None;
        for attr in start.attributes().with_checks(false) {
            let attr = attr.map_err(xml_error)?;
            let (namespace, name) = self.reader.resolver().resolve_attribute(attr.key);
            if name.into_inner() == "path"
                && matches!(namespace, ResolveResult::Bound(uri) if uri.into_inner() == PRODUCTION)
            {
                if path.is_some() {
                    return Err(invalid("duplicate Production path attribute"));
                }
                path = Some(
                    attr.normalized_value(XmlVersion::Implicit1_0)
                        .map_err(xml_error)?,
                );
            }
        }
        Ok(path)
    }
}

pub(crate) fn attrs<'element, const N: usize>(
    start: &'element BytesStart<'_>,
    names: [&str; N],
) -> Result<[Option<Cow<'element, str>>; N], ImportError> {
    let mut values = [const { None }; N];
    for attr in start.attributes().with_checks(false) {
        let attr = attr.map_err(xml_error)?;
        if let Some(index) = names.iter().position(|&name| name == attr.key.into_inner()) {
            values[index] = Some(
                attr.normalized_value(XmlVersion::Implicit1_0)
                    .map_err(xml_error)?,
            );
        }
    }
    Ok(values)
}

pub(crate) fn required<'value>(
    value: &'value Option<Cow<'_, str>>,
    name: &str,
) -> Result<&'value str, ImportError> {
    value
        .as_deref()
        .ok_or_else(|| invalid(format!("missing {name} attribute")))
}

fn append(output: &mut String, text: &str) -> Result<(), ImportError> {
    output
        .try_reserve(text.len())
        .map_err(|_| reserve("metadata text", text.len()))?;
    output.push_str(text);
    Ok(())
}

fn reference_text<'buffer>(
    reference: &BytesRef<'_>,
    buffer: &'buffer mut [u8; 4],
) -> Result<&'buffer str, ImportError> {
    match reference.resolve_char_ref().map_err(xml_error)? {
        Some(character) => Ok(character.encode_utf8(buffer)),
        None => resolve_xml_entity(reference).ok_or_else(|| invalid("unrecognized XML entity")),
    }
}

fn xml_error(error: impl std::fmt::Display) -> ImportError {
    invalid(format!("invalid XML: {error}"))
}

fn location(path: &AssetPath, offset: usize) -> SourceLocation {
    SourceLocation {
        path: Some(path.clone()),
        byte_span: Some(offset..offset),
        ..Default::default()
    }
}
