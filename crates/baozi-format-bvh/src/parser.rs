//! Parse BVH hierarchy declarations before decoding motion frame rows.
//! Joint declarations fix the motion column order and intrinsic Euler order.
//! End sites retain their local offsets without adding motion columns.

use std::{collections::HashSet, fmt::Display, mem::size_of};

use baozi_core::{
    AuthoredTransform, Axis, EulerOrder, Handedness, Node, NodeId, Quat, Scene, SceneSpace, Vec3,
};
use baozi_import::util::{
    alloc::{try_reserve_exact, try_reserve_set},
    number::{parse_f32, parse_u64},
    text::{TextLine, TextScanner},
};
use baozi_import::{
    ByteReservation, Diagnostic, ImportContext, ImportError, ImportLimits, ImportMode,
    SourceLocation,
};

mod motion;

const DECODED_BYTES: &str = "BVH decoded bytes";

pub(super) fn read(ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
    let bytes = ctx.read_primary()?;
    let text = std::str::from_utf8(&bytes).map_err(|error| {
        let start = error.valid_up_to();
        let end = error.error_len().map_or(bytes.len(), |len| start + len);
        Span {
            line: None,
            start,
            end,
        }
        .invalid(ctx, "BVH requires UTF-8 text")
    })?;
    let mut tokens = Tokens::new(text);
    let mut tree = Hierarchy::new(ctx)?;
    tree.read(&mut tokens, ctx)?;
    let Hierarchy {
        mut scene,
        mut scene_bytes,
        joints,
        joint_bytes,
        parents,
        names,
        walk_bytes,
    } = tree;
    // The motion pass needs only the joint layout. Release the name table
    // and hierarchy walk storage before accounting for the clip.
    drop((parents, names, walk_bytes));
    motion::read(tokens, &mut scene, &joints, &mut scene_bytes, ctx)?;
    ctx.check_cancelled()?;
    drop((joints, joint_bytes));
    scene_bytes.commit();
    Ok(scene)
}

struct Hierarchy<'a> {
    scene: Scene,
    joints: Vec<Joint>,
    parents: Vec<NodeId>,
    names: HashSet<&'a str>,
    scene_bytes: ByteReservation,
    joint_bytes: ByteReservation,
    walk_bytes: ByteReservation,
}

impl<'a> Hierarchy<'a> {
    fn new(ctx: &ImportContext<'_>) -> Result<Self, ImportError> {
        let mut scene = Scene::new();
        scene.space = SceneSpace {
            handedness: Some(Handedness::RightHanded),
            up_axis: Some(Axis::PosY),
            ..SceneSpace::UNKNOWN
        };
        Ok(Self {
            scene,
            joints: Vec::new(),
            parents: Vec::new(),
            names: HashSet::new(),
            scene_bytes: ctx.reserve_bytes(DECODED_BYTES, 0)?,
            joint_bytes: ctx.reserve_bytes(DECODED_BYTES, 0)?,
            walk_bytes: ctx.reserve_bytes(DECODED_BYTES, 0)?,
        })
    }

    fn read(
        &mut self,
        tokens: &mut Tokens<'a>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        tokens.expect("HIERARCHY", ctx)?;
        tokens.expect("ROOT", ctx)?;
        self.joint(tokens, ctx)?;
        loop {
            ctx.check_cancelled()?;
            let branch = tokens.require("`JOINT`, `End Site`, `}`, `ROOT` or `MOTION`", ctx)?;
            match (self.parents.is_empty(), branch.text) {
                (true, "MOTION") => return Ok(()),
                (true, "ROOT") | (false, "JOINT") => self.joint(tokens, ctx)?,
                (false, "End") => {
                    self.check_node(ctx)?;
                    tokens.expect("Site", ctx)?;
                    let offset = read_offset(tokens, ctx)?;
                    tokens.expect("}", ctx)?;
                    // Keep the joint tip without advancing the motion column layout.
                    self.node("End Site", offset)?;
                }
                (false, "}") => {
                    self.parents.pop();
                }
                _ => return Err(branch.span.invalid(ctx, "unexpected BVH hierarchy token")),
            }
        }
    }

    fn check_node(&self, ctx: &ImportContext<'_>) -> Result<(), ImportError> {
        let limits = ctx.limits();
        ImportLimits::check_count("nodes", self.scene.nodes.len() + 1, limits.max_nodes)?;
        ImportLimits::check_count("node depth", self.parents.len() + 1, limits.max_depth)?;
        NodeId::try_from(self.scene.nodes.len())
            .map_err(|_| ImportError::invalid_data("BVH node ID overflow"))?;
        Ok(())
    }

    fn joint(
        &mut self,
        tokens: &mut Tokens<'a>,
        ctx: &mut ImportContext<'_>,
    ) -> Result<(), ImportError> {
        self.check_node(ctx)?;
        let name = tokens.require_joint_name(ctx)?;
        if matches!(name.text, "{" | "}") || name.text.contains('\0') {
            return Err(name.span.invalid(ctx, "invalid BVH joint name"));
        }
        if self.names.contains(name.text) {
            recover(
                ctx,
                "bvh.duplicate_joint_name",
                "duplicate BVH joint name",
                name.span,
            )?;
        } else {
            if self.names.len() == self.names.capacity() {
                let count = self.names.capacity().max(1);
                let slot = (size_of::<&str>() + 1) * 2;
                reserve_bytes(&mut self.walk_bytes, count, slot)?;
                try_reserve_set(&mut self.names, count, DECODED_BYTES)?;
            }
            self.names.insert(name.text);
        }
        let offset = read_offset(tokens, ctx)?;
        let channels = Channels::read(tokens, ctx)?;
        let id = self.node(name.text, offset)?;
        grow(&mut self.joints, &mut self.joint_bytes)?;
        grow(&mut self.parents, &mut self.walk_bytes)?;
        self.joints.push(Joint {
            id,
            offset,
            channels,
        });
        self.parents.push(id);
        Ok(())
    }

    fn node(&mut self, name: &str, offset: [f32; 3]) -> Result<NodeId, ImportError> {
        let mut node = Node::new();
        let mut owned = String::new();
        reserve_bytes(&mut self.scene_bytes, name.len(), 1)?;
        owned
            .try_reserve_exact(name.len())
            .map_err(|_| ImportError::allocation(DECODED_BYTES, name.len()))?;
        owned.push_str(name);
        node.name = Some(owned);
        node.transform = AuthoredTransform::Trs {
            translation: Vec3::from_array(offset),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        };
        grow(&mut self.scene.nodes, &mut self.scene_bytes)?;
        if let Some(&parent) = self.parents.last() {
            grow(&mut self.scene[parent].children, &mut self.scene_bytes)?;
            Ok(self.scene.add_child_node(parent, node)?)
        } else {
            grow(&mut self.scene.roots, &mut self.scene_bytes)?;
            Ok(self.scene.add_root_node(node))
        }
    }
}

struct Joint {
    id: NodeId,
    offset: [f32; 3],
    channels: Channels,
}

struct Channels {
    rotation: [usize; 3],
    translation: Option<[usize; 3]>,
    order: EulerOrder,
}

impl Channels {
    fn read(tokens: &mut Tokens<'_>, ctx: &ImportContext<'_>) -> Result<Self, ImportError> {
        tokens.expect("CHANNELS", ctx)?;
        let count = tokens.require("a channel count", ctx)?;
        let width = match parse_u64(count.text) {
            Ok(width @ (3 | 6)) => width as usize,
            _ => {
                return Err(count
                    .span
                    .invalid(ctx, "BVH requires 3 or 6 channels per joint"));
            }
        };
        let mut rotation = [None; 3];
        let mut translation = [None; 3];
        for column in 0..width {
            let token = tokens.require("a channel name", ctx)?;
            let axis = match token.text {
                "Xrotation" => &mut rotation[0],
                "Yrotation" => &mut rotation[1],
                "Zrotation" => &mut rotation[2],
                "Xposition" => &mut translation[0],
                "Yposition" => &mut translation[1],
                "Zposition" => &mut translation[2],
                _ => return Err(token.span.invalid(ctx, "unknown BVH channel")),
            };
            if axis.replace(column).is_some() {
                return Err(token.span.invalid(ctx, "duplicate BVH channel"));
            }
        }
        let [Some(x), Some(y), Some(z)] = rotation else {
            return Err(count
                .span
                .invalid(ctx, "BVH rotation channels must cover X, Y and Z"));
        };
        let rotation = [x, y, z];
        let mut axes = [0, 1, 2];
        // Keep XYZ sample lookup separate from rotation composition order.
        // Sorting by column recovers the declared order, including non-ZXY files.
        axes.sort_unstable_by_key(|&axis| rotation[axis]);
        let order = match axes {
            [0, 1, 2] => EulerOrder::Xyz,
            [0, 2, 1] => EulerOrder::Xzy,
            [1, 0, 2] => EulerOrder::Yxz,
            [1, 2, 0] => EulerOrder::Yzx,
            [2, 0, 1] => EulerOrder::Zxy,
            _ => EulerOrder::Zyx,
        };
        let translation = match translation {
            [None, None, None] => None,
            [Some(x), Some(y), Some(z)] => Some([x, y, z]),
            _ => {
                return Err(count
                    .span
                    .invalid(ctx, "BVH position channels must cover X, Y and Z"));
            }
        };
        Ok(Self {
            rotation,
            translation,
            order,
        })
    }

    fn track_count(&self) -> usize {
        1 + usize::from(self.translation.is_some())
    }
}

fn read_offset(tokens: &mut Tokens<'_>, ctx: &ImportContext<'_>) -> Result<[f32; 3], ImportError> {
    tokens.expect("{", ctx)?;
    tokens.expect("OFFSET", ctx)?;
    let mut offset = [0.0; 3];
    for value in &mut offset {
        let token = tokens.require("an offset coordinate", ctx)?;
        *value = finite_f32(token.text).ok_or_else(|| {
            token
                .span
                .invalid(ctx, "BVH offsets require finite coordinates")
        })?;
    }
    Ok(offset)
}

fn finite_f32(text: &str) -> Option<f32> {
    parse_f32(text).ok().filter(|value| value.is_finite())
}

fn grow<T>(items: &mut Vec<T>, charge: &mut ByteReservation) -> Result<(), ImportError> {
    if items.len() == items.capacity() {
        let count = items.capacity().max(1);
        reserve_bytes(charge, count, size_of::<T>())?;
        try_reserve_exact(items, count, DECODED_BYTES)?;
    }
    Ok(())
}

fn reserve_bytes(
    charge: &mut ByteReservation,
    count: usize,
    size: usize,
) -> Result<(), ImportError> {
    let bytes = (count as u64)
        .checked_mul(size as u64)
        .ok_or_else(|| ImportError::invalid_data("BVH decoded byte count overflow"))?;
    charge.reserve_more(DECODED_BYTES, bytes)
}

fn recover(
    ctx: &mut ImportContext<'_>,
    code: &'static str,
    message: impl Display,
    span: Span,
) -> Result<(), ImportError> {
    ctx.check_cancelled()?;
    let location = span.location(ctx);
    if ctx.mode() == ImportMode::Strict {
        let message = message.to_string();
        ctx.warn(Diagnostic::error(code, message.clone()).at(location.clone()));
        Err(ImportError::invalid_at(message, location))
    } else {
        ctx.recover(code, message.to_string(), Some(location))
    }
}

#[derive(Clone, Copy)]
struct Span {
    line: Option<usize>,
    start: usize,
    end: usize,
}

impl Span {
    fn at_end(len: usize) -> Self {
        Self {
            line: None,
            start: len,
            end: len,
        }
    }

    fn line(line: TextLine<'_>) -> Self {
        Self {
            line: Some(line.number),
            start: line.byte_offset,
            end: line.byte_offset + line.text.len(),
        }
    }

    fn location(self, ctx: &ImportContext<'_>) -> SourceLocation {
        SourceLocation::new(ctx.source_path().clone())
            .with_line(self.line)
            .with_byte_span(self.start..self.end)
    }

    fn invalid(self, ctx: &ImportContext<'_>, message: impl Into<String>) -> ImportError {
        ImportError::invalid_at(message, self.location(ctx))
    }
}

#[derive(Clone, Copy)]
struct Token<'a> {
    text: &'a str,
    span: Span,
}

impl<'a> Token<'a> {
    fn strip_prefix(mut self, prefix: &str) -> Option<Self> {
        self.text = self.text.strip_prefix(prefix)?;
        self.span.start += prefix.len();
        Some(self)
    }
}

struct Tokens<'a> {
    lines: TextScanner<'a>,
    tail: &'a str,
    line: Span,
    eof: Span,
}

impl<'a> Tokens<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            lines: TextScanner::new(text),
            tail: "",
            line: Span::at_end(0),
            eof: Span::at_end(text.len()),
        }
    }

    fn require_joint_name(&mut self, ctx: &ImportContext<'_>) -> Result<Token<'a>, ImportError> {
        while self.tail.trim_ascii_start().is_empty() {
            ctx.check_cancelled()?;
            let line = self
                .lines
                .next()
                .ok_or_else(|| self.eof.invalid(ctx, "expected a joint name in BVH"))?;
            self.line = Span::line(line);
            self.tail = line.text;
        }
        self.tail = self.tail.trim_ascii_start();
        let stop = self
            .tail
            .bytes()
            .position(|byte| matches!(byte, b'{' | b'}'))
            .unwrap_or(self.tail.len());
        let (raw, tail) = self.tail.split_at(stop);
        let text = raw.trim_ascii_end();
        let start = self.line.end - self.tail.len();
        if text.is_empty() {
            return Err(Span {
                start,
                end: start + usize::from(!tail.is_empty()),
                ..self.line
            }
            .invalid(ctx, "invalid BVH joint name"));
        }
        self.tail = tail;
        Ok(Token {
            text,
            span: Span {
                start,
                end: start + text.len(),
                ..self.line
            },
        })
    }

    fn require(
        &mut self,
        expected: &str,
        ctx: &ImportContext<'_>,
    ) -> Result<Token<'a>, ImportError> {
        while self.tail.trim_ascii_start().is_empty() {
            ctx.check_cancelled()?;
            let line = self
                .lines
                .next()
                .ok_or_else(|| self.eof.invalid(ctx, format!("expected {expected} in BVH")))?;
            self.line = Span::line(line);
            self.tail = line.text;
        }
        self.tail = self.tail.trim_ascii_start();
        let len = if self.tail.starts_with(['{', '}']) {
            1
        } else {
            self.tail
                .bytes()
                .position(|byte| byte.is_ascii_whitespace() || matches!(byte, b'{' | b'}'))
                .unwrap_or(self.tail.len())
        };
        let start = self.line.end - self.tail.len();
        let (text, tail) = self.tail.split_at(len);
        self.tail = tail;
        Ok(Token {
            text,
            span: Span {
                start,
                end: start + len,
                ..self.line
            },
        })
    }

    fn expect(&mut self, expected: &str, ctx: &ImportContext<'_>) -> Result<(), ImportError> {
        let token = self.require(expected, ctx)?;
        if token.text == expected {
            Ok(())
        } else {
            Err(token
                .span
                .invalid(ctx, format!("expected `{expected}` in BVH")))
        }
    }

    fn label(&mut self, name: &str, ctx: &ImportContext<'_>) -> Result<Token<'a>, ImportError> {
        let token = self.require(name, ctx)?;
        let suffix = if token.text == name {
            self.require("`:`", ctx)?.strip_prefix(":")
        } else {
            token
                .strip_prefix(name)
                .and_then(|suffix| suffix.strip_prefix(":"))
        };
        let suffix = suffix.ok_or_else(|| {
            token
                .span
                .invalid(ctx, format!("expected `{name}:` in BVH"))
        })?;
        if suffix.text.is_empty() {
            self.require("a motion header value", ctx)
        } else {
            Ok(suffix)
        }
    }

    fn into_rows(self, ctx: &ImportContext<'_>) -> Result<TextScanner<'a>, ImportError> {
        // Frame rows use physical line boundaries. Do not let token parsing
        // absorb samples from the header line or a neighboring frame.
        if self.tail.trim_ascii().is_empty() {
            Ok(self.lines)
        } else {
            Err(self
                .line
                .invalid(ctx, "BVH motion rows must start after the Frame Time line"))
        }
    }
}
