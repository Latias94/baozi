use super::*;

#[derive(Clone, Copy)]
pub(super) enum Mode {
    Block,
    Header,
    Named,
    Delimited,
    ParamDefault,
}

impl Mode {
    pub(super) const BLOCK: Self = Self::Block;
    pub(super) const HEADER: Self = Self::Header;
    pub(super) const NAMED: Self = Self::Named;
    pub(super) const DELIMITED: Self = Self::Delimited;
    pub(super) const PARAM_DEFAULT: Self = Self::ParamDefault;
}

#[derive(Clone, Copy)]
struct Request {
    depth: usize,
    mode: Mode,
    min_power: u8,
    splice: bool,
}

impl Request {
    fn new(depth: usize, mode: Mode) -> Self {
        Self {
            depth,
            mode,
            min_power: 0,
            splice: false,
        }
    }
}

struct Parsed {
    value: Value,
    height: usize,
    comparison: bool,
    splice: bool,
    marker: Option<TextSpan>,
}

impl Parsed {
    fn new(kind: Form, span: TextSpan) -> Self {
        let marker = matches!(kind, Form::Param(_) | Form::Expr(_)).then_some(span);
        Self {
            value: Value { kind, span },
            height: 0,
            comparison: false,
            splice: false,
            marker,
        }
    }
}

enum Work {
    Start(Request),
    Continue(Request),
    Unary(Request, Token),
    Binary(Request, Parsed, Token),
    Index(Request, Parsed),
    Group(Request, Token),
    List(List),
    Member(List, Member),
}

struct List {
    request: Request,
    start: Token,
    body: ListBody,
    height: usize,
    marker: Option<TextSpan>,
    keywords: bool,
}

enum ListBody {
    Record(Option<Token>, Vec<Field>),
    Array(Vec<Item<Value>>),
    Call(Token, Vec<Value>),
}

enum Member {
    Field(Token),
    Element,
    Argument(Option<Token>),
}

impl ListBody {
    fn end(&self) -> Kind {
        match self {
            Self::Record(..) => Kind::CloseBrace,
            Self::Array(_) => Kind::CloseBracket,
            Self::Call(..) => Kind::CloseParen,
        }
    }

    fn finish(self) -> Form {
        match self {
            Self::Record(None, fields) => Form::Record(fields),
            Self::Record(Some(tag), fields) => Form::Tagged(tag, fields),
            Self::Array(items) => Form::Array(items),
            Self::Call(head, args) => Form::Call(head, args),
        }
    }
}

pub(super) fn binding_power(kind: Kind) -> Option<u8> {
    Some(match kind {
        Kind::Pipe => 1,
        Kind::OrOr => 2,
        Kind::Amp | Kind::AndAnd => 3,
        Kind::EqualEqual
        | Kind::NotEqual
        | Kind::Less
        | Kind::LessEqual
        | Kind::Greater
        | Kind::GreaterEqual => 4,
        Kind::Plus | Kind::Minus => 5,
        Kind::Star | Kind::Slash | Kind::Percent => 6,
        _ => return None,
    })
}

pub(super) fn continues_across_newline(kind: Kind) -> bool {
    matches!(kind, Kind::OrOr | Kind::AndAnd | Kind::Pipe)
}

const COMPARE: u8 = 4;
const PREFIX: u8 = 7;

impl Parser<'_, '_, '_> {
    pub(super) fn value(&mut self, depth: usize, mode: Mode) -> Result<Value, TextError> {
        self.parse_value(Request::new(depth, mode))
            .map(|parsed| parsed.value)
    }

    fn parse_value(&mut self, request: Request) -> Result<Parsed, TextError> {
        let mut work = Vec::new();
        let result = self.run_value(request, &mut work);
        let stack_bytes = product(work.capacity(), size_of::<Work>())?;
        drop(work);
        self.ledger.release_memory(stack_bytes);
        result
    }

    fn run_value(&mut self, request: Request, work: &mut Vec<Work>) -> Result<Parsed, TextError> {
        let mut output = None;
        push(work, Work::Start(request), self.ledger)?;
        while let Some(task) = work.pop() {
            self.step()?;
            match task {
                Work::Start(request) => self.start_value(request, work, &mut output)?,
                Work::Continue(request) => {
                    let left = output.take().expect("parsed operand");
                    output = self.continue_value(request, left, work)?;
                }
                Work::Unary(request, operator) => {
                    let operand = output.take().expect("parsed unary operand");
                    self.reject_marker(operand.marker)?;
                    let span = TextSpan::new(operator.span.start, operand.value.span.end);
                    let mut parsed =
                        Parsed::new(Form::Unary(operator.kind, self.boxed(operand.value)?), span);
                    parsed.height = operand.height + 1;
                    self.depth(request.depth + parsed.height)?;
                    output = Some(parsed);
                }
                Work::Binary(request, left, operator) => {
                    let right = output.take().expect("parsed binary operand");
                    output = Some(self.binary(request, left, operator, right)?);
                }
                Work::Index(request, left) => {
                    let index = output.take().expect("parsed index");
                    self.reject_marker(left.marker.or(index.marker))?;
                    let close =
                        self.expect_lines(Kind::CloseBracket, "expected `]` after index")?;
                    let span = TextSpan::new(left.value.span.start, close.span.end);
                    let height = left.height.max(index.height) + 1;
                    self.depth(request.depth + height)?;
                    let mut parsed = Parsed::new(
                        Form::Index(self.boxed(left.value)?, self.boxed(index.value)?),
                        span,
                    );
                    parsed.height = height;
                    output = Some(parsed);
                }
                Work::Group(request, open) => {
                    let parsed = output.as_mut().expect("parsed grouped value");
                    let close = self.expect_lines(Kind::CloseParen, "expected `)` after value")?;
                    parsed.value.span = TextSpan::new(open.span.start, close.span.end);
                    parsed.comparison = false;
                    self.depth(request.depth + parsed.height)?;
                }
                Work::List(list) => self.list_value(list, false, work, &mut output)?,
                Work::Member(mut list, member) => {
                    let child = output.take().expect("parsed list member");
                    self.append_member(&mut list, member, child)?;
                    self.list_value(list, true, work, &mut output)?;
                }
            }
        }
        Ok(output.expect("parsed value"))
    }

    fn start_value(
        &mut self,
        request: Request,
        work: &mut Vec<Work>,
        output: &mut Option<Parsed>,
    ) -> Result<(), TextError> {
        self.depth(request.depth)?;
        let start = self.peek();
        push(work, Work::Continue(request), self.ledger)?;
        if request.splice && self.loop_clause() {
            let repeat = self.value_repeat(request.depth)?;
            let mut items = Vec::new();
            push(&mut items, Item::For(repeat), self.ledger)?;
            let mut parsed = Parsed::new(Form::Array(items), self.span_from(start));
            parsed.splice = true;
            *output = Some(parsed);
            return Ok(());
        }
        if self.if_clause_at(self.cursor) {
            let conditional = self.conditional(request.depth, Self::splice_block)?;
            let is_value = conditional_has_value(&conditional);
            let mut parsed = Parsed::new(Form::If(self.boxed(conditional)?), self.span_from(start));
            parsed.splice = request.splice && !is_value;
            *output = Some(parsed);
            return Ok(());
        }
        let kind = match start.kind {
            Kind::OpenBrace => {
                self.next();
                return self.start_list(request, start, ListBody::Record(None, Vec::new()), work);
            }
            Kind::OpenBracket => {
                self.next();
                self.depth(request.depth + 1)?;
                return self.start_list(request, start, ListBody::Array(Vec::new()), work);
            }
            Kind::OpenParen => {
                self.next();
                self.lines();
                push(work, Work::Group(request, start), self.ledger)?;
                let request = Request::new(request.depth + 1, Mode::DELIMITED);
                return push(work, Work::Start(request), self.ledger).map_err(Into::into);
            }
            Kind::Ident => {
                return self.ident_value(request, work, output);
            }
            Kind::String => {
                self.next();
                Form::Scalar(start)
            }
            Kind::Number => {
                self.next();
                Form::Number {
                    token: start,
                    negative: false,
                }
            }
            Kind::Plus | Kind::Minus | Kind::Bang => {
                self.next();
                self.lines();
                if start.kind == Kind::Minus && self.peek().kind == Kind::Number {
                    Form::Number {
                        token: self.next(),
                        negative: true,
                    }
                } else {
                    push(work, Work::Unary(request, start), self.ledger)?;
                    return push(
                        work,
                        Work::Start(Request {
                            depth: request.depth + 1,
                            min_power: PREFIX,
                            splice: false,
                            ..request
                        }),
                        self.ledger,
                    )
                    .map_err(Into::into);
                }
            }
            Kind::Mark => {
                if !self.allow_markers {
                    return Err(
                        self.invalid(start.span, "legacy `$` is not allowed here; drop `$`")
                    );
                }
                self.next();
                self.lines();
                let open = self.peek();
                if self.take(Kind::OpenParen) {
                    self.frozen(start, open, request.depth)?
                } else {
                    Form::Param(self.name()?)
                }
            }
            kind if binding_power(kind).is_some() => {
                return Err(self.invalid(
                    start.span,
                    "expected a BZI value (wrap multiline binary expressions in parentheses or move the operator to the end of the previous line)",
                ));
            }
            _ => return Err(self.invalid(start.span, "expected a BZI value")),
        };
        *output = Some(Parsed::new(kind, self.span_from(start)));
        Ok(())
    }

    fn ident_value(
        &mut self,
        request: Request,
        work: &mut Vec<Work>,
        output: &mut Option<Parsed>,
    ) -> Result<(), TextError> {
        let head = if matches!(request.mode, Mode::Header) {
            self.next()
        } else {
            self.name()?
        };
        if !matches!(head.text(self.source), "true" | "false" | "null") {
            let across_lines = matches!(request.mode, Mode::Named | Mode::Delimited);
            let suffix = if across_lines {
                self.significant(self.cursor)
            } else {
                self.cursor
            };
            let body = match self.at(suffix).kind {
                Kind::OpenParen => Some(ListBody::Call(head, Vec::new())),
                Kind::OpenBrace if !matches!(request.mode, Mode::Header) => {
                    Some(ListBody::Record(Some(head), Vec::new()))
                }
                _ => None,
            };
            if let Some(body) = body {
                self.cursor = suffix + 1;
                return self.start_list(request, head, body, work);
            }
        }
        *output = Some(Parsed::new(Form::Scalar(head), head.span));
        Ok(())
    }

    fn continue_value(
        &mut self,
        request: Request,
        mut left: Parsed,
        work: &mut Vec<Work>,
    ) -> Result<Option<Parsed>, TextError> {
        if left.splice {
            return Ok(Some(left));
        }
        let (next, candidate) = loop {
            let next = self.significant(self.cursor);
            let candidate = self.at(next);
            if next != self.cursor
                && !matches!(request.mode, Mode::Delimited)
                && !continues_across_newline(candidate.kind)
            {
                return Ok(Some(left));
            }
            if candidate.kind != Kind::Dot {
                break (next, candidate);
            }
            self.reject_marker(left.marker)?;
            self.cursor = next + 1;
            let field = self.expect(Kind::Ident, "expected a field after `.`")?;
            let height = left.height + field.text(self.source).split('.').count();
            self.depth(request.depth + height)?;
            let span = TextSpan::new(left.value.span.start, field.span.end);
            let base = self.boxed(left.value)?;
            left = Parsed::new(Form::Access(base, field), span);
            left.height = height;
        };
        if candidate.kind == Kind::OpenBracket && !matches!(request.mode, Mode::ParamDefault) {
            self.cursor = next + 1;
            self.lines();
            push(work, Work::Continue(request), self.ledger)?;
            push(work, Work::Index(request, left), self.ledger)?;
            let index = Request::new(request.depth + 1, Mode::DELIMITED);
            push(work, Work::Start(index), self.ledger)?;
        } else if let Some(power) = binding_power(candidate.kind)
            && power >= request.min_power
        {
            if power == COMPARE && left.comparison {
                return Err(self.invalid(candidate.span, "comparison chains require parentheses"));
            }
            self.cursor = next + 1;
            self.lines();
            push(work, Work::Continue(request), self.ledger)?;
            push(work, Work::Binary(request, left, candidate), self.ledger)?;
            push(
                work,
                Work::Start(Request {
                    depth: request.depth + usize::from(candidate.kind != Kind::Pipe),
                    min_power: power + 1,
                    splice: false,
                    ..request
                }),
                self.ledger,
            )?;
        } else {
            return Ok(Some(left));
        }
        Ok(None)
    }

    fn binary(
        &mut self,
        request: Request,
        left: Parsed,
        operator: Token,
        right: Parsed,
    ) -> Result<Parsed, TextError> {
        self.reject_marker(left.marker.or(right.marker))?;
        let span = TextSpan::new(left.value.span.start, right.value.span.end);
        let (kind, height) = if operator.kind == Kind::Pipe {
            let mut height = left.height.max(right.height + 1);
            let mut stages = match left.value.kind {
                Form::Pipe(stages) => stages,
                _ => {
                    let mut stages = Vec::new();
                    height = height.max(left.height + 1);
                    push(&mut stages, left.value, self.ledger)?;
                    stages
                }
            };
            check_limit(
                stages.len() + 1,
                self.limits.max_pipe_stages,
                "definition pipe stages",
            )
            .map_err(|error| TextError::at(error, operator.span))?;
            push(&mut stages, right.value, self.ledger)?;
            (Form::Pipe(stages), height)
        } else {
            let height = left.height.max(right.height) + 1;
            let left = self.boxed(left.value)?;
            let right = self.boxed(right.value)?;
            (Form::Binary(operator.kind, left, right), height)
        };
        self.depth(request.depth + height)?;
        let mut parsed = Parsed::new(kind, span);
        parsed.height = height;
        parsed.comparison = binding_power(operator.kind) == Some(COMPARE);
        Ok(parsed)
    }

    fn reject_marker(&mut self, marker: Option<TextSpan>) -> Result<(), TextError> {
        if let Some(span) = marker {
            Err(self.invalid(
                span,
                "legacy `$` is not allowed in a compound expression; drop `$`",
            ))
        } else {
            Ok(())
        }
    }

    fn start_list(
        &mut self,
        request: Request,
        start: Token,
        body: ListBody,
        work: &mut Vec<Work>,
    ) -> Result<(), TextError> {
        push(
            work,
            Work::List(List {
                request,
                start,
                body,
                height: 0,
                marker: None,
                keywords: false,
            }),
            self.ledger,
        )?;
        Ok(())
    }

    fn list_value(
        &mut self,
        mut list: List,
        after_member: bool,
        work: &mut Vec<Work>,
        output: &mut Option<Parsed>,
    ) -> Result<(), TextError> {
        self.lines();
        let end = list.body.end();
        if after_member && self.peek().kind != end {
            self.expect(Kind::Comma, "expected `,` or the closing delimiter")?;
            self.lines();
        }
        if self.take(end) {
            let mut parsed = Parsed::new(list.body.finish(), self.span_from(list.start));
            parsed.height = list.height;
            parsed.marker = list.marker;
            *output = Some(parsed);
            return Ok(());
        }
        let mut child = Request::new(list.request.depth + 1, Mode::DELIMITED);
        let member = match &list.body {
            ListBody::Record(..) => {
                let key = self.name()?;
                self.expect_lines(Kind::Colon, "expected `:` after field name")?;
                self.lines();
                Member::Field(key)
            }
            ListBody::Array(_) => {
                child.splice = true;
                Member::Element
            }
            ListBody::Call(..) => {
                let (key, end) = self.joined_name(self.cursor);
                let separator = self.significant(end);
                let kind = self.at(separator).kind;
                let named = matches!(key.kind, Kind::Ident | Kind::String)
                    && matches!(kind, Kind::Colon | Kind::Equal);
                if named {
                    list.keywords |= kind == Kind::Equal;
                    self.cursor = separator + 1;
                    self.lines();
                } else if list.keywords {
                    return Err(self.invalid(
                        key.span,
                        "positional arguments must precede keyword arguments",
                    ));
                }
                child.splice = !named;
                Member::Argument(named.then_some(key))
            }
        };
        push(work, Work::Member(list, member), self.ledger)?;
        push(work, Work::Start(child), self.ledger)?;
        Ok(())
    }

    fn append_member(
        &mut self,
        list: &mut List,
        member: Member,
        child: Parsed,
    ) -> Result<(), TextError> {
        list.height = list.height.max(child.height + 1);
        let span = child.value.span;
        match (&mut list.body, member) {
            (ListBody::Record(_, fields), Member::Field(key)) => {
                push(
                    fields,
                    Field {
                        key: Key::Token(key),
                        value: child.value,
                    },
                    self.ledger,
                )?;
            }
            (ListBody::Array(items), Member::Element) => {
                list.marker = list.marker.or(child.marker);
                if child.splice {
                    let item = self.take_splice(child.value)?;
                    push(items, item, self.ledger)?;
                } else {
                    push(items, Item::Entry(child.value), self.ledger)?;
                }
            }
            (ListBody::Call(_, args), Member::Argument(name)) => {
                let value = if let Some(key) = name {
                    Value {
                        span: TextSpan::new(key.span.start, span.end),
                        kind: Form::NamedArg(key, self.boxed(child.value)?),
                    }
                } else if child.splice && matches!(child.value.kind, Form::If(_)) {
                    let item = self.take_splice(child.value)?;
                    let mut items = Vec::new();
                    push(&mut items, item, self.ledger)?;
                    Value {
                        kind: Form::Array(items),
                        span,
                    }
                } else {
                    child.value
                };
                push(args, value, self.ledger)?;
            }
            _ => unreachable!("list member matches its container"),
        }
        Ok(())
    }

    fn take_splice(&mut self, value: Value) -> Result<Item<Value>, TextError> {
        Ok(match value.kind {
            Form::If(conditional) => {
                self.ledger.release_memory(size_of::<Conditional<Value>>());
                Item::If(*conditional)
            }
            Form::Array(mut body) => {
                let item = body.pop().expect("single splice item");
                let bytes = product(body.capacity(), size_of::<Item<Value>>())?;
                drop(body);
                self.ledger.release_memory(bytes);
                item
            }
            _ => unreachable!("only `for` or `if` may splice"),
        })
    }

    fn value_repeat(&mut self, depth: usize) -> Result<Repeat<Value>, TextError> {
        let (variable, input) = self.loop_header(depth)?;
        let body = self.splice_items(depth + 1, true)?;
        Ok(Repeat {
            variable,
            input,
            body,
        })
    }

    fn splice_block(&mut self, depth: usize) -> Result<Vec<Item<Value>>, TextError> {
        self.splice_items(depth, false)
    }

    fn splice_items(
        &mut self,
        depth: usize,
        allow_adjacent_records: bool,
    ) -> Result<Vec<Item<Value>>, TextError> {
        self.depth(depth)?;
        let mut items = Vec::new();
        loop {
            self.lines();
            if self.take(Kind::CloseBrace) {
                return Ok(items);
            }
            self.step()?;
            let item = if self.let_clause() {
                let (name, ty, value) = self.let_binding(depth)?;
                Item::Let { name, ty, value }
            } else if self.assert_clause() {
                let (condition, message) = self.assertion(depth, true)?;
                Item::Assert { condition, message }
            } else {
                let value = self.parse_value(Request {
                    splice: true,
                    ..Request::new(depth, Mode::BLOCK)
                })?;
                if value.splice {
                    self.take_splice(value.value)?
                } else {
                    self.block_ambiguity()?;
                    Item::Entry(value.value)
                }
            };
            match self.peek().kind {
                Kind::Comma | Kind::Semicolon => {
                    self.next();
                }
                Kind::Newline | Kind::CloseBrace => {}
                _ if allow_adjacent_records
                    && self.at(self.cursor - 1).kind == Kind::CloseBrace
                    && matches!(
                        &item,
                        Item::Entry(Value {
                            kind: Form::Record(_) | Form::Tagged(..),
                            ..
                        })
                    )
                    && self.starts_placement_record() => {}
                _ => return Err(self.invalid(self.peek().span, "expected a splice item separator")),
            }
            push(&mut items, item, self.ledger)?;
        }
    }

    fn starts_placement_record(&self) -> bool {
        self.peek().kind == Kind::OpenBrace
            || (self.keyword("root") || self.keyword("place") || self.keyword("node")) && {
                let (_, end) = self.joined_name(self.cursor);
                end == self.cursor + 1 && self.at(end).kind == Kind::OpenBrace
            }
    }

    fn span_from(&self, token: Token) -> TextSpan {
        TextSpan::new(token.span.start, self.last_end())
    }
}

fn conditional_has_value(conditional: &Conditional<Value>) -> bool {
    matches!(conditional.yes.as_slice(), [Item::Entry(_)])
        && match conditional.no.as_slice() {
            [Item::Entry(_)] => true,
            [Item::If(nested)] => conditional_has_value(nested),
            _ => false,
        }
}
