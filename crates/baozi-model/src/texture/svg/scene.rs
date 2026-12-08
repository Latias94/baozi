use std::ops::Range;

use crate::error::ModelError;

use super::geometry::{Geometry, attributes, length};
use super::gradient::Gradients;
use super::outline::Outline;
use super::paint::{FillRule, Paint, Style};
use super::scan::{Grid, Rect};
use super::syntax::{Affine, Numbers, Point, transform, trim};
use super::xml::{Document, Element};
use super::{Resources, invalid};

pub(super) struct Drawing {
    pub(super) outline: Outline,
    pub(super) paint: Paint,
    pub(super) rule: FillRule,
    pub(super) bounds: Rect,
}

/// Preorder paint tree. Each node has a contiguous range of its own drawings
/// and an exclusive subtree end, allowing entire offscreen groups to be skipped.
pub(super) struct Node {
    pub(super) end: usize,
    pub(super) drawings: Range<usize>,
    pub(super) bounds: Rect,
    pub(super) opacity: f32,
}

pub(super) struct Scene<'text> {
    pub(super) nodes: Vec<Node>,
    pub(super) drawings: Vec<Drawing>,
    pub(super) gradients: Gradients<'text>,
    pub(super) layers: usize,
}

#[derive(Clone, Copy)]
struct State<'text> {
    matrix: Affine,
    viewport: Point,
    style: Style<'text>,
    opacity_depth: usize,
}

impl<'text> Scene<'text> {
    pub(super) fn build(
        document: &Document<'text>,
        grid: Grid,
        resources: &mut Resources<'_, '_>,
    ) -> Result<Self, ModelError> {
        let (matrix, viewport) = viewport(&document.elements[0], grid)?;
        let gradients = Gradients::collect(document, resources)?;
        let mut scene = Self {
            nodes: Vec::new(),
            drawings: Vec::new(),
            gradients,
            layers: 1,
        };
        let state = State {
            matrix,
            viewport,
            style: Style::default(),
            opacity_depth: 0,
        };
        scene.visit(document, 0, state, grid, resources)?;
        Ok(scene)
    }

    fn visit(
        &mut self,
        document: &Document<'text>,
        index: usize,
        parent: State<'text>,
        grid: Grid,
        resources: &mut Resources<'_, '_>,
    ) -> Result<Rect, ModelError> {
        resources.control.check()?;
        let element = &document.elements[index];
        if element.name == "defs" {
            return Ok(Rect::default());
        }
        let container = index == 0 || element.name == "g";
        let geometry_keys = attributes(element.name);
        if !container && geometry_keys.is_empty() {
            return Err(invalid(format_args!(
                "unsupported element <{}>",
                element.name
            )));
        }
        element.validate(|key| {
            Style::is_attribute(key)
                || key == "transform"
                || geometry_keys.contains(&key)
                || (index == 0 && root_attribute(key))
        })?;
        let local = element
            .get("transform")
            .map_or(Ok(Affine::IDENTITY), transform)?;
        let matrix = parent.matrix.compose(local).checked()?;
        let (style, opacity) = parent.style.cascade(element, parent.viewport)?;
        let opacity_depth = parent.opacity_depth + usize::from(opacity < 1.0 && opacity > 0.0);
        let previous_layers = self.layers;
        self.layers = self.layers.max(opacity_depth + 1);
        let state = State {
            matrix,
            style,
            opacity_depth,
            ..parent
        };
        let node = self.nodes.len();
        let start = self.drawings.len();
        resources.push(
            &mut self.nodes,
            Node {
                end: node + 1,
                drawings: start..start,
                bounds: Rect::default(),
                opacity,
            },
        )?;

        let mut bounds = Rect::default();
        if container {
            for child in document.children(index) {
                bounds = bounds.union(self.visit(document, child, state, grid, resources)?);
            }
        } else {
            if document.children(index).next().is_some() {
                return Err(invalid("shapes cannot contain child elements"));
            }
            bounds = self.shape(element, state, grid, resources)?;
            self.nodes[node].drawings.end = self.drawings.len();
        }
        if opacity == 0.0 {
            bounds = Rect::default();
        }
        if index != 0 && bounds.is_empty() {
            self.layers = previous_layers;
            self.nodes.truncate(node);
            self.drawings.truncate(start);
            return Ok(bounds);
        }
        self.nodes[node].end = self.nodes.len();
        self.nodes[node].bounds = bounds;
        Ok(bounds)
    }

    fn shape(
        &mut self,
        element: &Element<'_>,
        state: State<'text>,
        grid: Grid,
        resources: &mut Resources<'_, '_>,
    ) -> Result<Rect, ModelError> {
        let geometry = Geometry::parse(element, state.viewport, state.matrix, resources)?;
        let style = state.style;
        let fill = style.fill.prepare(
            style.fill_opacity,
            geometry.bounds,
            state.viewport,
            state.matrix,
            &self.gradients,
        )?;
        let stroke = style.stroke.prepare(
            style.stroke_opacity,
            geometry.bounds,
            state.viewport,
            state.matrix,
            &self.gradients,
        )?;
        let mut bounds = Rect::default();
        if state.matrix.determinant() == 0.0 {
            return Ok(bounds);
        }
        if !fill.is_empty() {
            let outline = Outline::fill(&geometry, state.matrix, resources)?;
            bounds = self.add(outline, fill, style.fill_rule, grid, resources)?;
        }
        if !stroke.is_empty() && style.stroke_style.width > 0.0 {
            let outline = Outline::stroke(&geometry, state.matrix, style.stroke_style, resources)?;
            bounds = bounds.union(self.add(outline, stroke, FillRule::NonZero, grid, resources)?);
        }
        Ok(bounds)
    }

    fn add(
        &mut self,
        outline: Outline,
        paint: Paint,
        rule: FillRule,
        grid: Grid,
        resources: &mut Resources<'_, '_>,
    ) -> Result<Rect, ModelError> {
        let bounds = grid.clip(outline.bounds);
        if outline.edges.is_empty() || bounds.is_empty() {
            return Ok(Rect::default());
        }
        resources.push(
            &mut self.drawings,
            Drawing {
                outline,
                paint,
                rule,
                bounds,
            },
        )?;
        Ok(bounds)
    }
}

fn root_attribute(key: &str) -> bool {
    matches!(
        key,
        "width"
            | "height"
            | "viewBox"
            | "preserveAspectRatio"
            | "xmlns"
            | "xmlns:xlink"
            | "version"
    )
}

fn viewport(root: &Element<'_>, grid: Grid) -> Result<(Affine, Point), ModelError> {
    if root
        .get("xmlns")
        .is_some_and(|value| value != "http://www.w3.org/2000/svg")
        || root
            .get("xmlns:xlink")
            .is_some_and(|value| value != "http://www.w3.org/1999/xlink")
    {
        return Err(invalid("unsupported SVG namespace URL"));
    }
    if root
        .get("version")
        .is_some_and(|value| !matches!(value, "1.0" | "1.1" | "2.0"))
    {
        return Err(invalid("unsupported SVG version"));
    }
    let target = grid.size();
    let size = Point::new(
        length(root, "width", target.x, target.x)?,
        length(root, "height", target.y, target.y)?,
    )
    .checked()?;
    if size.x <= 0.0 || size.y <= 0.0 {
        return Err(invalid("viewport dimensions must be positive"));
    }
    let target_scale = Affine::scale(Point::new(target.x / size.x, target.y / size.y));
    let aspect = AspectRatio::parse(
        root.get("preserveAspectRatio")
            .map(trim)
            .unwrap_or("xMidYMid meet"),
    )?;
    let Some(view_box) = root.get("viewBox") else {
        return Ok((target_scale.checked()?, size));
    };
    let mut numbers = Numbers::new(view_box);
    let origin = numbers.point()?.checked()?;
    let view_size = numbers.point()?.checked()?;
    if !numbers.is_empty() || view_size.x <= 0.0 || view_size.y <= 0.0 {
        return Err(invalid(
            "viewBox must contain four numbers with positive dimensions",
        ));
    }
    let matrix = target_scale
        .compose(aspect.matrix(size, view_size))
        .compose(Affine::translate(origin * -1.0));
    Ok((matrix.checked()?, view_size))
}

enum AspectRatio {
    None,
    Aligned { alignment: Point, slice: bool },
}

impl AspectRatio {
    fn parse(text: &str) -> Result<Self, ModelError> {
        let mut parts = text.split_ascii_whitespace();
        let align = parts
            .next()
            .ok_or_else(|| invalid("missing preserveAspectRatio alignment"))?;
        let slice = match parts.next() {
            None | Some("meet") => false,
            Some("slice") => true,
            _ => return Err(invalid("preserveAspectRatio mode must be meet or slice")),
        };
        if parts.next().is_some() {
            return Err(invalid("too many preserveAspectRatio arguments"));
        }
        if align == "none" {
            return Ok(Self::None);
        }
        let (x, rest) = [("xMin", 0.0), ("xMid", 0.5), ("xMax", 1.0)]
            .into_iter()
            .find_map(|(prefix, x)| align.strip_prefix(prefix).map(|rest| (x, rest)))
            .ok_or_else(|| invalid("unsupported preserveAspectRatio alignment"))?;
        let y = match rest {
            "YMin" => 0.0,
            "YMid" => 0.5,
            "YMax" => 1.0,
            _ => return Err(invalid("unsupported preserveAspectRatio alignment")),
        };
        Ok(Self::Aligned {
            alignment: Point::new(x, y),
            slice,
        })
    }

    fn matrix(self, viewport: Point, view_box: Point) -> Affine {
        let scale = Point::new(viewport.x / view_box.x, viewport.y / view_box.y);
        match self {
            Self::None => Affine::scale(scale),
            Self::Aligned { alignment, slice } => {
                let scale = if slice {
                    scale.x.max(scale.y)
                } else {
                    scale.x.min(scale.y)
                };
                let room = viewport - view_box * scale;
                let offset = Point::new(room.x * alignment.x, room.y * alignment.y);
                Affine::translate(offset).compose(Affine::scale(Point::new(scale, scale)))
            }
        }
    }
}
