//! Grammar-safe layout of lossless token ranges. Token-gap comments never move.

use crate::budget::{ModelBudget, ModelLedger};
use crate::csg::CsgControl;

use super::cst::{CstDocument, CstKind, CstToken, LayoutRoleKind, Trivia};
use super::fmt_doc::{Break, Group, Layout, Output, document_eol, rewrite};
use super::lexer::Kind;
use super::parser::{Conditional, Form, Item, Statement, Value};
use super::{TextError, TextParseBudget, TextSpan, push};

const INDENT: usize = 4;
const PIPE_INDENT: usize = 2;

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
    quantity_angle: bool,
    leading_pipe: bool,
}

struct Delimiter {
    group: Group,
    kind: Kind,
    indent: usize,
    condition_end: usize,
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
    stage_head_indent: Option<usize>,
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
        let mut conditions = Conditions::collect(document, output)?
            .into_iter()
            .peekable();
        let mut root_condition_end = 0;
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
                    let start = token.span.start;
                    let condition_end = self
                        .delimiters
                        .last_mut()
                        .map_or(&mut root_condition_end, |delimiter| {
                            &mut delimiter.condition_end
                        });
                    if let Some(span) = conditions.next_if(|span| span.start == start) {
                        *condition_end = (*condition_end).max(span.end);
                    }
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
                    let role = role.map(|role| role.kind);
                    let current = Atom {
                        kind,
                        text,
                        unary: role == Some(LayoutRoleKind::UnarySign)
                            || kind == Kind::Minus
                                && self.previous.is_some_and(|atom| atom.kind == Kind::Caret),
                        quantity_angle: role == Some(LayoutRoleKind::QuantityAngle),
                        leading_pipe: kind == Kind::Pipe && start >= *condition_end,
                    };
                    index = last;
                    if current.leading_pipe {
                        // Move an unanchored continuation newline to the leading pipe.
                        if let Some((skipped, lines)) = pipe_newlines(&tokens[index + 1..], output)?
                        {
                            self.paragraph.lines = self.paragraph.lines.max(lines);
                            index += skipped;
                        }
                    }
                    self.syntax(current, multiline, start_statement, output)?;
                }
            }
            index += 1;
        }
        if let Some(group) = self.statement.take() {
            self.layout.end(group);
        }
        self.layout.line("", 0, Break::Hard(1), output)?;
        Ok(self.layout)
    }

    fn comment(&mut self, text: &'source str, output: &mut Output<'_>) -> Result<(), TextError> {
        if self.has_text && self.paragraph.lines == 0 {
            self.layout.suffix(text, output)?;
        } else {
            if self.has_text {
                self.layout.line(
                    "",
                    self.continuation_indent(),
                    Break::Hard(self.paragraph.lines),
                    output,
                )?;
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
        let close = is_close(kind) || (current.quantity_angle && kind == Kind::Greater);
        let base = self.body_indent();
        let stage_indent = self.after_pipe().then_some(
            base + if self.paragraph.lines > 0 || self.paragraph.comment {
                2 * PIPE_INDENT
            } else {
                PIPE_INDENT
            },
        );
        let indent = if close {
            self.delimiters
                .last()
                .map_or(0, |delimiter| delimiter.indent)
        } else if current.leading_pipe {
            base + PIPE_INDENT
        } else {
            self.continuation_indent()
        };
        if start_statement {
            if let Some(group) = self.statement.take() {
                self.layout.end(group);
            }
            self.layout
                .line("", 0, Break::Hard(self.paragraph.lines.max(1)), output)?;
            self.parameter = kind == Kind::Ident && text == "param";
        } else if self.has_text {
            self.gap(current, indent, output)?;
        }
        if self.statement.is_none() {
            self.statement = Some(self.layout.group(output.ledger)?);
        }
        if is_open(kind) || (current.quantity_angle && kind == Kind::Less) {
            let indent = stage_indent.or(self.stage_head_indent).unwrap_or(base);
            let group = self.layout.group(output.ledger)?;
            push(
                &mut self.delimiters,
                Delimiter {
                    group,
                    kind,
                    indent,
                    condition_end: 0,
                },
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
        // The delimiter of `| op(...)` or `| op { ... }` inherits the stage indent.
        self.stage_head_indent = stage_indent.filter(|_| kind == Kind::Ident);
        Ok(())
    }

    fn gap(
        &mut self,
        right: Atom<'_>,
        indent: usize,
        output: &mut Output<'_>,
    ) -> Result<(), TextError> {
        let Gap { lines, comment } = self.paragraph;
        if !comment
            && (right.quantity_angle
                || self
                    .previous
                    .is_some_and(|left| left.quantity_angle && left.kind == Kind::Less))
        {
            return Ok(());
        }
        if comment || lines == 2 || (lines > 0 && right.leading_pipe) {
            return self
                .layout
                .line("", indent, Break::Hard(lines.max(1)), output);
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
                || right.leading_pipe
                || (matches!(left.kind, Kind::Comma | Kind::Semicolon) || break_after(left))
                    && !is_separator(right.kind));
        if lines > 0 && !soft && !empty {
            self.layout.line("", indent, Break::Hard(lines), output)?;
        } else if soft {
            let kind = match left.kind {
                Kind::Plus | Kind::Minus | Kind::Star | Kind::Slash | Kind::Percent
                    if !left.unary =>
                {
                    Break::Fill
                }
                _ => Break::Soft,
            };
            self.layout.line(flat, indent, kind, output)?;
        } else if !flat.is_empty() {
            self.layout.text(flat, false, output)?;
        }
        Ok(())
    }

    fn body_indent(&self) -> usize {
        self.delimiters
            .last()
            .map_or(0, |delimiter| delimiter.indent + INDENT)
    }

    fn after_pipe(&self) -> bool {
        self.previous.is_some_and(|left| left.leading_pipe)
    }

    fn continuation_indent(&self) -> usize {
        let base = self.body_indent();
        if self.after_pipe() {
            base + 2 * PIPE_INDENT
        } else if base == 0 && self.previous.is_some_and(break_after) {
            INDENT
        } else {
            self.stage_head_indent.unwrap_or(base)
        }
    }
}

// The parser's lookahead for `if` stops at a newline before an unparenthesized pipe.
// Record condition spans in source order so their delimiters can keep those pipes trailing.
struct Conditions<'output, 'ledger> {
    spans: Vec<TextSpan>,
    output: &'output mut Output<'ledger>,
}

impl<'output, 'ledger> Conditions<'output, 'ledger> {
    fn collect(
        document: &CstDocument,
        output: &'output mut Output<'ledger>,
    ) -> Result<Vec<TextSpan>, TextError> {
        let mut conditions = Self {
            spans: Vec::new(),
            output,
        };
        conditions.items(&document.statements, Self::statement)?;
        Ok(conditions.spans)
    }

    fn items<T>(
        &mut self,
        items: &[Item<T>],
        entry: fn(&mut Self, &T) -> Result<(), TextError>,
    ) -> Result<(), TextError> {
        for item in items {
            self.output.step()?;
            match item {
                Item::Entry(item) => entry(self, item)?,
                Item::If(branch) => self.conditional(branch, entry)?,
                Item::For(repeat) => {
                    for value in repeat.input.expressions() {
                        self.value(value)?;
                    }
                    self.items(&repeat.body, entry)?;
                }
                Item::Let { value, .. } => self.value(value)?,
                Item::Assert { condition, message } => {
                    self.assertion(condition, message.as_ref())?
                }
            }
        }
        Ok(())
    }

    fn conditional<T>(
        &mut self,
        branch: &Conditional<T>,
        entry: fn(&mut Self, &T) -> Result<(), TextError>,
    ) -> Result<(), TextError> {
        if matches!(branch.condition.kind, Form::Pipe(_)) {
            push(&mut self.spans, branch.condition.span, self.output.ledger)?;
        }
        self.value(&branch.condition)?;
        self.items(&branch.yes, entry)?;
        self.items(&branch.no, entry)
    }

    fn statement(&mut self, statement: &Statement) -> Result<(), TextError> {
        match statement {
            Statement::Use { .. } => Ok(()),
            Statement::Define { stages, .. } => self.values(stages),
            Statement::Callable(callable) => self.items(&callable.body, Self::statement),
            Statement::Assert { condition, message } => self.assertion(condition, message.as_ref()),
            Statement::Name(value)
            | Statement::Named { value, .. }
            | Statement::Override { value, .. }
            | Statement::Append { value, .. }
            | Statement::Roots(value)
            | Statement::Params(value)
            | Statement::UpAxis(value)
            | Statement::ChordTolerance(value)
            | Statement::Let { value, .. }
            | Statement::Expression(value) => self.value(value),
        }
    }

    fn assertion(&mut self, condition: &Value, message: Option<&Value>) -> Result<(), TextError> {
        self.value(condition)?;
        message.map_or(Ok(()), |message| self.value(message))
    }

    fn value(&mut self, value: &Value) -> Result<(), TextError> {
        self.output.step()?;
        match &value.kind {
            Form::Record(fields) | Form::Tagged(_, fields) => {
                fields.iter().try_for_each(|field| self.value(&field.value))
            }
            Form::Call(_, values) | Form::Pipe(values) => self.values(values),
            Form::Array(items) => self.items(items, Self::value),
            Form::Unary(_, child) | Form::NamedArg(_, child) | Form::Access(child, _) => {
                self.value(child)
            }
            Form::Binary(_, left, right) | Form::Index(left, right) => {
                self.value(left)?;
                self.value(right)
            }
            Form::If(branch) => self.conditional(branch, Self::value),
            Form::Scalar(_)
            | Form::Number { .. }
            | Form::Param(_)
            | Form::Expr(_)
            | Form::ParamType(_) => Ok(()),
        }
    }

    fn values(&mut self, values: &[Value]) -> Result<(), TextError> {
        values.iter().try_for_each(|value| self.value(value))
    }
}

fn pipe_newlines(
    tokens: &[CstToken],
    output: &mut Output<'_>,
) -> Result<Option<(usize, u8)>, TextError> {
    let mut lines = 0;
    for (index, token) in tokens.iter().enumerate() {
        output.step()?;
        match token.kind {
            CstKind::Trivia(Trivia::Whitespace) => {}
            CstKind::Trivia(Trivia::Newline) => lines = (lines + 1).min(2),
            CstKind::Syntax(_) if lines > 0 => return Ok(Some((index, lines))),
            _ => break,
        }
    }
    Ok(None)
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
            | (Kind::Less, Kind::Greater)
    )
}

fn is_separator(kind: Kind) -> bool {
    matches!(kind, Kind::Colon | Kind::Comma | Kind::Semicolon)
}

fn break_after(atom: Atom<'_>) -> bool {
    !atom.unary
        && !atom.quantity_angle
        && matches!(
            atom.kind,
            Kind::Pipe
                | Kind::OrOr
                | Kind::Amp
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
                | Kind::Percent
        )
        && !atom.leading_pipe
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
        | (OpenParen | OpenBracket | Mark | Bang | Range | RangeInclusive | Caret, _)
        | (_, Caret) => "",
        (Dot, _) | (CloseParen | CloseBracket | CloseBrace, Dot) => "",
        (_, Range | RangeInclusive) if !left.text.ends_with('.') => "",
        (Plus | Minus, _) if left.unary => "",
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

    fn formatted(source: &str) -> String {
        let budget = ModelBudget::default();
        let limits = TextParseBudget::default();
        let output = format_source_bzi(source, &budget, &limits).unwrap();
        assert_eq!(
            anchored_tokens(source),
            anchored_tokens(&output),
            "{output}"
        );
        assert_eq!(
            format_source_bzi(&output, &budget, &limits).unwrap(),
            output
        );
        output
    }

    #[test]
    fn multiline_pipes_indent_stages_and_their_arguments() {
        let source = "bzi 1\ntop=box(1,2,3)\n|\ntranslate(0,1,2)|paint(all,metal)\n\
            for i in 0..2 {\n\
            nested{i}=box(1,2,3)|translate(horizontal_displacement_for_this_stage,\
            vertical_displacement_for_this_stage,depth_displacement_for_this_stage)|paint(all,metal)\n\
            sibling{i}=box(1,2,3)\n}";
        assert_eq!(
            formatted(source),
            "bzi 1
top = box(1, 2, 3)
  | translate(0, 1, 2)
  | paint(all, metal)
for i in 0..2 {
    nested{i} = box(1, 2, 3)
      | translate(
          horizontal_displacement_for_this_stage,
          vertical_displacement_for_this_stage,
          depth_displacement_for_this_stage
      )
      | paint(all, metal)
    sibling{i} = box(1, 2, 3)
}
"
        );
    }

    #[test]
    fn pipes_in_if_headers_break_after_the_operator_outside_parentheses() {
        let operand = "condition_operand_".repeat(5);
        let source = format!(
            "bzi 1\nlet result=if {operand}|predicate(1,2,3){{1}}else{{2}}\n\
             if ({operand}|predicate(1,2,3)){{ p=box(1,2,3) }}"
        );
        let output = formatted(&source);
        assert!(
            output.contains(&format!("let result = if {operand} |\n    predicate(")),
            "{output}"
        );
        assert!(output.contains("\n      | predicate("), "{output}");
    }

    #[test]
    fn arithmetic_wraps_only_when_its_line_needs_the_break() {
        let left = "left_".repeat(10);
        let right = "right_".repeat(10);
        let source = format!("bzi 1\np=box(a+b,w/2,{left}+{right})");
        assert_eq!(
            formatted(&source),
            format!("bzi 1\np = box(\n    a + b,\n    w / 2,\n    {left} +\n    {right}\n)\n")
        );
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
            formatted(source);
        }
    }
}
