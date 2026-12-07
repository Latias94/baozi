//! A linear Wadler–Lindig document and its budgeted renderer.

use crate::budget::{ModelLedger, overflow};
use crate::csg::CsgControl;

use super::cst::{CstDocument, CstKind, Trivia};
use super::{TextError, TextParseBudget, charge_source, check_limit, growth, parser, push};

const WIDTH: usize = 100;

#[derive(Clone, Copy)]
pub(super) enum Break {
    Hard(u8),
    Soft,
    /// Keep a space in a broken group if the next run of text fits.
    Fill,
}

#[derive(Clone, Copy)]
enum Doc<'source> {
    Text(&'source str, usize),
    Verbatim(&'source str, usize),
    LineSuffix(&'source str, usize),
    Line {
        flat: &'static str,
        indent: usize,
        kind: Break,
    },
    Group {
        end: usize,
        width: Option<usize>,
    },
}

pub(super) struct Group {
    index: usize,
    width: usize,
    hard: usize,
}

#[derive(Default)]
pub(super) struct Layout<'source> {
    docs: Vec<Doc<'source>>,
    width: usize,
    hard: usize,
}

impl<'source> Layout<'source> {
    pub(super) fn group(&mut self, ledger: &mut ModelLedger) -> Result<Group, TextError> {
        let group = Group {
            index: self.docs.len(),
            width: self.width,
            hard: self.hard,
        };
        push(
            &mut self.docs,
            Doc::Group {
                end: 0,
                width: None,
            },
            ledger,
        )?;
        Ok(group)
    }

    pub(super) fn end(&mut self, group: Group) {
        self.docs[group.index] = Doc::Group {
            end: self.docs.len(),
            width: (self.hard == group.hard).then_some(self.width - group.width),
        };
    }

    pub(super) fn text(
        &mut self,
        text: &'source str,
        multiline: bool,
        output: &mut Output<'_>,
    ) -> Result<(), TextError> {
        let width = columns(text, output.control)?;
        let doc = if multiline {
            self.hard += 1;
            Doc::Verbatim(text, width)
        } else {
            self.width += width;
            Doc::Text(text, width)
        };
        push(&mut self.docs, doc, output.ledger)?;
        Ok(())
    }

    pub(super) fn bom(&mut self, output: &mut Output<'_>) -> Result<(), TextError> {
        push(&mut self.docs, Doc::Text("\u{feff}", 0), output.ledger)?;
        Ok(())
    }

    pub(super) fn suffix(
        &mut self,
        text: &'source str,
        output: &mut Output<'_>,
    ) -> Result<(), TextError> {
        let width = 1 + columns(text, output.control)?;
        self.width += width;
        push(&mut self.docs, Doc::LineSuffix(text, width), output.ledger)?;
        Ok(())
    }

    pub(super) fn line(
        &mut self,
        flat: &'static str,
        indent: usize,
        kind: Break,
        output: &mut Output<'_>,
    ) -> Result<(), TextError> {
        self.width += flat.len();
        self.hard += usize::from(matches!(kind, Break::Hard(_)));
        push(
            &mut self.docs,
            Doc::Line { flat, indent, kind },
            output.ledger,
        )?;
        Ok(())
    }

    pub(super) fn print(self, output: &mut Output<'_>, eol: &str) -> Result<(), TextError> {
        let mut flat_end = 0;
        let mut column = 0;
        let mut pending_indent = 0;
        let mut suffix = None;
        for (index, &doc) in self.docs.iter().enumerate() {
            output.step()?;
            if !matches!(
                doc,
                Doc::Line { .. } | Doc::Group { .. } | Doc::LineSuffix(..)
            ) {
                flush_suffix(&mut suffix, output)?;
            }
            match doc {
                Doc::Group { end, width } => {
                    if index >= flat_end
                        && let Some(width) = width
                        && let Some(remaining) = WIDTH.checked_sub(column + width)
                        && self.tail_fits(end, remaining, output)?
                    {
                        flat_end = end;
                    }
                }
                Doc::Text(text, width) => {
                    output.indent(&mut pending_indent)?;
                    output.append(text)?;
                    column += width;
                }
                Doc::Verbatim(text, tail_width) => {
                    output.indent(&mut pending_indent)?;
                    output.append(text)?;
                    column = tail_width;
                }
                Doc::LineSuffix(text, _) => {
                    flush_suffix(&mut suffix, output)?;
                    suffix = Some(text);
                }
                Doc::Line { flat, indent, kind } => {
                    let hard = match kind {
                        Break::Hard(lines) => lines,
                        _ => u8::from(suffix.is_some()),
                    };
                    let mut fits = index < flat_end;
                    if hard == 0
                        && !fits
                        && matches!(kind, Break::Fill)
                        && let Some(remaining) = WIDTH.checked_sub(column + flat.len())
                    {
                        fits = self.tail_fits(index + 1, remaining, output)?;
                    }
                    if hard == 0 && fits {
                        output.append(flat)?;
                        column += flat.len();
                    } else {
                        flush_suffix(&mut suffix, output)?;
                        for _ in 0..hard.max(1) {
                            output.append(eol)?;
                        }
                        pending_indent = indent;
                        column = indent;
                    }
                }
            }
        }
        flush_suffix(&mut suffix, output)
    }

    fn tail_fits(
        &self,
        end: usize,
        mut remaining: usize,
        output: &mut Output<'_>,
    ) -> Result<bool, TextError> {
        for doc in &self.docs[end..] {
            output.step()?;
            let width = match *doc {
                Doc::Text(_, width) | Doc::LineSuffix(_, width) => width,
                Doc::Group { .. } => continue,
                Doc::Line { .. } | Doc::Verbatim(..) => break,
            };
            let Some(rest) = remaining.checked_sub(width) else {
                return Ok(false);
            };
            remaining = rest;
        }
        Ok(true)
    }
}

fn flush_suffix(suffix: &mut Option<&str>, output: &mut Output<'_>) -> Result<(), TextError> {
    if let Some(text) = suffix.take() {
        output.append(" ")?;
        output.append(text)?;
    }
    Ok(())
}

fn columns(text: &str, control: CsgControl<'_>) -> Result<usize, TextError> {
    let mut count = 0;
    for bytes in text.as_bytes().chunks(4096) {
        control.check()?;
        for &byte in bytes {
            if matches!(byte, b'\n' | b'\r') {
                count = 0;
            } else if byte & 0xc0 != 0x80 {
                count += 1;
            }
        }
    }
    Ok(count)
}

pub(super) struct Output<'ledger> {
    text: String,
    pub(super) ledger: &'ledger mut ModelLedger,
    pub(super) control: CsgControl<'ledger>,
    limit: usize,
}

impl Output<'_> {
    pub(super) fn append(&mut self, text: &str) -> Result<(), TextError> {
        self.control.check()?;
        let len = self
            .text
            .len()
            .checked_add(text.len())
            .ok_or_else(overflow)?;
        check_limit(len, self.limit, "BZI output bytes")?;
        let old = self.text.capacity();
        if len > old {
            let capacity = growth(self.text.len(), old, text.len())?.min(self.limit);
            self.ledger.charge_memory(capacity)?;
            self.text
                .try_reserve_exact(capacity - self.text.len())
                .map_err(|_| overflow())?;
            self.ledger.release_memory(old);
        }
        self.text.push_str(text);
        Ok(())
    }

    fn indent(&mut self, indent: &mut usize) -> Result<(), TextError> {
        const SPACES: &str = "                ";
        let mut remaining = std::mem::take(indent);
        while remaining > 0 {
            let count = remaining.min(SPACES.len());
            self.append(&SPACES[..count])?;
            remaining -= count;
        }
        Ok(())
    }

    pub(super) fn step(&mut self) -> Result<(), TextError> {
        self.control.check()?;
        self.ledger.charge_work(1)?;
        Ok(())
    }

    pub(super) fn quote(&mut self, text: &str) -> Result<(), TextError> {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        self.append("\"")?;
        let mut offset = 0;
        for (count, (index, ch)) in text.char_indices().enumerate() {
            if count.is_multiple_of(256) {
                self.control.check()?;
            }
            let escape = match ch {
                '"' => "\\\"",
                '\\' => "\\\\",
                '\n' => "\\n",
                '\r' => "\\r",
                '\t' => "\\t",
                '\u{8}' => "\\b",
                '\u{c}' => "\\f",
                '{' => "{{",
                '}' => "}}",
                '\0'..='\u{1f}' => {
                    self.append(&text[offset..index])?;
                    let code = ch as usize;
                    let bytes = [b'\\', b'u', b'0', b'0', HEX[code >> 4], HEX[code & 15]];
                    self.append(std::str::from_utf8(&bytes).expect("ASCII escape"))?;
                    offset = index + 1;
                    continue;
                }
                _ => continue,
            };
            self.append(&text[offset..index])?;
            self.append(escape)?;
            offset = index + 1;
        }
        self.append(&text[offset..])?;
        self.append("\"")
    }
}

pub(super) fn rewrite(
    source: &str,
    ledger: &mut ModelLedger,
    limits: &TextParseBudget,
    control: CsgControl<'_>,
    run: impl FnOnce(&CstDocument, &mut Output<'_>) -> Result<(), TextError>,
) -> Result<String, TextError> {
    charge_source(source, ledger, limits, control, false)?;
    let limit = limits
        .max_formatted_bytes
        .min(limits.max_source_bytes)
        .min(ledger.budget().max_recipe_bytes);
    let before = ledger.usage().memory_bytes;
    let result = (|| {
        let document = parser::parse_document(source, ledger, limits, control, false)?;
        let mut output = Output {
            text: String::new(),
            ledger,
            control,
            limit,
        };
        run(&document, &mut output).map_err(|mut error| {
            if error.position.is_none() {
                error.position = error
                    .span
                    .and_then(|span| document.position(source, span.start));
            }
            error
        })?;
        Ok(output.text)
    })();
    let retained = result.as_ref().map_or(0, String::capacity);
    ledger.release_memory(ledger.usage().memory_bytes - before - retained);
    result
}

pub(super) fn document_eol<'source>(
    source: &'source str,
    document: &CstDocument,
    control: CsgControl<'_>,
    skip_frozen: bool,
) -> Result<&'source str, TextError> {
    let mut frozen = document.frozen.iter().peekable();
    for (index, token) in document.lossless.iter().enumerate() {
        control.check()?;
        if skip_frozen {
            if frozen.peek().is_some_and(|span| index == span.tokens.end) {
                frozen.next();
            }
            if frozen
                .peek()
                .is_some_and(|span| span.tokens.contains(&index))
            {
                continue;
            }
        }
        if token.kind == CstKind::Trivia(Trivia::Newline) {
            return Ok(&source[token.span.start..token.span.end]);
        }
    }
    Ok("\n")
}
