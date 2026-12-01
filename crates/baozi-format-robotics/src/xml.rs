use std::sync::Arc;

use baozi_import::util::xml::{Event, StartTag, XmlOptions, XmlReader};
use baozi_import::{AssetPath, ImportContext, ImportError};

use crate::{copy_text, invalid, push};

pub(crate) struct Element {
    pub(crate) name: String,
    pub(crate) attributes: Vec<(String, String)>,
    pub(crate) children: Vec<Element>,
    pub(crate) source: Arc<AssetPath>,
}

impl Element {
    pub(crate) fn attr(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub(crate) fn child(&self, name: &str) -> Option<&Self> {
        self.children.iter().find(|child| child.name == name)
    }

    #[cfg(feature = "mjcf")]
    pub(crate) fn named<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Self> {
        self.children.iter().filter(move |child| child.name == name)
    }

    fn start(
        tag: StartTag<'_, '_>,
        source: &Arc<AssetPath>,
        ctx: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let mut attributes = Vec::new();
        for attr in tag
            .attributes()
            .iter()
            .filter(|attr| !attr.name.contains(':') && attr.name != "xmlns")
        {
            let key = copy_text(attr.name, ctx)?;
            let value = copy_text(attr.value(), ctx)?;
            push(&mut attributes, (key, value), ctx)?;
        }
        Ok(Self {
            name: copy_text(tag.name(), ctx)?,
            attributes,
            children: Vec::new(),
            source: Arc::clone(source),
        })
    }
}

pub(crate) fn read(
    bytes: &[u8],
    source: &AssetPath,
    ctx: &ImportContext<'_>,
) -> Result<Element, ImportError> {
    let source_bytes =
        ctx.reserve_bytes("robotics XML origin", source.as_str().len() as u64 + 64)?;
    let origin = Arc::new(source.clone());
    source_bytes.commit();
    let text = std::str::from_utf8(bytes).map_err(|_| invalid("XML must use UTF-8"))?;
    // The tree owns its descendants, so keep its drop and expansion depth bounded as well.
    let options = XmlOptions::default()
        .with_max_depth(ctx.limits().max_depth.min(256))
        .with_expand_empty_elements(true);
    let mut reader = XmlReader::new(text, options);
    let mut attributes = Vec::new();
    let mut open = Vec::new();
    let mut root = None;
    loop {
        let event = reader
            .read_event(&mut attributes, ctx)
            .map_err(|error| error.with_asset_path(source.clone()))?;
        match event {
            Event::Start(tag) => {
                if open.is_empty() && root.is_some() {
                    return Err(invalid("XML has more than one root element"));
                }
                let element = Element::start(tag, &origin, ctx)?;
                push(&mut open, element, ctx)?;
            }
            Event::End(_) => {
                let element = open
                    .pop()
                    .ok_or_else(|| invalid("unexpected XML closing tag"))?;
                if let Some(parent) = open.last_mut() {
                    push(&mut parent.children, element, ctx)?;
                } else {
                    root = Some(element);
                }
            }
            Event::Text(text) | Event::CData(text)
                if open.is_empty() && !text.trim().is_empty() =>
            {
                return Err(invalid("text outside the XML root element"));
            }
            Event::Reference(_) if open.is_empty() => {
                return Err(invalid("reference outside the XML root element"));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !open.is_empty() {
        return Err(invalid("unterminated XML root element"));
    }
    root.ok_or_else(|| invalid("XML root element is missing"))
}

pub(crate) fn has_root(header: &[u8], name: &str) -> bool {
    let mut rest = header.strip_prefix(b"\xef\xbb\xbf").unwrap_or(header);
    loop {
        rest = rest.trim_ascii_start();
        if let Some((body, end)) = rest
            .strip_prefix(b"<!--")
            .map(|body| (body, b"-->".as_slice()))
            .or_else(|| {
                rest.strip_prefix(b"<?")
                    .map(|body| (body, b"?>".as_slice()))
            })
        {
            let Some(index) = body.windows(end.len()).position(|window| window == end) else {
                return false;
            };
            rest = &body[index + end.len()..];
        } else {
            return rest
                .strip_prefix(b"<")
                .and_then(|tag| tag.strip_prefix(name.as_bytes()))
                .and_then(|tail| tail.first())
                .is_some_and(|byte| byte.is_ascii_whitespace() || matches!(byte, b'/' | b'>'));
        }
    }
}
