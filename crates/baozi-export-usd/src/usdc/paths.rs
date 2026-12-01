use std::collections::{HashMap, hash_map::Entry};
use std::slice;

use baozi_export::{ExportContext, ExportError};

use super::{checkpoint, index, invalid, reserve};

pub(super) struct Paths {
    rows: Vec<Node>,
    ids: HashMap<(u32, i32), u32>,
}

struct Node {
    token: i32,
    authored: bool,
    children: Vec<u32>,
}

pub(super) struct PathRow {
    pub(super) id: u32,
    pub(super) token: i32,
    pub(super) jump: i32,
}

struct Branch<'a> {
    siblings: slice::Iter<'a, u32>,
    jump_from: Option<usize>,
}

impl Paths {
    pub(super) fn new() -> Self {
        Self {
            rows: vec![Node {
                token: 0,
                authored: true,
                children: Vec::new(),
            }],
            ids: HashMap::new(),
        }
    }

    pub(super) fn define(&mut self, parent: u32, token: i32) -> Result<u32, ExportError> {
        self.insert(parent, token, true)
    }

    pub(super) fn reference(&mut self, parent: u32, token: i32) -> Result<u32, ExportError> {
        self.insert(parent, token, false)
    }

    pub(super) fn get(&self, parent: u32, token: i32) -> Result<u32, ExportError> {
        self.ids
            .get(&(parent, token))
            .copied()
            .ok_or_else(|| invalid("missing USDC property path"))
    }

    fn insert(&mut self, parent: u32, token: i32, authored: bool) -> Result<u32, ExportError> {
        match self.ids.entry((parent, token)) {
            Entry::Occupied(_) if authored => Err(invalid("duplicate authored USDC path")),
            Entry::Occupied(entry) => Ok(*entry.get()),
            Entry::Vacant(entry) => {
                let id = index(self.rows.len())?;
                let siblings = &mut self.rows[parent as usize].children;
                reserve(siblings, 1)?;
                siblings.push(id);
                reserve(&mut self.rows, 1)?;
                self.rows.push(Node {
                    token,
                    authored,
                    children: Vec::new(),
                });
                entry.insert(id);
                Ok(id)
            }
        }
    }

    pub(super) fn children(
        &self,
        parent: u32,
        properties: bool,
        ctx: &ExportContext<'_>,
    ) -> Result<Vec<u32>, ExportError> {
        let mut indices = Vec::new();
        for (row, &child) in self.rows[parent as usize].children.iter().enumerate() {
            checkpoint(ctx, row)?;
            let item = &self.rows[child as usize];
            if item.authored && properties == item.token.is_negative() {
                reserve(&mut indices, 1)?;
                indices.push(item.token.unsigned_abs());
            }
        }
        Ok(indices)
    }

    pub(super) fn preorder(self, ctx: &ExportContext<'_>) -> Result<Vec<PathRow>, ExportError> {
        let mut rows = Vec::<PathRow>::new();
        reserve(&mut rows, self.rows.len())?;
        let mut stack = vec![Branch {
            siblings: [0].iter(),
            jump_from: None,
        }];
        let mut visited = 0;
        while let Some(branch) = stack.last_mut() {
            checkpoint(ctx, visited)?;
            visited += 1;
            if let Some(&id) = branch.siblings.next() {
                let node = &self.rows[id as usize];
                let has_sibling = !branch.siblings.as_slice().is_empty();
                let has_child = !node.children.is_empty();
                let row = rows.len();
                let jump = match (has_child, has_sibling) {
                    (false, false) => -2,
                    (true, false) => -1,
                    (_, true) => 0,
                };
                rows.push(PathRow {
                    id,
                    token: node.token,
                    jump,
                });
                if has_child {
                    reserve(&mut stack, 1)?;
                    stack.push(Branch {
                        siblings: node.children.iter(),
                        jump_from: has_sibling.then_some(row),
                    });
                }
            } else {
                if let Some(row) = branch.jump_from {
                    rows[row].jump = i32::try_from(rows.len() - row)
                        .map_err(|_| invalid("USDC path subtree jump overflows i32"))?;
                }
                stack.pop();
            }
        }
        Ok(rows)
    }
}

pub(super) fn identifier(
    name: &str,
    namespaced: bool,
    ctx: &ExportContext<'_>,
) -> Result<(), ExportError> {
    let mut first = true;
    for (row, ch) in name.chars().enumerate() {
        checkpoint(ctx, row)?;
        if namespaced && !first && ch == ':' {
            first = true;
        } else if ch == '_' || ch.is_alphabetic() || !first && ch.is_ascii_digit() {
            first = false;
        } else {
            return Err(invalid("invalid USDC namespace identifier"));
        }
    }
    if first {
        return Err(invalid("empty USDC namespace identifier"));
    }
    Ok(())
}
