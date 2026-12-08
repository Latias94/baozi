use super::value::{binding_power, continues_across_newline};
use super::*;

#[derive(Clone, Copy, Default)]
pub(super) struct Look {
    pub(super) significant: usize,
    group_end: Option<usize>,
    header_end: usize,
}

impl Look {
    pub(super) fn build(
        tokens: &[Token],
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Vec<Self>, TextError> {
        ledger.charge_work(tokens.len())?;
        let mut look = Vec::new();
        super::super::reserve_vec(&mut look, tokens.len(), ledger)?;
        look.resize(tokens.len(), Self::default());
        let mut opening = None;
        for (index, token) in tokens.iter().enumerate() {
            if index.is_multiple_of(256) {
                control.check()?;
            }
            match token.kind {
                Kind::OpenBrace | Kind::OpenBracket | Kind::OpenParen => {
                    look[index].group_end = opening;
                    opening = Some(index);
                }
                Kind::CloseBrace | Kind::CloseBracket | Kind::CloseParen => {
                    if let Some(start) = opening
                        && closes(tokens[start].kind, token.kind)
                    {
                        opening = look[start].group_end;
                        look[start].group_end = Some(index);
                    }
                }
                _ => {}
            }
        }
        while let Some(index) = opening {
            control.check()?;
            opening = look[index].group_end.take();
        }
        let mut significant = tokens.len() - 1;
        for (index, token) in tokens.iter().enumerate().rev() {
            if index.is_multiple_of(256) {
                control.check()?;
            }
            if token.kind != Kind::Newline {
                significant = index;
            }
            look[index].significant = significant;
            look[index].header_end = match token.kind {
                Kind::OpenBrace
                | Kind::CloseBrace
                | Kind::CloseBracket
                | Kind::CloseParen
                | Kind::Comma
                | Kind::Semicolon
                | Kind::Equal
                | Kind::Eof => index,
                Kind::Newline => {
                    let next = tokens[significant].kind;
                    if next == Kind::OpenBrace || continues_across_newline(next) {
                        look[significant].header_end
                    } else {
                        index
                    }
                }
                Kind::OpenParen | Kind::OpenBracket => look[index]
                    .group_end
                    .map_or(index, |end| look[end + 1].header_end),
                kind if binding_power(kind).is_some() => {
                    look[look[index + 1].significant].header_end
                }
                _ => look[index + 1].header_end,
            };
        }
        Ok(look)
    }
}

fn closes(open: Kind, close: Kind) -> bool {
    matches!(
        (open, close),
        (Kind::OpenBrace, Kind::CloseBrace)
            | (Kind::OpenParen, Kind::CloseParen)
            | (Kind::OpenBracket, Kind::CloseBracket)
    )
}

impl Parser<'_, '_, '_> {
    pub(super) fn if_clause_at(&self, index: usize) -> bool {
        if !self.keyword_at(index, "if") {
            return false;
        }
        let first = self.significant(index + 1);
        let end = self.look[first].header_end;
        end > first && self.at(end).kind == Kind::OpenBrace
    }

    pub(super) fn joined_name(&self, index: usize) -> (Token, usize) {
        let mut token = self.at(index);
        let mut cursor = index + 1;
        if token.kind != Kind::Ident {
            return (token, cursor);
        }
        while let Some(after) = self.interpolation(cursor, token.span.end) {
            cursor = after;
            token.span.end = self.at(cursor - 1).span.end;
            let tail = self.at(cursor);
            if tail.kind == Kind::Ident && tail.span.start == token.span.end {
                token.span.end = tail.span.end;
                cursor += 1;
            }
            let dot = self.at(cursor);
            let tail = self.at(cursor + 1);
            if dot.kind == Kind::Dot
                && dot.span.start == token.span.end
                && tail.kind == Kind::Ident
                && tail.span.start == dot.span.end
            {
                token.span.end = tail.span.end;
                cursor += 2;
            }
        }
        (token, cursor)
    }

    fn interpolation(&self, index: usize, start: usize) -> Option<usize> {
        let open = self.at(index);
        if open.kind != Kind::OpenBrace || open.span.start != start {
            return None;
        }
        let second = self.at(index + 1);
        let doubled = second.kind == Kind::OpenBrace && second.span.start == open.span.end;
        let inner = index + 1 + usize::from(doubled);
        let name = self.at(inner);
        let close = self.at(inner + 1);
        if name.kind != Kind::Ident
            || name.span.start != self.at(inner - 1).span.end
            || !plain_ident(name.text(self.source))
            || close.kind != Kind::CloseBrace
            || close.span.start != name.span.end
        {
            return None;
        }
        if doubled {
            let outer = self.at(inner + 2);
            if outer.kind != Kind::CloseBrace || outer.span.start != close.span.end {
                return None;
            }
        }
        Some(inner + 2 + usize::from(doubled))
    }

    pub(super) fn group_end(&self, index: usize) -> Option<usize> {
        self.look.get(index).and_then(|look| look.group_end)
    }
}
