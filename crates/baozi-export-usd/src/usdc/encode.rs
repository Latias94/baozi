//! Plans the Crate specs, field sets, and value payloads for a typed USD layer.
//!
//! The structural table writer delta-codes integer columns and LZ4-compresses them.
//! The value body assigns offsets for attributes, list ops, and time samples.

use baozi_export::{ExportContext, ExportError};

use super::super::layer::{Field, Layer, Property, PropertyValue, Value};
use super::paths::identifier;
use super::tables::{SpecKind, Tables};
use super::values::{Body, Rep, SPECIFIER, TOKEN, VARIABILITY};
use super::{invalid, reserve};

pub(super) struct Plan<'a> {
    pub(super) body: Body<'a>,
    pub(super) tables: Tables<'a>,
}

impl<'a> Plan<'a> {
    pub(super) fn new(layer: &'a Layer, ctx: &ExportContext<'_>) -> Result<Self, ExportError> {
        ctx.check_cancelled()?;
        let mut plan = Self {
            body: Body::new(),
            tables: Tables::new(),
        };
        // Declare authored paths first so forward references resolve to the same interned IDs.
        let prim_paths = plan.declare_paths(layer, ctx)?;

        plan.tables.start_spec(0, SpecKind::Root)?;
        plan.metadata(&layer.metadata, ctx)?;
        plan.children(0, false, ctx)?;
        plan.tables.end_spec()?;

        for (prim, path) in layer.prims.iter().zip(prim_paths) {
            ctx.check_cancelled()?;
            plan.tables.start_spec(path, SpecKind::Prim)?;
            plan.field("specifier", Rep::inline(SPECIFIER, 0), ctx)?;
            plan.token_field("typeName", prim.schema, ctx)?;
            plan.metadata(&prim.metadata, ctx)?;
            plan.children(path, false, ctx)?;
            plan.children(path, true, ctx)?;
            plan.tables.end_spec()?;
            for property in &prim.properties {
                plan.property(path, property, ctx)?;
            }
        }
        Ok(plan)
    }

    fn declare_paths(
        &mut self,
        layer: &'a Layer,
        ctx: &ExportContext<'_>,
    ) -> Result<Vec<u32>, ExportError> {
        let mut prim_paths = Vec::new();
        reserve(&mut prim_paths, layer.prims.len())?;
        for prim in &layer.prims {
            ctx.check_cancelled()?;
            let parent = match prim.parent {
                Some(parent) => *prim_paths
                    .get(parent)
                    .ok_or_else(|| invalid("USDC parent must precede its child"))?,
                None => 0,
            };
            identifier(&prim.name, false, ctx)?;
            let name = self.tables.token(&prim.name, ctx)?;
            let path = self.tables.paths.define(parent, name as i32)?;
            prim_paths.push(path);
            for property in &prim.properties {
                identifier(&property.name, true, ctx)?;
                let name = self.tables.token(&property.name, ctx)?;
                // Crate path rows distinguish properties by negating their name token index.
                self.tables.paths.define(path, -(name as i32))?;
            }
        }
        Ok(prim_paths)
    }

    fn property(
        &mut self,
        parent: u32,
        property: &'a Property,
        ctx: &ExportContext<'_>,
    ) -> Result<(), ExportError> {
        ctx.check_cancelled()?;
        let name = self.tables.token(&property.name, ctx)?;
        let path = self.tables.paths.get(parent, -(name as i32))?;
        match &property.value {
            PropertyValue::Attribute {
                type_name,
                uniform,
                default,
                samples,
                connection,
            } => {
                self.tables.start_spec(path, SpecKind::Attribute)?;
                self.token_field("typeName", type_name, ctx)?;
                self.field(
                    "variability",
                    Rep::inline(VARIABILITY, u32::from(*uniform)),
                    ctx,
                )?;
                if let Some(value) = default {
                    let rep = self
                        .body
                        .attribute(value, type_name, &mut self.tables, ctx)?;
                    self.field("default", rep, ctx)?;
                }
                if !samples.is_empty() {
                    let rep = self
                        .body
                        .samples(samples, type_name, &mut self.tables, ctx)?;
                    self.field("timeSamples", rep, ctx)?;
                }
                if let Some(target) = connection {
                    let index = self.tables.target(target, true, ctx)?;
                    let rep = self.body.targets(vec![index])?;
                    self.field("connectionPaths", rep, ctx)?;
                }
            }
            PropertyValue::Relationship(targets) => {
                self.tables.start_spec(path, SpecKind::Relationship)?;
                self.field("variability", Rep::inline(VARIABILITY, 1), ctx)?;
                let mut indices = Vec::new();
                reserve(&mut indices, targets.len())?;
                for target in targets {
                    indices.push(self.tables.target(target, false, ctx)?);
                }
                let rep = self.body.targets(indices)?;
                self.field("targetPaths", rep, ctx)?;
            }
        }
        if property.custom {
            let rep = self.body.value(&Value::Bool(true), &mut self.tables, ctx)?;
            self.field("custom", rep, ctx)?;
        }
        self.metadata(&property.metadata, ctx)?;
        self.tables.end_spec()
    }

    fn metadata(
        &mut self,
        fields: &'a [Field],
        ctx: &ExportContext<'_>,
    ) -> Result<(), ExportError> {
        for field in fields {
            ctx.check_cancelled()?;
            let value = self.body.value(&field.value, &mut self.tables, ctx)?;
            self.field(field.name, value, ctx)?;
        }
        Ok(())
    }

    fn children(
        &mut self,
        path: u32,
        properties: bool,
        ctx: &ExportContext<'_>,
    ) -> Result<(), ExportError> {
        // USD child lists store local name tokens. The path table supplies their parentage.
        let indices = self.tables.paths.children(path, properties, ctx)?;
        if !indices.is_empty() {
            let rep = self.body.children(indices)?;
            let key = if properties {
                "properties"
            } else {
                "primChildren"
            };
            self.field(key, rep, ctx)?;
        }
        Ok(())
    }

    fn token_field(
        &mut self,
        key: &'static str,
        value: &'a str,
        ctx: &ExportContext<'_>,
    ) -> Result<(), ExportError> {
        let value = self.tables.token(value, ctx)?;
        self.field(key, Rep::inline(TOKEN, value), ctx)
    }

    fn field(
        &mut self,
        key: &'static str,
        value: Rep,
        ctx: &ExportContext<'_>,
    ) -> Result<(), ExportError> {
        self.tables.field(key, value, ctx)
    }
}
