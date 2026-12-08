use std::collections::BTreeMap;
use std::sync::Arc;

use super::{Evaluated, Evaluator, Placement, Shape};
use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::error::{ModelError, ModelErrorKind};
use crate::math::{IDENTITY, Mat4D, mul};
use crate::socket::{BuiltInAnchor, SocketFrame, SocketRef};

#[derive(Clone, Copy)]
enum SocketMatch {
    Missing,
    Unique(SocketFrame),
    Ambiguous,
}

impl SocketMatch {
    fn merge(self, other: Self) -> Self {
        match (self, other) {
            (Self::Missing, found) | (found, Self::Missing) => found,
            _ => Self::Ambiguous,
        }
    }

    fn place(self, parent: &Mat4D, matrix: &Mat4D) -> Result<Self, ModelError> {
        match self {
            Self::Unique(frame) => Ok(Self::Unique(frame.transform(&mul(parent, matrix))?)),
            other => Ok(other),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct SocketMemoEntry {
    found: SocketMatch,
    checked_depth: usize,
}

impl Evaluator<'_, '_> {
    pub(super) fn resolve_socket(
        &mut self,
        value: &Arc<Evaluated>,
        reference: &SocketRef,
    ) -> Result<SocketFrame, ModelError> {
        match reference {
            SocketRef::Named(name) => {
                if !self.socket_memo.contains_key(name) {
                    self.ledger.charge_memory(name.len())?;
                    self.ledger.charge_buffer(
                        1,
                        size_of::<(String, BTreeMap<usize, SocketMemoEntry>)>(),
                    )?;
                }
                let mut lookup = SocketLookup {
                    name,
                    ledger: &mut self.ledger,
                    control: self.control,
                    memo: self.socket_memo.entry(name.clone()).or_default(),
                };
                match lookup.find_named_socket(value, 1)? {
                    SocketMatch::Missing => Err(ModelError::new(
                        ModelErrorKind::MissingSocket,
                        format!("missing socket {name:?}"),
                    )),
                    SocketMatch::Unique(frame) => Ok(frame),
                    SocketMatch::Ambiguous => Err(ModelError::new(
                        ModelErrorKind::DuplicateName,
                        format!("ambiguous socket {name:?} across group children"),
                    )),
                }
            }
            SocketRef::Anchor(anchor) => self.anchor_frame(value, *anchor),
        }
    }

    pub(super) fn anchor_frame(
        &mut self,
        value: &Evaluated,
        anchor: BuiltInAnchor,
    ) -> Result<SocketFrame, ModelError> {
        let bounds = self
            .placed_bounds(value, &[], &IDENTITY, 1)?
            .ok_or_else(|| {
                ModelError::new(
                    ModelErrorKind::MissingSocket,
                    format!("cannot resolve {anchor:?} on empty bounds"),
                )
            })?;
        let (anchor, forward) = match self.recipe.up_axis {
            crate::recipe::UpAxis::PosY => (anchor, [0.0, 0.0, 1.0]),
            crate::recipe::UpAxis::PosZ => (
                match anchor {
                    BuiltInAnchor::TopCenter => BuiltInAnchor::MaxZ,
                    BuiltInAnchor::BottomCenter => BuiltInAnchor::MinZ,
                    anchor => anchor,
                },
                [0.0, -1.0, 0.0],
            ),
        };
        SocketFrame::new(
            bounds.anchor_point(anchor),
            self.recipe.up_axis.direction(),
            forward,
        )
    }
}

struct SocketLookup<'a, 'control> {
    name: &'a str,
    ledger: &'a mut ModelLedger,
    control: CsgControl<'control>,
    memo: &'a mut BTreeMap<usize, SocketMemoEntry>,
}

impl SocketLookup<'_, '_> {
    fn find_named_socket(
        &mut self,
        value: &Arc<Evaluated>,
        depth: usize,
    ) -> Result<SocketMatch, ModelError> {
        self.control.check()?;
        self.ledger.check_depth(depth)?;
        // The evaluator's definition memo keeps these Arc addresses alive.
        let key = Arc::as_ptr(value) as usize;
        let cached = self.memo.get(&key);
        if let Some(entry) = cached
            && depth <= entry.checked_depth
        {
            return Ok(entry.found);
        }
        // A deeper occurrence must still enforce the depth limit on descendants.
        if cached.is_none() {
            self.ledger
                .charge_buffer(1, size_of::<(usize, SocketMemoEntry)>())?;
        }
        let found = if let Some(socket) = value.sockets.get(self.name) {
            SocketMatch::Unique(socket.frame()?.transform(&value.mat)?)
        } else if let Shape::Group(children) = &value.shape {
            self.children(children, &value.mat, depth + 1)?
        } else {
            SocketMatch::Missing
        };
        self.memo.insert(
            key,
            SocketMemoEntry {
                found,
                checked_depth: depth,
            },
        );
        Ok(found)
    }

    fn children(
        &mut self,
        children: &[Placement],
        parent: &Mat4D,
        depth: usize,
    ) -> Result<SocketMatch, ModelError> {
        let mut found = SocketMatch::Missing;
        for child in children {
            let from_def = self.find_named_socket(&child.value, depth)?;
            // Explicit children inherit the placement transform, like lowering does.
            let explicit = self.children(&child.children, &IDENTITY, depth + 1)?;
            let local = from_def.merge(explicit);
            found = found.merge(local.place(parent, &child.mat)?);
            if matches!(found, SocketMatch::Ambiguous) {
                break;
            }
        }
        Ok(found)
    }
}
