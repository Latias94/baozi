# Security Policy

Baozi parses untrusted asset files. Treat every importer as security-sensitive.

## Supported Versions

Before the canonical `0.1.0` release, security fixes apply to the current `main` branch.
The `baozi 0.0.1` registry placeholder is not a supported release. After `0.1.0`, security
fixes target the latest canonical `0.x` line. Report older affected versions as well.
[Release policy](docs/contributing/release-policy.md)

## Reporting a Vulnerability

Please report suspected vulnerabilities privately to Mingzhen Zhuang at `superfrankie621@gmail.com`.

Include:

- affected Baozi revision or crate version
- input file or minimized reproducer, if shareable
- observed behavior and expected behavior
- platform, Rust version, and enabled Cargo features

## Security Baseline

- Baozi's parser code forbids `unsafe`. This does not cover code supplied by dependencies or hosts.
- Parser failures must return `Result::Err` or diagnostics, not panic.
- Configure `ImportLimits` to bound bytes, file counts, decoded image payloads, geometry, nodes,
  hierarchy depth, and diagnostics. Format parsers check declared sizes and use fallible
  reservations before allocating file-controlled data.
- Use the shared import and decode budgets when authoring a format plugin. Cancellation remains
  cooperative, so hosts own admission limits and timeouts around blocking IO.
- Read sidecars and textures through `ImportContext::read_relative` with the declaring asset
  as the origin. It resolves references through the configured `AssetIo`. Lenient mode does not
  bypass explicit denial. Native path confinement assumes a stable directory tree. A network
  backend is responsible for enforcing its own policy on redirects and connected addresses.
- Exercise supported format paths with fuzz targets and malformed regression fixtures.
- Export validates the owned scene before encoding it. Native file export stages output in
  the selected directory and validates generated sibling filenames. Applications control
  destination permissions and can supply their own `ExportSink` for storage policy.

[Threat model and verification](docs/security/parser-threat-model.md)
