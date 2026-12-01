#![no_main]
#![forbid(unsafe_code)]

use baozi::{
    ImportError, ImportLimits, Importer, Scene,
    formats::{collada::ColladaImporter, mjcf::MjcfImporter, urdf::UrdfImporter},
    import::{
        FormatImporter, FormatInfo, FormatRegistry, ImportContext, ImportErrorKind,
        MatchConfidence, ProbeInput,
    },
};
use libfuzzer_sys::fuzz_target;

const PROBE_BYTES: usize = 4_096;
const MAX_PRIMARY_BYTES: usize = PROBE_BYTES + 1;
const CONTROL_BYTES: usize = 10;
const DETECTORS: [(&str, &[&str]); 4] = [
    ("org.baozi.fuzz.detector0", &["d0"]),
    ("org.baozi.fuzz.detector1", &["d1"]),
    ("org.baozi.fuzz.detector2", &["shared"]),
    ("org.baozi.fuzz.detector3", &["shared"]),
];
const SOURCES: [(&str, &str); 4] = [
    ("fuzz.bin", "bin"),
    ("fuzz.D0", "d0"),
    ("fuzz.d1", "d1"),
    ("fuzz.SHARED", "shared"),
];

fuzz_target!(|data: &[u8]| {
    let byte = |index: usize| data.get(index).copied().unwrap_or_default();
    let (source, extension) = SOURCES[usize::from(byte(3)) % SOURCES.len()];
    let primary = &data[data.len().min(CONTROL_BYTES)..];
    let primary = &primary[..primary.len().min(MAX_PRIMARY_BYTES)];
    let probe = &primary[..primary.len().min(PROBE_BYTES)];
    check_xml_probes(probe, byte(3));
    let plans = [
        DetectorPlan::decode(byte(4), byte(5), byte(6), byte(0)),
        DetectorPlan::decode(byte(7), byte(8), byte(9), byte(1)),
        DetectorPlan::decode(byte(2), byte(5), byte(9), byte(6)),
        DetectorPlan::decode(byte(0), byte(6), byte(8), byte(7)),
    ];
    let expected = expected_route(&plans, probe, extension);
    for order in [[0, 1, 2, 3], [3, 2, 1, 0]] {
        let mut importer = Importer::new(FormatRegistry::new()).with_limits(
            ImportLimits::new()
                .with_max_file_bytes(MAX_PRIMARY_BYTES as u64)
                .with_max_total_bytes(MAX_PRIMARY_BYTES as u64)
                .with_max_files(1)
                .with_max_asset_observation_bytes(4096)
                .with_max_vertices(0)
                .with_max_indices(0)
                .with_max_meshes(0)
                .with_max_nodes(0)
                .with_max_depth(0)
                .with_max_image_bytes(0)
                .with_max_custom_properties(0)
                .with_max_custom_property_bytes(0)
                .with_max_diagnostics(0),
        );
        for index in order {
            let (id, extensions) = DETECTORS[index];
            importer
                .register(SyntheticImporter {
                    info: FormatInfo::new(id, "Fuzz detector", extensions),
                    plan: plans[index],
                })
                .expect("register distinct synthetic formats");
        }
        for _ in 0..2 {
            assert_eq!(observe(&importer, source, primary), expected);
        }
    }
});

fn check_xml_probes(header: &[u8], extension: u8) {
    let extension = ["xml", "urdf", "mjcf", "dae"][usize::from(extension) % 4];
    let input = ProbeInput::new(header, Some(extension), None);
    let xml: [&dyn FormatImporter; 3] = [&ColladaImporter, &UrdfImporter, &MjcfImporter];
    assert!(
        xml.iter()
            .filter(|plugin| plugin.can_read(&input) == MatchConfidence::High)
            .count()
            <= 1
    );
}

#[derive(Clone, Copy)]
enum DetectorPlan {
    Fixed(MatchConfidence),
    Extension,
    ProbeByte { offset: usize, expected: u8 },
}

impl DetectorPlan {
    fn decode(opcode: u8, low: u8, expected: u8, high: u8) -> Self {
        use MatchConfidence::{High, Low, Medium, None};
        match opcode % 6 {
            0 => Self::Fixed(None),
            1 => Self::Fixed(Low),
            2 => Self::Fixed(Medium),
            3 => Self::Fixed(High),
            4 => Self::ProbeByte {
                offset: usize::from(u16::from_le_bytes([low, high])) % MAX_PRIMARY_BYTES,
                expected,
            },
            _ => Self::Extension,
        }
    }

    fn score(self, probe: &[u8], extension_matches: bool) -> MatchConfidence {
        match self {
            Self::Fixed(score) => score,
            Self::Extension if extension_matches => MatchConfidence::ExtensionOnly,
            Self::ProbeByte { offset, expected } if probe.get(offset) == Some(&expected) => {
                MatchConfidence::High
            }
            _ => MatchConfidence::None,
        }
    }
}

struct SyntheticImporter {
    info: FormatInfo,
    plan: DetectorPlan,
}

impl FormatImporter for SyntheticImporter {
    fn info(&self) -> FormatInfo {
        self.info
    }

    fn can_read(&self, probe: &ProbeInput<'_>) -> MatchConfidence {
        assert!(probe.header.len() <= PROBE_BYTES);
        let extension_matches = probe
            .extension_hint
            .is_some_and(|ext| self.info.extensions.contains(&ext));
        self.plan.score(probe.header, extension_matches)
    }

    fn import(&self, _ctx: &mut ImportContext<'_>) -> Result<Scene, ImportError> {
        Ok(Scene::default())
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Route {
    Selected(&'static str),
    Unknown,
    Ambiguous(Vec<&'static str>),
}

fn observe(importer: &Importer, source: &str, primary: &[u8]) -> Route {
    match importer.read_bytes(source, primary) {
        Ok(report) => {
            assert!(
                report
                    .loaded_assets()
                    .map(|path| path.as_str())
                    .eq([source])
            );
            Route::Selected(report.format.id)
        }
        Err(error) => match error.kind() {
            ImportErrorKind::UnknownFormat(path) => {
                assert_eq!(path.as_str(), source);
                Route::Unknown
            }
            ImportErrorKind::AmbiguousFormat(ids) => {
                let mut ids = ids.clone();
                ids.sort_unstable();
                Route::Ambiguous(ids)
            }
            other => panic!("unexpected synthetic import error: {other:?}"),
        },
    }
}

fn expected_route(plans: &[DetectorPlan; 4], probe: &[u8], extension: &str) -> Route {
    let scores = std::array::from_fn::<_, 4, _>(|index| {
        plans[index].score(probe, DETECTORS[index].1.contains(&extension))
    });
    let best = scores.into_iter().max().expect("four detector scores");
    if best == MatchConfidence::None {
        return Route::Unknown;
    }
    let winners: Vec<_> = DETECTORS
        .iter()
        .zip(scores)
        .filter_map(|(&(id, _), score)| (score == best).then_some(id))
        .collect();
    match winners.as_slice() {
        [winner] => Route::Selected(winner),
        _ => Route::Ambiguous(winners),
    }
}
