# Retire a neutral Selected staging-scope treatment

Coalescing three manual local staging-failure branches into one fallible lexical scope
passes all 355 Postprocess tests with two existing skips and strict all-target/all-feature
Clippy/fmt, but has zero repeated gains and zero repeated regressions across two ordinary
24-path rounds. Save the exact owned patch and remove this candidate. Current production
returns byte-for-byte to qualified runtime `d7f2322`; no code-quality or speedup claim keeps
an unpriced trial alive.

`prepare::execute_selected` manually drops successfully allocated scratch prefixes, stores
one runtime body cause and rejects the operation at three sites. The single-file treatment
uses a locally inferred fallible closure around the same descriptor allocation/projection,
mapping allocation and Core build. Scratch drops on scope exit; prepared values drop before
one shared local-runtime failure dispatch. Actual Core semantic rejection remains the inner
Result, and input unchanged/body failure handling stays outside. No action, byte admission,
poll, final-control or error precedence changes; no new helper/type/guard or inline hint.

Existing cleanup, rejected-Core-build, final cancellation, normal/tangent and unchanged tests
are not edited. The initial fmt check asks only to wrap one action-execution closure; apply
that exact layout and preserve the original failure/freeze, then pass retry/tests/lint.
All 880 candidate release inputs stay frozen afterward. Candidate build uses the same
absolute isolated source and ordinary Rust1.95/LLVM22.1.2 O3/ThinLTO/CGU1/System/unwind.
Every local crate is rebuilt without prior diagnostic wrappers, and the isolated copy is
restored to its exact original bytes in `finally`. Main source is never broadly restored.

Ordinary reference SHA-256 is
`5951a16c761b0432c682cf57fc026e02bc2eef3e8c83a26203c18016f2f8c9ef`;
candidate is `e2dfc0617f4997c17d4cfd8ab2a55bbd58e60de9ae2dce0fd7d1b669d1478d27`.
Both files are 5,681,392 bytes. The Selected entry's next-symbol span falls 21,576 to 20,924
bytes and non-NOP instruction count 5,394 to 5,231. Its local stack bottom probe changes
0xf40 to 0xeb0 after the same preceding page probes. These are static observations, not an
executed working-set or latency price.

The unchanged comparison runner retains twenty fresh children after three excluded per
path/engine; reference/candidate then candidate/reference. All original analytical/precision
oracles pass. The [48-row export](2026-11-15-selected-fallible-scope.csv) retains each variant's
median, IQR and own Assimp observations. In microseconds, round one / round two:

| Memory endpoint | Ordinary reference | Lexical scope candidate |
| --- | ---: | ---: |
| OBJ1 Prepare | 38.1665 / 39.6460 | 36.8750 / 39.1255 |
| Repeated16384 Prepare | 577.9375 / 578.6670 | 580.2495 / 581.2920 |
| Grid128 Import | 10,642.3545 / 10,422.1460 | 10,430.3750 / 10,474.2295 |

No path has a same-direction difference exceeding both IQRs in both rounds. A smaller
Selected body is therefore not an ordinary repair. After verifying all frozen candidate
hashes and the sole source diff, save the patch/decision, reverse only that reviewed
`prepare.rs` patch, verify the file equals HEAD and all 880 ordinary input hashes again.
The cleanup candidate and its test-free implementation are entirely retired. Source-exact
restoration needs no mechanical repeat of the already qualified full workspace.

Machine-local `selected-fallible-scope-20261115-*` retains qualification, the initial fmt
correction, build, linked shape, raw observations, pairs, decision and retired patch. No
second cleanup/hint/layout variant is selected from this neutral result. Maintained
full 110/RSS/archive qualification remains d7f2322 with the same four repeated small breaches.
