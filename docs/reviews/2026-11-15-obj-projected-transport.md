# Price OBJ projected transport before replacing its intermediate representation

Using the existing bounded numerical source over OBJ's existing compact UV/Normal values and
selectors does not establish a stable endpoint improvement. Two ordinary paired rounds over
24 memory paths have **zero repeated gains and zero repeated regressions**; all analytical
output and precision checks pass. The private contrast is not integrated. Current production
remains the [qualified unique-domain replacement](2026-11-15-unique-scene-domains.md), `a0ec688`.

This is a narrower question than deleting the intermediate representation. The candidate keeps
parsing, compact source construction, optional-channel remapping/ordering, selectors, Position
identity, profile and metadata. It changes only the authoring transport for the same final Corner
scalars: `GeometryAttributeAuthoring::f32_source` borrows the existing values/selectors instead of
passing them as a DenseF32 projected input. Both dense and general OBJ construction use it.
The reader handles bounded requested ranges and tuple splits with checked lookup; Core retains
its existing returned-count and finite destination checks. No Core code, trusted flag, bypass,
new backend or whole-field temporary projection is introduced.

OBJ still parses and rejects every nonfinite source literal, including unused or discarded input.
Its closed compact channel consists of referenced source tuples. This does not change the public
projected-authoring API's whole-supplied-source qualification, including its discarded-value
regressions; those Core paths are unchanged. Numerical source reads run synchronously inside the
original admitted operation and cannot retain a source or reenter the parser context.

## Actual observations

Microsecond medians, round one / round two. The
[48-row export](2026-11-15-obj-projected-transport.csv) includes all paths, both IQRs and each
variant's own Assimp observations.

| Memory path | Original projection | Existing-source transport | Original IQR | Source IQR |
| --- | ---: | ---: | ---: | ---: |
| Grid128 Import | 11352.7915 / 11349.1665 | 11019.1880 / 11097.9165 | 448.9480 / 457.1570 | 503.0000 / 241.6245 |
| Grid128 Pipeline | 11571.3955 / 11420.0625 | 11095.1040 / 11261.1455 | 516.1360 / 335.94775 | 396.95825 / 418.22875 |
| Repeated16384 Import | 2657.6670 / 2589.4165 | 2609.0625 / 2602.6460 | 192.1765 / 133.8860 | 175.34425 / 68.7610 |
| OBJ1 Prepare | 42.2500 / 42.5205 | 40.3960 / 41.1245 | 10.21875 / 11.81225 | 5.6765 / 10.81275 |

Grid Import's nominal reductions are 333.6035 / 251.2500 us, or 2.94% / 2.21%. Neither
round exceeds both variant IQRs. A repeated change requires the same direction and separation
from both IQRs in both rounds. The unchanged missing-normal preparation and other controls also
have no repeated change. This is not evidence that every removed action costs zero or that a
larger representation change would be neutral; it does not establish a source-transport speedup.

The changed static Grid schedule has 15,360 bounded source reads and 15,360 checked writes for
its optional channels, versus 196,608 projected tuple actions and 1,042 supplied-source checks.
The compact intermediate bytes and construction walks still exist. Work counts alone therefore
do not provide a millisecond savings budget. Today's ordinary approximately 3.6-ms Grid gap
against Assimp remains unallocated by this contrast.

## Qualification and decision

The private candidate passes all 197 OBJ tests and strict all-target/all-feature OBJ Clippy.
Its same-absolute-path ordinary control is the exact `a0ec688` binary; both use Rust 1.95.0,
O3/ThinLTO/one codegen unit/System/unwind, original corpus and original public endpoint clocks.
Round two reverses variant order. Each engine/path retains twenty fresh children after three
excluded children. Collection runs without Cargo, tests, samplers or agents. There is no complete
110-path/RSS campaign for a contrast that is not selected for integration.

The control is 5,702,448 bytes, SHA-256
`81b7495b28e79db8c7b962e822361e8dac00b477a9f9a1dfb160bf9570be5cad`.
The candidate is 5,703,472 bytes, SHA-256
`18b6a623747c717dcfda96e1dd8859835cc7b10edb76dd4ffc9f590bdae95589`.
Exactly two private OBJ source files differ. After collection, only those owned private files
are restored and all 881 ordinary reference input hashes match. Main source and its index are
untouched by this experiment. Machine-local `obj-corner-source-*` artifacts retain the patch,
source hashes, builds, raw measurements, test receipts and restoration receipt.

The broader necessity read finds that local compact numbering is not an observable output or
metadata requirement. Actual corner source references, native scalar bits, segment UV width,
partial-channel policy and source lifetimes are requirements. Retaining the complete original
corner-reference buffer can increase peak storage, so deleting 919,572 intermediate bytes does
not by itself imply a memory saving. The next separate format-local cut must replace the actual
optional-channel normalization, preserve these facts and measure the resulting tradeoff. Merely
integrating this adapter or repeating the same counterfactual is not selected.
