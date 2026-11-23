mod common;

use baozi_import::{
    ImportCause, ImportFailure, ImportOperationControl, ImportPhase, ImportProgressPhase,
    ImportProgressUnit, ScopeAbortCause,
};
use baozi_operation::{
    CancellationOrigin, ControlCause, ProgressDecision, ProgressEvent, StoreRuntimeError,
};
use common::{
    TestResult, expected_error, import_assets_result_with_control, sidecar_options,
    skinned_triangle_bin, skinned_triangle_gltf, triangle_bin, triangle_gltf, triangle_png,
};
use serde_json::{Value, json};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static REFUSE_SCRATCH_BYTES: Cell<usize> = const { Cell::new(0) };
}

struct TestAllocator;

// SAFETY: Successful allocations and their deallocation use System with the original layouts.
unsafe impl GlobalAlloc for TestAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if REFUSE_SCRATCH_BYTES
            .try_with(|bytes| {
                layout.size() == bytes.get()
                    && layout.align() >= align_of::<u32>()
                    && bytes.replace(0) != 0
            })
            .unwrap_or(false)
        {
            return std::ptr::null_mut();
        }
        // SAFETY: The caller supplies a valid allocation layout.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: The pointer was allocated by System with the same layout.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: TestAllocator = TestAllocator;

#[test]
fn relation_allocation_failure_precedes_finalize_cancellation() -> TestResult<()> {
    // This fixture reserves one palette maximum and four influence-uniqueness marks.
    for (allocation_bytes, cancel) in [(16, false), (16, true), (32, true)] {
        let control = ImportOperationControl::default().with_progress_observer(
            move |event: ProgressEvent<ImportProgressPhase, ImportProgressUnit>| {
                if event.phase() == ImportProgressPhase::Validate {
                    REFUSE_SCRATCH_BYTES.set(allocation_bytes);
                }
                if event.phase() == ImportProgressPhase::Finalize {
                    assert_eq!(REFUSE_SCRATCH_BYTES.replace(0), 0);
                    if cancel {
                        return ProgressDecision::Cancel;
                    }
                }
                ProgressDecision::Continue
            },
        );
        let (result, _) = import_assets_result_with_control(
            "models/skin.gltf",
            [
                ("models/skin.gltf", skinned_triangle_gltf()),
                ("models/skin.bin", skinned_triangle_bin()),
            ],
            sidecar_options(),
            control,
        )?;
        assert_scratch_failure(&expected_error(result)?, ImportPhase::DraftBuilt, cancel);
    }
    Ok(())
}

#[test]
fn image_index_allocation_failure_precedes_finalize_cancellation() -> TestResult<()> {
    let mut document: Value = serde_json::from_slice(&triangle_gltf())?;
    let image_names = [
        "first.png",
        "second.png",
        "third.png",
        "fourth.png",
        "fifth.png",
    ];
    document["images"] = json!(image_names.map(|name| json!({ "uri": name })));
    document["textures"] = json!(std::array::from_fn::<_, 5, _>(
        |index| json!({"source": index, "sampler": 0})
    ));
    document["materials"][0]["pbrMetallicRoughness"]["metallicRoughnessTexture"] =
        json!({"index": 1});
    document["materials"][0]["normalTexture"] = json!({"index": 2});
    document["materials"][0]["occlusionTexture"] = json!({"index": 3});
    document["materials"][0]["emissiveTexture"] = json!({"index": 4});
    let document = serde_json::to_vec(&document)?;

    for cancel in [false, true] {
        let mut dependencies = 0;
        let control = ImportOperationControl::default().with_progress_observer(
            move |event: ProgressEvent<ImportProgressPhase, ImportProgressUnit>| {
                if event.phase() == ImportProgressPhase::AcquireDependency {
                    dependencies += 1;
                    if dependencies == 6 {
                        // Primary, geometry buffer and five images occupy seven resource rows.
                        REFUSE_SCRATCH_BYTES.set(7 * size_of::<u32>());
                    }
                }
                if event.phase() == ImportProgressPhase::Finalize {
                    assert_eq!(REFUSE_SCRATCH_BYTES.replace(0), 0);
                    if cancel {
                        return ProgressDecision::Cancel;
                    }
                }
                ProgressDecision::Continue
            },
        );
        let (result, _) = import_assets_result_with_control(
            "scene.gltf",
            [
                ("scene.gltf", document.clone()),
                ("triangle.bin", triangle_bin()),
            ]
            .into_iter()
            .chain(image_names.map(|name| (name, triangle_png()))),
            sidecar_options(),
            control,
        )?;
        assert_scratch_failure(
            &expected_error(result)?,
            ImportPhase::SelectionCompleted,
            cancel,
        );
    }
    Ok(())
}

fn assert_scratch_failure(failure: &ImportFailure, stage: ImportPhase, cancel: bool) {
    let ImportCause::Scope(abort) = failure.cause() else {
        panic!("expected the original allocation error, got {failure:?}");
    };
    assert!(
        matches!(
            abort.cause(),
            ScopeAbortCause::SceneAllocation(StoreRuntimeError::BatchAllocationFailed)
        ),
        "unexpected cause: {:?}",
        abort.cause()
    );
    assert_eq!(failure.last_completed().phase(), stage);
    let terminal_control = cancel.then_some(ControlCause::Cancelled {
        origin: CancellationOrigin::Observer,
    });
    assert_eq!(failure.terminal_control_cause(), terminal_control.as_ref());
}
