use std::{collections::HashMap, iter};

use baozi_core::{AuthoredTransform, Mat4, Quat, Vec3};
use baozi_import::{ImportContext, ImportError};

use crate::{build::reserve_map, numbers::floats, orientation, push, xml::Element};

use super::{at, document::Compiler, location};

const TEMPLATE_NAMES: [&str; 9] = [
    "body", "geom", "joint", "site", "camera", "light", "mesh", "material", "texture",
];

struct Class<'a> {
    templates: [Vec<&'a Element>; TEMPLATE_NAMES.len()],
    parent: Option<&'a str>,
}

pub(super) struct Defaults<'a> {
    classes: HashMap<&'a str, Class<'a>>,
    main: &'a str,
}

impl<'a> Defaults<'a> {
    pub(super) fn read(model: &'a Element, ctx: &ImportContext<'_>) -> Result<Self, ImportError> {
        let main = model
            .child("default")
            .and_then(|element| element.attr("class"))
            .unwrap_or("main");
        let mut classes: HashMap<&'a str, Class<'a>> = HashMap::new();
        let mut pending = Vec::new();
        for element in model
            .children
            .iter()
            .rev()
            .filter(|element| element.name == "default")
        {
            let unnamed = element.attr("class").is_none();
            let name = element.attr("class").unwrap_or(main);
            push(
                &mut pending,
                (element, name, (name != main).then_some(main), unnamed),
                ctx,
            )?;
        }
        while let Some((definition, name, parent, unnamed_root)) = pending.pop() {
            ctx.check_cancelled()?;
            if name.is_empty() {
                return Err(at(definition, "MJCF default class name is empty"));
            }
            let merge_main = unnamed_root && name == main && classes.contains_key(name);
            if !merge_main && classes.contains_key(name) {
                return Err(at(
                    definition,
                    format_args!("duplicate or cyclic MJCF default class {name}"),
                ));
            }
            let mut templates: [Vec<&'a Element>; TEMPLATE_NAMES.len()] =
                std::array::from_fn(|_| Vec::new());
            for child in &definition.children {
                ctx.check_cancelled()?;
                if child.name == "default" {
                    let child_name = child
                        .attr("class")
                        .ok_or_else(|| at(child, "nested MJCF default requires a class name"))?;
                    push(&mut pending, (child, child_name, Some(name), false), ctx)?;
                } else if let Some(index) = template_index(&child.name) {
                    push(&mut templates[index], child, ctx)?;
                }
            }
            if merge_main {
                let existing = classes.get_mut(name).expect("checked main default class");
                for (dst, src) in existing.templates.iter_mut().zip(templates) {
                    for element in src {
                        push(dst, element, ctx)?;
                    }
                }
            } else {
                reserve_map(&mut classes, ctx)?;
                classes.insert(name, Class { templates, parent });
            }
        }
        Ok(Self { classes, main })
    }

    pub(super) fn child_class(
        &self,
        element: &'a Element,
        inherited: Option<&'a str>,
    ) -> Result<Option<&'a str>, ImportError> {
        if let Some(name) = element.attr("childclass") {
            self.class(element, name)?;
            Ok(Some(name))
        } else {
            Ok(inherited)
        }
    }

    pub(super) fn attributes(
        &'a self,
        element: &'a Element,
        inherited: Option<&'a str>,
    ) -> Result<Attributes<'a>, ImportError> {
        let name = element.attr("class").or(inherited).unwrap_or(self.main);
        Ok(Attributes {
            element,
            defaults: self,
            class: self.class(element, name)?,
            template: template_index(&element.name),
        })
    }

    fn class(&self, element: &Element, name: &str) -> Result<Option<&Class<'a>>, ImportError> {
        let class = self.classes.get(name);
        if class.is_none() && name != self.main {
            return Err(at(
                element,
                format_args!("unknown MJCF default class {name}"),
            ));
        }
        Ok(class)
    }
}

fn template_index(name: &str) -> Option<usize> {
    TEMPLATE_NAMES.iter().position(|&template| template == name)
}

#[derive(Clone, Copy)]
pub(super) struct Attributes<'a> {
    pub(super) element: &'a Element,
    defaults: &'a Defaults<'a>,
    class: Option<&'a Class<'a>>,
    template: Option<usize>,
}

impl<'a> Attributes<'a> {
    pub(super) fn layers(&self) -> impl Iterator<Item = &'a Element> + '_ {
        let classes = iter::successors(self.class, |class| {
            class
                .parent
                .and_then(|name| self.defaults.classes.get(name))
        });
        iter::once(self.element).chain(classes.flat_map(|class| {
            self.template
                .map(|index| class.templates[index].as_slice())
                .unwrap_or(&[])
                .iter()
                .rev()
                .copied()
        }))
    }

    pub(super) fn declaration(&self, name: &str) -> Option<(&'a Element, &'a str)> {
        self.layers()
            .find_map(|element| element.attr(name).map(|value| (element, value)))
    }

    pub(super) fn attr(&self, name: &str) -> Option<&'a str> {
        self.declaration(name).map(|(_, value)| value)
    }

    pub(super) fn parse<T>(
        &self,
        name: &str,
        parse: impl FnOnce(&str) -> Result<T, ImportError>,
    ) -> Result<Option<T>, ImportError> {
        self.declaration(name)
            .map(|(element, value)| {
                parse(value).map_err(|error| error.with_location(location(element)))
            })
            .transpose()
    }
}

pub(super) struct Pose {
    pub(super) rigid: RigidPose,
    pub(super) segment_length: Option<f32>,
}

impl Pose {
    pub(super) fn read(
        attributes: Attributes<'_>,
        compiler: Compiler<'_>,
    ) -> Result<Self, ImportError> {
        let mut translation = None;
        let mut rotation = None;
        for layer in attributes.layers() {
            if matches!(attributes.element.name.as_str(), "geom" | "site")
                && translation.is_none()
                && rotation.is_none()
                && let Some(value) = layer.attr("fromto")
            {
                let (center, length, orientation) = floats(value)
                    .and_then(orientation::fromto)
                    .map_err(|error| error.with_location(location(layer)))?;
                return Ok(Self {
                    rigid: RigidPose::new(center, orientation),
                    segment_length: Some(length),
                });
            }
            if translation.is_none()
                && let Some(value) = layer.attr("pos")
            {
                translation = Some(Vec3::from(
                    floats(value).map_err(|error| error.with_location(location(layer)))?,
                ));
            }
            if rotation.is_none() {
                rotation = read_rotation(layer, compiler)?;
            }
            if translation.is_some() && rotation.is_some() {
                break;
            }
        }
        Ok(Self {
            rigid: RigidPose::new(
                translation.unwrap_or(Vec3::ZERO),
                rotation.unwrap_or(Quat::IDENTITY),
            ),
            segment_length: None,
        })
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct RigidPose {
    translation: Vec3,
    rotation: Quat,
}

impl RigidPose {
    pub(super) const IDENTITY: Self = Self::new(Vec3::ZERO, Quat::IDENTITY);

    pub(super) const fn new(translation: Vec3, rotation: Quat) -> Self {
        Self {
            translation,
            rotation,
        }
    }

    pub(super) fn compose(self, local: Self, element: &Element) -> Result<Self, ImportError> {
        if self == Self::IDENTITY {
            return Ok(local);
        }
        let parent = Mat4::from_trs(self.translation, self.rotation, Vec3::ONE);
        let translation = parent.transform_point3(local.translation);
        if !translation.is_finite() {
            return Err(at(
                element,
                "composed MJCF frame position exceeds the finite range",
            ));
        }
        let rotation = (self.rotation * local.rotation)
            .normalize()
            .ok_or_else(|| at(element, "composed MJCF frame orientation is invalid"))?;
        Ok(Self::new(translation, rotation))
    }

    pub(super) fn authored(self) -> AuthoredTransform {
        AuthoredTransform::Trs {
            translation: self.translation,
            rotation: self.rotation,
            scale: Vec3::ONE,
        }
    }

    pub(super) fn rotation(self) -> Quat {
        self.rotation
    }
}

fn read_rotation(layer: &Element, compiler: Compiler<'_>) -> Result<Option<Quat>, ImportError> {
    let mut authored = ["quat", "euler", "axisangle", "xyaxes", "zaxis"]
        .into_iter()
        .filter_map(|name| layer.attr(name).map(|value| (name, value)));
    let Some((name, value)) = authored.next() else {
        return Ok(None);
    };
    if authored.next().is_some() {
        return Err(at(
            layer,
            "multiple MJCF orientation attributes on the same element",
        ));
    }
    let rotation = match name {
        "quat" => floats(value).and_then(orientation::quat),
        "euler" => floats(value)
            .and_then(|angles| orientation::euler(angles, compiler.eulerseq, compiler.degrees)),
        "axisangle" => {
            floats(value).and_then(|rotation| orientation::axisangle(rotation, compiler.degrees))
        }
        "xyaxes" => floats(value).and_then(orientation::xyaxes),
        _ => floats(value).and_then(orientation::zaxis),
    };
    rotation
        .map(Some)
        .map_err(|error| error.with_location(location(layer)))
}
