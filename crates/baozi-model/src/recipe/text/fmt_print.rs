//! Grammar-safe layout of lossless token ranges. Token-gap comments never move.

use crate::budget::{ModelBudget, ModelLedger};
use crate::csg::CsgControl;

use super::cst::{CstDocument, CstKind, CstToken, Trivia};
use super::fmt_doc::{Group, Layout, Output, document_eol, rewrite};
use super::lexer::Kind;
use super::{TextError, TextParseBudget, push};

/// Formats BZI source without lowering it or evaluating parameters, expressions or assertions.
///
/// Authored token text and comment order are retained. Legacy `$(...)` regions
/// are emitted verbatim, including their original line endings.
/// Layout changes leave the static expansion sites used to name private nodes intact.
pub fn format_source_bzi(
    source: &str,
    budget: &ModelBudget,
    limits: &TextParseBudget,
) -> Result<String, TextError> {
    format_source_bzi_with_control(source, budget, limits, CsgControl::default())
}

/// Formats BZI source with cooperative cancellation during parsing, layout and printing.
pub fn format_source_bzi_with_control(
    source: &str,
    budget: &ModelBudget,
    limits: &TextParseBudget,
    control: CsgControl<'_>,
) -> Result<String, TextError> {
    rewrite(
        source,
        &mut ModelLedger::new(budget),
        limits,
        control,
        |document, output| {
            let eol = document_eol(source, document, output.control, true)?;
            let eol = if eol == "\r\n" { eol } else { "\n" };
            Printer::default()
                .document(source, document, output)?
                .print(output, eol)
        },
    )
}

#[derive(Clone, Copy)]
struct Atom<'source> {
    kind: Kind,
    text: &'source str,
    unary: bool,
}

struct Delimiter {
    group: Group,
    kind: Kind,
}

#[derive(Default)]
struct Gap {
    lines: u8,
    comment: bool,
}

#[derive(Default)]
struct Printer<'source> {
    layout: Layout<'source>,
    delimiters: Vec<Delimiter>,
    statement: Option<Group>,
    previous: Option<Atom<'source>>,
    paragraph: Gap,
    has_text: bool,
    parameter: bool,
}

impl<'source> Printer<'source> {
    fn document(
        mut self,
        source: &'source str,
        document: &CstDocument,
        output: &mut Output<'_>,
    ) -> Result<Layout<'source>, TextError> {
        let mut statements = document.statement_tokens.iter().peekable();
        let mut frozen = document.frozen.iter().peekable();
        let mut roles = document
            .layout_roles(source, output.ledger, output.control)?
            .into_iter()
            .peekable();
        let tokens = &document.lossless;
        let mut index = 0;
        while let Some(&token) = tokens.get(index) {
            output.step()?;
            let start_statement = statements.peek().is_some_and(|range| range.start == index);
            if start_statement {
                statements.next();
            }
            match token.kind {
                CstKind::Trivia(Trivia::Bom) => self.layout.bom(output)?,
                CstKind::Trivia(Trivia::Whitespace) => {}
                CstKind::Trivia(Trivia::Newline) => {
                    self.paragraph.lines = (self.paragraph.lines + 1).min(2);
                }
                CstKind::Trivia(Trivia::HashComment | Trivia::SlashComment) => {
                    self.comment(raw(source, token), output)?;
                }
                CstKind::Syntax(kind) => {
                    let role = roles.next_if(|role| role.tokens.start == index);
                    let (last, multiline, text) =
                        if let Some(span) = frozen.next_if(|span| span.tokens.start == index) {
                            (
                                span.tokens.end - 1,
                                span.contains_newline,
                                &source[span.span.start..span.span.end],
                            )
                        } else {
                            let last = role.as_ref().map_or(index, |role| role.tokens.end - 1);
                            (
                                last,
                                false,
                                &source[token.span.start..tokens[last].span.end],
                            )
                        };
                    let current = Atom {
                        kind,
                        text,
                        unary: role.is_some_and(|role| role.unary),
                    };
                    self.syntax(current, multiline, start_statement, output)?;
                    index = last;
                }
            }
            index += 1;
        }
        if let Some(group) = self.statement.take() {
            self.layout.end(group);
        }
        self.layout.line("", 0, 1, output)?;
        Ok(self.layout)
    }

    fn comment(&mut self, text: &'source str, output: &mut Output<'_>) -> Result<(), TextError> {
        if self.has_text && self.paragraph.lines == 0 {
            self.layout.suffix(text, output)?;
        } else {
            if self.has_text {
                let indent = continuation_indent(self.previous, self.delimiters.len());
                self.layout.line("", indent, self.paragraph.lines, output)?;
            }
            self.layout.text(text, false, output)?;
        }
        self.paragraph = Gap {
            lines: 0,
            comment: true,
        };
        self.has_text = true;
        Ok(())
    }

    fn syntax(
        &mut self,
        current: Atom<'source>,
        multiline: bool,
        start_statement: bool,
        output: &mut Output<'_>,
    ) -> Result<(), TextError> {
        let Atom { kind, text, .. } = current;
        let close = is_close(kind);
        let depth = self.delimiters.len();
        let indent = if close {
            depth.saturating_sub(1)
        } else {
            continuation_indent(self.previous, depth)
        };
        if start_statement {
            if let Some(group) = self.statement.take() {
                self.layout.end(group);
            }
            self.layout
                .line("", 0, self.paragraph.lines.max(1), output)?;
            self.parameter = kind == Kind::Ident && text == "param";
        } else if self.has_text {
            self.gap(current, indent, output)?;
        }
        if self.statement.is_none() {
            self.statement = Some(self.layout.group(output.ledger)?);
        }
        if is_open(kind) {
            let group = self.layout.group(output.ledger)?;
            push(
                &mut self.delimiters,
                Delimiter { group, kind },
                output.ledger,
            )?;
        }
        self.layout.text(text, multiline, output)?;
        if close && let Some(delimiter) = self.delimiters.pop() {
            debug_assert!(same_delimiter(delimiter.kind, kind));
            self.layout.end(delimiter.group);
        }
        self.paragraph = Gap::default();
        self.has_text = true;
        self.previous = Some(current);
        Ok(())
    }

    fn gap(
        &mut self,
        right: Atom<'_>,
        indent: usize,
        output: &mut Output<'_>,
    ) -> Result<(), TextError> {
        let Gap { lines, comment } = self.paragraph;
        if comment || lines == 2 {
            return self.layout.line("", indent, lines.max(1), output);
        }
        let Some(left) = self.previous else {
            return Ok(());
        };
        let empty = same_delimiter(left.kind, right.kind);
        let flat = spacing(
            left,
            right,
            self.parameter && self.delimiters.is_empty(),
            empty,
        );
        let soft = !empty
            && (is_open(left.kind)
                || is_close(right.kind)
                || (matches!(left.kind, Kind::Comma | Kind::Semicolon) || break_after(left))
                    && !is_separator(right.kind));
        if lines > 0 && !soft && !empty {
            self.layout.line("", indent, lines, output)?;
        } else if soft {
            self.layout.line(flat, indent, 0, output)?;
        } else if !flat.is_empty() {
            self.layout.text(flat, false, output)?;
        }
        Ok(())
    }
}

fn is_open(kind: Kind) -> bool {
    matches!(kind, Kind::OpenBrace | Kind::OpenBracket | Kind::OpenParen)
}

fn is_close(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::CloseBrace | Kind::CloseBracket | Kind::CloseParen
    )
}

fn same_delimiter(open: Kind, close: Kind) -> bool {
    matches!(
        (open, close),
        (Kind::OpenBrace, Kind::CloseBrace)
            | (Kind::OpenBracket, Kind::CloseBracket)
            | (Kind::OpenParen, Kind::CloseParen)
    )
}

fn is_separator(kind: Kind) -> bool {
    matches!(kind, Kind::Colon | Kind::Comma | Kind::Semicolon)
}

fn break_after(atom: Atom<'_>) -> bool {
    !atom.unary
        && matches!(
            atom.kind,
            Kind::Pipe
                | Kind::OrOr
                | Kind::AndAnd
                | Kind::EqualEqual
                | Kind::NotEqual
                | Kind::Less
                | Kind::LessEqual
                | Kind::Greater
                | Kind::GreaterEqual
                | Kind::Plus
                | Kind::Minus
                | Kind::Star
                | Kind::Slash
        )
}

fn continuation_indent(left: Option<Atom<'_>>, depth: usize) -> usize {
    if depth == 0 && left.is_some_and(break_after) {
        1
    } else {
        depth
    }
}

fn operand(atom: Atom<'_>) -> bool {
    matches!(atom.kind, Kind::Number | Kind::String | Kind::Mark)
        || is_close(atom.kind)
        || atom.kind == Kind::Ident && !matches!(atom.text, "if" | "assert" | "in")
}

fn spacing(left: Atom<'_>, right: Atom<'_>, parameter: bool, empty: bool) -> &'static str {
    use Kind::*;
    match (left.kind, right.kind) {
        _ if empty => "",
        (_, Colon | Comma | Semicolon | CloseParen | CloseBracket)
        | (OpenParen | OpenBracket | Mark | Bang | Range, _) => "",
        (_, Range) if !left.text.ends_with('.') => "",
        (Minus, _) if left.unary => "",
        (Ident, OpenParen) if !matches!(left.text, "if" | "assert" | "in") => "",
        (_, OpenBracket)
            if !parameter && operand(left) && !matches!(left.text, "roots" | "assert" | "in") =>
        {
            ""
        }
        _ => " ",
    }
}

fn raw(source: &str, token: CstToken) -> &str {
    &source[token.span.start..token.span.end]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipe::text::parser::parse_document;

    fn anchored_tokens(source: &str) -> Vec<(CstKind, &str)> {
        let doc = parse_document(
            source,
            &mut ModelLedger::new(&ModelBudget::default()),
            &TextParseBudget::default(),
            CsgControl::default(),
            false,
        )
        .unwrap();
        doc.lossless
            .into_iter()
            .filter(|token| {
                !matches!(
                    token.kind,
                    CstKind::Trivia(Trivia::Whitespace | Trivia::Newline)
                )
            })
            .map(|token| (token.kind, raw(source, token)))
            .collect()
    }

    #[test]
    fn formatting_preserves_order_and_text_of_tokens_and_their_anchored_comments() {
        let sources = [
            "\u{feff}\n# before header\r\nbzi // before version\n1\r\n\
             for i in 0..2 { part{i}.copy = box(1. # before comma\n, 2, 3) } // eof",
            "bzi 1\nlet positive=1. - -2\nif true{assert positive > 0}else{#empty\n}\
             \na=if true { 1 # close\n} else { 2 }\nelse=box(1,2,3)",
            "bzi 1\nif true { thing }\nelse{thing}\nif true{thing}next=box(1,2,3)",
            "bzi 1\nparam n: int = 1\n[0..2]\nfn first(a: [int; 2])->int{a[0]}",
            "bzi 1\np = box($ # before open\n(1 + # comment with )\n2), 2, 3)",
        ];
        for source in sources {
            let output =
                format_source_bzi(source, &ModelBudget::default(), &TextParseBudget::default())
                    .unwrap();
            assert_eq!(
                anchored_tokens(source),
                anchored_tokens(&output),
                "{output}"
            );
            assert_eq!(
                format_source_bzi(
                    &output,
                    &ModelBudget::default(),
                    &TextParseBudget::default()
                )
                .unwrap(),
                output
            );
        }
    }
}
