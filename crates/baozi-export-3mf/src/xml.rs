use std::{borrow::Cow, io::Write};

use quick_xml::{
    Writer,
    escape::escape,
    events::{BytesDecl, BytesEnd, BytesStart, BytesText, Event, attributes::Attribute},
};

use baozi_export::{ExportContext, ExportError};

pub(super) struct Xml<W>(Writer<W>);

impl<W: Write> Xml<W> {
    pub(super) fn new(writer: W) -> Result<Self, ExportError> {
        let mut writer = Writer::new(writer);
        writer.write_event(Event::Decl(BytesDecl::new("1.0", Some("UTF-8"), None)))?;
        Ok(Self(writer))
    }

    pub(super) fn start(&mut self, name: &str, attrs: &[(&str, &str)]) -> Result<(), ExportError> {
        self.0.write_event(Event::Start(element(name, attrs)))?;
        Ok(())
    }

    pub(super) fn empty(&mut self, name: &str, attrs: &[(&str, &str)]) -> Result<(), ExportError> {
        self.0.write_event(Event::Empty(element(name, attrs)))?;
        Ok(())
    }

    pub(super) fn end(&mut self, name: &str) -> Result<(), ExportError> {
        self.0.write_event(Event::End(BytesEnd::new(name)))?;
        Ok(())
    }

    pub(super) fn text(&mut self, text: &str) -> Result<(), ExportError> {
        let escaped = escape(text);
        let escaped = if escaped.contains('\r') {
            Cow::Owned(escaped.replace('\r', "&#xD;"))
        } else {
            escaped
        };
        self.0
            .write_event(Event::Text(BytesText::from_escaped(escaped)))?;
        Ok(())
    }
}

fn element<'a>(name: &'a str, attrs: &[(&str, &str)]) -> BytesStart<'a> {
    let mut start = BytesStart::new(name);
    for &(name, value) in attrs {
        start.push_attribute((name, value));
    }
    start
}

pub(super) fn is_text(value: &str) -> bool {
    value.chars().all(|ch| matches!(ch,
        '\t' | '\n' | '\r' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}'
    ))
}

pub(super) fn checked_attribute<'a>(
    value: Option<&'a str>,
    context: &mut ExportContext<'_>,
    code: &'static str,
    entity: impl std::fmt::Display,
) -> Result<Option<&'a str>, ExportError> {
    if let Some(value) = value
        && (!is_text(value)
            || value.len() > 64 * 1024
            || Attribute::from(("", value)).value.len() > 64 * 1024)
    {
        context.warn_loss(
            code,
            format!("{entity} cannot be written as a 3MF XML attribute"),
        )?;
        return Ok(None);
    }
    Ok(value)
}
