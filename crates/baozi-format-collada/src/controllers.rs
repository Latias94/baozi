use baozi_core::{Mat4, MorphTargetInfo};
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::geometry::Geometry;
use crate::source::{self, Source};
use crate::xml::{Document, Element};
use crate::{fragment, invalid};

mod morph;
mod skin;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JointKind {
    IdRef,
    Sid,
}

pub(crate) struct SkinBinding<'a> {
    pub(crate) joints: Vec<&'a str>,
    pub(crate) joint_kind: JointKind,
    pub(crate) inverse_bind_matrices: Vec<Mat4>,
    /// A final palette entry for COLLADA joint index -1, using an identity-world node.
    pub(crate) bind_shape_joint: Option<Mat4>,
}

pub(crate) struct Deformer<'a> {
    pub(crate) skin: Option<SkinBinding<'a>>,
    pub(crate) morph_id: Option<&'a str>,
    pub(crate) morph_targets: Vec<MorphTargetInfo>,
    pub(crate) default_morph_weights: Vec<f32>,
}

pub(crate) struct Controller<'a> {
    geometry_id: &'a str,
    skin: Option<Element<'a>>,
    morph: Option<(Option<&'a str>, Element<'a>)>,
}

impl<'a> Controller<'a> {
    pub(crate) fn read(
        element: Element<'a>,
        doc: &'a Document<'a>,
        _budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        ctx.check_cancelled()?;
        let body = controller_body(element)?;
        let (source_id, source) = reference(body, doc)?;
        if source.index() == element.index() {
            return Err(invalid("controller source cycle"));
        }
        let (geometry_id, skin, morph) = match (body.name(), source.name()) {
            ("skin", "geometry") => (source_id, Some(body), None),
            ("morph", "geometry") => (source_id, None, Some((element.attr("id"), body))),
            ("skin", "controller") => {
                let inner = controller_body(source)?;
                let (geometry_id, geometry) = reference(inner, doc)?;
                if [element.index(), source.index()].contains(&geometry.index()) {
                    return Err(invalid("controller source cycle"));
                }
                if inner.name() != "morph" || geometry.name() != "geometry" {
                    return Err(invalid("a skin may only wrap a morph over a base geometry"));
                }
                (geometry_id, Some(body), Some((source.attr("id"), inner)))
            }
            ("skin", _) => return Err(invalid("skin source must be a geometry or morph")),
            _ => return Err(invalid("morph source must be a geometry")),
        };
        Ok(Self {
            geometry_id,
            skin,
            morph,
        })
    }

    pub(crate) fn geometry_id(&self) -> &'a str {
        self.geometry_id
    }

    pub(crate) fn apply(
        &self,
        geometry: &mut Geometry<'a>,
        doc: &'a Document<'a>,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<Deformer<'a>, ImportError> {
        let skin = self
            .skin
            .map(|element| skin::read(element, geometry, doc, budget, ctx))
            .transpose()?;
        let morph = self
            .morph
            .map(|(_, element)| morph::read(element, geometry, doc, budget, ctx))
            .transpose()?;
        ctx.check_cancelled()?;
        let mut deformer = Deformer {
            skin: None,
            morph_id: self.morph.and_then(|(id, _)| id),
            morph_targets: Vec::new(),
            default_morph_weights: Vec::new(),
        };
        if let Some((binding, rows)) = skin {
            for (part, rows) in geometry.parts.iter_mut().zip(rows) {
                part.primitive.influences = Some(rows);
            }
            deformer.skin = Some(binding);
        }
        if let Some(morph) = morph {
            for (part, deltas) in geometry.parts.iter_mut().zip(morph.deltas) {
                part.primitive.morph_deltas = deltas;
            }
            deformer.morph_targets = morph.targets;
            deformer.default_morph_weights = morph.weights;
        }
        Ok(deformer)
    }
}

fn controller_body(element: Element<'_>) -> Result<Element<'_>, ImportError> {
    if element.name() != "controller" {
        return Err(invalid("controller reference must target a controller"));
    }
    let mut bodies = element
        .children()
        .filter(|child| matches!(child.name(), "skin" | "morph"));
    let body = bodies
        .next()
        .ok_or_else(|| invalid("controller is missing its skin or morph"))?;
    if bodies.next().is_some() {
        return Err(invalid("controller has more than one skin or morph"));
    }
    Ok(body)
}

fn input<'a>(element: Element<'a>, semantic: &str) -> Result<Element<'a>, ImportError> {
    let mut inputs = element
        .children_named("input")
        .filter(|input| input.attr("semantic") == Some(semantic));
    let input = inputs.next().ok_or_else(|| {
        invalid(format_args!(
            "{} is missing its {semantic} input",
            element.name()
        ))
    })?;
    if inputs.next().is_some() {
        return Err(invalid(format_args!(
            "{} has duplicate {semantic} inputs",
            element.name()
        )));
    }
    Ok(input)
}

fn reference<'a>(
    element: Element<'a>,
    doc: &'a Document<'a>,
) -> Result<(&'a str, Element<'a>), ImportError> {
    let url = element
        .attr("source")
        .ok_or_else(|| invalid(format_args!("{} is missing source", element.name())))?;
    let id = fragment(url)?;
    let target = doc
        .get(id)
        .ok_or_else(|| invalid(format_args!("source #{id} does not exist")))?;
    Ok((id, target))
}

fn read_source<'a>(
    element: Element<'a>,
    doc: &'a Document<'a>,
    budget: &DecodeBudget,
    ctx: &ImportContext<'_>,
) -> Result<Source<'a>, ImportError> {
    let (_, target) = reference(element, doc)?;
    source::read_with(target, budget, ctx, |id| doc.get(id))
}

fn scalar_lane(source: &Source<'_>, name: &str) -> Result<usize, ImportError> {
    source
        .lane(name)?
        .or_else(|| (source.width() == 1).then_some(0))
        .ok_or_else(|| invalid(format_args!("source is missing scalar {name} data")))
}

fn checkpoint(index: usize, ctx: &ImportContext<'_>) -> Result<(), ImportError> {
    if index.is_multiple_of(1024) {
        ctx.check_cancelled()?;
    }
    Ok(())
}
