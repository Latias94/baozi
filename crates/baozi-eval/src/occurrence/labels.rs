use std::borrow::Cow;
use std::cmp::Ordering;
use std::fmt::Write;

use baozi_core::{CancellationToken, Scene};

use super::{MeshPlacements, MeshSources};
use crate::{EvalError, check_cancelled, checkpoint};

pub(super) enum Path<'a> {
    Borrowed(&'a str),
    Joined(usize),
    Mesh(usize),
}

impl Path<'_> {
    fn owned_bytes(&self) -> usize {
        match *self {
            Self::Borrowed(_) => 0,
            Self::Joined(length) => length,
            Self::Mesh(id) => 5 + digits(id),
        }
    }
}

fn digits(value: usize) -> usize {
    value.checked_ilog10().map_or(1, |log| log as usize + 1)
}

#[derive(Clone, Copy, Default)]
pub(crate) struct LabelBudget {
    pub(crate) occurrences: usize,
    paths: usize,
    path_bytes: usize,
}

impl LabelBudget {
    pub(crate) fn count(&mut self, source: MeshPlacements<'_>) -> Result<(), EvalError> {
        self.occurrences = self
            .occurrences
            .checked_add(source.count())
            .ok_or(EvalError::LimitExceeded("mesh occurrence label bytes"))?;
        self.paths += 1;
        Ok(())
    }

    pub(crate) fn add(
        &mut self,
        scene: &Scene,
        source: MeshPlacements<'_>,
        cancellation: Option<&CancellationToken>,
    ) -> Result<(), EvalError> {
        self.count(source)?;
        self.path_bytes = self
            .path_bytes
            .checked_add(source.path(scene, cancellation)?.owned_bytes())
            .ok_or(EvalError::LimitExceeded("mesh occurrence label bytes"))?;
        Ok(())
    }

    pub(crate) fn bytes(self) -> Option<usize> {
        self.occurrences
            .checked_mul(size_of::<Row>())?
            .checked_add(self.paths.checked_mul(size_of::<Cow<'_, str>>())?)?
            .checked_add(self.path_bytes)
    }
}

struct Row {
    path: usize,
    source_index: usize,
    ordinal: usize,
}

impl Row {
    fn label<'a>(&self, paths: &'a [Cow<'_, str>]) -> Label<'a> {
        Label {
            path: &paths[self.path],
            ordinal: self.ordinal,
        }
    }
}

pub(crate) struct Labels<'a> {
    paths: Vec<Cow<'a, str>>,
    rows: Vec<Row>,
}

impl<'a> Labels<'a> {
    pub(crate) fn build(
        sources: MeshSources<'a>,
        budget: LabelBudget,
        mut admit_path_bytes: impl FnMut(usize) -> bool,
    ) -> Result<Self, EvalError> {
        let scene = sources.scene;
        let cancellation = sources.cancellation;
        check_cancelled(cancellation)?;
        let mut paths = Vec::new();
        let mut rows = Vec::new();
        paths.try_reserve_exact(budget.paths)?;
        rows.try_reserve_exact(budget.occurrences)?;
        let mut source_index = 0;
        for source in sources.visible() {
            let source = source?;
            let path = source.path(scene, cancellation)?;
            if admit_path_bytes(path.owned_bytes()) {
                for placement in 0..source.count() {
                    checkpoint(cancellation, placement)?;
                    rows.push(Row {
                        path: paths.len(),
                        source_index: source_index + placement,
                        ordinal: 0,
                    });
                }
                paths.push(make_path(scene, source, path, cancellation)?);
            }
            source_index += source.count();
        }
        sort_rows(&mut rows, cancellation, |a, b| {
            let path_order = if a.path == b.path {
                Ordering::Equal
            } else {
                paths[a.path].cmp(&paths[b.path])
            };
            path_order.then_with(|| a.source_index.cmp(&b.source_index))
        })?;
        let mut first = 0;
        let mut disambiguated = false;
        while first < rows.len() {
            checkpoint(cancellation, first)?;
            let path = paths[rows[first].path].as_ref();
            let mut end = first + 1;
            while end < rows.len()
                && (rows[end].path == rows[first].path || paths[rows[end].path] == path)
            {
                checkpoint(cancellation, end)?;
                end += 1;
            }
            if end - first > 1 {
                disambiguated = true;
                let mut ordinal = 0;
                for index in first..end {
                    loop {
                        ordinal += 1;
                        checkpoint(cancellation, ordinal)?;
                        // An authored path can already use a suffix such as `lid#1`.
                        let label = Label { path, ordinal };
                        if rows[end..]
                            .binary_search_by(|row| row.label(&paths).compare(label))
                            .is_err()
                        {
                            break;
                        }
                    }
                    rows[index].ordinal = ordinal;
                }
            }
            first = end;
        }
        if disambiguated {
            sort_rows(&mut rows, cancellation, |a, b| {
                a.label(&paths).compare(b.label(&paths))
            })?;
        }
        Ok(Self { paths, rows })
    }

    pub(crate) fn iter(&self) -> impl ExactSizeIterator<Item = (usize, Label<'_>)> {
        self.rows
            .iter()
            .map(|row| (row.source_index, row.label(&self.paths)))
    }
}

fn sort_rows(
    rows: &mut [Row],
    cancellation: Option<&CancellationToken>,
    compare: impl Fn(&Row, &Row) -> Ordering,
) -> Result<(), EvalError> {
    // Heapsort avoids temporary row storage and lets each sift stop on cancellation.
    let mut steps = 0_usize;
    let mut sift = |rows: &mut [Row], mut root: usize| -> Result<(), EvalError> {
        while root < rows.len() / 2 {
            checkpoint(cancellation, steps)?;
            steps = steps.wrapping_add(1);
            let left = 2 * root + 1;
            let right = left + 1;
            let child = if right < rows.len() && compare(&rows[left], &rows[right]).is_lt() {
                right
            } else {
                left
            };
            if compare(&rows[root], &rows[child]).is_ge() {
                break;
            }
            rows.swap(root, child);
            root = child;
        }
        Ok(())
    };
    for root in (0..rows.len() / 2).rev() {
        sift(rows, root)?;
    }
    for end in (1..rows.len()).rev() {
        rows.swap(0, end);
        sift(&mut rows[..end], 0)?;
    }
    check_cancelled(cancellation)
}

fn make_path<'a>(
    scene: &'a Scene,
    source: MeshPlacements<'_>,
    path: Path<'a>,
    cancellation: Option<&CancellationToken>,
) -> Result<Cow<'a, str>, EvalError> {
    match path {
        Path::Borrowed(name) => Ok(Cow::Borrowed(name)),
        Path::Joined(length) => {
            let mut bytes = Vec::new();
            bytes.try_reserve_exact(length)?;
            bytes.resize(length, b'/');
            // Traverse leaf to root and fill backward to keep one allocation per path.
            let mut end = length;
            for name in source.names(scene, cancellation) {
                let name = name?.as_bytes();
                let start = end - name.len();
                bytes[start..end].copy_from_slice(name);
                end = start.saturating_sub(1);
            }
            Ok(Cow::Owned(
                String::from_utf8(bytes).expect("UTF-8 path components"),
            ))
        }
        Path::Mesh(id) => {
            let mut text = String::new();
            text.try_reserve_exact(path.owned_bytes())?;
            write!(text, "mesh_{id}").expect("writing to String succeeds");
            Ok(Cow::Owned(text))
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Label<'a> {
    pub(crate) path: &'a str,
    pub(crate) ordinal: usize,
}

impl Label<'_> {
    pub(crate) fn len(self) -> usize {
        self.path.len()
            + if self.ordinal == 0 {
                0
            } else {
                1 + digits(self.ordinal)
            }
    }

    pub(crate) fn to_owned(self) -> Result<String, EvalError> {
        let mut text = String::new();
        text.try_reserve_exact(self.len())?;
        text.push_str(self.path);
        text.push_str(self.suffix(&mut [0; 21]));
        Ok(text)
    }

    pub(crate) fn suffix(self, buffer: &mut [u8; 21]) -> &str {
        if self.ordinal == 0 {
            return "";
        }
        let mut value = self.ordinal;
        let start = buffer.len() - digits(value) - 1;
        buffer[start] = b'#';
        for byte in buffer[start + 1..].iter_mut().rev() {
            *byte = b'0' + (value % 10) as u8;
            value /= 10;
        }
        std::str::from_utf8(&buffer[start..]).expect("ASCII ordinal")
    }

    fn compare(self, other: Self) -> Ordering {
        // Compare the final `path#ordinal` byte strings without materializing them.
        let (left, right) = (self.path.as_bytes(), other.path.as_bytes());
        let prefix = left.len().min(right.len());
        if !std::ptr::eq(left, right) {
            let order = left[..prefix].cmp(&right[..prefix]);
            if order != Ordering::Equal {
                return order;
            }
        }
        let (mut left_suffix, mut right_suffix) = ([0; 21], [0; 21]);
        left[prefix..]
            .iter()
            .chain(self.suffix(&mut left_suffix).as_bytes())
            .cmp(
                right[prefix..]
                    .iter()
                    .chain(other.suffix(&mut right_suffix).as_bytes()),
            )
    }
}
