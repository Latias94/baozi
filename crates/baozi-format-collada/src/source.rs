//! Shared typed COLLADA source arrays and accessor rows.

use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{fragment, invalid, xml::Element};

enum Data<'a> {
    Floats(Vec<f64>),
    Names { values: Vec<&'a str>, idref: bool },
}

struct Param<'a> {
    name: &'a str,
    first: usize,
    lane: usize,
    width: usize,
}

pub(crate) struct Source<'a> {
    data: Data<'a>,
    params: Vec<Param<'a>>,
    count: usize,
    width: usize,
}

impl<'a> Source<'a> {
    /// Number of logical records declared by the accessor.
    pub(crate) fn count(&self) -> usize {
        self.count
    }

    pub(crate) fn width(&self) -> usize {
        self.width
    }

    pub(crate) fn is_idref(&self) -> bool {
        matches!(&self.data, Data::Names { idref: true, .. })
    }

    pub(crate) fn is_float(&self) -> bool {
        matches!(&self.data, Data::Floats(_))
    }

    /// First scalar lane of a named parameter within a decoded row.
    pub(crate) fn lane(&self, name: &str) -> Option<usize> {
        self.params
            .binary_search_by(|param| param.name.cmp(name))
            .ok()
            .map(|index| self.params[index].lane)
    }

    pub(crate) fn float_row(&self, index: usize) -> Result<&[f64], ImportError> {
        match &self.data {
            Data::Floats(values) => self.row(values, index),
            Data::Names { .. } => Err(invalid("expected a COLLADA float_array source")),
        }
    }

    pub(crate) fn name_row(&self, index: usize) -> Result<&[&'a str], ImportError> {
        match &self.data {
            Data::Names { values, .. } => self.row(values, index),
            Data::Floats(_) => Err(invalid("expected a COLLADA name or reference array source")),
        }
    }

    fn row<'s, T>(&self, values: &'s [T], index: usize) -> Result<&'s [T], ImportError> {
        if index >= self.count {
            return Err(invalid(format!(
                "COLLADA source row {index} is outside its accessor count {}",
                self.count
            )));
        }
        let first = index * self.width;
        Ok(&values[first..first + self.width])
    }
}

/// Resolves an accessor against an array inside its source.
pub(crate) fn read<'a>(
    source: Element<'a>,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<Source<'a>, ImportError> {
    read_with(source, budget, ctx, |_| None)
}

/// Also accepts an array resolved through the caller's document or local ID index.
pub(crate) fn read_with<'a>(
    source: Element<'a>,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
    resolve: impl FnOnce(&str) -> Option<Element<'a>>,
) -> Result<Source<'a>, ImportError> {
    ctx.check_cancelled()?;
    if source.name() != "source" {
        return Err(invalid("COLLADA input does not reference a source element"));
    }
    let technique = unique_child(source, "technique_common")?
        .ok_or_else(|| invalid("source is missing technique_common"))?;
    let accessor = unique_child(technique, "accessor")?
        .ok_or_else(|| invalid("source is missing its accessor"))?;
    let array_id = fragment(
        accessor
            .attr("source")
            .ok_or_else(|| invalid("COLLADA accessor is missing its source attribute"))?,
    )?;
    let array = source
        .children()
        .find(|child| child.attr("id") == Some(array_id))
        .or_else(|| resolve(array_id))
        .ok_or_else(|| invalid(format!("COLLADA accessor array #{array_id} does not exist")))?;
    let floats = match array.name() {
        "float_array" => true,
        "Name_array" | "IDREF_array" | "SIDREF_array" => false,
        _ => return Err(invalid("unsupported COLLADA source array type")),
    };
    let array_count = number(array, "count", None)?;
    let count = number(accessor, "count", None)?;
    let offset = number(accessor, "offset", Some(0))?;
    let stride = number(accessor, "stride", Some(1))?;
    if stride == 0 {
        return Err(invalid("COLLADA accessor stride must be positive"));
    }

    let text = array.text();
    let actual = token_count(text, ctx)?;
    if actual != array_count {
        return Err(invalid(format!(
            "COLLADA {} declares {array_count} values but contains {actual}",
            array.name()
        )));
    }

    let mut params = budget.array(
        accessor.children_named("param").count(),
        "COLLADA accessor parameters",
    )?;
    let mut span = 0usize;
    let mut width = 0;
    for (index, param) in accessor.children_named("param").enumerate() {
        checkpoint(index, ctx)?;
        let size = param_width(param.attr("type"), floats)?;
        let first = span;
        span = span
            .checked_add(size)
            .filter(|&end| end <= stride)
            .ok_or_else(|| invalid("COLLADA accessor parameters exceed its stride"))?;
        if let Some(name) = param.attr("name").filter(|name| !name.is_empty()) {
            params.push(Param {
                name,
                first,
                lane: width,
                width: size,
            });
            width += size;
        }
    }
    // Without param declarations the accessor exposes the full positional record.
    if span == 0 {
        span = stride;
        width = stride;
    }
    let end = match count.checked_sub(1) {
        Some(last) => last
            .checked_mul(stride)
            .and_then(|last| offset.checked_add(last))
            .and_then(|last| last.checked_add(span)),
        None => Some(offset),
    };
    if end.is_none_or(|end| end > array_count) {
        return Err(invalid("COLLADA accessor range exceeds its source array"));
    }

    let tokens = text.split_ascii_whitespace();
    let mut result = Source {
        data: if floats {
            let mut values = budget.array(array_count, "COLLADA float_array")?;
            for (index, token) in tokens.enumerate() {
                checkpoint(index, ctx)?;
                let value = token
                    .parse::<f64>()
                    .ok()
                    .filter(|value| value.is_finite())
                    .ok_or_else(|| invalid("invalid or non-finite float in COLLADA float_array"))?;
                values.push(value);
            }
            Data::Floats(values)
        } else {
            let mut values = budget.array(array_count, "COLLADA name array")?;
            for (index, token) in tokens.enumerate() {
                checkpoint(index, ctx)?;
                values.push(token);
            }
            Data::Names {
                values,
                idref: array.name() == "IDREF_array",
            }
        },
        params,
        count,
        width,
    };
    match &mut result.data {
        Data::Floats(values) => compact(values, count, width, offset, stride, &result.params, ctx)?,
        Data::Names { values, .. } => {
            compact(values, count, width, offset, stride, &result.params, ctx)?;
        }
    }
    result.params.sort_unstable_by_key(|param| param.name);
    if result
        .params
        .windows(2)
        .any(|pair| pair[0].name == pair[1].name)
    {
        return Err(invalid("accessor has duplicate named parameters"));
    }
    Ok(result)
}

pub(crate) fn unique_child<'a>(
    element: Element<'a>,
    name: &'static str,
) -> Result<Option<Element<'a>>, ImportError> {
    let mut children = element.children_named(name);
    let first = children.next();
    if children.next().is_some() {
        return Err(invalid(format_args!(
            "{} has more than one {name} element",
            element.name()
        )));
    }
    Ok(first)
}

pub(crate) fn token_count(text: &str, ctx: &ImportContext<'_>) -> Result<usize, ImportError> {
    let mut count = 0;
    let mut in_token = false;
    for chunk in text.as_bytes().chunks(16 * 1024) {
        ctx.check_cancelled()?;
        for byte in chunk {
            let token = !byte.is_ascii_whitespace();
            count += usize::from(token && !in_token);
            in_token = token;
        }
    }
    Ok(count)
}

/// Parse a nonnegative XML integer attribute with an optional schema default.
pub(crate) fn number(
    element: Element<'_>,
    attr: &str,
    default: Option<usize>,
) -> Result<usize, ImportError> {
    match element.attr(attr) {
        Some(value) => value
            .trim()
            .parse()
            .map_err(|_| invalid(format!("invalid COLLADA {} {attr}", element.name()))),
        None => {
            default.ok_or_else(|| invalid(format!("COLLADA {} is missing {attr}", element.name())))
        }
    }
}

fn param_width(kind: Option<&str>, floats: bool) -> Result<usize, ImportError> {
    if !floats && matches!(kind, Some("Name" | "name" | "IDREF" | "SIDREF")) {
        return Ok(1);
    }
    if floats && let Some(shape) = kind.and_then(|kind| kind.strip_prefix("float")) {
        match shape.as_bytes() {
            [] => return Ok(1),
            [n @ b'1'..=b'4'] => return Ok(usize::from(n - b'0')),
            [n @ b'1'..=b'4', b'x', m @ b'1'..=b'4'] => {
                return Ok(usize::from(n - b'0') * usize::from(m - b'0'));
            }
            _ => {}
        }
    }
    Err(invalid(
        "COLLADA accessor parameter type does not match a supported source array",
    ))
}

fn compact<T: Copy>(
    values: &mut Vec<T>,
    count: usize,
    width: usize,
    offset: usize,
    stride: usize,
    params: &[Param<'_>],
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    if width > 0 && (offset != 0 || width != stride) {
        for row in 0..count {
            checkpoint(row, ctx)?;
            let first = offset + row * stride;
            let dst = row * width;
            if params.is_empty() {
                values.copy_within(first..first + width, dst);
            } else {
                // Destinations are at or before the source lanes, including within each row.
                for (column, param) in params.iter().enumerate() {
                    if column & 4095 == 4095 {
                        ctx.check_cancelled()?;
                    }
                    let src = first + param.first;
                    values.copy_within(src..src + param.width, dst + param.lane);
                }
            }
        }
    }
    values.truncate(count * width);
    Ok(())
}

fn checkpoint(index: usize, ctx: &ImportContext<'_>) -> Result<(), ImportError> {
    if index & 4095 == 0 {
        ctx.check_cancelled()?;
    }
    Ok(())
}
