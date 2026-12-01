use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::io::{self, Write};
use std::rc::Rc;

use baozi_core::{Scene, SharedBytes};
use baozi_export::{
    CancellationToken, ExportContext, ExportError, ExportErrorKind, ExportFormatInfo,
    ExportRegistry, ExportSink, Exporter, FormatExporter, StagedExportAsset,
};

const PRIMARY: &str = "model.fixture";
const FIRST: &str = "first.bin";
const SECOND: &str = "second.bin";

struct Bundle {
    reject: bool,
}

impl Bundle {
    fn stage_sidecars(context: &mut ExportContext<'_>) -> Result<(), ExportError> {
        context.write_sidecar(FIRST, b"one")?;
        context.stage_shared_sidecar(SECOND, b"two".as_slice().into())
    }
}

impl FormatExporter for Bundle {
    fn info(&self) -> ExportFormatInfo {
        ExportFormatInfo::new("fixture", "Fixture bundle", &["fixture"])
    }

    fn export(
        &self,
        _: &Scene,
        context: &mut ExportContext<'_>,
        writer: &mut dyn Write,
    ) -> Result<(), ExportError> {
        Self::stage_sidecars(context)?;
        writer.write_all(b"head")?;
        if self.reject {
            return Err(ExportError::invalid_data("injected encoder rejection"));
        }
        writer.write_all(b"body")?;
        Ok(())
    }

    fn export_owned(
        &self,
        _: &Scene,
        context: &mut ExportContext<'_>,
    ) -> Result<Vec<u8>, ExportError> {
        Self::stage_sidecars(context)?;
        Ok(b"owned".to_vec())
    }
}

fn exporter(reject: bool) -> Exporter {
    let mut registry = ExportRegistry::new();
    registry.register(Bundle { reject }).unwrap();
    Exporter::new(registry)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Open,
    Write,
    Flush,
    FirstSidecar,
    SecondSidecar,
    Commit,
    Discard,
}

const STEPS: [Step; 7] = [
    Step::Open,
    Step::Write,
    Step::Write,
    Step::Flush,
    Step::FirstSidecar,
    Step::SecondSidecar,
    Step::Commit,
];

#[derive(Default)]
struct State {
    steps: Vec<Step>,
    visible: BTreeMap<String, Vec<u8>>,
}

#[derive(Clone, Default)]
struct Sink {
    state: Rc<RefCell<State>>,
    fail_at: Option<Step>,
    cancel_at: Option<(Step, CancellationToken)>,
}

impl Sink {
    fn record(&self, step: Step) -> io::Result<()> {
        self.state.borrow_mut().steps.push(step);
        if self.fail_at == Some(step) {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                format!("injected {step:?} failure"),
            ));
        }
        if let Some((cancel_at, token)) = &self.cancel_at
            && *cancel_at == step
        {
            token.cancel();
        }
        Ok(())
    }

    fn assert_discarded(&self, after: usize, previous_primary: Option<&[u8]>) {
        let state = self.state.borrow();
        assert_eq!(
            state.steps.split_last(),
            Some((&Step::Discard, &STEPS[..after]))
        );
        assert_eq!(
            state.visible.get(PRIMARY).map(Vec::as_slice),
            previous_primary
        );
    }
}

impl ExportSink for Sink {
    fn open_asset(&mut self, name: &str) -> io::Result<Option<Box<dyn StagedExportAsset>>> {
        assert_eq!(name, PRIMARY);
        self.record(Step::Open)?;
        Ok(Some(Box::new(Staged {
            sink: self.clone(),
            name: name.to_owned(),
            bytes: Vec::new(),
            committed: false,
        })))
    }

    fn write_asset(&mut self, _: &str, _: &[u8]) -> io::Result<()> {
        panic!("the sink accepts owned sidecars")
    }

    fn write_owned_asset(&mut self, name: String, bytes: Vec<u8>) -> io::Result<()> {
        let step = match name.as_str() {
            FIRST => Step::FirstSidecar,
            SECOND => Step::SecondSidecar,
            _ => panic!("unexpected owned asset {name:?}"),
        };
        self.record(step)?;
        self.state.borrow_mut().visible.insert(name, bytes);
        Ok(())
    }

    fn write_shared_asset(&mut self, name: String, bytes: SharedBytes) -> io::Result<()> {
        self.write_owned_asset(name, bytes.into_vec())
    }
}

struct Staged {
    sink: Sink,
    name: String,
    bytes: Vec<u8>,
    committed: bool,
}

impl Write for Staged {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.sink.record(Step::Write)?;
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.sink.record(Step::Flush)
    }
}

impl StagedExportAsset for Staged {
    fn commit(mut self: Box<Self>) -> io::Result<()> {
        self.sink.record(Step::Commit)?;
        self.sink.state.borrow_mut().visible.insert(
            std::mem::take(&mut self.name),
            std::mem::take(&mut self.bytes),
        );
        self.committed = true;
        Ok(())
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if !self.committed {
            self.sink.state.borrow_mut().steps.push(Step::Discard);
        }
    }
}

fn assert_asset_error(error: &ExportError, filename: &str, step: Step) {
    assert!(
        matches!(
            error.kind(),
            ExportErrorKind::Asset { name, source }
                if name == filename
                    && source.kind() == io::ErrorKind::BrokenPipe
                    && source.to_string() == format!("injected {step:?} failure")
        ),
        "{error}"
    );
}

#[test]
fn streams_multiple_primary_chunks_and_commits_after_sidecars() {
    let sink = Sink::default();
    let report = exporter(false)
        .export_to_sink(PRIMARY, &Scene::default(), sink.clone())
        .unwrap();
    let state = sink.state.borrow();

    assert_eq!(state.steps, STEPS);
    assert_eq!(state.visible[PRIMARY], b"headbody");
    assert_eq!(state.visible[FIRST], b"one");
    assert_eq!(state.visible[SECOND], b"two");
    assert_eq!(report.format.id, "fixture");
    assert_eq!(report.written_sidecars, [FIRST, SECOND]);
}

#[test]
fn failed_sidecar_discards_unpublished_primary() {
    let sink = Sink {
        fail_at: Some(Step::SecondSidecar),
        ..Sink::default()
    };
    let error = exporter(false)
        .export_to_sink(PRIMARY, &Scene::default(), sink.clone())
        .unwrap_err();

    assert_asset_error(&error, SECOND, Step::SecondSidecar);
    sink.assert_discarded(6, None);
    let state = sink.state.borrow();
    assert_eq!(state.visible[FIRST], b"one");
    assert!(!state.visible.contains_key(SECOND));
}

#[test]
fn encoder_rejection_discards_staged_bytes_without_publishing_sidecars() {
    let sink = Sink::default();
    let error = exporter(true)
        .export_to_sink(PRIMARY, &Scene::default(), sink.clone())
        .unwrap_err();

    assert!(matches!(
        error.kind(),
        ExportErrorKind::InvalidData(message) if message == "injected encoder rejection"
    ));
    sink.assert_discarded(2, None);
    assert!(sink.state.borrow().visible.is_empty());
}

#[test]
fn a_completion_callback_can_unwind_after_asset_publication() {
    let sink = Sink::default();
    let exporter = exporter(false).with_progress(|event| {
        if event.stage == "complete" {
            std::panic::panic_any("injected completion callback panic");
        }
    });
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        exporter.export_to_sink(PRIMARY, &Scene::default(), sink.clone())
    }));
    let panic = result.expect_err("the host must receive the completion callback panic");
    assert_eq!(
        panic.downcast_ref::<&str>(),
        Some(&"injected completion callback panic")
    );
    let state = sink.state.borrow();
    assert_eq!(state.steps, STEPS);
    assert_eq!(state.visible[PRIMARY], b"headbody");
    assert_eq!(state.visible[FIRST], b"one");
    assert_eq!(state.visible[SECOND], b"two");
}

#[test]
fn staged_io_errors_preserve_the_cause_and_existing_primary() {
    for (step, after) in [
        (Step::Open, 1),
        (Step::Write, 2),
        (Step::Flush, 4),
        (Step::Commit, 7),
    ] {
        let sink = Sink {
            fail_at: Some(step),
            ..Sink::default()
        };
        sink.state
            .borrow_mut()
            .visible
            .insert(PRIMARY.into(), b"original".to_vec());

        let error = exporter(false)
            .export_to_sink(PRIMARY, &Scene::default(), sink.clone())
            .unwrap_err();

        assert_asset_error(&error, PRIMARY, step);
        if step == Step::Open {
            let state = sink.state.borrow();
            assert_eq!(state.steps, [Step::Open]);
            assert_eq!(state.visible[PRIMARY], b"original");
        } else {
            sink.assert_discarded(after, Some(b"original"));
        }
    }
}

#[test]
fn cancellation_through_the_last_sidecar_still_discards_primary() {
    for (step, after) in [
        (Step::Open, 1),
        (Step::Write, 3),
        (Step::Flush, 4),
        (Step::FirstSidecar, 5),
        (Step::SecondSidecar, 6),
    ] {
        let token = CancellationToken::new();
        let sink = Sink {
            cancel_at: Some((step, token.clone())),
            ..Sink::default()
        };
        let error = exporter(false)
            .with_cancellation(token)
            .export_to_sink(PRIMARY, &Scene::default(), sink.clone())
            .unwrap_err();

        assert!(matches!(error.kind(), ExportErrorKind::Cancelled));
        sink.assert_discarded(after, None);
    }
}

#[test]
fn cancellation_inside_commit_reports_its_outcome() {
    let token = CancellationToken::new();
    let sink = Sink {
        cancel_at: Some((Step::Commit, token.clone())),
        ..Sink::default()
    };
    exporter(false)
        .with_cancellation(token)
        .export_to_sink(PRIMARY, &Scene::default(), sink.clone())
        .unwrap();

    let state = sink.state.borrow();
    assert_eq!(state.steps, STEPS);
    assert_eq!(state.visible[PRIMARY], b"headbody");
}

#[test]
fn buffered_sink_uses_owned_encoding_and_finishes_publication_after_cancellation() {
    struct OwnedSink<'a> {
        written: &'a mut Vec<(String, Vec<u8>)>,
        token: CancellationToken,
    }

    impl ExportSink for OwnedSink<'_> {
        fn write_asset(&mut self, _: &str, _: &[u8]) -> io::Result<()> {
            panic!("the sink accepts owned assets")
        }

        fn write_owned_asset(&mut self, name: String, bytes: Vec<u8>) -> io::Result<()> {
            self.written.push((name, bytes));
            self.token.cancel();
            Ok(())
        }

        fn write_shared_asset(&mut self, name: String, bytes: SharedBytes) -> io::Result<()> {
            self.write_owned_asset(name, bytes.into_vec())
        }
    }

    let mut written = Vec::new();
    let token = CancellationToken::new();
    let sink = OwnedSink {
        written: &mut written,
        token: token.clone(),
    };
    exporter(false)
        .with_cancellation(token)
        .export_to_sink(PRIMARY, &Scene::default(), sink)
        .unwrap();

    assert_eq!(
        written,
        [
            (FIRST.into(), b"one".to_vec()),
            (SECOND.into(), b"two".to_vec()),
            (PRIMARY.into(), b"owned".to_vec()),
        ]
    );
}

#[test]
fn shared_assets_borrow_by_default_and_move_into_collecting_sinks() {
    struct BorrowingSink(SharedBytes);

    impl ExportSink for BorrowingSink {
        fn write_asset(&mut self, name: &str, bytes: &[u8]) -> io::Result<()> {
            assert_eq!(name, SECOND);
            assert_eq!(bytes.as_ptr(), self.0.as_ptr());
            Ok(())
        }
    }

    let bytes = SharedBytes::from(b"two".as_slice());
    BorrowingSink(bytes.clone())
        .write_shared_asset(SECOND.into(), bytes)
        .unwrap();

    fn move_bytes(mut sink: impl ExportSink) -> *const u8 {
        let bytes = SharedBytes::from(b"two".as_slice());
        let expected = bytes.as_ptr();
        sink.write_shared_asset(SECOND.into(), bytes).unwrap();
        expected
    }

    let mut ordered = BTreeMap::new();
    let mut hashed = HashMap::new();
    let ordered_bytes = move_bytes(&mut ordered);
    let hashed_bytes = move_bytes(&mut hashed);
    assert_eq!(ordered[SECOND].as_ptr(), ordered_bytes);
    assert_eq!(hashed[SECOND].as_ptr(), hashed_bytes);
}
