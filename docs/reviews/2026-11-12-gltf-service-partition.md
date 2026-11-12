# Separate GLB service CPU from first-touch variation

Frozen source is accepted `6ad747d`. One isolated diagnostic executable supports four runtime
modes only while the actual glTF callback runs: `off` leaves services intact, `control` omits the
root admission poll, `ledger` omits its numerical header/bounds/attempted update, and `both` skips
that root admission after the existing service-state check. Scope terminal/reentry/class lowering
and the Import submission/root-state guards remain. Host IO, retained construction and physical
storage continue. These deliberate budget/control omissions are never a production candidate.
No elapsed result here is ordinary timing qualification.

## Fresh children expose large variation

Two mode-order-reversed rounds run three excluded plus 20 retained children for each of GLB1,
GLB32 and an unaffected STL1 control. All 552 original complete-pipeline output/precision checks
pass. The [72-row cold export](2026-11-12-gltf-service-partition-cold.csv) retains medians/IQRs.
GLB32 import medians, microseconds:

| Round | off | control | ledger | both |
| --- | ---: | ---: | ---: | ---: |
|1|576.562|508.688|499.125|482.084|
|2|542.021|517.771|498.666|530.500|

Combined omission does not provide a stable additive fraction across these cold-child rounds;
GLB1 and the unchanged STL control also fluctuate. Do not subtract independent medians as exact
component costs or attribute every cold difference to the omitted service.

## Warm repeats price the executing work

A separate same-binary warm diagnostic repeats the original complete measurement 260 times per
child: four excluded, 256 retained. Each iteration still creates its importer/plan, calls the same
public import/preparation/extraction endpoints, observes selected geometry and drops native owners.
Every iteration's complete observation, native scalar width and output size must exactly equal
that child's initial observation; the original validator checks its final output against the fixed
corpus. 72 children therefore execute 18,720 successful complete pipelines with within-child
output/precision equality. Two reversed rounds use three child averages per case/mode. This
removes repeated cold execution from the attribution question; it does not replace the required
fresh-child comparison. Cargo/tests/samplers do not overlap either collection.

The [96-row warm export](2026-11-12-gltf-service-partition-warm.csv) gives the distribution of child
averages. Medians in microseconds:

| Input / round | off import | control | ledger | both |
| --- | ---: | ---: | ---: | ---: |
|gltf-shared-1 /1|61.065|58.393|56.945|54.364|
|gltf-shared-1 /2|60.980|60.533|57.833|56.912|
|gltf-shared-32 /1|291.609|279.678|264.312|252.276|
|gltf-shared-32 /2|299.269|274.458|257.015|248.639|
|stl-repeated-1 /1|14.032|13.914|14.089|13.702|
|stl-repeated-1 /2|15.149|14.689|14.598|15.579|

In GLB32, omitting ledger work changes 291.609/299.269 to 264.312/257.015 us; omitting both changes
it to 252.276/248.639 us. This bounds a real executing service contribution in this diagnostic, but
still leaves roughly 250 us of hot import. It cannot explain the whole ordinary Assimp gap.

The same-child coarse stage capture locates normal core tables at 38.443/38.668 us and remaining
relations at 10.247/10.134 us. Format callback work excluding completion remains 236.441/242.731 us;
even with both root services omitted it is 195.979/193.067 us. These residuals are formed inside each
child before summarizing. The next locating measurement belongs inside glTF admission/decoding,
normalization and source association, with the generic service cost kept distinct. Do not prioritize
another shared-counter protocol rewrite or remove all validation on the basis of this capture.

The wrapper adds coarse clocks, mode branches and repeated observation work outside endpoint
clocks. Warm cache/allocation state differs from fresh children; medians of three child averages
are attribution evidence only. Warm control differences are small compared with cold variation.
The isolated build restores all 1,666 baseline inputs afterward; main runtime remains unchanged.

Local receipts use `gltf-service-partition-*` and `gltf-service-warm-*` under
`target/review/format-depth-execution/`. The cold/warm binary SHA-256 values are respectively
`de9a2aa0a7d5ec18960301694fd8d7be34250a2eb7d7c5b1a43c4818a3daaf45` and
`c888a6c182161b97623ee998aa1cfb1d7c27cb67109794f7ed771917f4cc4fd9`.
