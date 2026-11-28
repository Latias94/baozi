use baozi_import::{DecodeBudget, ImportContext, ImportError};

use crate::invalid;
use crate::tree::{FbxNode, Parsed};

#[derive(Clone, Copy)]
pub(crate) struct Object<'tree, 'source> {
    pub(crate) id: i64,
    pub(crate) element: &'tree FbxNode<'source>,
}

impl<'tree, 'source> Object<'tree, 'source> {
    pub(crate) fn kind(self) -> &'tree str {
        self.element.name
    }

    pub(crate) fn subtype(self) -> &'tree str {
        self.element.text(2).unwrap_or("")
    }

    pub(crate) fn name(self) -> Option<&'tree str> {
        let name = self.element.text(1)?;
        let kind = self.kind();
        let stripped = if let Some((name, _)) = name.split_once("\0\u{1}") {
            name
        } else if let Some((class, name)) = name.split_once("::")
            && (class == kind
                || matches!(
                    (class, kind),
                    ("AnimStack", "AnimationStack")
                        | ("AnimLayer", "AnimationLayer")
                        | ("AnimCurve", "AnimationCurve")
                        | ("AnimCurveNode", "AnimationCurveNode")
                        | ("SubDeformer", "Deformer")
                ))
        {
            name
        } else {
            return Some(name);
        };
        (!stripped.is_empty()).then_some(stripped)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Link<'tree> {
    pub(crate) source: i64,
    pub(crate) target: i64,
    pub(crate) property: Option<&'tree str>,
}

struct Template<'tree, 'source> {
    kind: &'tree str,
    name: &'tree str,
    element: &'tree FbxNode<'source>,
}

pub(crate) struct Document<'tree, 'source> {
    pub(crate) version: u32,
    nodes: &'tree [FbxNode<'source>],
    objects: Vec<Object<'tree, 'source>>,
    objects_by_id: Vec<usize>,
    links: Vec<Link<'tree>>,
    links_by_source: Vec<usize>,
    links_by_target: Vec<usize>,
    templates: Vec<Template<'tree, 'source>>,
}

impl<'tree, 'source> Document<'tree, 'source> {
    pub(crate) fn read(
        parsed: &'tree Parsed<'source>,
        budget: &DecodeBudget,
        context: &mut ImportContext<'_>,
    ) -> Result<Self, ImportError> {
        let root = |name| parsed.nodes.iter().find(|node| node.name == name);
        let records = root("Objects").map_or(&[][..], |node| node.children.as_slice());
        let mut objects = budget.array(records.len(), "FBX objects")?;
        for record in records {
            context.check_cancelled()?;
            let id = record.integer(0).ok_or_else(|| {
                invalid(format_args!(
                    "{} object has no signed 64-bit ID",
                    record.name
                ))
            })?;
            if id == 0 {
                return Err(invalid("object ID zero is reserved for the scene root"));
            }
            objects.push(Object {
                id,
                element: record,
            });
        }
        let objects_by_id = ordering(objects.len(), budget, context, |i| (objects[i].id, i))?;
        if objects_by_id
            .windows(2)
            .any(|ids| objects[ids[0]].id == objects[ids[1]].id)
        {
            return Err(invalid("duplicate object ID"));
        }

        let records = root("Connections").map_or(&[][..], |node| node.children.as_slice());
        let mut links = budget.array(records.len(), "FBX links")?;
        for record in records {
            context.check_cancelled()?;
            if !matches!(record.name, "C" | "Connect") {
                continue;
            }
            let property = match record.text(0) {
                Some("OO") => None,
                Some("OP") => Some(
                    record
                        .text(3)
                        .ok_or_else(|| invalid("unnamed connection property"))?,
                ),
                Some("PP" | "PO") => continue,
                _ => return Err(invalid("invalid connection kind")),
            };
            let source = record
                .integer(1)
                .ok_or_else(|| invalid("missing connection source ID"))?;
            let target = record
                .integer(2)
                .ok_or_else(|| invalid("missing connection target ID"))?;
            links.push(Link {
                source,
                target,
                property,
            });
        }
        let links_by_source = ordering(links.len(), budget, context, |i| (links[i].source, i))?;
        let links_by_target = ordering(links.len(), budget, context, |i| (links[i].target, i))?;

        let mut templates = Vec::new();
        if let Some(definitions) = root("Definitions") {
            for object_type in definitions.children_named("ObjectType") {
                context.check_cancelled()?;
                let Some(kind) = object_type.text(0) else {
                    continue;
                };
                for element in object_type.children_named("PropertyTemplate") {
                    if let Some(name) = element.text(0) {
                        crate::tree::push(
                            &mut templates,
                            Template {
                                kind,
                                name,
                                element,
                            },
                            context,
                        )?;
                    }
                }
            }
            templates.sort_unstable_by(|a, b| (a.kind, a.name).cmp(&(b.kind, b.name)));
        }
        let doc = Self {
            version: parsed.version,
            nodes: &parsed.nodes,
            objects,
            objects_by_id,
            links,
            links_by_source,
            links_by_target,
            templates,
        };
        doc.check_links(context)?;
        Ok(doc)
    }

    fn check_links(&self, context: &mut ImportContext<'_>) -> Result<(), ImportError> {
        // A few writers leave links to deleted objects. Those links have no effect on ownership.
        for link in &self.links {
            context.check_cancelled()?;
            if self.object(link.source).is_none()
                || (link.target != 0 && self.object(link.target).is_none())
            {
                context.recover(
                    "fbx.dangling_connection",
                    format!(
                        "FBX connection {} -> {} references an unknown object",
                        link.source, link.target
                    ),
                    None,
                )?;
            }
        }
        Ok(())
    }

    pub(crate) fn root(&self, name: &str) -> Option<&'tree FbxNode<'source>> {
        self.nodes.iter().find(|node| node.name == name)
    }

    pub(crate) fn creator(&self) -> Option<&'tree str> {
        self.root("FBXHeaderExtension")
            .and_then(|node| node.child("Creator"))
            .or_else(|| self.root("Creator"))
            .and_then(|node| node.text(0))
    }

    pub(crate) fn objects<'a>(
        &'a self,
        kind: &'a str,
    ) -> impl Iterator<Item = Object<'tree, 'source>> + 'a {
        self.objects
            .iter()
            .copied()
            .filter(move |object| object.kind() == kind)
    }

    pub(crate) fn object(&self, id: i64) -> Option<Object<'tree, 'source>> {
        let index = self
            .objects_by_id
            .binary_search_by_key(&id, |&i| self.objects[i].id)
            .ok()?;
        Some(self.objects[self.objects_by_id[index]])
    }

    pub(crate) fn incoming(&self, target: i64) -> impl Iterator<Item = Link<'tree>> + '_ {
        let keys = &self.links_by_target;
        let range = equal_range(keys, target, |i| self.links[i].target);
        keys[range].iter().map(|&i| self.links[i])
    }

    pub(crate) fn outgoing(&self, source: i64) -> impl Iterator<Item = Link<'tree>> + '_ {
        let keys = &self.links_by_source;
        let range = equal_range(keys, source, |i| self.links[i].source);
        keys[range].iter().map(|&i| self.links[i])
    }

    pub(crate) fn template(
        &self,
        kind: &str,
        name: Option<&str>,
    ) -> Option<&'tree FbxNode<'source>> {
        let first = self.templates.partition_point(|entry| entry.kind < kind);
        let remaining = self.templates.get(first..)?;
        let index = name.map_or(0, |name| {
            remaining.partition_point(|entry| entry.kind == kind && entry.name < name)
        });
        let entry = remaining.get(index)?;
        (entry.kind == kind && name.is_none_or(|name| name == entry.name)).then_some(entry.element)
    }
}

fn equal_range(keys: &[usize], find: i64, key: impl Fn(usize) -> i64) -> std::ops::Range<usize> {
    let start = keys.partition_point(|&i| key(i) < find);
    start..start + keys[start..].partition_point(|&i| key(i) == find)
}

fn ordering<T: Ord>(
    count: usize,
    budget: &DecodeBudget,
    context: &ImportContext<'_>,
    key: impl Fn(usize) -> T,
) -> Result<Vec<usize>, ImportError> {
    context.check_cancelled()?;
    let mut indices = budget.array(count, "FBX object or link order")?;
    indices.extend(0..count);
    indices.sort_unstable_by_key(|&i| key(i));
    context.check_cancelled()?;
    Ok(indices)
}
