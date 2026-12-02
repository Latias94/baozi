//! Bind FBX stack, layer, curve-node and curve connections to animation targets.
//! Object links establish membership, while property links select transform
//! lanes, blend-shape channels or layer weights.

use baozi_core::MeshId;
use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::{
    deform::{MorphBinding, MorphInbetween},
    document::{Document, Object},
    invalid,
    properties::PropertySet,
    scene::Models,
    tree::{FbxNode, push},
};

use super::{
    TimeRange,
    curve::Curve,
    layers::{Controls, Layer, LayerSource, WeightSource},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Component {
    Translation,
    Rotation,
    Scale,
}

impl Component {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "Lcl Translation" => Self::Translation,
            "Lcl Rotation" => Self::Rotation,
            "Lcl Scaling" => Self::Scale,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Target {
    Node(i64, Component),
    Morph(MeshId, u32),
}

pub(super) struct Binding<'a, 'tree, 'src, T = Target> {
    pub(super) target: T,
    pub(super) layer: usize,
    pub(super) props: PropertySet<'tree, 'src>,
    pub(super) curves: [Option<&'a Curve>; 3],
    pub(super) inbetween: Option<MorphInbetween>,
    id: i64,
}

pub(super) struct MorphSource {
    channel: i64,
    keyed: bool,
    invalid_lane: bool,
}

pub(super) struct BoundStack<'a, 'tree, 'src> {
    pub(super) layers: Vec<Layer>,
    pub(super) nodes: Vec<Binding<'a, 'tree, 'src>>,
    pub(super) morphs: Vec<Binding<'a, 'tree, 'src, MorphSource>>,
    pub(super) range: TimeRange,
}

pub(crate) struct Source<'a, 'tree, 'src> {
    doc: &'a Document<'tree, 'src>,
    curves: Vec<(i64, Curve)>,
    takes: Vec<(&'tree str, &'tree FbxNode<'src>)>,
    ticks_per_second: f64,
}

impl<'a, 'tree, 'src> Source<'a, 'tree, 'src> {
    pub(crate) fn read(
        doc: &'a Document<'tree, 'src>,
        budget: &DecodeBudget,
        context: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let header = doc.root("FBXHeaderExtension");
        let number = |name| {
            header
                .and_then(|node| node.child(name))
                .and_then(|node| node.integer(0))
        };
        let ticks_per_second = if number("FBXHeaderVersion").is_some_and(|version| version >= 1004)
            && header
                .and_then(|node| node.child("OtherFlags"))
                .and_then(|node| node.child("TCDefinition"))
                .and_then(|node| node.integer(0))
                .is_some_and(|definition| definition != 127)
        {
            141_120_000.0
        } else {
            46_186_158_000.0
        };

        let mut curves = Vec::new();
        let mut takes = Vec::new();
        if doc.objects("AnimationStack").next().is_some() {
            for object in doc.objects("AnimationCurve") {
                context.check_cancelled()?;
                let curve = Curve::read(
                    object.element,
                    doc.version,
                    ticks_per_second,
                    budget,
                    context,
                )?;
                push(&mut curves, (object.id, curve), context)?;
            }
            curves.sort_unstable_by_key(|entry| entry.0);
            context.check_cancelled()?;
            if let Some(root) = doc.root("Takes") {
                for take in root.children_named("Take") {
                    context.check_cancelled()?;
                    if let Some(name) = take.text(0) {
                        push(&mut takes, (name, take), context)?;
                    }
                }
            }
            takes.sort_unstable_by_key(|&(name, _)| name);
        }
        context.check_cancelled()?;
        Ok(Self {
            doc,
            curves,
            takes,
            ticks_per_second,
        })
    }

    pub(super) fn stacks(&self) -> impl Iterator<Item = Object<'tree, 'src>> + '_ {
        self.doc.objects("AnimationStack")
    }

    pub(super) fn bind<'b>(
        &'b self,
        stack: Object<'tree, 'src>,
        models: &Models,
        budget: &DecodeBudget,
        context: &mut ImportContext<'_>,
    ) -> Result<BoundStack<'b, 'tree, 'src>, ImportError> {
        let mut layer_objects = Vec::new();
        for link in self
            .doc
            .incoming(stack.id)
            .filter(|link| link.property.is_none())
        {
            context.check_cancelled()?;
            if let Some(layer) = self
                .doc
                .object(link.source)
                .filter(|object| object.kind() == "AnimationLayer")
            {
                let index = layer_objects.len();
                push(&mut layer_objects, (index, layer), context)?;
            }
        }
        // Remove duplicate layer links without losing connection order,
        // which determines the base layer and subsequent accumulation order.
        layer_objects.sort_unstable_by_key(|(index, layer)| (layer.id, *index));
        layer_objects.dedup_by_key(|(_, layer)| layer.id);
        layer_objects.sort_unstable_by_key(|(index, _)| *index);

        let layer_template = self
            .doc
            .template("AnimationLayer", Some("FbxAnimLayer"))
            .or_else(|| self.doc.template("AnimationLayer", None));
        let mut controlled = budget.array(layer_objects.len(), "FBX animation layer controls")?;
        let mut solo = false;
        for (index, object) in layer_objects {
            context.check_cancelled()?;
            let props = PropertySet::new(object.element, layer_template);
            let controls = Controls::read(props)?;
            solo |= controls.active_solo();
            controlled.push((index, object, props, controls));
        }
        let mut inferred: Option<[i64; 2]> = None;
        let mut sources = Vec::new();
        let mut nodes = Vec::new();
        let mut morphs = Vec::new();
        let curve_template = self
            .doc
            .template("AnimationCurveNode", Some("FbxAnimCurveNode"))
            .or_else(|| self.doc.template("AnimationCurveNode", None));
        for (original_index, object, props, controls) in controlled {
            context.check_cancelled()?;
            if !controls.active(solo) {
                continue;
            }
            let index = sources.len();
            // Filtering muted or non-solo layers must not promote a later
            // layer to the base layer.
            let mut source = LayerSource::read(props, original_index == 0)?;
            let mut weight_inferred: Option<[i64; 2]> = None;
            if source.uses_weight() {
                source.weight =
                    self.weight(object.id, curve_template, &mut weight_inferred, context)?;
            }
            push(&mut sources, source, context)?;
            let nodes_before = nodes.len();
            let morphs_before = morphs.len();
            for link in self
                .doc
                .incoming(object.id)
                .filter(|link| link.property.is_none())
            {
                context.check_cancelled()?;
                let Some(value) = self
                    .doc
                    .object(link.source)
                    .filter(|object| object.kind() == "AnimationCurveNode")
                else {
                    continue;
                };
                let props = PropertySet::new(value.element, curve_template);
                let mut curves = None;
                for link in self.doc.outgoing(value.id) {
                    context.check_cancelled()?;
                    let Some(property) = link.property else {
                        continue;
                    };
                    if property == "Weight"
                        && self
                            .doc
                            .object(link.target)
                            .is_some_and(|object| object.kind() == "AnimationLayer")
                    {
                        continue;
                    }
                    let curves = match &mut curves {
                        Some(curves) => curves,
                        slot @ None => slot.insert(self.curves_for(
                            value,
                            "DeformPercent",
                            &mut inferred,
                            context,
                        )?),
                    };
                    if let Some(component) =
                        Component::parse(property).filter(|_| models.get(link.target).is_some())
                    {
                        if curves.invalid_axis {
                            recover_binding(context, value.id, "unexpected transform curve lane")?;
                            continue;
                        }
                        push(
                            &mut nodes,
                            Binding {
                                target: Target::Node(link.target, component),
                                layer: index,
                                props,
                                curves: curves.axes,
                                inbetween: None,
                                id: value.id,
                            },
                            context,
                        )?;
                    } else if property == "DeformPercent" {
                        push(
                            &mut morphs,
                            Binding {
                                target: MorphSource {
                                    channel: link.target,
                                    keyed: curves.keyed,
                                    invalid_lane: curves.invalid_scalar,
                                },
                                layer: index,
                                props,
                                curves: [curves.scalar, None, None],
                                inbetween: None,
                                id: value.id,
                            },
                            context,
                        )?;
                    } else if curves.keyed {
                        context.recover("fbx.animation_target", format!("FBX animation property {property} on object {} has no scene channel", link.target), None)?;
                    }
                }
            }
            if (nodes.len() > nodes_before || morphs.len() > morphs_before)
                && let Some([start, end]) = weight_inferred
            {
                inferred = Some(match inferred {
                    Some([lo, hi]) => [lo.min(start), hi.max(end)],
                    None => [start, end],
                });
            }
        }
        let range = self.range(stack, inferred, context)?;
        let mut layers = budget.array(sources.len(), "FBX animation layers")?;
        for source in sources {
            layers.push(source.project(range, budget, context)?);
        }
        order_bindings(&mut nodes);
        context.check_cancelled()?;
        Ok(BoundStack {
            layers,
            nodes,
            morphs,
            range,
        })
    }

    fn weight<'b>(
        &'b self,
        layer: i64,
        template: Option<&'tree FbxNode<'src>>,
        inferred: &mut Option<[i64; 2]>,
        context: &ImportContext<'_>,
    ) -> Result<WeightSource<'b>, ImportError> {
        let mut value: Option<Object<'tree, 'src>> = None;
        for link in self
            .doc
            .incoming(layer)
            .filter(|link| link.property == Some("Weight"))
        {
            context.check_cancelled()?;
            let Some(node) = self
                .doc
                .object(link.source)
                .filter(|object| object.kind() == "AnimationCurveNode")
            else {
                continue;
            };
            if value.is_some_and(|previous| previous.id != node.id) {
                return Ok(WeightSource::Unsupported(
                    "more than one curve node for layer Weight",
                ));
            }
            value = Some(node);
        }
        let Some(node) = value else {
            return Ok(WeightSource::Authored);
        };
        let curves = self.curves_for(node, "Weight", inferred, context)?;
        if curves.invalid_scalar {
            return Ok(WeightSource::Unsupported(
                "unexpected layer Weight curve lane",
            ));
        }
        let default = PropertySet::new(node.element, template)
            .number_any(&["d|Weight", "Weight", "d|X", "X", "d"])?;
        Ok(WeightSource::Curve(curves.scalar, default))
    }

    fn curves_for<'b>(
        &'b self,
        object: Object<'tree, 'src>,
        scalar_property: &str,
        bounds: &mut Option<[i64; 2]>,
        context: &ImportContext<'_>,
    ) -> Result<Curves<'b>, ImportError> {
        let mut result = Curves::default();
        for link in self.doc.incoming(object.id) {
            context.check_cancelled()?;
            let Ok(index) = self
                .curves
                .binary_search_by_key(&link.source, |entry| entry.0)
            else {
                continue;
            };
            let curve = &self.curves[index].1;
            let Some((first, last)) = curve.keys.first().zip(curve.keys.last()) else {
                continue;
            };
            let [min, max] = bounds.get_or_insert([first.tick, last.tick]);
            *min = (*min).min(first.tick);
            *max = (*max).max(last.tick);
            result.keyed = true;
            let property = link.property.unwrap_or("");
            let name = property.strip_prefix("d|").unwrap_or(property);
            // Exporters use X for some scalar curves too. Record ambiguity
            // separately for scalar and vector targets until binding picks one.
            match name {
                "X" => {
                    result.invalid_axis |= duplicate(&mut result.axes[0], curve);
                    result.invalid_scalar |= duplicate(&mut result.scalar, curve);
                }
                "Y" | "Z" => {
                    let lane = if name == "Y" { 1 } else { 2 };
                    result.invalid_axis |= duplicate(&mut result.axes[lane], curve);
                    result.invalid_scalar = true;
                }
                name if matches!(name, "d" | "") || name == scalar_property => {
                    result.invalid_axis = true;
                    result.invalid_scalar |= duplicate(&mut result.scalar, curve);
                }
                _ => {
                    result.invalid_axis = true;
                    result.invalid_scalar = true;
                }
            }
        }
        Ok(result)
    }

    fn range(
        &self,
        stack: Object<'tree, 'src>,
        inferred: Option<[i64; 2]>,
        context: &mut ImportContext<'_>,
    ) -> Result<TimeRange, ImportError> {
        let take = stack.name().and_then(|name| {
            let index = self.takes.partition_point(|&(taken, _)| taken < name);
            self.takes
                .get(index)
                .filter(|&&(taken, _)| taken == name)
                .map(|&(_, node)| node)
        });
        let props = PropertySet::new(stack.element, None);
        let mut declared = [None; 2];
        for (start, end, record) in [
            ("LocalStart", "LocalStop", "LocalTime"),
            ("ReferenceStart", "ReferenceStop", "ReferenceTime"),
        ] {
            let take = take.and_then(|node| node.child(record));
            let take_start = take.and_then(|node| node.integer(0));
            let take_end = take.and_then(|node| node.integer(1));
            if take.is_some() && (take_start.is_none() || take_end.is_none()) {
                return Err(invalid(
                    "FBX take time span must contain two signed tick times",
                ));
            }
            for (tick, (property, take_tick)) in declared
                .iter_mut()
                .zip([(start, take_start), (end, take_end)])
            {
                if tick.is_none() {
                    *tick = props.integer(property)?.or(take_tick);
                }
            }
            if declared.iter().all(Option::is_some) {
                break;
            }
        }
        let [mut start, mut end] = if declared == [None; 2] {
            inferred.unwrap_or([0, 0])
        } else {
            declared.map(|tick| tick.unwrap_or(0))
        };
        if start > end {
            context.recover(
                "fbx.animation_range",
                format!(
                    "FBX animation stack {} declares a reversed time span; used its key range",
                    stack.id
                ),
                None,
            )?;
            [start, end] = inferred.unwrap_or([0, 0]);
        }
        Ok(TimeRange {
            start,
            end,
            ticks_per_second: self.ticks_per_second,
        })
    }
}

pub(super) fn bind_morphs<'a, 'tree, 'src>(
    sources: Vec<Binding<'a, 'tree, 'src, MorphSource>>,
    morphs: &[&MorphBinding],
    context: &mut ImportContext<'_>,
) -> Result<Vec<Binding<'a, 'tree, 'src>>, ImportError> {
    let mut bindings = Vec::new();
    for source in sources {
        context.check_cancelled()?;
        let id = source.target.channel;
        // One DeformPercent track can drive several projected targets,
        // including targets at different in-between thresholds.
        let first = morphs.partition_point(|binding| binding.source < id);
        let len = morphs[first..].partition_point(|binding| binding.source == id);
        if len == 0 && source.target.keyed {
            recover_binding(
                context,
                source.id,
                "blend shape channel has no matching morph target",
            )?;
        } else if source.target.invalid_lane {
            recover_binding(context, source.id, "unexpected blend shape curve lane")?;
        } else {
            for morph in &morphs[first..first + len] {
                context.check_cancelled()?;
                push(
                    &mut bindings,
                    Binding {
                        target: Target::Morph(morph.mesh, morph.target_index),
                        layer: source.layer,
                        props: source.props,
                        curves: source.curves,
                        inbetween: morph.inbetween,
                        id: source.id,
                    },
                    context,
                )?;
            }
        }
    }
    order_bindings(&mut bindings);
    context.check_cancelled()?;
    Ok(bindings)
}

fn order_bindings(bindings: &mut Vec<Binding<'_, '_, '_>>) {
    bindings.sort_unstable_by_key(|binding| (binding.target, binding.layer, binding.id));
    bindings.dedup_by_key(|binding| (binding.target, binding.layer, binding.id));
}

#[derive(Default)]
struct Curves<'a> {
    axes: [Option<&'a Curve>; 3],
    scalar: Option<&'a Curve>,
    keyed: bool,
    invalid_axis: bool,
    invalid_scalar: bool,
}

fn duplicate<'a>(slot: &mut Option<&'a Curve>, curve: &'a Curve) -> bool {
    slot.replace(curve)
        .is_some_and(|previous| !std::ptr::eq(previous, curve))
}

fn recover_binding(
    context: &mut ImportContext<'_>,
    id: i64,
    reason: &str,
) -> Result<(), ImportError> {
    context.recover(
        "fbx.animation_binding",
        format!("FBX animation curve node {id}: {reason}; omitted binding"),
        None,
    )
}
