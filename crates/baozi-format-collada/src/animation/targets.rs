use std::collections::HashMap;

use baozi_core::{MeshInstanceId, NodeId};
use baozi_import::{DecodeBudget, ImportContext, ImportError, ImportLimits};

use crate::{
    fragment, invalid, push, reserve_map,
    scene::{MorphPlacement, NodePlacement},
    transform::{Kind, Transform},
    xml::{Document, Element},
};

#[derive(Clone, Copy)]
pub(super) enum Selector {
    Whole,
    Axis(usize),
    Angle,
    Index(usize),
    Matrix(usize, usize),
}

impl Selector {
    pub(super) fn lanes(
        self,
        kind: Option<Kind>,
        width: usize,
        curve_width: usize,
    ) -> Result<(usize, usize), ImportError> {
        let range = match (kind, self) {
            (_, Self::Whole) => (0, width),
            (Some(Kind::Translate | Kind::Scale | Kind::Rotate), Self::Axis(index))
            | (Some(Kind::Translate | Kind::Scale | Kind::Rotate) | None, Self::Index(index)) => {
                (index, 1)
            }
            (Some(Kind::Rotate), Self::Angle) => (3, 1),
            (Some(Kind::Matrix), Self::Matrix(column, row)) if column < 4 && row < 4 => {
                (4 * row + column, 1)
            }
            _ => return Err(invalid("animation selector does not address this property")),
        };
        if range.1 != curve_width || range.0 >= width {
            return Err(invalid(
                "animation OUTPUT width or component index does not match its target",
            ));
        }
        Ok(range)
    }
}

pub(super) enum Target<'a> {
    Node {
        anchor: Element<'a>,
        steps: Vec<usize>,
        owner: Element<'a>,
        slot: Element<'a>,
        selector: Selector,
    },
    Morph {
        id: &'a str,
        selector: Selector,
    },
}

struct Scope<'a> {
    elements: Vec<ScopedElement<'a>>,
    next_level: usize,
    sids: HashMap<&'a str, SidMatch>,
}

#[derive(Clone, Copy)]
struct ScopedElement<'a> {
    element: Element<'a>,
    parent: usize,
}

struct SidMatch {
    row: usize,
    ambiguous: bool,
}

impl<'a> Scope<'a> {
    fn new(root: Element<'a>, ctx: &ImportContext<'_>) -> Result<Self, ImportError> {
        let mut elements = Vec::new();
        push(
            &mut elements,
            ScopedElement {
                element: root,
                parent: 0,
            },
            ctx,
        )?;
        Ok(Self {
            elements,
            next_level: 0,
            sids: HashMap::new(),
        })
    }

    fn find(
        &mut self,
        doc: &'a Document<'a>,
        sid: &str,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<ScopedElement<'a>, ImportError> {
        // Finish each level before using its matches. Later lookups reuse the same frontier.
        while !self.sids.contains_key(sid) && self.next_level < self.elements.len() {
            let level_start = self.elements.len();
            for parent in self.next_level..level_start {
                ctx.check_cancelled()?;
                for element in self.elements[parent].element.children() {
                    ctx.check_cancelled()?;
                    let row = self.elements.len();
                    push(&mut self.elements, ScopedElement { element, parent }, ctx)?;
                    let name = element.attr("sid").or_else(|| {
                        if element.name() == "instance_node" {
                            instance(doc, element).and_then(|node| node.attr("sid"))
                        } else {
                            None
                        }
                    });
                    if let Some(name) = name {
                        if let Some(hit) = self.sids.get_mut(name) {
                            hit.ambiguous |= hit.row >= level_start;
                        } else {
                            reserve_map(&mut self.sids, budget, "COLLADA scoped animation SIDs")?;
                            self.sids.insert(
                                name,
                                SidMatch {
                                    row,
                                    ambiguous: false,
                                },
                            );
                        }
                    }
                }
            }
            self.next_level = level_start;
        }
        match self.sids.get(sid) {
            Some(hit) if !hit.ambiguous => Ok(self.elements[hit.row]),
            Some(_) => Err(invalid("animation SID is ambiguous in its scope")),
            None => Err(invalid("animation SID does not exist in its scope")),
        }
    }
}

pub(super) struct Addresses<'a> {
    doc: &'a Document<'a>,
    scopes: HashMap<usize, Scope<'a>>,
    morphs: HashMap<usize, Option<MorphNames<'a>>>,
}

impl<'a> Addresses<'a> {
    pub(super) fn new(doc: &'a Document<'a>) -> Self {
        Self {
            doc,
            scopes: HashMap::new(),
            morphs: HashMap::new(),
        }
    }

    pub(super) fn target(
        &mut self,
        address: &'a str,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<Target<'a>, ImportError> {
        let (path, property) = address.rsplit_once('/').unwrap_or(("", address));
        let (sid, selector) = property_selector(property)?;
        if path.is_empty() {
            return match self.doc.get(sid) {
                Some(element) if matches!(element.name(), "source" | "float_array") => {
                    Ok(Target::Morph { id: sid, selector })
                }
                _ => Err(invalid("unsupported direct COLLADA animation target")),
            };
        }

        let mut components = path.split('/');
        let id = components.next().expect("nonempty SID path");
        let anchor = self
            .doc
            .get(id)
            .ok_or_else(|| invalid("animation target ID does not exist"))?;
        if anchor.name() == "controller" {
            if !self.morphs.contains_key(&anchor.index()) {
                let names = morph_names(self.doc, anchor, ctx)?;
                reserve_map(
                    &mut self.morphs,
                    budget,
                    "COLLADA addressed morph controllers",
                )?;
                self.morphs.insert(anchor.index(), names);
            }
            let names = self.morphs[&anchor.index()].as_ref();
            let inner = components.next();
            if names.is_some_and(|names| {
                inner.is_none_or(|inner| inner == "morph" || Some(inner) == names.morph_sid)
                    && components.next().is_none()
                    && (matches!(sid, "weights" | "morph-weights")
                        || names.aliases().any(|alias| alias == sid))
            }) {
                return Ok(Target::Morph { id, selector });
            }
            return Err(invalid("unsupported controller animation target"));
        }
        if !matches!(anchor.name(), "node" | "visual_scene") {
            return Err(invalid("unsupported COLLADA animation target ID type"));
        }

        let mut scope = anchor;
        let mut steps = Vec::new();
        for sid in components {
            let (edge, _) = self.scoped(scope, sid, &mut steps, budget, ctx)?;
            scope = match edge.name() {
                "node" => edge,
                // Follow the reference once its edge has been selected in the XML scope.
                "instance_node" => instance(self.doc, edge)
                    .ok_or_else(|| invalid("unresolved animated instance_node"))?,
                _ => return Err(invalid("animation SID path steps must address nodes")),
            };
            push_edge(&mut steps, edge, ctx)?;
        }
        let (slot, owner) = self.scoped(scope, sid, &mut steps, budget, ctx)?;
        if owner.name() != "node"
            || !matches!(slot.name(), "translate" | "scale" | "rotate" | "matrix")
        {
            return Err(invalid("unsupported COLLADA animation property"));
        }
        Ok(Target::Node {
            anchor,
            steps,
            owner,
            slot,
            selector,
        })
    }

    fn scoped(
        &mut self,
        scope: Element<'a>,
        sid: &str,
        steps: &mut Vec<usize>,
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<(Element<'a>, Element<'a>), ImportError> {
        ctx.check_cancelled()?;
        let index = scope.index();
        if !self.scopes.contains_key(&index) {
            reserve_map(&mut self.scopes, budget, "COLLADA animation SID scopes")?;
            self.scopes.insert(index, Scope::new(scope, ctx)?);
        }
        let search = self.scopes.get_mut(&index).expect("initialized SID scope");
        let found = search.find(self.doc, sid, budget, ctx)?;
        let from = steps.len();
        let mut parent = found.parent;
        while parent != 0 {
            let entry = search.elements[parent];
            if entry.element.name() != "node" {
                return Err(invalid("animation SID path steps must address nodes"));
            }
            push_edge(steps, entry.element, ctx)?;
            parent = entry.parent;
        }
        steps[from..].reverse();
        Ok((found.element, search.elements[found.parent].element))
    }
}

fn push_edge(
    steps: &mut Vec<usize>,
    edge: Element<'_>,
    ctx: &ImportContext<'_>,
) -> Result<(), ImportError> {
    ctx.check_cancelled()?;
    ImportLimits::check_count(
        "COLLADA animation SID path depth",
        steps.len() + 1,
        ctx.limits().max_depth,
    )?;
    push(steps, edge.index(), ctx)
}

fn instance<'a>(doc: &'a Document<'a>, edge: Element<'a>) -> Option<Element<'a>> {
    let id = fragment(edge.attr("url")?).ok()?;
    doc.get(id).filter(|node| node.name() == "node")
}

fn property_selector(property: &str) -> Result<(&str, Selector), ImportError> {
    let (sid, selector) = if let Some(start) = property.find('(') {
        let (first, rest) = index_selector(&property[start..])?;
        let selector = if rest.is_empty() {
            Selector::Index(first)
        } else {
            let (second, tail) = index_selector(rest)?;
            if !tail.is_empty() {
                return Err(invalid("too many indices in animation selector"));
            }
            Selector::Matrix(first, second)
        };
        (&property[..start], selector)
    } else if let Some(sid) = property.strip_suffix(".ANGLE") {
        (sid, Selector::Angle)
    } else if let Some((sid, axis)) = property.rsplit_once('.') {
        match axis {
            "X" => (sid, Selector::Axis(0)),
            "Y" => (sid, Selector::Axis(1)),
            "Z" => (sid, Selector::Axis(2)),
            _ => (property, Selector::Whole),
        }
    } else {
        (property, Selector::Whole)
    };
    if sid.is_empty() {
        return Err(invalid("animation target property is empty"));
    }
    Ok((sid, selector))
}

fn index_selector(text: &str) -> Result<(usize, &str), ImportError> {
    text.strip_prefix('(')
        .and_then(|text| text.split_once(')'))
        .and_then(|(index, rest)| {
            index
                .bytes()
                .all(|byte| byte.is_ascii_digit())
                .then_some(())?;
            Some((index.parse().ok()?, rest))
        })
        .ok_or_else(|| invalid("invalid COLLADA animation array selector"))
}

struct MorphNames<'a> {
    morph_sid: Option<&'a str>,
    weights_id: &'a str,
    weights_sid: Option<&'a str>,
    array_id: Option<&'a str>,
}

impl<'a> MorphNames<'a> {
    fn aliases(&self) -> impl Iterator<Item = &'a str> + '_ {
        [Some(self.weights_id), self.weights_sid, self.array_id]
            .into_iter()
            .flatten()
    }
}

fn morph_names<'a>(
    doc: &'a Document<'a>,
    controller: Element<'a>,
    ctx: &ImportContext<'_>,
) -> Result<Option<MorphNames<'a>>, ImportError> {
    let Some(morph) = controller.child("morph") else {
        return Ok(None);
    };
    let Some(targets) = morph.child("targets") else {
        return Ok(None);
    };
    for input in targets.children_named("input") {
        ctx.check_cancelled()?;
        if input.attr("semantic") != Some("MORPH_WEIGHT") {
            continue;
        }
        let Some(id) = input.attr("source").and_then(|url| fragment(url).ok()) else {
            break;
        };
        let Some(weights) = doc.get(id).filter(|source| source.name() == "source") else {
            break;
        };
        let array_id = weights
            .child("technique_common")
            .and_then(|common| common.child("accessor"))
            .and_then(|accessor| accessor.attr("source"))
            .and_then(|url| fragment(url).ok());
        return Ok(Some(MorphNames {
            morph_sid: morph.attr("sid"),
            weights_id: id,
            weights_sid: weights.attr("sid"),
            array_id,
        }));
    }
    Ok(None)
}

#[derive(Clone, Copy)]
pub(super) enum Binding {
    Node(NodeId, Transform, Selector),
    Morph(MeshInstanceId, Selector),
}

pub(super) struct Placements<'a, 's> {
    nodes: &'s [NodePlacement<'a>],
    by_source: HashMap<usize, Vec<usize>>,
    by_edge: HashMap<(Option<usize>, usize), usize>,
    slots: HashMap<(usize, usize), usize>,
    morphs: HashMap<&'a str, Vec<MeshInstanceId>>,
}

impl<'a, 's> Placements<'a, 's> {
    pub(super) fn new(
        doc: &'a Document<'a>,
        nodes: &'s [NodePlacement<'a>],
        morphs: &[MorphPlacement<'a>],
        budget: &DecodeBudget,
        ctx: &ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let mut result = Self {
            nodes,
            by_source: HashMap::new(),
            by_edge: HashMap::new(),
            slots: HashMap::new(),
            morphs: HashMap::new(),
        };
        for (index, placement) in nodes.iter().enumerate() {
            ctx.check_cancelled()?;
            let source = placement.source.index();
            reserve_map(
                &mut result.by_source,
                budget,
                "COLLADA animated node placements",
            )?;
            push(result.by_source.entry(source).or_default(), index, ctx)?;
            let edge = placement.instance.map_or(source, Element::index);
            reserve_map(
                &mut result.by_edge,
                budget,
                "COLLADA animated placement edges",
            )?;
            result.by_edge.insert((placement.parent, edge), index);
            for (slot_index, slot) in placement.slots.iter().enumerate() {
                ctx.check_cancelled()?;
                reserve_map(
                    &mut result.slots,
                    budget,
                    "COLLADA animated transform slots",
                )?;
                result
                    .slots
                    .insert((index, slot.source.index()), slot_index);
            }
        }
        let mut names = HashMap::new();
        for placement in morphs {
            ctx.check_cancelled()?;
            if !names.contains_key(placement.id) {
                let aliases = doc
                    .get(placement.id)
                    .map(|controller| morph_names(doc, controller, ctx))
                    .transpose()?
                    .flatten();
                reserve_map(&mut names, budget, "COLLADA morph source aliases")?;
                names.insert(placement.id, aliases);
            }
            let aliases = names[placement.id].as_ref();
            for id in std::iter::once(placement.id).chain(aliases.into_iter().flat_map(|names| {
                [Some(names.weights_id), names.array_id]
                    .into_iter()
                    .flatten()
            })) {
                reserve_map(
                    &mut result.morphs,
                    budget,
                    "COLLADA animated morph placements",
                )?;
                let entries = result.morphs.entry(id).or_default();
                if entries.last() != Some(&placement.instance) {
                    push(entries, placement.instance, ctx)?;
                }
            }
        }
        Ok(result)
    }

    pub(super) fn bind(
        &self,
        target: &Target<'_>,
        ctx: &ImportContext<'_>,
    ) -> Result<Vec<Binding>, ImportError> {
        let mut bindings = Vec::new();
        match target {
            Target::Node {
                anchor,
                steps,
                slot,
                selector,
                ..
            } => {
                let mut bind = |start, steps: &[usize]| -> Result<(), ImportError> {
                    let mut index = start;
                    for &edge in steps {
                        ctx.check_cancelled()?;
                        let Some(&next) = self.by_edge.get(&(Some(index), edge)) else {
                            return Ok(());
                        };
                        index = next;
                    }
                    if let Some(&slot_index) = self.slots.get(&(index, slot.index())) {
                        let slot = &self.nodes[index].slots[slot_index];
                        push(
                            &mut bindings,
                            Binding::Node(slot.node, slot.transform, *selector),
                            ctx,
                        )?;
                    }
                    Ok(())
                };
                if anchor.name() == "visual_scene" {
                    if let Some((&first, rest)) = steps.split_first()
                        && let Some(&index) = self.by_edge.get(&(None, first))
                    {
                        bind(index, rest)?;
                    }
                } else if let Some(places) = self.by_source.get(&anchor.index()) {
                    for &index in places {
                        ctx.check_cancelled()?;
                        bind(index, steps)?;
                    }
                }
            }
            Target::Morph { id, selector } => {
                if let Some(places) = self.morphs.get(id) {
                    for &instance in places {
                        push(&mut bindings, Binding::Morph(instance, *selector), ctx)?;
                    }
                }
            }
        }
        Ok(bindings)
    }
}
