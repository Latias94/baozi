//! Pre-allocation resource accounting for recipe evaluation.

use crate::error::{ModelError, ModelErrorKind};

/// Resource ceilings for one model build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelBudget {
    /// Serialized recipe byte limit.
    pub max_recipe_bytes: usize,
    /// Maximum number of recipe nodes.
    pub max_nodes: usize,
    /// Maximum active definition and assembly nesting depth.
    pub max_depth: usize,
    /// Maximum points in one profile, including all holes.
    pub max_profile_points: usize,
    /// Maximum subdivisions per parameter axis.
    pub max_segments: u32,
    /// Maximum cumulative instance count.
    pub max_instances: usize,
    /// Maximum cumulative geometric vertices.
    pub max_vertices: usize,
    /// Maximum cumulative triangles.
    pub max_triangles: usize,
    /// Maximum number of CSG operations.
    pub max_csg_ops: usize,
    /// Maximum cumulative estimated buffer and provenance bytes.
    pub max_memory_bytes: usize,
}

impl Default for ModelBudget {
    fn default() -> Self {
        Self {
            max_recipe_bytes: 4 * 1024 * 1024,
            max_nodes: 4_096,
            max_depth: 64,
            max_profile_points: 8_192,
            max_segments: 512,
            max_instances: 16_384,
            max_vertices: 1_000_000,
            max_triangles: 2_000_000,
            max_csg_ops: 256,
            max_memory_bytes: 256 * 1024 * 1024,
        }
    }
}

/// Cumulative resource usage in a model ledger.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ModelUsage {
    /// Recipe bytes processed.
    pub recipe_bytes: usize,
    /// Recipe nodes visited or declared.
    pub nodes: usize,
    /// Instances billed.
    pub instances: usize,
    /// Vertices billed.
    pub vertices: usize,
    /// Triangles billed.
    pub triangles: usize,
    /// Boolean operations billed.
    pub csg_ops: usize,
    /// Estimated allocation bytes billed.
    pub memory_bytes: usize,
}

/// Checked cumulative accounting and active definition stack for one build.
#[derive(Debug)]
pub struct ModelLedger {
    budget: ModelBudget,
    usage: ModelUsage,
    work_steps: usize,
    active: Vec<String>,
}

impl ModelLedger {
    /// Creates an empty ledger using the supplied limits.
    pub fn new(budget: &ModelBudget) -> Self {
        Self {
            budget: budget.clone(),
            usage: ModelUsage::default(),
            work_steps: 0,
            active: Vec::new(),
        }
    }

    /// Returns the resource ceilings.
    pub fn budget(&self) -> &ModelBudget {
        &self.budget
    }

    /// Returns the current cumulative counters.
    pub fn usage(&self) -> ModelUsage {
        self.usage
    }

    /// Returns the cumulative work limit derived from the triangle budget.
    pub fn max_work_steps(&self) -> usize {
        self.budget.max_triangles.saturating_mul(128).max(4_096)
    }

    /// Bills deterministic modeling work against the cumulative step limit.
    pub fn charge_work(&mut self, steps: usize) -> Result<(), ModelError> {
        self.work_steps = after(self.work_steps, steps, self.max_work_steps(), "work steps")?;
        Ok(())
    }

    /// Bills bytes before decoding recipe input.
    pub fn charge_recipe_bytes(&mut self, count: usize) -> Result<(), ModelError> {
        self.usage.recipe_bytes = after(
            self.usage.recipe_bytes,
            count,
            self.budget.max_recipe_bytes,
            "recipe bytes",
        )?;
        Ok(())
    }

    /// Bills recipe nodes.
    pub fn charge_nodes(&mut self, count: usize) -> Result<(), ModelError> {
        self.usage.nodes = after(self.usage.nodes, count, self.budget.max_nodes, "nodes")?;
        Ok(())
    }

    /// Bills one or more placements before expansion.
    pub fn charge_instances(&mut self, count: usize) -> Result<(), ModelError> {
        self.usage.instances = after(
            self.usage.instances,
            count,
            self.budget.max_instances,
            "instances",
        )?;
        Ok(())
    }

    /// Bills vertex and triangle counts together.
    pub fn charge_geometry(&mut self, vertices: usize, triangles: usize) -> Result<(), ModelError> {
        let vertices = after(
            self.usage.vertices,
            vertices,
            self.budget.max_vertices,
            "vertices",
        )?;
        let triangles = after(
            self.usage.triangles,
            triangles,
            self.budget.max_triangles,
            "triangles",
        )?;
        self.usage.vertices = vertices;
        self.usage.triangles = triangles;
        Ok(())
    }

    /// Bills estimated buffer and provenance storage.
    pub fn charge_memory(&mut self, bytes: usize) -> Result<(), ModelError> {
        self.usage.memory_bytes = after(
            self.usage.memory_bytes,
            bytes,
            self.budget.max_memory_bytes,
            "memory bytes",
        )?;
        Ok(())
    }

    /// Bills an array of fixed-size records with checked multiplication.
    pub fn charge_buffer(&mut self, count: usize, stride: usize) -> Result<(), ModelError> {
        self.charge_memory(product(count, stride)?)
    }

    /// Bills Boolean operations before running the backend.
    pub fn charge_csg_ops(&mut self, count: usize) -> Result<(), ModelError> {
        self.usage.csg_ops = after(
            self.usage.csg_ops,
            count,
            self.budget.max_csg_ops,
            "CSG operations",
        )?;
        Ok(())
    }

    /// Checks subdivision count against the configured limit.
    pub fn check_segments(&self, count: u32) -> Result<(), ModelError> {
        after(
            0,
            count as usize,
            self.budget.max_segments as usize,
            "segments",
        )
        .map(|_| ())
    }

    /// Checks nesting before descending into another level.
    pub fn check_depth(&self, depth: usize) -> Result<(), ModelError> {
        after(0, depth, self.budget.max_depth, "nesting depth").map(|_| ())
    }

    /// Enters a definition, rejecting an already active name or excess nesting.
    pub fn enter_node(&mut self, name: &str) -> Result<(), ModelError> {
        if let Some(start) = self.active.iter().position(|active| active == name) {
            let cycle = self.active[start..]
                .iter()
                .map(String::as_str)
                .chain([name]);
            return Err(ModelError::new(
                ModelErrorKind::CycleDetected,
                cycle.collect::<Vec<_>>().join(" -> "),
            )
            .at_node(name));
        }
        self.check_depth(self.active.len() + 1)?;
        self.active.push(name.to_owned());
        Ok(())
    }

    /// Leaves the most recently entered definition.
    pub fn exit_node(&mut self) {
        self.active.pop();
    }
}

fn after(current: usize, count: usize, limit: usize, name: &str) -> Result<usize, ModelError> {
    let total = current.checked_add(count).ok_or_else(overflow)?;
    if total > limit {
        return Err(ModelError::new(
            ModelErrorKind::BudgetExceeded,
            format!("{name}: {total} exceeds limit {limit}"),
        ));
    }
    Ok(total)
}

pub(crate) fn overflow() -> ModelError {
    ModelError::new(ModelErrorKind::BudgetExceeded, "resource count overflow")
}

pub(crate) fn product(left: usize, right: usize) -> Result<usize, ModelError> {
    left.checked_mul(right).ok_or_else(overflow)
}
