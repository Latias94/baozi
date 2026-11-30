use baozi_import::{
    Diagnostic, ImportContext, ImportError, ImportErrorKind, ImportMode, SourceLocation,
};

pub(super) const TEXT_CHUNK: usize = 4096;

#[derive(Clone, Copy)]
pub(super) struct Mark {
    pub(super) start: usize,
    pub(super) len: usize,
    line: Option<usize>,
}

impl Mark {
    pub(super) fn binary(start: usize, len: usize) -> Self {
        Self {
            start,
            len,
            line: None,
        }
    }

    fn location(self, ctx: &ImportContext<'_>) -> SourceLocation {
        self.location_at(ctx, 0, self.len)
    }

    pub(super) fn location_at(
        self,
        ctx: &ImportContext<'_>,
        offset: usize,
        len: usize,
    ) -> SourceLocation {
        let start = self.start + offset;
        SourceLocation {
            path: Some(ctx.source_path().clone()),
            byte_span: Some(start..start + len),
            line: self.line,
            column: self.line.map(|_| offset + 1),
        }
    }

    pub(super) fn error(self, ctx: &ImportContext<'_>, message: impl Into<String>) -> ImportError {
        ImportError::invalid_at(message, self.location(ctx))
    }

    pub(super) fn attach(self, ctx: &ImportContext<'_>, error: ImportError) -> ImportError {
        match error.kind() {
            ImportErrorKind::InvalidData {
                message,
                location: None,
            } => self.error(ctx, message.clone()),
            _ => error,
        }
    }

    pub(super) fn unsupported(
        self,
        ctx: &mut ImportContext<'_>,
        code: &'static str,
        message: impl Into<String>,
    ) -> Result<(), ImportError> {
        self.unsupported_with_opt_in(ctx, code, message, false)
    }

    pub(super) fn unsupported_with_opt_in(
        self,
        ctx: &mut ImportContext<'_>,
        code: &'static str,
        message: impl Into<String>,
        allow_in_strict: bool,
    ) -> Result<(), ImportError> {
        recover(ctx, code, message, self.location(ctx), allow_in_strict)
    }
}

fn recover(
    ctx: &mut ImportContext<'_>,
    code: &'static str,
    message: impl Into<String>,
    location: SourceLocation,
    allow_in_strict: bool,
) -> Result<(), ImportError> {
    if ctx.mode() == ImportMode::Strict && !allow_in_strict {
        return Err(ImportError::invalid_at(message, location));
    }
    ctx.warn(Diagnostic::warning(code, message).at(location));
    Ok(())
}

pub(super) struct Text<'a> {
    pub(super) remaining: &'a [u8],
    pub(super) offset: usize,
    line: usize,
    warned_bare_cr: bool,
}

impl<'a> Text<'a> {
    pub(super) fn new(remaining: &'a [u8]) -> Self {
        Self {
            remaining,
            offset: 0,
            line: 1,
            warned_bare_cr: false,
        }
    }

    pub(super) fn mark(&self, len: usize) -> Mark {
        Mark {
            start: self.offset,
            len,
            line: Some(self.line),
        }
    }

    pub(super) fn next(
        &mut self,
        ctx: &mut ImportContext<'_>,
        allow_utf8: bool,
    ) -> Result<(&'a str, Mark), ImportError> {
        if self.remaining.is_empty() {
            return Err(self.mark(0).error(ctx, "unexpected end of PLY text"));
        }
        let mut end = 0;
        let mut terminator = 0;
        for chunk in self.remaining.chunks(TEXT_CHUNK) {
            ctx.check_cancelled()?;
            if let Some(index) = chunk.iter().position(|&byte| {
                !(matches!(byte, b'\t' | b' '..=b'~') || allow_utf8 && !byte.is_ascii())
            }) {
                end += index;
                terminator = match &self.remaining[end..] {
                    [b'\n', ..] => 1,
                    [b'\r', b'\n', ..] => 2,
                    [b'\r', ..] => {
                        if !self.warned_bare_cr {
                            recover(
                                ctx,
                                "ply.bare_cr",
                                "bare CR line ending in PLY text",
                                self.mark(0).location_at(ctx, end, 1),
                                false,
                            )?;
                            self.warned_bare_cr = true;
                        }
                        1
                    }
                    _ => {
                        return Err(ImportError::invalid_at(
                            "invalid PLY text byte",
                            self.mark(0).location_at(ctx, end, 1),
                        ));
                    }
                };
                break;
            }
            end += chunk.len();
        }
        let mark = self.mark(end);
        let line = std::str::from_utf8(&self.remaining[..end]).map_err(|error| {
            let offset = error.valid_up_to();
            let len = error.error_len().unwrap_or(end - offset);
            ImportError::invalid_at(
                "invalid UTF-8 in PLY text",
                mark.location_at(ctx, offset, len),
            )
        })?;
        self.remaining = &self.remaining[end + terminator..];
        self.offset += end + terminator;
        self.line += 1;
        Ok((line, mark))
    }
}

pub(super) fn token<'a>(
    text: &mut &'a str,
    ctx: &ImportContext<'_>,
) -> Result<Option<&'a str>, ImportError> {
    while !text.is_empty() && matches!(text.as_bytes()[0], b' ' | b'\t') {
        let scan = text.len().min(TEXT_CHUNK);
        let trimmed = text.as_bytes()[..scan].trim_ascii_start();
        *text = &text[scan - trimmed.len()..];
        if !trimmed.is_empty() {
            break;
        }
        ctx.check_cancelled()?;
    }
    if text.is_empty() {
        return Ok(None);
    }
    let prefix = &text.as_bytes()[..text.len().min(TEXT_CHUNK + 1)];
    let end = prefix
        .iter()
        .position(|&byte| matches!(byte, b' ' | b'\t'))
        .unwrap_or(prefix.len());
    if end > TEXT_CHUNK {
        return Err(ImportError::invalid_data("oversized PLY token"));
    }
    let (word, remaining) = text.split_at(end);
    *text = remaining;
    Ok(Some(word))
}

pub(super) fn copy_text(ctx: &ImportContext<'_>, text: &str) -> Result<String, ImportError> {
    let mut copy = String::new();
    copy.try_reserve(text.len())
        .map_err(|_| ImportErrorKind::Allocation {
            resource: "PLY text",
            additional: text.len(),
        })?;
    let mut start = 0;
    while start < text.len() {
        ctx.check_cancelled()?;
        let mut end = (start + TEXT_CHUNK).min(text.len());
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        copy.push_str(&text[start..end]);
        start = end;
    }
    Ok(copy)
}
