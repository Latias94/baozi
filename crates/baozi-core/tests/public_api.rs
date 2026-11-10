use baozi_core::{OrderedMap, PreparedOrderedMapCapacity};

#[test]
fn prepared_ordered_map_capacity_is_nameable_by_external_callers() {
    let mut map = OrderedMap::<String, u32>::new();
    let plan = map.capacity_plan(1).expect("one entry capacity plan");
    let prepared = map
        .prepare_capacity_replacement(plan)
        .expect("one entry replacement allocation");

    fn assert_public_type(_: &PreparedOrderedMapCapacity<'_, String, u32>) {}
    assert_public_type(&prepared);
}

#[test]
fn scene_construction_is_nameable_only_as_one_opaque_value() {
    fn accepts_construction(
        _: baozi_core::__scene_integration::integration::SceneConstruction<'_>,
    ) {
    }
    fn accepts_error(_: baozi_core::__scene_integration::integration::SceneConstructionStartError) {
    }

    let _: fn(baozi_core::__scene_integration::integration::SceneConstruction<'_>) =
        accepts_construction;
    let _: fn(baozi_core::__scene_integration::integration::SceneConstructionStartError) =
        accepts_error;
}

#[test]
fn scene_bridge_is_available_without_feature_authority() {
    use baozi_core::__scene_integration::authoring::SceneAuthoringBatch;
    use baozi_core::__scene_integration::integration::{
        SceneCandidate, SceneConstruction, SceneConstructionStartError, ScenePublicationError,
        ScenePublishedSuccess,
    };

    fn accepts_session_types(
        _: SceneCandidate,
        _: ScenePublicationError,
        _: ScenePublishedSuccess,
    ) {
    }
    let _: fn(SceneCandidate, ScenePublicationError, ScenePublishedSuccess) = accepts_session_types;

    fn _admit_authority_free_input(input: SceneAuthoringBatch<'_>) {
        let _: Result<SceneConstruction<'_>, SceneConstructionStartError> =
            SceneConstruction::try_new(input, baozi_core::SceneValidationLimits::default());
    }
}
