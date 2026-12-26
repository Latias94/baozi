use std::borrow::Cow;

use baozi_import::{
    AssetPath, ImportContext, ImportError, ImportErrorKind, ImportLimits, SourceLocation,
    util::xml::{
        Attribute, Event, StartTag, XmlOptions, XmlReader, try_normalize_xml10_line_endings,
    },
};

use crate::{invalid, reserve};

pub(crate) const CORE: &str = "http://schemas.microsoft.com/3dmanufacturing/core/2015/02";
pub(crate) const MATERIAL: &str = "http://schemas.microsoft.com/3dmanufacturing/material/2015/02";
pub(crate) const PRODUCTION: &str =
    "http://schemas.microsoft.com/3dmanufacturing/production/2015/06";

const MAX_METADATA_BYTES: usize = 1024 * 1024;

pub(crate) struct Xml<'data, 'import> {
    reader: XmlReader<'data>,
    context: &'data mut ImportContext<'import>,
}

impl<'data, 'import> Xml<'data, 'import> {
    pub(crate) fn parse<T>(
        bytes: &'data [u8],
        path: &AssetPath,
        context: &'data mut ImportContext<'import>,
        root: (&str, &str),
        parse_root: impl FnOnce(&mut Self, StartTag<'data, '_>) -> Result<T, ImportError>,
    ) -> Result<T, ImportError> {
        let source = std::str::from_utf8(bytes)
            .map_err(|_| ImportError::invalid_at("3MF XML must be UTF-8", location(path, 0)))?;
        let reader = XmlReader::new(
            source,
            XmlOptions::default()
                .with_max_depth(context.limits().max_depth.max(8))
                .with_expand_empty_elements(true),
        );
        let mut xml = Self { reader, context };
        xml.document(root, parse_root).map_err(|error| {
            if let ImportErrorKind::InvalidData {
                message,
                location: None,
            } = error.kind()
            {
                ImportError::invalid_at(message, location(path, xml.reader.position()))
            } else {
                error
            }
        })
    }

    pub(crate) fn limits(&self) -> &ImportLimits {
        self.context.limits()
    }

    pub(crate) fn charge_embedded_bytes(&mut self, length: usize) -> Result<(), ImportError> {
        self.context.charge_embedded_bytes(length as u64)
    }

    fn document<T>(
        &mut self,
        (namespace, name): (&str, &str),
        parse_root: impl FnOnce(&mut Self, StartTag<'data, '_>) -> Result<T, ImportError>,
    ) -> Result<T, ImportError> {
        let mut attributes = Vec::new();
        let start = loop {
            match self.read(&mut attributes)? {
                Event::Declaration | Event::Comment(_) | Event::ProcessingInstruction(_) => {}
                Event::Text(text) if text.trim().is_empty() => {}
                Event::Start(start) if self.is(&start, namespace, name) => break start,
                _ => return Err(invalid(format!("expected a {name} root element"))),
            }
        };
        let result = parse_root(self, start)?;
        loop {
            match self.read(&mut attributes)? {
                Event::Eof => return Ok(result),
                Event::Text(text) if text.trim().is_empty() => {}
                Event::Comment(_) | Event::ProcessingInstruction(_) => {}
                _ => return Err(invalid("unexpected content after the XML root element")),
            }
        }
    }

    fn read<'scratch>(
        &mut self,
        attributes: &'scratch mut Vec<Attribute<'data>>,
    ) -> Result<Event<'data, 'scratch>, ImportError> {
        self.reader
            .read_event(attributes, self.context)
            .map_err(|error| match error.kind() {
                ImportErrorKind::InvalidData { message, .. } => invalid(message),
                _ => error,
            })
    }

    pub(crate) fn is(&self, start: &StartTag<'_, '_>, namespace: &str, name: &str) -> bool {
        start.local_name() == name && self.namespace(start) == Some(namespace)
    }

    pub(crate) fn namespace(&self, start: &StartTag<'_, '_>) -> Option<&str> {
        self.reader.element_namespace(start.name())
    }

    pub(crate) fn extension(&self, prefix: &str) -> Option<&str> {
        self.reader.prefix_namespace(prefix)
    }

    pub(crate) fn children(
        &mut self,
        mut visit: impl FnMut(&mut Self, StartTag<'data, '_>) -> Result<(), ImportError>,
    ) -> Result<(), ImportError> {
        let mut attributes = Vec::new();
        loop {
            match self.read(&mut attributes)? {
                Event::Start(start) => visit(self, start)?,
                Event::End(_) => return Ok(()),
                Event::Text(text) if text.trim().is_empty() => {}
                Event::Comment(_) | Event::ProcessingInstruction(_) => {}
                _ => return Err(invalid("unexpected XML content inside an element")),
            }
        }
    }

    pub(crate) fn skip(&mut self) -> Result<(), ImportError> {
        let outer = self.reader.depth();
        let mut attributes = Vec::new();
        loop {
            match self.read(&mut attributes)? {
                Event::End(_) if self.reader.depth() < outer => return Ok(()),
                Event::Declaration | Event::Eof => {
                    return Err(invalid("unexpected end of XML element"));
                }
                _ => {}
            }
        }
    }

    pub(crate) fn metadata_text(&mut self, used: &mut usize) -> Result<String, ImportError> {
        let mut result = String::new();
        let mut attributes = Vec::new();
        loop {
            let mut character = [0; 4];
            let _scratch;
            let content = match self.read(&mut attributes)? {
                Event::End(_) => return Ok(result),
                Event::Text(text) | Event::CData(text) => {
                    check_encoded_text_bytes(text.len())?;
                    _scratch = if text.contains('\r') {
                        Some(
                            self.context
                                .reserve_bytes("3MF metadata normalization", text.len() as u64)?,
                        )
                    } else {
                        None
                    };
                    try_normalize_xml10_line_endings(text)?
                }
                Event::Reference(reference) => Cow::Borrowed(reference.encode_utf8(&mut character)),
                Event::Comment(_) | Event::ProcessingInstruction(_) => continue,
                _ => return Err(invalid("expected XML text content")),
            };
            charge_metadata_bytes(used, content.len())?;
            self.charge_embedded_bytes(content.len())?;
            result
                .try_reserve(content.len())
                .map_err(|_| reserve("metadata text", content.len()))?;
            result.push_str(&content);
        }
    }

    pub(crate) fn production_path<'element>(
        &self,
        start: &'element StartTag<'_, '_>,
    ) -> Result<Option<Cow<'element, str>>, ImportError> {
        let mut path = None;
        for attr in start.attributes() {
            if attr
                .name
                .split_once(':')
                .is_some_and(|(_, name)| name == "path")
                && self.reader.attribute_namespace(attr.name) == Some(PRODUCTION)
            {
                if path.is_some() {
                    return Err(invalid("duplicate Production path attribute"));
                }
                path = Some(Cow::Borrowed(attr.value()));
            }
        }
        Ok(path)
    }
}

pub(crate) fn attrs<'element, const N: usize>(
    start: &'element StartTag<'_, '_>,
    names: [&str; N],
) -> Result<[Option<Cow<'element, str>>; N], ImportError> {
    let mut values = [const { None }; N];
    for attr in start.attributes() {
        if let Some(index) = names.iter().position(|&name| name == attr.name) {
            values[index] = Some(Cow::Borrowed(attr.value()));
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

pub(crate) fn charge_metadata_bytes(used: &mut usize, length: usize) -> Result<(), ImportError> {
    let total = used.saturating_add(length);
    ImportLimits::check_count("3MF metadata bytes", total, MAX_METADATA_BYTES)?;
    *used = total;
    Ok(())
}

fn check_encoded_text_bytes(length: usize) -> Result<(), ImportError> {
    // XML 1.0 line ending normalization can turn two bytes into one.
    ImportLimits::check_count(
        "3MF encoded metadata text bytes",
        length,
        MAX_METADATA_BYTES * 2,
    )
}

fn location(path: &AssetPath, offset: usize) -> SourceLocation {
    SourceLocation::default()
        .with_path(Some(path.clone()))
        .with_byte_span(Some(offset..offset))
}
