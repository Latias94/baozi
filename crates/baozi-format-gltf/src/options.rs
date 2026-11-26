#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct GltfOptions {
    pub scene_selection: GltfSceneSelection,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum GltfSceneSelection {
    /// Selects the document's default scene, or the first scene when permitted by the import mode.
    #[default]
    Default,
    Index(usize),
}
